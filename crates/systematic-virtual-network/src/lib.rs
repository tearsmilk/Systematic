// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Systematic виртуальная сеть (этап 4, control plane).
//!
//! Этот крейт — чистое, синхронное состояние **плоскости управления (ICP)**: реестр виртуальных портов,
//! адаптеров микросерверов, их heartbeat/метрик, игровых сессий и внутренней авторизации. Он не делает
//! ввода-вывода, не открывает сокетов и не содержит `async`: его целиком приводит в движение ядро из ICP-сервера
//! (этап 4, сетевая часть, пишется параллельно в соседнем крейте).
//!
//! # Чистая логика vs. ввод-вывод
//!
//! Весь этот крейт — **чистое ядро**: каждый метод берёт обычные значения (`&str`, `u64`, `u16`) и возвращает
//! данные или [`systematic_api::Result`]. Время не берётся из [`std::time::SystemTime`] внутри — «текущее время»
//! `now_ms` всегда передаёт вызывающая сторона, поэтому возраст heartbeat и свежесть полностью детерминированы и
//! проверяются юнит-тестами. Реальный ввод-вывод (сокеты UDS/loopback-TCP) живёт в транспортном/ICP-крейте.
//!
//! # Виртуальные порты
//!
//! Виртуальный порт — это **не** TCP-порт ОС, а логический адрес микросервера внутри Systematic (см.
//! [`systematic_api::VirtualPort`]). Реестр гарантирует уникальность виртуальных портов и имён серверов.
//! Статические порты берутся из конфига; динамические выдаются из переданного диапазона.
//!
//! # О токенах (важно, безопасность)
//!
//! Токены, которые выдают [`VirtualNetwork::register_static`] и [`VirtualNetwork::allocate_dynamic`], —
//! **непрозрачные псевдослучайные строки, а НЕ криптографические секреты**. Они получаются из монотонного
//! счётчика, смешанного с хешем имени сервера (без внешних крейтов вроде `rand`), поэтому предсказуемы для того,
//! кто знает алгоритм и состояние счётчика. Это осознанно допустимо: настоящая защита control-plane-канала в том,
//! что он слушает только **loopback/UDS и не виден из интернета** (см. `RISKS.md`), а токен лишь отсекает
//! случайную подмену имени адаптера на уже занятом канале. Сравнение токенов — в «почти постоянном» времени,
//! а имя регистрирующегося сервера обязано владеть токеном (анти-спуфинг). Если понадобится криптостойкость —
//! её должен обеспечивать транспортный слой, а не этот реестр.

#![forbid(unsafe_code)]

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::ops::RangeInclusive;

use systematic_api::{Error, Result, VirtualPort};

/// Снимок состояния одного адаптера микросервера для консоли/метрик.
///
/// Строится на лету методом [`VirtualNetwork::list`] из внутреннего состояния; возраст heartbeat считается
/// относительно переданного `now_ms`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterInfo {
    /// Имя сервера (ключ в конфиге).
    pub server: String,
    /// Логический адрес внутри Systematic.
    pub virtual_port: VirtualPort,
    /// Вид ядра/адаптера ("paper", "folia", ...); пусто, пока ядро не передало его.
    pub core_kind: String,
    /// Нативная версия Minecraft, если известна.
    pub mc_version: Option<String>,
    /// Подключён ли адаптер сейчас.
    pub connected: bool,
    /// Возраст последнего heartbeat в миллисекундах относительно `now_ms`, если heartbeat был.
    pub last_heartbeat_age_ms: Option<u64>,
    /// Накопленный входящий трафик (байт) по control plane.
    pub bytes_in: u64,
    /// Накопленный исходящий трафик (байт) по control plane.
    pub bytes_out: u64,
    /// Число игроков, закреплённых за этим сервером.
    pub sessions: usize,
}

/// Внутренняя запись об адаптере микросервера.
#[derive(Clone, Debug)]
struct Adapter {
    virtual_port: VirtualPort,
    token: String,
    core_kind: String,
    mc_version: Option<String>,
    connected: bool,
    pid: Option<u32>,
    last_heartbeat_ms: Option<u64>,
    bytes_in: u64,
    bytes_out: u64,
}

