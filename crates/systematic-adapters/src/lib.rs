// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Адаптеры игровых ядер Systematic (этап 6).
//!
//! Это **декларативная, расширяемая** система адаптеров: как запускать ядро, какие у него аргументы JVM, как
//! подготовить его конфиги, как остановить, как устроена внутренняя сеть (loopback-TCP порт бэкенда), как
//! передаётся forwarding-секрет/auth, по какому маркеру считать сервер готовым и совместим ли он с ванильным
//! клиентом. Описание ядра — это **YAML-документ**: встроенные ([`builtin`]) вкомпилированы в этот крейт, а
//! пользовательские кладутся файлом `adapters/<имя>.yml` рядом с конфигом. Новый тип ядра добавляется **без
//! правки исходников Systematic** — достаточно положить YAML; он же может переопределить встроенный.
//!
//! # Границы ответственности
//!
//! Крейт **чистый и синхронный**. Всё, кроме [`write_files`] и чтения файла в [`resolve`], — чистые функции над
//! строками и числами, покрытые юнит-тестами; ошибки — через [`systematic_api::Result`], без паник.
//! [`build_plan`] лишь подставляет плейсхолдеры и собирает [`LaunchPlan`]; сам процесс запускает
//! `systematic-process` (в [`LaunchPlan`] уже всё, что нужно для его `LaunchSpec`). Сборку `-Xms/-Xmx` и GC-флаги
//! ядро может докидывать и из `systematic-memory`; поэтому [`build_plan`] не дублирует `-XX:+UseG1GC`, если он уже
//! задан в `jvm_args`, и добавляет `-Xms/-Xmx` только когда их ещё нет.
//!
//! # ВАЖНО: встроенные адаптеры — ПРОВИЗОРНЫЕ
//!
//! Значения во встроенных YAML (jar-имена, пути `@args`-файлов forge/neoforge, типы forwarding, конфиги
//! velocity/bungeecord) — это **разумные заготовки по умолчанию, а не гарантия**. Ядро считается «поддержанным»
//! только после настоящего **интеграционного теста** с реальным jar ядра и живым клиентом (ТЗ). До этого любое
//! значение следует считать требующим проверки. Декларативный дизайн на то и рассчитан: пользователь кладёт
//! `adapters/<ядро>.yml` и чинит/добавляет ядро, ничего не пересобирая.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use systematic_api::{Error, Result};

/// Описание одного игрового ядра (адаптера).
///
/// Опциональные поля помечены `#[serde(default)]`, поэтому частичный YAML корректно разбирается: отсутствующие
/// поля получают значения по умолчанию ([`AdapterSpec::default`]).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdapterSpec {
    /// Имя ядра/адаптера (ключ, напр. `"paper"`).
    #[serde(default)]
    pub name: String,
    /// Семейство (напр. `"bukkit"`, `"fabric"`, `"forge"`, `"vanilla"`, `"custom"`).
    #[serde(default)]
    pub family: String,
    /// Исполняемый файл (по умолчанию `"java"`).
    #[serde(default = "default_program")]
    pub program: String,
    /// Явные аргументы JVM (перед `program_args`). Плейсхолдеры подставляются.
    #[serde(default)]
    pub jvm_args: Vec<String>,
    /// Профиль GC: `"g1"` — добавить короткий собственный G1-набор; `"none"` — ничего не добавлять.
    #[serde(default = "default_gc")]
    pub gc: String,
    /// Имя jar-файла ядра (если запуск через `-jar`). У forge/neoforge может быть `None` (запуск через `@args`).
    #[serde(default)]
    pub jar: Option<String>,
    /// Аргументы программы (после аргументов JVM), напр. `["-jar", "{jar}", "nogui"]`. Плейсхолдеры подставляются.
    #[serde(default)]
    pub program_args: Vec<String>,
    /// Подстрока stdout, означающая готовность (напр. `"Done ("`). `None` — готов сразу после старта.
    #[serde(default)]
    pub ready_marker: Option<String>,
    /// Консольная команда корректной остановки (напр. `"stop"`). `None` — только kill.
    #[serde(default)]
    pub stop_command: Option<String>,
    /// Таймаут грейсфул-стопа в секундах перед kill.
    #[serde(default = "default_stop_timeout")]
    pub stop_timeout_seconds: u64,
    /// Онлайн-режим самого ядра. За прокси обычно `false` (аутентификацию держит шлюз).
    #[serde(default)]
    pub online_mode: bool,
    /// Схема проброса идентичности: `"none"`|`"bungeecord"`|`"velocity-modern"`|`"paper-legacy"`.
    #[serde(default = "default_forwarding")]
    pub forwarding: String,
    /// Какие конфиг-файлы готовить при запуске.
    #[serde(default)]
    pub config_files: Vec<ConfigFileSpec>,
    /// Диапазон/версия протокола клиента, которые ядро принимает (информационно). См. `ServerConfig::accepts`.
    #[serde(default)]
    pub accepts: Option<String>,
    /// Совместимо ли ядро с ванильным клиентом (без клиентских модов).
    #[serde(default)]
    pub vanilla_compatible: bool,
}

