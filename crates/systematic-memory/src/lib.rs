// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Memory Manager Systematic (этап 3).
//!
//! Этот крейт отвечает за память дочерних микросерверов: сколько в системе всего и сколько реально доступно,
//! сколько ест конкретный процесс (RSS), можно ли вообще запускать новый сервер при текущем давлении на память,
//! и как собрать аргументы JVM (`-Xms`/`-Xmx`, флаги GC) под конкретное игровое ядро.
//!
//! # Честные оговорки
//!
//! - **`-Xmx` — это НЕ полная память JVM.** Помимо кучи (heap) JVM тратит память на metaspace, стеки потоков,
//!   direct byte buffers, код JIT и структуры самого GC. Поэтому реальный RSS процесса почти всегда больше, чем
//!   `-Xmx`. Контролировать потребление надо по RSS (и лимитам cgroup, когда они есть), а не только по `-Xmx`.
//! - **Допуск к старту ([`admit`]) — эвристика поверх `MemAvailable`.** `MemAvailable` из `/proc/meminfo` — это
//!   оценка ядра «сколько можно отдать без ухода в своп», она подвижна и не гарантия. Мы лишь прикидываем, влезет
//!   ли запрошенный `-Xmx` плюс запас, и запрещаем заведомо безнадёжный старт; это не замена cgroup-лимитам.
//! - **`-Xmx` не меняется вживую.** У уже запущенного JVM-процесса размер кучи не переставить — динамический
//!   ресайз не обещаем. Изменение памяти сервера возможно только через его перезапуск.
//! - Значения памяти везде — **в байтах** (`u64`). Строки вида `"2G"` в этом крейте не парсятся: их разбирает
//!   `systematic-config::parse_size`, а JVM сам понимает суффиксы, которые отдаёт [`format_size`].
//!
//! # Чистое ядро против зондов
//!
//! Весь разбор текста (`/proc/meminfo`, `/proc/<pid>/status`), вся арифметика размеров, допуска и приоритетов —
//! чистые функции над `&str`/числами, покрытые юнит-тестами на синтетических данных. Чтение реальных файлов
//! `/proc` спрятано за тонкими обёртками ([`read_system_memory`], [`process_rss`]), которые на не-Linux честно
//! возвращают `None`.

/// Снимок памяти системы, в байтах.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemMemory {
    /// Всего физической памяти (`MemTotal`), байт.
    pub total: u64,
    /// Оценка доступной памяти (`MemAvailable`), байт.
    pub available: u64,
}

/// Разбирает текст в формате `/proc/meminfo` и достаёт `MemTotal`/`MemAvailable`.
///
/// Значения в `/proc/meminfo` даны в килобайтах (kB = 1024 байт), здесь переводятся в байты. Возвращает `None`,
/// если не нашлось хотя бы одно из двух полей или число не разобралось. Чистая функция.
pub fn parse_meminfo(text: &str) -> Option<SystemMemory> {
    let total = meminfo_field_bytes(text, "MemTotal")?;
    let available = meminfo_field_bytes(text, "MemAvailable")?;
    Some(SystemMemory { total, available })
}

/// Находит строку `<key>: <число> kB` и возвращает значение в байтах.
fn meminfo_field_bytes(text: &str, key: &str) -> Option<u64> {
    for line in text.lines() {
        let (name, rest) = line.split_once(':')?;
        if name.trim() != key {
            continue;
        }
        // rest вида "  16384000 kB"; первый токен — число в kB.
        let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
        return kb.checked_mul(1024);
    }
    None
}

/// Читает `/proc/meminfo` на Linux и возвращает снимок памяти; на других ОС — `None`.
///
/// Тонкая обёртка над [`parse_meminfo`]; вся логика разбора — в чистой функции.
#[cfg(target_os = "linux")]
pub fn read_system_memory() -> Option<SystemMemory> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    parse_meminfo(&text)
}

/// На не-Linux чтение памяти недоступно — честно возвращаем `None`.
#[cfg(not(target_os = "linux"))]
pub fn read_system_memory() -> Option<SystemMemory> {
    None
}