/// Реестр виртуальной сети: виртуальные порты, адаптеры, сессии и внутренняя авторизация.
///
/// Полностью синхронный и детерминированный; «текущее время» всегда приходит снаружи как `now_ms`.
#[derive(Debug)]
pub struct VirtualNetwork {
    /// Диапазон для динамической выдачи виртуальных портов (включительно).
    dynamic_range: RangeInclusive<u16>,
    /// Адаптеры по имени сервера.
    adapters: HashMap<String, Adapter>,
    /// Обратный индекс: виртуальный порт -> имя сервера (упорядочен для стабильного `list`).
    by_vp: BTreeMap<u16, String>,
    /// Активные сессии: UUID игрока -> имя сервера.
    sessions: HashMap<String, String>,
    /// Число сессий по серверу (поддерживается синхронно с `sessions`).
    session_counts: HashMap<String, usize>,
    /// Монотонный счётчик для генерации токенов (не криптостойкий).
    token_counter: u64,
}

impl VirtualNetwork {
    /// Создаёт пустой реестр с заданным диапазоном динамических виртуальных портов
    /// (например `1000..=65000`).
    pub fn new(dynamic_range: RangeInclusive<u16>) -> Self {
        Self {
            dynamic_range,
            adapters: HashMap::new(),
            by_vp: BTreeMap::new(),
            sessions: HashMap::new(),
            session_counts: HashMap::new(),
            token_counter: 0,
        }
    }

    /// Резервирует фиксированный виртуальный порт `vp` за сервером `server` (из конфига) и возвращает
    /// сгенерированный для него токен авторизации.
    ///
    /// Ошибка, если имя сервера уже занято или виртуальный порт уже используется.
    pub fn register_static(&mut self, server: &str, vp: u16) -> Result<String> {
        self.ensure_name_free(server)?;
        self.ensure_vp_free(vp)?;
        let token = self.mint_token(server);
        self.insert_adapter(server, VirtualPort(vp), token.clone());
        Ok(token)
    }

    /// Выдаёт свободный виртуальный порт из динамического диапазона серверу `server` и возвращает пару
    /// `(порт, токен)`.
    ///
    /// Ошибка, если имя сервера уже занято или в диапазоне не осталось свободных портов.
    pub fn allocate_dynamic(&mut self, server: &str) -> Result<(VirtualPort, String)> {
        self.ensure_name_free(server)?;
        let vp = self
            .dynamic_range
            .clone()
            .find(|candidate| !self.by_vp.contains_key(candidate))
            .ok_or_else(|| {
                Error::Config(format!(
                    "нет свободных виртуальных портов в диапазоне {}..={}",
                    self.dynamic_range.start(),
                    self.dynamic_range.end()
                ))
            })?;
        let token = self.mint_token(server);
        self.insert_adapter(server, VirtualPort(vp), token.clone());
        Ok((VirtualPort(vp), token))
    }

    /// Освобождает виртуальный порт и токен сервера и удаляет его из реестра.
    ///
    /// Сессии игроков при этом не трогаются (их завершает вызывающая сторона отдельно). Неизвестное имя —
    /// безопасный no-op.
    pub fn release(&mut self, server: &str) {
        if let Some(adapter) = self.adapters.remove(server) {
            self.by_vp.remove(&adapter.virtual_port.0);
        }
    }

    /// Проверяет, что `server` предъявляет свой собственный токен.
    ///
    /// Сравнение — в «почти постоянном» времени (без раннего выхода по содержимому). Неизвестное имя или
    /// чужой токен дают `false`; это и есть анти-спуфинг: токен принадлежит конкретному имени сервера.
    pub fn authenticate(&self, server: &str, token: &str) -> bool {
        match self.adapters.get(server) {
            Some(adapter) => ct_eq(adapter.token.as_bytes(), token.as_bytes()),
            None => {
                // Всё равно выполняем сравнение (результат отбрасываем), чтобы по времени не выдавать,
                // зарегистрировано ли имя сервера.
                let _ = ct_eq(token.as_bytes(), token.as_bytes());
                false
            }
        }
    }

    /// Отмечает адаптер как подключённый (зарегистрированный и живой).
    ///
    /// Неизвестное имя — предупреждение в лог и no-op: адаптер сначала должен быть зарегистрирован.
    pub fn on_connected(&mut self, server: &str, pid: Option<u32>, now_ms: u64) {
        match self.adapters.get_mut(server) {
            Some(adapter) => {
                adapter.connected = true;
                adapter.pid = pid;
                adapter.last_heartbeat_ms = Some(now_ms);
            }
            None => tracing::warn!(
                server,
                "on_connected для незарегистрированного сервера — игнорирую"
            ),
        }
    }