impl Default for AdapterSpec {
    fn default() -> Self {
        Self {
            name: String::new(),
            family: String::new(),
            program: default_program(),
            jvm_args: Vec::new(),
            gc: default_gc(),
            jar: None,
            program_args: Vec::new(),
            ready_marker: None,
            stop_command: None,
            stop_timeout_seconds: default_stop_timeout(),
            online_mode: false,
            forwarding: default_forwarding(),
            config_files: Vec::new(),
            accepts: None,
            vanilla_compatible: false,
        }
    }
}

/// Описание одного подготавливаемого конфиг-файла.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConfigFileSpec {
    /// Путь относительно каталога сервера (напр. `"server.properties"`, `"config/paper-global.yml"`).
    #[serde(default)]
    pub path: String,
    /// Формат: `"properties"` | `"yaml"` | `"text"`. Для `properties` [`write_files`] делает merge по ключам.
    #[serde(default = "default_format")]
    pub format: String,
    /// Пары ключ→значение (значения проходят подстановку плейсхолдеров). Для `properties` — `key=value`.
    #[serde(default)]
    pub set: BTreeMap<String, String>,
    /// Готовый шаблон содержимого (проходит подстановку). Если задан — используется вместо [`set`](Self::set).
    #[serde(default)]
    pub template: Option<String>,
}

impl Default for ConfigFileSpec {
    fn default() -> Self {
        Self {
            path: String::new(),
            format: default_format(),
            set: BTreeMap::new(),
            template: None,
        }
    }
}

/// Контекст запуска конкретного микросервера, из которого подставляются плейсхолдеры.
#[derive(Clone, Debug)]
pub struct LaunchContext {
    /// Имя сервера (плейсхолдер `{name}`).
    pub server_name: String,
    /// Рабочий каталог сервера (плейсхолдер `{server_dir}`).
    pub server_dir: PathBuf,
    /// `-Xms` в байтах (`{min}`, `{min_mb}`), если задан.
    pub xms: Option<u64>,
    /// `-Xmx` в байтах (`{max}`, `{max_mb}`), если задан.
    pub xmx: Option<u64>,
    /// Loopback-TCP порт бэкенда (`{port}`).
    pub backend_port: u16,
    /// Forwarding-секрет (`{secret}`).
    pub forwarding_secret: String,
    /// Адрес ICP-эндпоинта (`{icp}`), если есть.
    pub icp_endpoint: Option<String>,
    /// ICP-токен (`{icp_token}`), если есть.
    pub icp_token: Option<String>,
}

/// Подготовленный к записи файл.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedFile {
    /// Путь относительно каталога сервера.
    pub path: String,
    /// Итоговое содержимое (после подстановки плейсхолдеров).
    pub contents: String,
}

