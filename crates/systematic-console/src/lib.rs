// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Systematic's interactive management console.
//!
//! [`execute`] parses one command line and returns a [`Response`]: the lines to print plus an optional
//! [`Action`] the caller (the bootstrap) must carry out — `Stop` to shut the kernel down, `Reload` to re-read
//! the config file. Query commands read the kernel directly. Commands whose subsystem is not built yet return a
//! clear "stage N" message instead of pretending to work, as the spec demands.
//!
//! Parsing and dispatch are pure and synchronous, so the whole command surface is unit-tested without a terminal.

use std::collections::BTreeSet;

use systematic_kernel::Kernel;
use systematic_memory::human_bytes;
use systematic_scheduler::affinity::cpu_list;

/// A follow-up the caller performs after printing the response.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    /// Nothing to do.
    None,
    /// Shut the kernel down and exit.
    Stop,
    /// Re-read the config file and apply it.
    Reload,
    /// Start a microserver's process.
    StartServer(String),
    /// Stop a microserver's process.
    StopServer(String),
    /// Restart a microserver's process.
    RestartServer(String),
    /// Send a console line to a microserver.
    SendConsole(String, String),
    /// Print a microserver's recent console output.
    ShowConsole(String),
}

/// The result of running one command line.
#[derive(Clone, Debug)]
pub struct Response {
    pub lines: Vec<String>,
    pub action: Action,
}

impl Response {
    fn lines(lines: Vec<String>) -> Self {
        Self {
            lines,
            action: Action::None,
        }
    }
    fn line(s: impl Into<String>) -> Self {
        Self {
            lines: vec![s.into()],
            action: Action::None,
        }
    }
    fn with(mut self, action: Action) -> Self {
        self.action = action;
        self
    }
}

/// One documented command (for `help` and argument checking).
struct CommandDoc {
    /// Used by `help` output matching in tests and for future validation.
    #[allow(dead_code)]
    name: &'static str,
    usage: &'static str,
    about: &'static str,
}

const COMMANDS: &[CommandDoc] = &[
    CommandDoc {
        name: "help",
        usage: "help",
        about: "показать список команд",
    },
    CommandDoc {
        name: "status",
        usage: "status",
        about: "состояние ядра и микросерверов",
    },
    CommandDoc {
        name: "stop",
        usage: "stop",
        about: "корректно остановить Systematic",
    },
    CommandDoc {
        name: "reload",
        usage: "reload",
        about: "перечитать config.yml",
    },
    CommandDoc {
        name: "server",
        usage: "server <list|info <id>|...>",
        about: "управление микросерверами",
    },
    CommandDoc {
        name: "cpu",
        usage: "cpu <info|usage|affinity|rebalance>",
        about: "вычислительные ресурсы",
    },
    CommandDoc {
        name: "memory",
        usage: "memory <info|usage>",
        about: "память",
    },
    CommandDoc {
        name: "vp",
        usage: "vp <list|info <port>>",
        about: "виртуальные порты",
    },
    CommandDoc {
        name: "player",
        usage: "player <list|transfer <uuid> <vp>>",
        about: "игроки",
    },
    CommandDoc {
        name: "network",
        usage: "network <info|connections>",
        about: "сеть",
    },
];

/// Runs one command line against the kernel.
pub fn execute(kernel: &Kernel, line: &str) -> Response {
    let parts: Vec<&str> = line.split_whitespace().collect();
    let Some((&cmd, args)) = parts.split_first() else {
        return Response::lines(Vec::new());
    };
    match cmd {
        "help" | "?" => Response::lines(help_text()),
        "status" => Response::lines(status(kernel)),
        "stop" | "exit" | "quit" => Response::line("Останавливаю Systematic…").with(Action::Stop),
        "reload" => Response::line("Перечитываю config.yml…").with(Action::Reload),
        "server" => server(kernel, args),
        "cpu" => cpu(kernel, args),
        "memory" => memory(kernel, args),
        "vp" => vp(kernel, args),
        "player" => player(kernel, args),
        "network" => network(kernel, args),
        other => Response::line(format!("Неизвестная команда «{other}». Наберите help.")),
    }
}