/// Разбирает текст в формате `/proc/<pid>/status` и достаёт `VmRSS` в байтах.
///
/// `VmRSS` дан в килобайтах (kB = 1024 байт). Возвращает `None`, если поля нет или число не разобралось.
/// Чистая функция.
pub fn parse_vmrss(status_text: &str) -> Option<u64> {
    for line in status_text.lines() {
        let (name, rest) = line.split_once(':')?;
        if name.trim() != "VmRSS" {
            continue;
        }
        let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
        return kb.checked_mul(1024);
    }
    None
}

/// Читает резидентный размер (RSS) процесса из `/proc/<pid>/status` на Linux; на других ОС — `None`.
///
/// Тонкая обёртка над [`parse_vmrss`]. `None` также если процесс исчез или файл недоступен.
#[cfg(target_os = "linux")]
pub fn process_rss(pid: u32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    parse_vmrss(&text)
}

/// На не-Linux чтение RSS недоступно — честно возвращаем `None`.
#[cfg(not(target_os = "linux"))]
pub fn process_rss(_pid: u32) -> Option<u64> {
    None
}

// ---- cgroup-aware эффективная память (панельный фикс) -------------------------------------------
//
// Внутри контейнера (панельный хостинг) `/proc/meminfo` показывает ВСЮ память физической машины, а не
// лимит слота, поэтому допуск по памяти переподписывал бы RAM. [`read_effective_memory`] предпочитает
// лимит cgroup (v2 `memory.max` / v1 `memory.limit_in_bytes`) и откатывается к `/proc/meminfo`, только
// когда реального лимита нет. Разбор — чистые функции под тестами; чтение файлов — тонкие обёртки.

/// Лимит cgroup на уровне или выше этого считается «без лимита» (сентинелы v1 вроде
/// `0x7FFF_FFFF_FFFF_F000` или прочие абсурдно большие значения). Совпадает с Java-изданием (½ i64::MAX).
const UNLIMITED_THRESHOLD: u64 = (i64::MAX as u64) / 2;

/// Разбирает значение cgroup v2 `memory.max`: число байт или `"max"` (без лимита → `None`).
/// `None` также при непарсящемся вводе или сентинел-большом значении.
pub fn parse_cgroup_v2_max(text: &str) -> Option<u64> {
    let s = text.trim();
    if s.is_empty() || s == "max" {
        return None;
    }
    match s.parse::<u64>() {
        Ok(v) if v > 0 && v < UNLIMITED_THRESHOLD => Some(v),
        _ => None,
    }
}

/// Разбирает одно-числовой файл cgroup (usage/limit); `None` при непарсящемся или сентинел-большом.
pub fn parse_cgroup_long(text: &str) -> Option<u64> {
    let s = text.trim();
    if s.is_empty() || s == "max" {
        return None;
    }
    let first = s.split_whitespace().next()?;
    match first.parse::<u64>() {
        Ok(v) if v < UNLIMITED_THRESHOLD => Some(v),
        _ => None,
    }
}

/// Чистый комбинатор: по снимку хоста и (опциональным) лимиту/использованию cgroup возвращает
/// эффективный потолок памяти. Лимит cgroup побеждает только если он реальный (задан и, когда известен
/// total хоста, строго меньше него); доступно = лимит минус использование, но не больше доступного хоста.
pub fn effective_memory(
    host: Option<SystemMemory>,
    cgroup_limit: Option<u64>,
    cgroup_usage: Option<u64>,
) -> Option<SystemMemory> {
    let cap_applies = match (cgroup_limit, host) {
        (Some(limit), Some(h)) => limit < h.total,
        (Some(_), None) => true,
        (None, _) => false,
    };
    if !cap_applies {
        return host;
    }
    let limit = cgroup_limit?;
    let usage = cgroup_usage.unwrap_or(0);
    let mut avail = limit.saturating_sub(usage);
    if let Some(h) = host {
        avail = avail.min(h.available);
    }
    Some(SystemMemory {
        total: limit,
        available: avail,
    })
}