/// Готовый план запуска: всё, что нужно `systematic-process` для построения `LaunchSpec`.
#[derive(Clone, Debug)]
pub struct LaunchPlan {
    /// Исполняемый файл.
    pub program: String,
    /// Полный список аргументов (JVM-аргументы + аргументы программы), плейсхолдеры подставлены.
    pub args: Vec<String>,
    /// Дополнительные переменные окружения для процесса.
    pub env: Vec<(String, String)>,
    /// Маркер готовности.
    pub ready_marker: Option<String>,
    /// Команда остановки.
    pub stop_command: Option<String>,
    /// Таймаут грейсфул-стопа, секунд.
    pub stop_timeout_seconds: u64,
    /// Конфиг-файлы к подготовке.
    pub files: Vec<PreparedFile>,
}

/// Таблица встроенных адаптеров: имя → вкомпилированный YAML.
const BUILTINS: &[(&str, &str)] = &[
    ("vanilla", include_str!("builtins/vanilla.yml")),
    ("bukkit", include_str!("builtins/bukkit.yml")),
    ("spigot", include_str!("builtins/spigot.yml")),
    ("paper", include_str!("builtins/paper.yml")),
    ("purpur", include_str!("builtins/purpur.yml")),
    ("leaf", include_str!("builtins/leaf.yml")),
    ("folia", include_str!("builtins/folia.yml")),
    ("fabric", include_str!("builtins/fabric.yml")),
    ("forge", include_str!("builtins/forge.yml")),
    ("neoforge", include_str!("builtins/neoforge.yml")),
    ("archlight", include_str!("builtins/archlight.yml")),
    ("custom", include_str!("builtins/custom.yml")),
];

/// Имена всех встроенных адаптеров.
pub fn builtin_names() -> Vec<&'static str> {
    BUILTINS.iter().map(|(n, _)| *n).collect()
}

/// Разбирает встроенный YAML для данного типа ядра, если он есть.
pub fn builtin(name: &str) -> Option<AdapterSpec> {
    let yaml = BUILTINS.iter().find(|(n, _)| *n == name).map(|(_, y)| *y)?;
    // Встроенные YAML валидны на этапе сборки; на всякий случай не паникуем при ошибке разбора.
    parse_spec(yaml).ok()
}

/// Разбирает [`AdapterSpec`] из YAML-строки.
pub fn parse_spec(yaml: &str) -> Result<AdapterSpec> {
    serde_yaml::from_str(yaml)
        .map_err(|e| Error::Config(format!("некорректный YAML адаптера: {e}")))
}

/// Разрешает адаптер по имени: файл `adapters_dir/<name>.yml` **перекрывает** встроенный; иначе встроенный;
/// иначе ошибка «неизвестное ядро».
///
/// Единственный ввод-вывод — попытка чтения файла; отсутствие каталога/файла просто откатывается к встроенному.
pub fn resolve(name: &str, adapters_dir: &Path) -> Result<AdapterSpec> {
    // Пользовательский файл перекрывает встроенный — но только для безопасного имени (без обхода пути).
    if is_safe_name(name) {
        let path = adapters_dir.join(format!("{name}.yml"));
        match std::fs::read_to_string(&path) {
            Ok(text) => return parse_spec(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::Io(e)),
        }
    }
    builtin(name).ok_or_else(|| {
        Error::Config(format!(
            "неизвестное ядро \"{name}\": нет встроенного адаптера и файла {name}.yml"
        ))
    })
}