fn with_id<'a>(args: &'a [&'a str], usage: &str, f: impl FnOnce(&'a str) -> Response) -> Response {
    match args.get(1) {
        Some(id) => f(id),
        None => Response::line(format!("Использование: {usage}")),
    }
}

fn help_text() -> Vec<String> {
    let mut out = vec!["Команды Systematic:".to_string()];
    for c in COMMANDS {
        out.push(format!("  {:<28} — {}", c.usage, c.about));
    }
    out
}

fn status(kernel: &Kernel) -> Vec<String> {
    let secs = kernel.uptime().as_secs();
    let mut out = vec![
        format!(
            "Systematic: аптайм {}ч {}м {}с, микросерверов: {}",
            secs / 3600,
            (secs % 3600) / 60,
            secs % 60,
            kernel.server_count()
        ),
        format!(
            "Сеть: {}:{}, online-mode={}, лимбо-VP по умолчанию {}",
            kernel.config().network.bind,
            kernel.config().network.port,
            kernel.config().network.online_mode,
            kernel.config().network.default_virtual_port
        ),
    ];
    for r in kernel.servers() {
        out.push(format!(
            "  {:<16} {:<8} {:<7} core={} auto={}",
            r.id,
            r.virtual_port,
            kernel.effective_state(r).label(),
            r.core,
            r.auto_start
        ));
    }
    out
}

fn server(kernel: &Kernel, args: &[&str]) -> Response {
    match args.first().copied() {
        Some("list") | None => {
            let mut out = vec![format!("Микросерверы ({}):", kernel.server_count())];
            for r in kernel.servers() {
                out.push(format!(
                    "  {:<16} {:<8} {:<7} core={} mc={} auto={}",
                    r.id,
                    r.virtual_port,
                    kernel.effective_state(r).label(),
                    r.core,
                    r.mc_version.as_deref().unwrap_or("?"),
                    r.auto_start
                ));
            }
            Response::lines(out)
        }
        Some("info") => {
            let Some(id) = args.get(1) else {
                return Response::line("Использование: server info <id>");
            };
            match kernel.server(id) {
                Ok(r) => Response::lines(vec![
                    format!("Сервер {}", r.id),
                    format!("  состояние:      {}", kernel.effective_state(r).label()),
                    format!("  ядро:           {}", r.core),
                    format!("  виртуальный порт: {}", r.virtual_port),
                    format!(
                        "  mc-версия:      {}",
                        r.mc_version.as_deref().unwrap_or("не указана")
                    ),
                    format!("  авто-запуск:    {}", r.auto_start),
                ]),
                Err(e) => Response::line(format!("Ошибка: {e}")),
            }
        }
        Some("start") => with_id(args, "server start <id>", |id| {
            Response::line(format!("Запускаю {id}…")).with(Action::StartServer(id.to_string()))
        }),
        Some("stop") => with_id(args, "server stop <id>", |id| {
            Response::line(format!("Останавливаю {id}…")).with(Action::StopServer(id.to_string()))
        }),
        Some("restart") => with_id(args, "server restart <id>", |id| {
            Response::line(format!("Перезапускаю {id}…"))
                .with(Action::RestartServer(id.to_string()))
        }),
        Some("console") => with_id(args, "server console <id>", |id| {
            Response::line(format!("Последний вывод {id}:"))
                .with(Action::ShowConsole(id.to_string()))
        }),
        Some("send") => {
            let Some(id) = args.get(1) else {
                return Response::line("Использование: server send <id> <команда...>");
            };
            let line = args[2..].join(" ");
            if line.is_empty() {
                return Response::line("Использование: server send <id> <команда...>");
            }
            Response::line(format!("-> {id}: {line}"))
                .with(Action::SendConsole(id.to_string(), line))
        }
        Some(sub @ ("create" | "delete")) => Response::line(format!(
            "server {sub}: создание/удаление серверов появится позже."
        )),
        Some(other) => Response::line(format!(
            "Неизвестная подкоманда «server {other}». Наберите help."
        )),
    }
}