/// Эффективная память для решений о допуске: cgroup v2, затем v1, затем `/proc/meminfo`. Именно это
/// ядро должно спрашивать на панельном слоте, чтобы не переподписывать RAM хоста.
#[cfg(target_os = "linux")]
pub fn read_effective_memory() -> Option<SystemMemory> {
    let host = read_system_memory();
    // cgroup v2 (unified hierarchy)
    if let Some(limit) = std::fs::read_to_string("/sys/fs/cgroup/memory.max")
        .ok()
        .and_then(|t| parse_cgroup_v2_max(&t))
    {
        let usage = std::fs::read_to_string("/sys/fs/cgroup/memory.current")
            .ok()
            .and_then(|t| parse_cgroup_long(&t));
        return effective_memory(host, Some(limit), usage);
    }
    // cgroup v1
    if let Some(limit) = std::fs::read_to_string("/sys/fs/cgroup/memory/memory.limit_in_bytes")
        .ok()
        .and_then(|t| parse_cgroup_long(&t))
    {
        let usage = std::fs::read_to_string("/sys/fs/cgroup/memory/memory.usage_in_bytes")
            .ok()
            .and_then(|t| parse_cgroup_long(&t));
        return effective_memory(host, Some(limit), usage);
    }
    host
}

/// На не-Linux эффективная память = системная (cgroup недоступен).
#[cfg(not(target_os = "linux"))]
pub fn read_effective_memory() -> Option<SystemMemory> {
    read_system_memory()
}

/// Запрос на допуск к старту нового микросервера, всё в байтах.
///
/// Поля [`reserved`](Self::reserved) и [`others_committed_xmx`](Self::others_committed_xmx) — это **учёт на
/// стороне вызывающего**: сами по себе в [`admit`] они не входят. Предполагается, что вызывающий заранее вычел
/// их из доступной памяти (`system_available`), которую передаёт в [`admit`], либо использует их для собственной
/// отчётности/логов. Непосредственно решение о допуске [`admit`] принимает по `request_xmx + headroom`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdmissionRequest {
    /// Память, зарезервированная под сам Systematic (учёт вызывающего).
    pub reserved: u64,
    /// Суммарный `-Xmx` уже запущенных/запланированных серверов (учёт вызывающего).
    pub others_committed_xmx: u64,
    /// Запрошенный `-Xmx` для нового сервера, байт.
    pub request_xmx: u64,
    /// Запас сверх `-Xmx` на внекучевую память JVM (metaspace, стеки, direct buffers и т.п.), байт.
    pub headroom: u64,
}

/// Вердикт допуска к старту.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Памяти достаточно — старт разрешён.
    Ok,
    /// Памяти не хватает: нужно `need` байт, доступно `available`.
    Insufficient {
        /// Сколько требуется (`request_xmx + headroom`), байт.
        need: u64,
        /// Сколько доступно (`system_available`), байт.
        available: u64,
    },
}

/// Решает, можно ли запускать новый сервер при текущей доступной памяти.
///
/// Нужная память `need = request_xmx + headroom`. Если `need > system_available` — [`Admission::Insufficient`],
/// иначе [`Admission::Ok`]. Это эвристика поверх подвижной оценки `MemAvailable`, а не гарантия; см. оговорки
/// в документации крейта. Чистая функция.
pub fn admit(system_available: u64, req: &AdmissionRequest) -> Admission {
    let need = req.request_xmx.saturating_add(req.headroom);
    if need > system_available {
        Admission::Insufficient {
            need,
            available: system_available,
        }
    } else {
        Admission::Ok
    }
}

/// Собирает аргументы JVM для размера кучи: `-Xms`/`-Xmx`.
///
/// Каждый аргумент добавляется только для заданного значения (байт), размер рендерится через [`format_size`]
/// в понятную JVM форму (`-Xms1G`, `-Xmx2G`). Чистая функция.
pub fn jvm_memory_args(xms: Option<u64>, xmx: Option<u64>) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(xms) = xms {
        args.push(format!("-Xms{}", format_size(xms)));
    }
    if let Some(xmx) = xmx {
        args.push(format!("-Xmx{}", format_size(xmx)));
    }
    args
}