/// ЧИСТАЯ сборка плана запуска: подстановка плейсхолдеров и компоновка аргументов/файлов.
pub fn build_plan(spec: &AdapterSpec, ctx: &LaunchContext) -> LaunchPlan {
    let vars = placeholders(spec, ctx);

    let jvm_args: Vec<String> = spec.jvm_args.iter().map(|a| subst(a, &vars)).collect();
    let program_args: Vec<String> = spec.program_args.iter().map(|a| subst(a, &vars)).collect();

    let mut prefix: Vec<String> = Vec::new();

    // GC: короткий собственный G1-набор (в духе Aikar-флагов, не копия), только если ядро этого просит и
    // -XX:+UseG1GC ещё не задан в jvm_args (ядро/Memory Manager могут дать свой набор — не дублируем).
    if spec.gc.eq_ignore_ascii_case("g1") && !jvm_args.iter().any(|a| a.contains("UseG1GC")) {
        prefix.extend(g1_flags());
    }

    // Память: добавляем -Xms/-Xmx, только если -Xmx ещё не задан в jvm_args и значения переданы.
    if !jvm_args.iter().any(|a| a.starts_with("-Xmx")) {
        if let Some(xms) = ctx.xms {
            prefix.push(format!("-Xms{}", jvm_size(xms)));
        }
        if let Some(xmx) = ctx.xmx {
            prefix.push(format!("-Xmx{}", jvm_size(xmx)));
        }
    }

    let mut args = prefix;
    args.extend(jvm_args);
    args.extend(program_args);

    let files = spec
        .config_files
        .iter()
        .map(|cf| prepare_file(cf, &vars))
        .collect();

    LaunchPlan {
        program: subst(&spec.program, &vars),
        args,
        env: launch_env(ctx),
        ready_marker: spec.ready_marker.as_ref().map(|m| subst(m, &vars)),
        stop_command: spec.stop_command.as_ref().map(|c| subst(c, &vars)),
        stop_timeout_seconds: spec.stop_timeout_seconds,
        files,
    }
}

/// Записывает/мёржит каждый [`PreparedFile`] в каталог сервера. Единственная IO-функция плана.
///
/// Для файлов `*.properties` делает merge: существующие (и несвязанные) ключи и комментарии сохраняются,
/// совпадающие ключи перезаписываются, новые — дописываются. Остальные файлы пишутся как есть.
pub fn write_files(plan: &LaunchPlan, server_dir: &Path) -> Result<()> {
    for file in &plan.files {
        let full = safe_join(server_dir, &file.path)?;
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let is_properties = Path::new(&file.path)
            .extension()
            .map(|e| e.eq_ignore_ascii_case("properties"))
            .unwrap_or(false);
        if is_properties {
            let existing = std::fs::read_to_string(&full).unwrap_or_default();
            let merged = merge_properties(&existing, &file.contents);
            std::fs::write(&full, merged)?;
        } else {
            std::fs::write(&full, &file.contents)?;
        }
    }
    Ok(())
}

// --- внутреннее ----------------------------------------------------------------------------------------------

/// Строит таблицу подстановок `(ключ-без-скобок, значение)`.
fn placeholders(spec: &AdapterSpec, ctx: &LaunchContext) -> Vec<(&'static str, String)> {
    vec![
        ("jar", spec.jar.clone().unwrap_or_default()),
        ("min", ctx.xms.map(jvm_size).unwrap_or_default()),
        ("max", ctx.xmx.map(jvm_size).unwrap_or_default()),
        ("min_mb", ctx.xms.map(mb).unwrap_or_default()),
        ("max_mb", ctx.xmx.map(mb).unwrap_or_default()),
        ("port", ctx.backend_port.to_string()),
        ("secret", ctx.forwarding_secret.clone()),
        ("name", ctx.server_name.clone()),
        ("icp", ctx.icp_endpoint.clone().unwrap_or_default()),
        ("icp_token", ctx.icp_token.clone().unwrap_or_default()),
        ("server_dir", ctx.server_dir.display().to_string()),
    ]
}

/// Подставляет `{key}` из таблицы. Более длинные ключи идут раньше в таблице, поэтому `{min_mb}` не ломается о
/// `{min}` (мы заменяем именно `{min_mb}` целиком).
fn subst(input: &str, vars: &[(&str, String)]) -> String {
    // Заменяем сначала более длинные ключи, чтобы `{min}` не «съел» часть `{min_mb}`.
    let mut ordered: Vec<&(&str, String)> = vars.iter().collect();
    ordered.sort_by_key(|p| std::cmp::Reverse(p.0.len()));
    let mut out = input.to_string();
    for (k, v) in ordered {
        let pat = format!("{{{k}}}");
        if out.contains(&pat) {
            out = out.replace(&pat, v);
        }
    }
    out
}