    /// Отмечает адаптер как отключённый (виртуальный порт и токен сохраняются).
    pub fn on_disconnected(&mut self, server: &str) {
        if let Some(adapter) = self.adapters.get_mut(server) {
            adapter.connected = false;
        } else {
            tracing::warn!(
                server,
                "on_disconnected для незарегистрированного сервера — игнорирую"
            );
        }
    }

    /// Регистрирует heartbeat адаптера на момент `now_ms`.
    pub fn on_heartbeat(&mut self, server: &str, now_ms: u64) {
        if let Some(adapter) = self.adapters.get_mut(server) {
            adapter.last_heartbeat_ms = Some(now_ms);
        } else {
            tracing::warn!(
                server,
                "heartbeat для незарегистрированного сервера — игнорирую"
            );
        }
    }

    /// Доступен ли сервер: подключён И heartbeat свежий (не старше `stale_after_ms` относительно `now_ms`).
    pub fn is_available(&self, server: &str, now_ms: u64, stale_after_ms: u64) -> bool {
        match self.adapters.get(server) {
            Some(adapter) => {
                adapter.connected
                    && adapter
                        .last_heartbeat_ms
                        .is_some_and(|hb| now_ms.saturating_sub(hb) <= stale_after_ms)
            }
            None => false,
        }
    }

    /// Накапливает счётчики трафика control-plane для сервера (с насыщением, без паники при переполнении).
    pub fn add_traffic(&mut self, server: &str, bytes_in: u64, bytes_out: u64) {
        if let Some(adapter) = self.adapters.get_mut(server) {
            adapter.bytes_in = adapter.bytes_in.saturating_add(bytes_in);
            adapter.bytes_out = adapter.bytes_out.saturating_add(bytes_out);
        } else {
            tracing::warn!(
                server,
                "add_traffic для незарегистрированного сервера — игнорирую"
            );
        }
    }

    /// Закрепляет игрока (`uuid`) за сервером; перенос уже существующего UUID обновляет привязку.
    ///
    /// Ошибка, если сервер не зарегистрирован (чтобы не плодить «висячие» сессии).
    pub fn start_session(&mut self, uuid: &str, server: &str) -> Result<()> {
        if !self.adapters.contains_key(server) {
            return Err(Error::UnknownServer(server.to_string()));
        }
        if let Some(previous) = self.sessions.insert(uuid.to_string(), server.to_string()) {
            if previous == server {
                return Ok(()); // тот же сервер — счётчик не меняем.
            }
            decrement(&mut self.session_counts, &previous);
        }
        *self.session_counts.entry(server.to_string()).or_insert(0) += 1;
        Ok(())
    }

    /// Завершает сессию игрока. Неизвестный UUID — безопасный no-op.
    pub fn end_session(&mut self, uuid: &str) {
        if let Some(server) = self.sessions.remove(uuid) {
            decrement(&mut self.session_counts, &server);
        }
    }

    /// Число игроков, закреплённых за сервером.
    pub fn session_count(&self, server: &str) -> usize {
        self.session_counts.get(server).copied().unwrap_or(0)
    }

    /// Сервер, за которым закреплён игрок, если есть.
    pub fn player_server(&self, uuid: &str) -> Option<String> {
        self.sessions.get(uuid).cloned()
    }

    /// Имя сервера по виртуальному порту.
    pub fn by_virtual_port(&self, vp: u16) -> Option<&str> {
        self.by_vp.get(&vp).map(String::as_str)
    }

    /// Виртуальный порт сервера по его имени.
    pub fn virtual_port_of(&self, server: &str) -> Option<VirtualPort> {
        self.adapters
            .get(server)
            .map(|adapter| adapter.virtual_port)
    }

    /// Снимок всех адаптеров, отсортированный по виртуальному порту.
    pub fn list(&self, now_ms: u64) -> Vec<AdapterInfo> {
        self.by_vp
            .iter()
            .filter_map(|(vp, server)| {
                let adapter = self.adapters.get(server)?;
                Some(AdapterInfo {
                    server: server.clone(),
                    virtual_port: VirtualPort(*vp),
                    core_kind: adapter.core_kind.clone(),
                    mc_version: adapter.mc_version.clone(),
                    connected: adapter.connected,
                    last_heartbeat_age_ms: adapter
                        .last_heartbeat_ms
                        .map(|hb| now_ms.saturating_sub(hb)),
                    bytes_in: adapter.bytes_in,
                    bytes_out: adapter.bytes_out,
                    sessions: self.session_count(server),
                })
            })
            .collect()
    }