fn cpu(kernel: &Kernel, args: &[&str]) -> Response {
    match args.first().copied() {
        Some("info") | None => {
            let topo = kernel.topology();
            let mut out = vec![
                format!(
                    "Процессоры: {} логических, {} физических, SMT: {}",
                    topo.logical,
                    topo.physical,
                    if topo.is_smt() { "да" } else { "нет" }
                ),
                format!(
                    "Зарезервировано под Systematic: {:?}",
                    kernel.reserved_cpus()
                ),
                format!("Режим планировщика: {:?}", kernel.config().scheduler.mode),
                "План распределения ядер по серверам:".to_string(),
            ];
            let plan = kernel.cpu_plan();
            for (name, cpus) in &plan.assignments {
                out.push(format!("  {name:<16} CPU [{}]", cpu_list(cpus)));
            }
            for w in &plan.warnings {
                out.push(format!("  ⚠ {w}"));
            }
            Response::lines(out)
        }
        Some("usage") => match kernel.sample_cpu_usage() {
            Some(u) => {
                let mut out = vec![format!("Загрузка CPU: {:.0}% (всего)", u.total * 100.0)];
                for (i, v) in u.per_cpu.iter().enumerate() {
                    out.push(format!("  cpu{i}: {:.0}%", v * 100.0));
                }
                Response::lines(out)
            }
            None => Response::line("Загрузка CPU недоступна на этой ОС."),
        },
        Some("affinity") => {
            // `cpu affinity` — показать план; `cpu affinity <id> <cpus>` — задать на лету.
            if let (Some(id), Some(list)) = (args.get(1), args.get(2)) {
                let cpus = parse_cpu_list(list);
                if cpus.is_empty() {
                    return Response::line(
                        "Неверный список CPU. Пример: cpu affinity prison 4,5,6-7",
                    );
                }
                return match kernel.set_affinity(id, &cpus) {
                    Ok(()) => Response::line(format!("{id}: привязан к CPU [{}]", cpu_list(&cpus))),
                    Err(e) => Response::line(format!("Ошибка: {e}")),
                };
            }
            let plan = kernel.cpu_plan();
            let mut out = vec!["Привязка CPU (план):".to_string()];
            for (name, cpus) in &plan.assignments {
                let pid = kernel
                    .server_pid(name)
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "—".into());
                out.push(format!("  {name:<16} CPU [{}]  pid={pid}", cpu_list(cpus)));
            }
            Response::lines(out)
        }
        Some("rebalance") => Response::lines(kernel.rebalance()),
        Some(other) => Response::line(format!("Неизвестная подкоманда «cpu {other}».")),
    }
}

/// Parses a CPU list like "2,3,4-7" into a set.
fn parse_cpu_list(raw: &str) -> BTreeSet<usize> {
    let mut set = BTreeSet::new();
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            if let (Ok(a), Ok(b)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
                for c in a..=b {
                    set.insert(c);
                }
            }
        } else if let Ok(c) = part.parse::<usize>() {
            set.insert(c);
        }
    }
    set
}