/// Переменные окружения с координатами control plane (ICP) и идентичностью сервера.
fn launch_env(ctx: &LaunchContext) -> Vec<(String, String)> {
    let mut env = vec![
        ("SYSTEMATIC_SERVER".to_string(), ctx.server_name.clone()),
        (
            "SYSTEMATIC_BACKEND_PORT".to_string(),
            ctx.backend_port.to_string(),
        ),
    ];
    if let Some(icp) = &ctx.icp_endpoint {
        env.push(("SYSTEMATIC_ICP_ENDPOINT".to_string(), icp.clone()));
    }
    if let Some(token) = &ctx.icp_token {
        env.push(("SYSTEMATIC_ICP_TOKEN".to_string(), token.clone()));
    }
    env
}

/// Готовит содержимое одного конфиг-файла.
fn prepare_file(cf: &ConfigFileSpec, vars: &[(&str, String)]) -> PreparedFile {
    let contents = if let Some(tpl) = &cf.template {
        subst(tpl, vars)
    } else {
        render_set(&cf.format, &cf.set, vars)
    };
    PreparedFile {
        path: subst(&cf.path, vars),
        contents,
    }
}

/// Рендерит карту `set` по формату.
fn render_set(format: &str, set: &BTreeMap<String, String>, vars: &[(&str, String)]) -> String {
    let sep = match format.to_ascii_lowercase().as_str() {
        "yaml" => ": ",
        // properties и text: `key=value`.
        _ => "=",
    };
    let mut out = String::new();
    for (k, v) in set {
        out.push_str(k);
        out.push_str(sep);
        out.push_str(&subst(v, vars));
        out.push('\n');
    }
    out
}

/// Мёрж properties: сохраняет существующие строки (комментарии и несвязанные ключи), перезаписывает совпадающие
/// ключи, дописывает новые.
fn merge_properties(existing: &str, incoming: &str) -> String {
    let overrides = parse_properties(incoming);
    let mut applied = vec![false; overrides.len()];
    let mut out_lines: Vec<String> = Vec::new();

    for line in existing.lines() {
        if let Some(key) = property_key(line) {
            if let Some(idx) = overrides.iter().position(|(k, _)| k == &key) {
                out_lines.push(format!("{}={}", key, overrides[idx].1));
                applied[idx] = true;
                continue;
            }
        }
        out_lines.push(line.to_string());
    }
    for (idx, (k, v)) in overrides.iter().enumerate() {
        if !applied[idx] {
            out_lines.push(format!("{k}={v}"));
        }
    }

    let mut out = out_lines.join("\n");
    out.push('\n');
    out
}

/// Разбирает текст properties в упорядоченный список пар, пропуская пустые строки и комментарии.
fn parse_properties(text: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            if k.is_empty() || k.starts_with('#') || k.starts_with('!') {
                continue;
            }
            pairs.push((k.to_string(), v.trim().to_string()));
        }
    }
    pairs
}

/// Возвращает ключ строки properties `key=value`, если это не комментарий/пустая строка.
fn property_key(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
        return None;
    }
    line.split_once('=').map(|(k, _)| k.trim().to_string())
}

/// Безопасно соединяет каталог сервера с относительным путём файла (защита от обхода пути).
fn safe_join(server_dir: &Path, rel: &str) -> Result<PathBuf> {
    let p = Path::new(rel);
    if p.is_absolute() {
        return Err(Error::Config(format!(
            "абсолютный путь конфига запрещён: {rel}"
        )));
    }
    for comp in p.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            _ => {
                return Err(Error::Config(format!(
                    "небезопасный путь конфига (обход каталога): {rel}"
                )))
            }
        }
    }
    Ok(server_dir.join(p))
}

/// Проверяет, что имя безопасно для использования как имя файла (без обхода пути).
fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Короткий собственный G1-набор (в духе Aikar-флагов, подобран, а не скопирован). Держим компактным.
fn g1_flags() -> Vec<String> {
    vec![
        "-XX:+UseG1GC".to_string(),
        "-XX:+ParallelRefProcEnabled".to_string(),
        "-XX:MaxGCPauseMillis=200".to_string(),
        "-XX:+DisableExplicitGC".to_string(),
    ]
}