    /// Свободен ли виртуальный порт (ещё не занят ни одним адаптером).
    pub fn uniqueness_ok(&self, vp: u16) -> bool {
        !self.by_vp.contains_key(&vp)
    }

    // --- приватные помощники ---

    fn ensure_name_free(&self, server: &str) -> Result<()> {
        if self.adapters.contains_key(server) {
            return Err(Error::Config(format!(
                "сервер {server:?} уже зарегистрирован в виртуальной сети"
            )));
        }
        Ok(())
    }

    fn ensure_vp_free(&self, vp: u16) -> Result<()> {
        if let Some(existing) = self.by_vp.get(&vp) {
            return Err(Error::DuplicateVirtualPort(vp, existing.clone()));
        }
        Ok(())
    }

    fn insert_adapter(&mut self, server: &str, vp: VirtualPort, token: String) {
        self.by_vp.insert(vp.0, server.to_string());
        self.adapters.insert(
            server.to_string(),
            Adapter {
                virtual_port: vp,
                token,
                core_kind: String::new(),
                mc_version: None,
                connected: false,
                pid: None,
                last_heartbeat_ms: None,
                bytes_in: 0,
                bytes_out: 0,
            },
        );
    }

    /// Генерирует непрозрачный, но НЕ криптостойкий токен из монотонного счётчика и хеша имени сервера.
    ///
    /// Без внешних крейтов (`rand` не используется). Подробности и модель угроз — в документации крейта.
    fn mint_token(&mut self, server: &str) -> String {
        self.token_counter = self.token_counter.wrapping_add(1);
        const SEED: u64 = 0x9E37_79B9_7F4A_7C15; // «золотое сечение», просто для перемешивания бит.

        let mut h1 = DefaultHasher::new();
        SEED.hash(&mut h1);
        server.hash(&mut h1);
        self.token_counter.hash(&mut h1);
        let a = h1.finish();

        let mut h2 = DefaultHasher::new();
        a.hash(&mut h2);
        server.len().hash(&mut h2);
        self.token_counter.rotate_left(32).hash(&mut h2);
        let b = h2.finish();

        format!("{a:016x}{b:016x}")
    }
}