fn memory(kernel: &Kernel, args: &[&str]) -> Response {
    match args.first().copied() {
        Some("info") | None => {
            let mut out = Vec::new();
            match kernel.system_memory() {
                Some(sm) => out.push(format!(
                    "Память системы: всего {}, доступно {}",
                    human_bytes(sm.total),
                    human_bytes(sm.available)
                )),
                None => out.push("Память системы: недоступно на этой ОС.".to_string()),
            }
            out.push(format!(
                "Зарезервировано под Systematic: {}",
                human_bytes(kernel.reserved_bytes())
            ));
            out.push("Лимиты серверов (min/max):".to_string());
            for r in kernel.servers() {
                let min = kernel
                    .config()
                    .servers
                    .get(r.id.as_str())
                    .and_then(|s| s.memory.min.clone())
                    .unwrap_or_else(|| "—".into());
                let max = kernel
                    .config()
                    .servers
                    .get(r.id.as_str())
                    .and_then(|s| s.memory.max.clone())
                    .unwrap_or_else(|| "—".into());
                out.push(format!("  {:<16} Xms {min}  Xmx {max}", r.id));
            }
            Response::lines(out)
        }
        Some("usage") => {
            let mut out = Vec::new();
            if let Some(sm) = kernel.system_memory() {
                out.push(format!(
                    "Память системы: доступно {} из {}",
                    human_bytes(sm.available),
                    human_bytes(sm.total)
                ));
            }
            out.push("RSS процессов серверов:".to_string());
            let mut any = false;
            for r in kernel.servers() {
                if let Some(rss) = kernel.server_rss(r.id.as_str()) {
                    any = true;
                    let xmx = kernel
                        .server_xmx_bytes(r.id.as_str())
                        .map(human_bytes)
                        .unwrap_or_else(|| "—".into());
                    out.push(format!(
                        "  {:<16} RSS {}  (Xmx {xmx})",
                        r.id,
                        human_bytes(rss)
                    ));
                }
            }
            if !any {
                out.push("  (нет запущенных серверов)".to_string());
            }
            Response::lines(out)
        }
        Some(other) => Response::line(format!("Неизвестная подкоманда «memory {other}».")),
    }
}

fn vp(kernel: &Kernel, args: &[&str]) -> Response {
    match args.first().copied() {
        Some("list") | None => {
            let mut out = vec!["Виртуальные порты:".to_string()];
            let mut rows: Vec<_> = kernel.servers().collect();
            rows.sort_by_key(|r| r.virtual_port.get());
            for r in rows {
                out.push(format!(
                    "  {} -> {} ({})",
                    r.virtual_port,
                    r.id,
                    kernel.effective_state(r).label()
                ));
            }
            Response::lines(out)
        }
        Some("info") => {
            let Some(port) = args.get(1).and_then(|p| p.parse::<u16>().ok()) else {
                return Response::line("Использование: vp info <порт>");
            };
            match kernel.server_by_virtual_port(port) {
                Some(r) => Response::line(format!(
                    "{} -> {} ({})",
                    r.virtual_port,
                    r.id,
                    kernel.effective_state(r).label()
                )),
                None => Response::line(format!("Виртуальный порт {port} не зарегистрирован.")),
            }
        }
        Some(other) => Response::line(format!("Неизвестная подкоманда «vp {other}».")),
    }
}

fn player(kernel: &Kernel, args: &[&str]) -> Response {
    match args.first().copied() {
        Some("list") | None => {
            let players = kernel.players();
            let mut out = vec![format!("Игроки в лимбо ({}):", players.len())];
            for (name, uuid) in &players {
                out.push(format!("  {name}  {uuid}"));
            }
            if players.is_empty() {
                out.push("  (никого)".to_string());
            }
            Response::lines(out)
        }
        Some("transfer") => {
            let Some(target) = args.get(1) else {
                return Response::line("Использование: player transfer <сервер|виртуальный-порт>");
            };
            Response::line(format!(
                "player transfer {target}: {}",
                kernel.resolve_transfer(target)
            ))
        }
        Some(other) => Response::line(format!("Неизвестная подкоманда «player {other}».")),
    }
}