/// Байты → JVM-строка (`"1G"`, `"1536M"`, `"512K"`, иначе байты). Ноль → `"0"`.
fn jvm_size(bytes: u64) -> String {
    const G: u64 = 1024 * 1024 * 1024;
    const M: u64 = 1024 * 1024;
    const K: u64 = 1024;
    if bytes == 0 {
        "0".to_string()
    } else if bytes % G == 0 {
        format!("{}G", bytes / G)
    } else if bytes % M == 0 {
        format!("{}M", bytes / M)
    } else if bytes % K == 0 {
        format!("{}K", bytes / K)
    } else {
        bytes.to_string()
    }
}

/// Байты → число мегабайт (целочисленно, вниз).
fn mb(bytes: u64) -> String {
    (bytes / (1024 * 1024)).to_string()
}

fn default_program() -> String {
    "java".to_string()
}
fn default_gc() -> String {
    "none".to_string()
}
fn default_forwarding() -> String {
    "none".to_string()
}
fn default_format() -> String {
    "text".to_string()
}
fn default_stop_timeout() -> u64 {
    30
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> LaunchContext {
        LaunchContext {
            server_name: "lobby".to_string(),
            server_dir: PathBuf::from("/srv/lobby"),
            xms: Some(1024 * 1024 * 1024),
            xmx: Some(2 * 1024 * 1024 * 1024),
            backend_port: 30001,
            forwarding_secret: "s3cr3t".to_string(),
            icp_endpoint: Some("/run/systematic/icp.sock".to_string()),
            icp_token: Some("tok-123".to_string()),
        }
    }

    #[test]
    fn builtin_names_covers_all_twelve() {
        let names = builtin_names();
        assert_eq!(names.len(), 12);
        for expected in [
            "vanilla",
            "bukkit",
            "spigot",
            "paper",
            "purpur",
            "leaf",
            "folia",
            "fabric",
            "forge",
            "neoforge",
            "archlight",
            "custom",
        ] {
            assert!(names.contains(&expected), "нет встроенного ядра {expected}");
        }
    }

    #[test]
    fn every_builtin_parses_and_is_non_empty() {
        for name in builtin_names() {
            let spec = builtin(name).unwrap_or_else(|| panic!("не разобрался builtin {name}"));
            assert_eq!(spec.name, name, "имя в YAML должно совпадать с ключом");
            assert!(!spec.program.is_empty(), "{name}: пустая программа");
            assert!(!spec.family.is_empty(), "{name}: пустое семейство");
            assert!(!spec.program_args.is_empty(), "{name}: пустые program_args");
        }
    }

    #[test]
    fn build_plan_substitutes_jar_port_and_memory() {
        let spec = builtin("paper").unwrap();
        let plan = build_plan(&spec, &ctx());
        // jar подставился в program_args.
        assert!(plan.args.iter().any(|a| a == "server.jar"));
        assert!(!plan.args.iter().any(|a| a.contains("{jar}")));
        // -Xms/-Xmx добавлены (их не было в jvm_args).
        assert!(plan.args.iter().any(|a| a == "-Xms1G"));
        assert!(plan.args.iter().any(|a| a == "-Xmx2G"));
        // g1 профиль добавил UseG1GC ровно один раз.
        assert_eq!(
            plan.args.iter().filter(|a| a.contains("UseG1GC")).count(),
            1
        );
        // порт подставился в server.properties.
        let sp = plan
            .files
            .iter()
            .find(|f| f.path == "server.properties")
            .expect("нет server.properties");
        assert!(sp.contents.contains("server-port=30001"));
    }

    #[test]
    fn build_plan_prepends_xmx_only_when_missing() {
        // jvm_args уже содержит -Xmx → build_plan не добавляет свой.
        let spec = AdapterSpec {
            name: "x".into(),
            jvm_args: vec!["-Xmx4G".into()],
            gc: "none".into(),
            jar: Some("server.jar".into()),
            program_args: vec!["-jar".into(), "{jar}".into()],
            ..AdapterSpec::default()
        };
        let plan = build_plan(&spec, &ctx());
        assert_eq!(
            plan.args.iter().filter(|a| a.starts_with("-Xmx")).count(),
            1
        );
        assert!(plan.args.iter().any(|a| a == "-Xmx4G"));
        assert!(!plan.args.iter().any(|a| a == "-Xmx2G"));
        // -Xms тоже не добавляем, раз -Xmx уже задан пользователем.
        assert!(!plan.args.iter().any(|a| a.starts_with("-Xms")));
    }

    #[test]
    fn build_plan_g1_not_duplicated_when_present() {
        let spec = AdapterSpec {
            name: "x".into(),
            jvm_args: vec!["-XX:+UseG1GC".into()],
            gc: "g1".into(),
            program_args: vec!["nogui".into()],
            ..AdapterSpec::default()
        };
        let plan = build_plan(&spec, &ctx());
        assert_eq!(
            plan.args.iter().filter(|a| a.contains("UseG1GC")).count(),
            1
        );
    }

    #[test]
    fn paper_plan_writes_server_properties_prepared_file() {
        let spec = builtin("paper").unwrap();
        let plan = build_plan(&spec, &ctx());
        let sp = plan
            .files
            .iter()
            .find(|f| f.path == "server.properties")
            .unwrap();
        assert!(sp.contents.contains("server-port=30001"));
        assert!(sp.contents.contains("online-mode=false"));
        // velocity-секрет подставился в paper-global.yml.
        let pg = plan
            .files
            .iter()
            .find(|f| f.path == "config/paper-global.yml")
            .expect("нет paper-global.yml");
        assert!(pg.contents.contains("secret: \"s3cr3t\""));
    }

    #[test]
    fn secret_and_name_substitution() {
        let spec = AdapterSpec {
            name: "x".into(),
            program_args: vec!["{name}".into(), "{secret}".into()],
            ..AdapterSpec::default()
        };
        let plan = build_plan(&spec, &ctx());
        assert!(plan.args.iter().any(|a| a == "lobby"));
        assert!(plan.args.iter().any(|a| a == "s3cr3t"));
    }

    #[test]
    fn min_mb_substitution_not_broken_by_min() {
        let spec = AdapterSpec {
            name: "x".into(),
            jvm_args: vec!["{min}".into(), "{min_mb}".into(), "{max_mb}".into()],
            gc: "none".into(),
            program_args: vec![],
            ..AdapterSpec::default()
        };
        let plan = build_plan(&spec, &ctx());
        assert!(plan.args.iter().any(|a| a == "1G"));
        assert!(plan.args.iter().any(|a| a == "1024"));
        assert!(plan.args.iter().any(|a| a == "2048"));
    }

    #[test]
    fn resolve_prefers_file_over_builtin() {
        let dir = std::env::temp_dir().join(format!("sysadapt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("paper.yml");
        std::fs::write(
            &path,
            "name: paper\nfamily: bukkit\nprogram: java17\nprogram_args: [\"-jar\", \"{jar}\"]\n",
        )
        .unwrap();
        let spec = resolve("paper", &dir).unwrap();
        assert_eq!(spec.program, "java17", "файл должен перекрыть встроенный");
        std::fs::remove_file(&path).ok();
        std::fs::remove_dir(&dir).ok();
    }

    #[test]
    fn resolve_falls_back_to_builtin_when_no_file() {
        let dir = std::env::temp_dir().join("sysadapt-nonexistent-dir-xyz");
        let spec = resolve("paper", &dir).unwrap();
        assert_eq!(spec.name, "paper");
        assert_eq!(spec.program, "java");
    }

    #[test]
    fn resolve_errors_on_unknown_core() {
        let dir = std::env::temp_dir();
        assert!(resolve("no-such-core-zzz", &dir).is_err());
    }

    #[test]
    fn write_files_merges_without_dropping_unrelated_keys() {
        let dir = std::env::temp_dir().join(format!("sysadapt-merge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let props = dir.join("server.properties");
        std::fs::write(
            &props,
            "# заголовок\nmotd=Привет\nserver-port=25565\nview-distance=10\n",
        )
        .unwrap();

        let plan = LaunchPlan {
            program: "java".into(),
            args: vec![],
            env: vec![],
            ready_marker: None,
            stop_command: None,
            stop_timeout_seconds: 30,
            files: vec![PreparedFile {
                path: "server.properties".into(),
                contents: "server-port=30001\nonline-mode=false\n".into(),
            }],
        };
        write_files(&plan, &dir).unwrap();

        let result = std::fs::read_to_string(&props).unwrap();
        // Несвязанные ключи и комментарий сохранены.
        assert!(result.contains("# заголовок"));
        assert!(result.contains("motd=Привет"));
        assert!(result.contains("view-distance=10"));
        // Совпавший ключ перезаписан.
        assert!(result.contains("server-port=30001"));
        assert!(!result.contains("server-port=25565"));
        // Новый ключ дописан.
        assert!(result.contains("online-mode=false"));

        std::fs::remove_file(&props).ok();
        std::fs::remove_dir(&dir).ok();
    }

    #[test]
    fn write_files_writes_yaml_in_subdir() {
        let dir = std::env::temp_dir().join(format!("sysadapt-yaml-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plan = LaunchPlan {
            program: "java".into(),
            args: vec![],
            env: vec![],
            ready_marker: None,
            stop_command: None,
            stop_timeout_seconds: 30,
            files: vec![PreparedFile {
                path: "config/paper-global.yml".into(),
                contents: "proxies:\n  velocity:\n    enabled: true\n".into(),
            }],
        };
        write_files(&plan, &dir).unwrap();
        let written = std::fs::read_to_string(dir.join("config/paper-global.yml")).unwrap();
        assert!(written.contains("enabled: true"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn write_files_rejects_path_traversal() {
        let dir = std::env::temp_dir();
        let plan = LaunchPlan {
            program: "java".into(),
            args: vec![],
            env: vec![],
            ready_marker: None,
            stop_command: None,
            stop_timeout_seconds: 30,
            files: vec![PreparedFile {
                path: "../evil.properties".into(),
                contents: "x=1\n".into(),
            }],
        };
        assert!(write_files(&plan, &dir).is_err());
    }

    #[test]
    fn partial_user_yaml_parses_with_defaults() {
        let spec = parse_spec("name: myfork\nfamily: bukkit\n").unwrap();
        assert_eq!(spec.name, "myfork");
        assert_eq!(spec.program, "java"); // default
        assert_eq!(spec.gc, "none"); // default
        assert_eq!(spec.forwarding, "none"); // default
        assert_eq!(spec.stop_timeout_seconds, 30); // default
        assert!(!spec.online_mode);
        assert!(spec.program_args.is_empty());
        assert!(spec.jar.is_none());
    }

    #[test]
    fn config_file_spec_defaults() {
        let spec = parse_spec(
            "name: x\nconfig_files:\n  - path: server.properties\n    format: properties\n    set:\n      a: \"1\"\n",
        )
        .unwrap();
        assert_eq!(spec.config_files.len(), 1);
        let cf = &spec.config_files[0];
        assert_eq!(cf.path, "server.properties");
        assert_eq!(cf.format, "properties");
        assert!(cf.template.is_none());
        assert_eq!(cf.set.get("a").map(String::as_str), Some("1"));
    }

    #[test]
    fn forge_jar_is_none_and_uses_args_file() {
        let spec = builtin("forge").unwrap();
        assert!(spec.jar.is_none());
        assert!(spec
            .program_args
            .iter()
            .any(|a| a.starts_with("@libraries")));
    }

    #[test]
    fn roundtrip_serialize_deserialize() {
        let spec = builtin("paper").unwrap();
        let yaml = serde_yaml::to_string(&spec).unwrap();
        let back = parse_spec(&yaml).unwrap();
        assert_eq!(back.name, spec.name);
        assert_eq!(back.forwarding, spec.forwarding);
        assert_eq!(back.config_files.len(), spec.config_files.len());
    }
}