/// Возвращает набор флагов GC по умолчанию для данного типа ядра.
///
/// Для тяжёлых Bukkit-совместимых ядер (`paper`/`spigot`/`bukkit`/`purpur`/`leaf`) — настройка G1 в духе
/// «Aikar flags»: собственный список, подобранный под длинные паузы и большие кучи игрового сервера. Для прочих
/// ядер — более лёгкий универсальный набор. Сравнение имени ядра регистронезависимо. Чистая функция.
pub fn default_gc_flags(core_kind: &str) -> Vec<String> {
    let kind = core_kind.trim().to_ascii_lowercase();
    let heavy = matches!(
        kind.as_str(),
        "paper" | "spigot" | "bukkit" | "purpur" | "leaf"
    );
    if heavy {
        // Собственный G1-набор под игровой сервер: ранний смешанный сбор, короткие цели по паузам,
        // большие регионы, без явной динамической подстройки молодого поколения.
        vec![
            "-XX:+UseG1GC".to_string(),
            "-XX:+ParallelRefProcEnabled".to_string(),
            "-XX:MaxGCPauseMillis=180".to_string(),
            "-XX:+UnlockExperimentalVMOptions".to_string(),
            "-XX:+DisableExplicitGC".to_string(),
            "-XX:G1HeapRegionSize=8M".to_string(),
            "-XX:G1NewSizePercent=30".to_string(),
            "-XX:G1MaxNewSizePercent=40".to_string(),
            "-XX:G1ReservePercent=20".to_string(),
            "-XX:InitiatingHeapOccupancyPercent=15".to_string(),
            "-XX:G1MixedGCCountTarget=4".to_string(),
            "-XX:+AlwaysPreTouch".to_string(),
        ]
    } else {
        // Лёгкий универсальный набор: современный G1 без агрессивной подстройки под большой heap.
        vec![
            "-XX:+UseG1GC".to_string(),
            "-XX:+ParallelRefProcEnabled".to_string(),
            "-XX:MaxGCPauseMillis=200".to_string(),
            "-XX:+DisableExplicitGC".to_string(),
        ]
    }
}

/// Форматирует размер в человекочитаемую строку с двоичными единицами, напр. `"1.5 GiB"`.
///
/// Для значений меньше 1024 байт — `"<N> B"` без дроби. Для остальных — одна цифра после запятой. Чистая функция.
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Форматирует размер в JVM-строку, выбирая наибольшую единицу, на которую значение делится нацело.
///
/// Напр. `2*1024^3 -> "2G"`, `1536*1024^2 -> "1536M"`, `512*1024 -> "512K"`, `123 -> "123"`. Ноль -> `"0"`.
/// Такую запись понимает сам JVM в `-Xms`/`-Xmx`. Чистая функция.
pub fn format_size(bytes: u64) -> String {
    const G: u64 = 1024 * 1024 * 1024;
    const M: u64 = 1024 * 1024;
    const K: u64 = 1024;
    if bytes == 0 {
        return "0".to_string();
    }
    if bytes % G == 0 {
        format!("{}G", bytes / G)
    } else if bytes % M == 0 {
        format!("{}M", bytes / M)
    } else if bytes % K == 0 {
        format!("{}K", bytes / K)
    } else {
        bytes.to_string()
    }
}