fn network(kernel: &Kernel, args: &[&str]) -> Response {
    match args.first().copied() {
        Some("info") | None => {
            let n = &kernel.config().network;
            Response::lines(vec![
                format!("Публичный адрес: {}:{}", n.bind, n.port),
                format!("online-mode: {}", n.online_mode),
                format!(
                    "ICP: {} (протокол v{})",
                    kernel.icp_endpoint().unwrap_or_else(|| "не запущен".into()),
                    systematic_ipc::PROTOCOL_VERSION
                ),
                format!(
                    "Транспорт к бэкендам: {:?} (fallback TCP: {})",
                    kernel.config().transport.preferred,
                    kernel.config().transport.allow_local_tcp_fallback
                ),
            ])
        }
        Some("connections") => {
            let adapters = kernel.vnet_list();
            let mut out = vec!["Адаптеры (ICP):".to_string()];
            for a in &adapters {
                let hb = a
                    .last_heartbeat_age_ms
                    .map(|ms| format!("{} мс назад", ms))
                    .unwrap_or_else(|| "—".into());
                out.push(format!(
                    "  {:<16} {}  {}  сессий={}  трафик ↓{} ↑{}  heartbeat {hb}",
                    a.server,
                    a.virtual_port,
                    if a.connected {
                        "подключён"
                    } else {
                        "offline"
                    },
                    a.sessions,
                    human_bytes(a.bytes_in),
                    human_bytes(a.bytes_out),
                ));
            }
            if adapters.is_empty() {
                out.push("  (нет)".to_string());
            }
            Response::lines(out)
        }
        Some(other) => Response::line(format!("Неизвестная подкоманда «network {other}».")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use systematic_config::Config;
    use systematic_kernel::Kernel;

    fn kernel() -> Kernel {
        let cfg = Config::from_yaml(
            r#"
network: { port: 25565 }
servers:
  lobby:  { core: paper, virtual-port: 1000, auto-start: true, mc-version: "1.21.4" }
  prison: { core: paper, virtual-port: 1001 }
"#,
        )
        .unwrap();
        Kernel::new(cfg).unwrap()
    }

    #[test]
    fn help_lists_every_command() {
        let r = execute(&kernel(), "help");
        for c in COMMANDS {
            assert!(
                r.lines.iter().any(|l| l.contains(c.name)),
                "help missing {}",
                c.name
            );
        }
    }

    #[test]
    fn stop_and_reload_signal_actions() {
        assert_eq!(execute(&kernel(), "stop").action, Action::Stop);
        assert_eq!(execute(&kernel(), "reload").action, Action::Reload);
    }

    #[test]
    fn server_info_and_unknown() {
        let k = kernel();
        let ok = execute(&k, "server info lobby");
        assert!(ok.lines.iter().any(|l| l.contains("1.21.4")));
        let bad = execute(&k, "server info ghost");
        assert!(bad.lines[0].contains("Ошибка"));
    }

    #[test]
    fn vp_list_sorted_and_lookup() {
        let k = kernel();
        let r = execute(&k, "vp list");
        assert!(r.lines.iter().any(|l| l.contains("VP1000 -> lobby")));
        let one = execute(&k, "vp info 1001");
        assert!(one.lines[0].contains("prison"));
        let miss = execute(&k, "vp info 9999");
        assert!(miss.lines[0].contains("не зарегистрирован"));
    }

    #[test]
    fn player_transfer_resolves_a_decision() {
        let k = kernel();
        // Unknown target -> reject; a known-but-offline server -> unavailable. Either way, a real decision
        // (no "stage N" placeholder), proving the transfer path is wired.
        assert!(execute(&k, "player transfer ghost").lines[0].contains("отказ"));
        let known = execute(&k, "player transfer lobby").lines[0].clone();
        assert!(
            known.contains("отказ") || known.contains("переход"),
            "got: {known}"
        );
    }

    #[test]
    fn server_process_commands_return_actions() {
        let k = kernel();
        assert_eq!(
            execute(&k, "server start lobby").action,
            Action::StartServer("lobby".into())
        );
        assert_eq!(
            execute(&k, "server stop lobby").action,
            Action::StopServer("lobby".into())
        );
        assert_eq!(
            execute(&k, "server restart lobby").action,
            Action::RestartServer("lobby".into())
        );
        assert_eq!(
            execute(&k, "server send lobby say hi").action,
            Action::SendConsole("lobby".into(), "say hi".into())
        );
        assert_eq!(
            execute(&k, "server console lobby").action,
            Action::ShowConsole("lobby".into())
        );
        // Missing id -> usage, no action.
        assert_eq!(execute(&k, "server start").action, Action::None);
    }

    #[test]
    fn unknown_command() {
        assert!(execute(&kernel(), "frobnicate").lines[0].contains("Неизвестная"));
        assert!(execute(&kernel(), "").lines.is_empty());
    }
}
