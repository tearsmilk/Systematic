// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Systematic entry point.
//!
//! Starts with one command: initialise logging, load (or create) `config.yml`, build the kernel, report what
//! stage 2 will auto-start, then run the interactive console until `stop`, EOF or Ctrl-C — shutting down cleanly.
//! Networking, processes and the Minecraft gateway arrive in later stages; this is the lifecycle skeleton.

use std::path::PathBuf;

use anyhow::Context;
use systematic_config::Config;
use systematic_console::{execute, Action};
use systematic_kernel::Kernel;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tracing::{error, info, warn};

/// The config written on first run when none exists (the spec's example, trimmed to what stage 1 validates).
const DEFAULT_CONFIG: &str = include_str!("../../../config.yml");

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_logging();

    let config_path = config_path_from_args();
    let config = load_or_create_config(&config_path)?;

    let mut kernel = Kernel::new(config).context("building kernel")?;
    info!(
        servers = kernel.server_count(),
        "Systematic запущен (config: {})",
        config_path.display()
    );
    // Start the ICP server (virtual network control plane) before launching children, so each child's env
    // carries the ICP endpoint + its token for a future core adapter to connect back.
    match kernel.start_icp().await {
        Ok(ep) => info!("ICP слушает на {ep}"),
        Err(e) => warn!("не удалось запустить ICP: {e}"),
    }
    match kernel.start_gateway().await {
        Ok(addr) => info!("Шлюз Minecraft (лимбо) слушает на {addr}"),
        Err(e) => warn!("не удалось запустить шлюз Minecraft: {e}"),
    }

    // Auto-start the servers marked auto-start (stage 2: real child processes).
    let auto: Vec<String> = kernel
        .auto_start_servers()
        .map(|r| r.id.as_str().to_string())
        .collect();
    for id in &auto {
        match kernel.start_server(id) {
            Ok(()) => info!("авто-запуск: {id}"),
            Err(e) => warn!("авто-запуск {id} пропущен: {e}"),
        }
    }
    info!("Введите help для списка команд. stop или Ctrl-C — остановка.");

    run_console(&mut kernel, &config_path).await?;

    info!("Systematic остановлен.");
    Ok(())
}

fn init_logging() {
    use tracing_subscriber::{fmt, EnvFilter};
    let filter = EnvFilter::try_from_env("SYSTEMATIC_LOG")
        .or_else(|_| EnvFilter::try_new("info"))
        .expect("valid default filter");
    fmt().with_env_filter(filter).with_target(false).init();
}

fn config_path_from_args() -> PathBuf {
    // `systematic [--config <path>] [<path>]`; default ./config.yml.
    let mut args = std::env::args().skip(1).peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" | "-c" => {
                if let Some(p) = args.next() {
                    return PathBuf::from(p);
                }
            }
            other if !other.starts_with('-') => return PathBuf::from(other),
            _ => {}
        }
    }
    PathBuf::from("config.yml")
}

fn load_or_create_config(path: &PathBuf) -> anyhow::Result<Config> {
    if !path.exists() {
        warn!("{} не найден — создаю конфиг по умолчанию", path.display());
        std::fs::write(path, DEFAULT_CONFIG)
            .with_context(|| format!("writing default config to {}", path.display()))?;
    }
    Config::load(path).with_context(|| format!("loading {}", path.display()))
}

async fn run_console(kernel: &mut Kernel, config_path: &PathBuf) -> anyhow::Result<()> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();

    // На панелях (Pterodactyl и т.п.) и в фоне stdin может быть закрыт сразу. Закрытый stdin — НЕ повод
    // завершаться: шлюз и дочерние серверы должны работать, остановка приходит сигналом (SIGTERM/SIGINT).
    let mut stdin_open = true;
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .context("установка обработчика SIGTERM")?;

    prompt(&mut stdout).await;
    loop {
        tokio::select! {
            // Ctrl-C: graceful stop.
            _ = tokio::signal::ctrl_c() => {
                let _ = stdout.write_all(b"\n").await;
                info!("Получен сигнал остановки (Ctrl-C).");
                break;
            }
            // SIGTERM: панель/систем останавливают процесс этим сигналом.
            _ = sigterm.recv() => {
                info!("Получен SIGTERM — останавливаюсь.");
                break;
            }
            // A console line (None = stdin closed). Пока stdin открыт.
            line = lines.next_line(), if stdin_open => {
                let Some(line) = line.context("reading stdin")? else {
                    info!("stdin закрыт — консоль недоступна, работаю до сигнала остановки (stop извне/SIGTERM).");
                    stdin_open = false;
                    continue;
                };
                let line = line.trim();
                if line.is_empty() {
                    prompt(&mut stdout).await;
                    continue;
                }
                let response = execute(kernel, line);
                for out in &response.lines {
                    let _ = stdout.write_all(out.as_bytes()).await;
                    let _ = stdout.write_all(b"\n").await;
                }
                match response.action {
                    Action::Stop => break,
                    Action::Reload => reload(kernel, config_path, &mut stdout).await,
                    Action::None => {}
                    Action::StartServer(id) => {
                        if let Err(e) = kernel.start_server(&id) {
                            let _ = stdout.write_all(format!("Ошибка: {e}\n").as_bytes()).await;
                        }
                    }
                    Action::StopServer(id) => {
                        if let Err(e) = kernel.stop_server(&id).await {
                            let _ = stdout.write_all(format!("Ошибка: {e}\n").as_bytes()).await;
                        }
                    }
                    Action::RestartServer(id) => {
                        if let Err(e) = kernel.restart_server(&id).await {
                            let _ = stdout.write_all(format!("Ошибка: {e}\n").as_bytes()).await;
                        }
                    }
                    Action::SendConsole(id, line) => {
                        if let Err(e) = kernel.send_console(&id, &line).await {
                            let _ = stdout.write_all(format!("Ошибка: {e}\n").as_bytes()).await;
                        }
                    }
                    Action::ShowConsole(id) => {
                        match kernel.recent_logs(&id) {
                            Ok(lines) if !lines.is_empty() => {
                                for l in lines {
                                    let _ = stdout.write_all(l.as_bytes()).await;
                                    let _ = stdout.write_all(b"\n").await;
                                }
                            }
                            Ok(_) => { let _ = stdout.write_all("(вывода пока нет)\n".as_bytes()).await; }
                            Err(e) => { let _ = stdout.write_all(format!("Ошибка: {e}\n").as_bytes()).await; }
                        }
                    }
                }
                prompt(&mut stdout).await;
            }
        }
    }
    info!("Останавливаю микросерверы…");
    kernel.stop_all().await;
    Ok(())
}

async fn reload(kernel: &mut Kernel, config_path: &PathBuf, stdout: &mut tokio::io::Stdout) {
    match Config::load(config_path) {
        Ok(cfg) => match kernel.reload(cfg) {
            Ok(n) => info!("Конфиг перечитан: {n} микросерверов."),
            Err(e) => {
                error!("reload: {e}");
                let _ = stdout
                    .write_all(format!("Ошибка reload: {e}\n").as_bytes())
                    .await;
            }
        },
        Err(e) => {
            error!("reload: {e}");
            let _ = stdout
                .write_all(format!("Ошибка чтения конфига: {e}\n").as_bytes())
                .await;
        }
    }
}

async fn prompt(stdout: &mut tokio::io::Stdout) {
    let _ = stdout.write_all(b"systematic> ").await;
    let _ = stdout.flush().await;
}