/// Упорядочивает идентификаторы по приоритету: сначала больший приоритет, при равенстве — по возрастанию id.
///
/// Это даёт устойчивый, воспроизводимый порядок (например, для очереди старта/допуска по приоритетам).
/// Чистая функция; исходный срез не меняется.
pub fn order_by_priority(ids_with_priority: &[(String, i32)]) -> Vec<String> {
    let mut items: Vec<&(String, i32)> = ids_with_priority.iter().collect();
    // Больший приоритет раньше; при равенстве — лексикографически по id.
    items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    items.into_iter().map(|(id, _)| id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMINFO: &str = "\
MemTotal:       16384000 kB
MemFree:         1048576 kB
MemAvailable:    8192000 kB
Buffers:          102400 kB
Cached:          4096000 kB
";

    #[test]
    fn parse_meminfo_extracts_total_and_available_in_bytes() {
        let m = parse_meminfo(MEMINFO).expect("должны найтись оба поля");
        assert_eq!(m.total, 16_384_000 * 1024);
        assert_eq!(m.available, 8_192_000 * 1024);
    }

    #[test]
    fn parse_meminfo_missing_available_is_none() {
        let text = "MemTotal:       16384000 kB\nMemFree:  1048576 kB\n";
        assert!(parse_meminfo(text).is_none());
    }

    #[test]
    fn parse_meminfo_garbage_value_is_none() {
        let text = "MemTotal:       xyz kB\nMemAvailable:    8192000 kB\n";
        assert!(parse_meminfo(text).is_none());
    }

    #[test]
    fn parse_meminfo_empty_is_none() {
        assert!(parse_meminfo("").is_none());
    }

    #[test]
    fn parse_vmrss_extracts_bytes() {
        let status = "\
Name:   java
Pid:    4242
VmPeak:   900000 kB
VmRSS:    512000 kB
Threads:  40
";
        assert_eq!(parse_vmrss(status), Some(512_000 * 1024));
    }

    #[test]
    fn parse_vmrss_missing_is_none() {
        assert!(parse_vmrss("Name: java\nPid: 1\n").is_none());
    }

    #[test]
    fn parse_vmrss_garbage_is_none() {
        assert!(parse_vmrss("VmRSS:   notanumber kB\n").is_none());
    }

    #[test]
    fn admit_ok_when_enough() {
        let req = AdmissionRequest {
            reserved: 2 * 1024 * 1024 * 1024,
            others_committed_xmx: 4 * 1024 * 1024 * 1024,
            request_xmx: 2 * 1024 * 1024 * 1024,
            headroom: 512 * 1024 * 1024,
        };
        // need = 2G + 512M = 2560M; доступно 3G.
        let available = 3 * 1024 * 1024 * 1024;
        assert_eq!(admit(available, &req), Admission::Ok);
    }

    #[test]
    fn admit_insufficient_reports_need_and_available() {
        let req = AdmissionRequest {
            reserved: 0,
            others_committed_xmx: 0,
            request_xmx: 2 * 1024 * 1024 * 1024,
            headroom: 1024 * 1024 * 1024,
        };
        let available = 2 * 1024 * 1024 * 1024; // 2G < 3G need
        let need = 3 * 1024 * 1024 * 1024;
        assert_eq!(
            admit(available, &req),
            Admission::Insufficient { need, available }
        );
    }

    #[test]
    fn admit_exact_fit_is_ok() {
        let req = AdmissionRequest {
            reserved: 0,
            others_committed_xmx: 0,
            request_xmx: 1024,
            headroom: 1024,
        };
        assert_eq!(admit(2048, &req), Admission::Ok);
    }

    #[test]
    fn admit_handles_overflow_without_panic() {
        let req = AdmissionRequest {
            reserved: 0,
            others_committed_xmx: 0,
            request_xmx: u64::MAX,
            headroom: u64::MAX,
        };
        // need насыщается до u64::MAX, что заведомо больше любого доступного.
        assert_eq!(
            admit(1024, &req),
            Admission::Insufficient {
                need: u64::MAX,
                available: 1024,
            }
        );
    }

    #[test]
    fn jvm_memory_args_both() {
        let args = jvm_memory_args(Some(1024 * 1024 * 1024), Some(2 * 1024 * 1024 * 1024));
        assert_eq!(args, vec!["-Xms1G".to_string(), "-Xmx2G".to_string()]);
    }

    #[test]
    fn jvm_memory_args_only_xmx() {
        let args = jvm_memory_args(None, Some(2 * 1024 * 1024 * 1024));
        assert_eq!(args, vec!["-Xmx2G".to_string()]);
    }

    #[test]
    fn jvm_memory_args_none() {
        assert!(jvm_memory_args(None, None).is_empty());
    }

    #[test]
    fn default_gc_flags_heavy_cores_use_g1() {
        for core in ["paper", "Spigot", "BUKKIT", "purpur", "leaf"] {
            let flags = default_gc_flags(core);
            assert!(
                flags.iter().any(|f| f == "-XX:+UseG1GC"),
                "ядро {core} должно получить G1"
            );
            assert!(
                flags.iter().any(|f| f.contains("G1HeapRegionSize")),
                "ядро {core} должно получить тяжёлый G1-набор"
            );
        }
    }

    #[test]
    fn default_gc_flags_other_core_is_lighter() {
        let flags = default_gc_flags("fabric");
        assert!(flags.iter().any(|f| f == "-XX:+UseG1GC"));
        assert!(
            !flags.iter().any(|f| f.contains("G1HeapRegionSize")),
            "лёгкий набор не должен содержать тяжёлых G1-тюнингов"
        );
    }

    #[test]
    fn human_bytes_formats_binary_units() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1024), "1.0 KiB");
        assert_eq!(human_bytes(1024 * 1024), "1.0 MiB");
        assert_eq!(human_bytes(1024 * 1024 * 1024), "1.0 GiB");
        assert_eq!(
            human_bytes(1024 * 1024 * 1024 + 512 * 1024 * 1024),
            "1.5 GiB"
        );
    }

    #[test]
    fn format_size_picks_largest_even_unit() {
        assert_eq!(format_size(2 * 1024 * 1024 * 1024), "2G");
        assert_eq!(format_size(1536 * 1024 * 1024), "1536M");
        assert_eq!(format_size(512 * 1024), "512K");
        assert_eq!(format_size(123), "123");
        assert_eq!(format_size(0), "0");
    }

    #[test]
    fn order_by_priority_higher_first_then_id() {
        let input = vec![
            ("lobby".to_string(), 5),
            ("survival".to_string(), 10),
            ("creative".to_string(), 10),
            ("minigames".to_string(), 1),
        ];
        let ordered = order_by_priority(&input);
        assert_eq!(ordered, vec!["creative", "survival", "lobby", "minigames"]);
    }

    #[test]
    fn order_by_priority_empty() {
        assert!(order_by_priority(&[]).is_empty());
    }

    #[test]
    fn read_system_memory_degrades_gracefully() {
        // Не падает: на Linux вернёт снимок, иначе None. Проверяем только отсутствие паники и инвариант.
        if let Some(m) = read_system_memory() {
            assert!(m.total >= m.available);
        }
    }

    const G: u64 = 1024 * 1024 * 1024;

    #[test]
    fn parse_cgroup_v2_max_handles_max_and_numbers() {
        assert_eq!(parse_cgroup_v2_max("max"), None);
        assert_eq!(parse_cgroup_v2_max(""), None);
        assert_eq!(parse_cgroup_v2_max("8589934592\n"), Some(8 * G));
        // Сентинел-большое (v1-подобное) трактуем как «без лимита».
        assert_eq!(parse_cgroup_v2_max("9223372036854771712"), None);
    }

    #[test]
    fn parse_cgroup_long_reads_usage() {
        assert_eq!(parse_cgroup_long("1234567\n"), Some(1_234_567));
        assert_eq!(parse_cgroup_long("max"), None);
        assert_eq!(parse_cgroup_long("garbage"), None);
    }

    #[test]
    fn effective_memory_prefers_cgroup_cap() {
        let host = Some(SystemMemory {
            total: 16 * G,
            available: 12 * G,
        });
        let eff = effective_memory(host, Some(8 * G), Some(2 * G)).unwrap();
        assert_eq!(eff.total, 8 * G);
        assert_eq!(eff.available, 6 * G); // 8G - 2G, не больше 12G хоста
    }

    #[test]
    fn effective_memory_clamps_available_to_host() {
        let host = Some(SystemMemory {
            total: 16 * G,
            available: G,
        });
        let eff = effective_memory(host, Some(8 * G), Some(0)).unwrap();
        assert_eq!(eff.total, 8 * G);
        assert_eq!(eff.available, G); // ограничено доступным хоста
    }

    #[test]
    fn effective_memory_ignores_cap_at_or_above_host_total() {
        let host = Some(SystemMemory {
            total: 8 * G,
            available: 6 * G,
        });
        // лимит == total хоста → не реальный лимит → откат к хосту
        assert_eq!(effective_memory(host, Some(8 * G), Some(0)), host);
    }

    #[test]
    fn effective_memory_no_cap_returns_host() {
        let host = Some(SystemMemory {
            total: 8 * G,
            available: 6 * G,
        });
        assert_eq!(effective_memory(host, None, None), host);
    }

    #[test]
    fn read_effective_memory_does_not_panic() {
        if let Some(m) = read_effective_memory() {
            assert!(m.available <= m.total);
        }
    }
}