/// Сравнение байтов в «почти постоянном» времени: не выходит рано по содержимому.
///
/// Длина может утечь по времени (разные длины дают быстрый `false`) — для не-секретных токенов на loopback/UDS
/// этого достаточно.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Уменьшает счётчик сессий сервера, убирая запись при обнулении.
fn decrement(counts: &mut HashMap<String, usize>, server: &str) {
    if let Some(count) = counts.get_mut(server) {
        *count = count.saturating_sub(1);
        if *count == 0 {
            counts.remove(server);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net() -> VirtualNetwork {
        VirtualNetwork::new(1000..=1003)
    }

    #[test]
    fn register_static_returns_token_and_reserves_port() {
        let mut vn = net();
        let token = vn.register_static("lobby", 1000).expect("регистрация");
        assert!(!token.is_empty());
        assert_eq!(vn.virtual_port_of("lobby"), Some(VirtualPort(1000)));
        assert_eq!(vn.by_virtual_port(1000), Some("lobby"));
        assert!(!vn.uniqueness_ok(1000));
        assert!(vn.uniqueness_ok(1001));
    }

    #[test]
    fn register_static_rejects_duplicate_name() {
        let mut vn = net();
        vn.register_static("lobby", 1000).unwrap();
        let err = vn.register_static("lobby", 1001).unwrap_err();
        assert!(matches!(err, Error::Config(_)));
    }

    #[test]
    fn register_static_rejects_duplicate_virtual_port() {
        let mut vn = net();
        vn.register_static("lobby", 1000).unwrap();
        let err = vn.register_static("prison", 1000).unwrap_err();
        assert!(matches!(err, Error::DuplicateVirtualPort(1000, _)));
    }

    #[test]
    fn dynamic_allocation_picks_free_ports_and_skips_static() {
        let mut vn = net();
        // Статический порт 1001 занят заранее — динамика должна его пропустить.
        vn.register_static("static-one", 1001).unwrap();
        let (vp_a, _) = vn.allocate_dynamic("a").unwrap();
        let (vp_b, _) = vn.allocate_dynamic("b").unwrap();
        assert_eq!(vp_a, VirtualPort(1000));
        assert_eq!(vp_b, VirtualPort(1002));
        assert_ne!(vp_a, vp_b);
    }

    #[test]
    fn dynamic_allocation_exhaustion_errors() {
        let mut vn = VirtualNetwork::new(1000..=1001);
        vn.allocate_dynamic("a").unwrap();
        vn.allocate_dynamic("b").unwrap();
        let err = vn.allocate_dynamic("c").unwrap_err();
        assert!(matches!(err, Error::Config(_)));
    }

    #[test]
    fn dynamic_allocation_rejects_duplicate_name() {
        let mut vn = net();
        vn.allocate_dynamic("a").unwrap();
        assert!(vn.allocate_dynamic("a").is_err());
    }

    #[test]
    fn release_frees_port_and_name() {
        let mut vn = net();
        vn.register_static("lobby", 1000).unwrap();
        vn.release("lobby");
        assert!(vn.uniqueness_ok(1000));
        assert_eq!(vn.virtual_port_of("lobby"), None);
        assert_eq!(vn.by_virtual_port(1000), None);
        // Повторно освободить/освободить неизвестное — без паники.
        vn.release("lobby");
        vn.release("missing");
        // Порт снова можно выдать.
        assert!(vn.register_static("lobby2", 1000).is_ok());
    }

    #[test]
    fn authenticate_success_and_failure() {
        let mut vn = net();
        let token = vn.register_static("lobby", 1000).unwrap();
        assert!(vn.authenticate("lobby", &token));
        assert!(!vn.authenticate("lobby", "deadbeef"));
        assert!(!vn.authenticate("lobby", &format!("{token}x")));
    }

    #[test]
    fn authenticate_rejects_spoofed_server_for_token() {
        let mut vn = net();
        let lobby_token = vn.register_static("lobby", 1000).unwrap();
        let prison_token = vn.register_static("prison", 1001).unwrap();
        // Токены разные, и токен одного сервера не проходит под именем другого.
        assert_ne!(lobby_token, prison_token);
        assert!(!vn.authenticate("prison", &lobby_token));
        assert!(!vn.authenticate("lobby", &prison_token));
        // Неизвестное имя — всегда false.
        assert!(!vn.authenticate("ghost", &lobby_token));
    }

    #[test]
    fn availability_tracks_connection_and_heartbeat_staleness() {
        let mut vn = net();
        vn.register_static("lobby", 1000).unwrap();
        // Зарегистрирован, но ещё не подключён.
        assert!(!vn.is_available("lobby", 1_000, 5_000));
        vn.on_connected("lobby", Some(42), 1_000);
        assert!(vn.is_available("lobby", 1_000, 5_000));
        // Heartbeat свежий в пределах окна.
        vn.on_heartbeat("lobby", 4_000);
        assert!(vn.is_available("lobby", 8_000, 5_000));
        // Heartbeat устарел.
        assert!(!vn.is_available("lobby", 10_000, 5_000));
        // После отключения — недоступен, даже со свежим heartbeat.
        vn.on_heartbeat("lobby", 10_000);
        vn.on_disconnected("lobby");
        assert!(!vn.is_available("lobby", 10_000, 5_000));
        // Неизвестный сервер — недоступен.
        assert!(!vn.is_available("ghost", 10_000, 5_000));
    }

    #[test]
    fn unknown_server_lifecycle_calls_are_safe_noops() {
        let mut vn = net();
        // Ни одна из этих операций над незарегистрированным сервером не должна паниковать.
        vn.on_connected("ghost", None, 1);
        vn.on_disconnected("ghost");
        vn.on_heartbeat("ghost", 1);
        vn.add_traffic("ghost", 1, 1);
        assert_eq!(vn.virtual_port_of("ghost"), None);
    }

    #[test]
    fn sessions_start_move_end_and_count() {
        let mut vn = net();
        vn.register_static("lobby", 1000).unwrap();
        vn.register_static("prison", 1001).unwrap();

        vn.start_session("uuid-1", "lobby").unwrap();
        vn.start_session("uuid-2", "lobby").unwrap();
        assert_eq!(vn.session_count("lobby"), 2);
        assert_eq!(vn.player_server("uuid-1"), Some("lobby".to_string()));

        // Повторный старт того же игрока на тот же сервер — счётчик не раздувается.
        vn.start_session("uuid-1", "lobby").unwrap();
        assert_eq!(vn.session_count("lobby"), 2);

        // Перенос игрока на другой сервер.
        vn.start_session("uuid-1", "prison").unwrap();
        assert_eq!(vn.session_count("lobby"), 1);
        assert_eq!(vn.session_count("prison"), 1);
        assert_eq!(vn.player_server("uuid-1"), Some("prison".to_string()));

        // Завершение сессии.
        vn.end_session("uuid-1");
        assert_eq!(vn.session_count("prison"), 0);
        assert_eq!(vn.player_server("uuid-1"), None);
        // Завершить неизвестного — no-op.
        vn.end_session("ghost");
        assert_eq!(vn.session_count("lobby"), 1);
    }

    #[test]
    fn start_session_on_unknown_server_errors() {
        let mut vn = net();
        let err = vn.start_session("uuid-1", "ghost").unwrap_err();
        assert!(matches!(err, Error::UnknownServer(name) if name == "ghost"));
    }

    #[test]
    fn traffic_accumulates_with_saturation() {
        let mut vn = net();
        vn.register_static("lobby", 1000).unwrap();
        vn.add_traffic("lobby", 100, 50);
        vn.add_traffic("lobby", 20, 5);
        let info = &vn.list(0)[0];
        assert_eq!(info.bytes_in, 120);
        assert_eq!(info.bytes_out, 55);

        vn.add_traffic("lobby", u64::MAX, u64::MAX);
        let info = &vn.list(0)[0];
        assert_eq!(info.bytes_in, u64::MAX);
        assert_eq!(info.bytes_out, u64::MAX);
    }

    #[test]
    fn lookup_by_virtual_port_and_name() {
        let mut vn = net();
        vn.register_static("lobby", 1000).unwrap();
        vn.register_static("prison", 1002).unwrap();
        assert_eq!(vn.by_virtual_port(1000), Some("lobby"));
        assert_eq!(vn.by_virtual_port(1002), Some("prison"));
        assert_eq!(vn.by_virtual_port(1001), None);
        assert_eq!(vn.virtual_port_of("lobby"), Some(VirtualPort(1000)));
        assert_eq!(vn.virtual_port_of("ghost"), None);
    }

    #[test]
    fn list_is_sorted_by_virtual_port() {
        let mut vn = VirtualNetwork::new(1000..=2000);
        // Регистрируем в «неправильном» порядке.
        vn.register_static("c", 1500).unwrap();
        vn.register_static("a", 1000).unwrap();
        vn.register_static("b", 1200).unwrap();
        let (dyn_vp, _) = vn.allocate_dynamic("d").unwrap();

        let list = vn.list(0);
        let ports: Vec<u16> = list.iter().map(|info| info.virtual_port.0).collect();
        let mut sorted = ports.clone();
        sorted.sort_unstable();
        assert_eq!(
            ports, sorted,
            "list должен быть отсортирован по виртуальному порту"
        );
        assert_eq!(list.len(), 4);
        // Динамический порт — первый свободный (1001), т.к. 1000 занят.
        assert_eq!(dyn_vp, VirtualPort(1001));
    }

    #[test]
    fn list_reports_heartbeat_age_and_connection() {
        let mut vn = net();
        vn.register_static("lobby", 1000).unwrap();
        vn.on_connected("lobby", Some(7), 1_000);
        let list = vn.list(3_500);
        let info = &list[0];
        assert_eq!(info.server, "lobby");
        assert!(info.connected);
        assert_eq!(info.last_heartbeat_age_ms, Some(2_500));
        assert_eq!(info.sessions, 0);
        assert!(info.core_kind.is_empty());
        assert_eq!(info.mc_version, None);
    }

    #[test]
    fn tokens_differ_per_server_and_allocation() {
        let mut vn = VirtualNetwork::new(1000..=2000);
        let t1 = vn.register_static("a", 1000).unwrap();
        let t2 = vn.register_static("b", 1001).unwrap();
        let (_, t3) = vn.allocate_dynamic("c").unwrap();
        assert_ne!(t1, t2);
        assert_ne!(t2, t3);
        assert_ne!(t1, t3);
        // 32 hex-символа (128 бит перемешанных, не криптостойких).
        assert_eq!(t1.len(), 32);
        assert!(t1.bytes().all(|b| b.is_ascii_hexdigit()));
    }
}
