// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! # capture-limbo — лимбо из захваченного у бэкенда логина (этап 5, веха 1)
//!
//! Встроенное лимбо ([`crate::connection`]) вручную собирает последовательность Login/Registry/Join для
//! протокола **765 (1.20.4)** — поэтому в него входят только клиенты 1.20.4. Идея capture-limbo: не
//! сочинять версионно-зависимые реестры руками, а **захватить** их у живого бэкенда той же версии и
//! **переиграть** подключившемуся клиенту того же протокола.
//!
//! Модуль делает три вещи:
//! 1. [`probe_protocol`] — через стабильный Status-хендшейк узнаёт РЕАЛЬНЫЙ номер протокола бэкенда
//!    (без хардкода версии).
//! 2. [`capture_login`] — подключается к бэкенду как КЛИЕНТ и захватывает все клиентбаунд-кадры фазы
//!    Configuration плюс первый Play-пакет (LoginPlay) в [`CapturedLogin`].
//! 3. [`CaptureCache`] — ленивый кэш: захват дорогой, делаем его ОДИН раз на процесс.
//!
//! ## Что проверено headless, а что требует ЖИВОЙ проверки
//!
//! **Проверено юнит-тестами (чистая/детерминированная логика):**
//! * извлечение `version.protocol` из статус-JSON ([`extract_protocol`]);
//! * сборка/разбор полезной нагрузки кадра `VarInt(id)+body` ([`frame_payload`]/[`split_payload`]);
//! * **переигрывание (re-framing)** захваченных кадров через [`PacketIo`] клиента — со сжатием и без,
//!   на in-memory каналах (клиентское сжатие применяется независимо от сжатия бэкенда);
//! * [`probe_protocol`] против локального игрушечного Status-сервера (Status не версионируется).
//!
//! **НЕ проверяемо headless (нет живого сервера/клиента) — помечено `NEEDS LIVE VERIFICATION`:**
//! * конкретные id версионно-зависимых пакетов, которые мы ОТПРАВЛЯЕМ сами, — собраны в ОДНОМ месте,
//!   модуле [`ids_1_21`];
//! * сам сервербаунд-флоу фазы Configuration современного логина (ClientInformation, эхо KnownPacks,
//!   FinishConfigurationAck, эхо KeepAlive/Ping);
//! * id клиентбаунд/сервербаунд KeepAlive фазы Play (для цикла удержания);
//! * то, что реальный клиент действительно войдёт в мир по переигранным кадрам.
//!
//! Клиентбаунд-реестры мы НЕ сочиняем — их id знать не нужно, они просто захватываются и
//! переигрываются как «сырьё». Версионно-зависимы только те пакеты, которые шлюз шлёт сам.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::time::{interval, MissedTickBehavior};

use systematic_mc_protocol::frame::{PacketIo, DEFAULT_MAX_PACKET};
use systematic_mc_protocol::packets::{handshake, status};
use systematic_mc_protocol::types::{write_i64, write_string, write_u16, write_uuid, ReadBuf};
use systematic_mc_protocol::varint::{read_varint, write_varint};

use crate::md5::offline_uuid;

/// ЕДИНСТВЕННОЕ место с версионно-зависимыми id пакетов, которые шлюз ОТПРАВЛЯЕТ сам (бэкенду как клиент
/// и клиенту при переигрывании). Значения ориентированы на современный флоу логина (протокол ~767, 1.21)
/// и ПОЧТИ НАВЕРНЯКА потребуют правки под конкретную сборку/версию (включая Leaf 1.21.11).
///
/// Клиентбаунд-реестры (RegistryData, Tags, FeatureFlags, ResourcePack-пакеты и т. п.) здесь НЕ нужны —
/// они захватываются и переигрываются как сырые кадры, их id знать не требуется.
///
/// NEEDS LIVE VERIFICATION: все значения ниже. Правьте их ТОЛЬКО здесь.
pub mod ids_1_21 {
    // ---- Login phase: сервербаунд (мы -> бэкенд) ----
    /// `LoginStart` (имя + UUID).
    pub const LOGIN_START_SB: i32 = 0x00;
    /// `LoginPluginResponse` (ответ на LoginPluginRequest; шлём «не поддержано»).
    pub const LOGIN_PLUGIN_RESPONSE_SB: i32 = 0x02;
    /// `LoginAcknowledged` (пустой; подтверждаем переход в Configuration).
    pub const LOGIN_ACKNOWLEDGED_SB: i32 = 0x03;

    // ---- Login phase: клиентбаунд (бэкенд -> мы) ----
    /// `Disconnect` (JSON-строка причины).
    pub const LOGIN_DISCONNECT_CB: i32 = 0x00;
    /// `EncryptionRequest` (означает online-mode бэкенда — захват невозможен).
    pub const LOGIN_ENCRYPTION_REQUEST_CB: i32 = 0x01;
    /// `LoginSuccess`.
    pub const LOGIN_SUCCESS_CB: i32 = 0x02;
    /// `SetCompression` (VarInt-порог).
    pub const LOGIN_SET_COMPRESSION_CB: i32 = 0x03;
    /// `LoginPluginRequest`.
    pub const LOGIN_PLUGIN_REQUEST_CB: i32 = 0x04;

    // ---- Configuration phase: сервербаунд (мы -> бэкенд / мы -> клиент при переигрывании) ----
    /// `ClientInformation`.
    pub const CONFIG_CLIENT_INFORMATION_SB: i32 = 0x00;
    /// `AcknowledgeFinishConfiguration` (пустой).
    pub const CONFIG_FINISH_ACK_SB: i32 = 0x03;
    /// `KeepAlive` (эхо i64).
    pub const CONFIG_KEEP_ALIVE_SB: i32 = 0x04;
    /// `Pong` (эхо i32 id из Ping).
    pub const CONFIG_PONG_SB: i32 = 0x05;
    /// `KnownPacks` (эхо тела клиентбаунд KnownPacks).
    pub const CONFIG_KNOWN_PACKS_SB: i32 = 0x07;

    // ---- Configuration phase: клиентбаунд (бэкенд -> мы) ----
    /// `Disconnect`.
    pub const CONFIG_DISCONNECT_CB: i32 = 0x02;
    /// `FinishConfiguration` (пустой; сервер просит войти в Play).
    pub const CONFIG_FINISH_CB: i32 = 0x03;
    /// `KeepAlive` (i64).
    pub const CONFIG_KEEP_ALIVE_CB: i32 = 0x04;
    /// `Ping` (i32).
    pub const CONFIG_PING_CB: i32 = 0x05;
    /// `KnownPacks`.
    pub const CONFIG_KNOWN_PACKS_CB: i32 = 0x0E;

    // ---- Play phase (цикл удержания в лимбо) ----
    /// Клиентбаунд `KeepAlive`. Проверено дампом живого 1.21.11 (протокол 774): 0x2b.
    /// (В 1.20.4 было 0x24.) При смене версии сверяйте дампом.
    pub const PLAY_KEEP_ALIVE_CB: i32 = 0x2B;
    /// Сервербаунд `KeepAlive`. Мы его не шлём (клиентский keepalive читаем-и-игнорируем), значение
    /// информационное. NEEDS LIVE VERIFICATION при необходимости.
    pub const PLAY_KEEP_ALIVE_SB: i32 = 0x1A;
}

/// Захваченная у бэкенда последовательность входа для переигрывания клиенту того же протокола.
#[derive(Clone, Debug)]
pub struct CapturedLogin {
    /// Реальный номер протокола бэкенда (из Status и подтверждённый фазой Login).
    pub protocol: i32,
    /// Порог сжатия, который бэкенд включил в фазе Login (`None`, если не включал).
    pub compression_threshold: Option<usize>,
    /// Клиентбаунд-кадры ПОСЛЕ LoginSuccess: все кадры фазы Configuration по порядку, затем первый
    /// Play-пакет (LoginPlay) последним. Каждый кадр — это РАЗЖАТАЯ нагрузка `VarInt(id)+body`.
    pub clientbound_frames: Vec<Vec<u8>>,
}

impl CapturedLogin {
    /// Разделяет захваченные кадры на `(кадры_конфигурации, кадр_LoginPlay)`.
    ///
    /// LoginPlay — всегда последний кадр (мы останавливаем захват на нём). `None`, если кадров нет.
    pub fn split_login_play(&self) -> Option<(&[Vec<u8>], &[u8])> {
        let (last, rest) = self.clientbound_frames.split_last()?;
        Some((rest, last))
    }
}

/// Собирает нагрузку кадра `VarInt(id)+body` (как хранится в [`CapturedLogin::clientbound_frames`]).
pub fn frame_payload(id: i32, body: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(body.len() + 5);
    write_varint(&mut p, id);
    p.extend_from_slice(body);
    p
}

/// Разбирает нагрузку кадра обратно в `(id, body)`. `Err`, если ведущий VarInt битый.
pub fn split_payload(payload: &[u8]) -> io::Result<(i32, &[u8])> {
    let (id, used) =
        read_varint(payload).ok_or_else(|| proto_err("битый VarInt id в захваченном кадре"))?;
    Ok((id, &payload[used..]))
}

/// Переигрывает захваченные кадры клиенту через его [`PacketIo`]: каждый кадр разбирается на `(id, body)`
/// и пишется обычным `write_packet`, поэтому СЖАТИЕ КЛИЕНТА применяется автоматически и независимо от
/// того, было ли сжатие у бэкенда (кадры хранятся разжатыми).
pub async fn replay_frames<S>(io: &mut PacketIo<S>, frames: &[Vec<u8>]) -> io::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    for frame in frames {
        let (id, body) = split_payload(frame)?;
        io.write_packet(id, body).await?;
    }
    Ok(())
}

/// Открывает TCP к бэкенду, делает Status-хендшейк и возвращает его РЕАЛЬНЫЙ номер протокола.
///
/// Status-флоу стабилен между версиями, поэтому это даёт версию без хардкода. `addr` — вида
/// `"127.0.0.1:25599"`.
pub async fn probe_protocol(addr: &str) -> io::Result<i32> {
    let stream = TcpStream::connect(addr).await?;
    let _ = stream.set_nodelay(true);
    let mut io = PacketIo::new(stream, DEFAULT_MAX_PACKET);

    let (host, port) = split_host_port(addr);
    // Handshake(next_state=1 = Status). Номер протокола в Status не проверяется; шлём нейтральный.
    let mut hs = Vec::new();
    write_varint(&mut hs, 0);
    write_string(&mut hs, &host);
    write_u16(&mut hs, port);
    write_varint(&mut hs, 1);
    io.write_packet(handshake::Handshake::ID, &hs).await?;
    // StatusRequest (0x00, пустой).
    io.write_packet(status::StatusRequest::ID, &[]).await?;

    let (id, body) = io.read_packet().await?;
    if id != status::STATUS_RESPONSE_ID {
        return Err(proto_err("ожидался StatusResponse"));
    }
    let mut r = ReadBuf::new(&body);
    let json = r
        .read_string()
        .ok_or_else(|| proto_err("битый StatusResponse (не строка)"))?;
    extract_protocol(&json)
        .ok_or_else(|| proto_err("в статус-JSON нет version.protocol"))
        .map(|p| p as i32)
}

/// Подключается к бэкенду как КЛИЕНТ протокола `protocol` и захватывает кадры логина в [`CapturedLogin`].
///
/// Флоу (современный логин 1.20.2+): Handshake(next=2) → LoginStart → (SetCompression?) → LoginSuccess →
/// LoginAcknowledged → Configuration (ClientInformation, эхо KnownPacks/KeepAlive/Ping, FinishAck) → первый
/// Play-пакет (LoginPlay). Все КЛИЕНТБАУНД-кадры после LoginSuccess захватываются; стоп на LoginPlay.
///
/// NEEDS LIVE VERIFICATION: весь сервербаунд-флоу фазы Configuration и предположение, что бэкенд в
/// offline-mode (без EncryptionRequest). Версионные id — в [`ids_1_21`].
pub async fn capture_login(addr: &str, protocol: i32, username: &str) -> io::Result<CapturedLogin> {
    let stream = TcpStream::connect(addr).await?;
    let _ = stream.set_nodelay(true);
    let mut io = PacketIo::new(stream, DEFAULT_MAX_PACKET);
    let (host, port) = split_host_port(addr);

    // Handshake(next_state=2 = Login).
    let mut hs = Vec::new();
    write_varint(&mut hs, protocol);
    write_string(&mut hs, &host);
    write_u16(&mut hs, port);
    write_varint(&mut hs, 2);
    io.write_packet(handshake::Handshake::ID, &hs).await?;

    // LoginStart: имя + offline-UUID.
    let uuid = offline_uuid(username);
    let mut ls = Vec::new();
    write_string(&mut ls, username);
    write_uuid(&mut ls, uuid);
    io.write_packet(ids_1_21::LOGIN_START_SB, &ls).await?;

    // --- Фаза Login: ждём LoginSuccess, попутно включаем сжатие по SetCompression. ---
    let mut compression_threshold: Option<usize> = None;
    loop {
        let (id, body) = io.read_packet().await?;
        match id {
            ids_1_21::LOGIN_SET_COMPRESSION_CB => {
                let mut r = ReadBuf::new(&body);
                let t = r
                    .read_varint()
                    .ok_or_else(|| proto_err("битый SetCompression"))?;
                if t >= 0 {
                    io.set_compression(Some(t as usize));
                    compression_threshold = Some(t as usize);
                } else {
                    io.set_compression(None);
                    compression_threshold = None;
                }
            }
            ids_1_21::LOGIN_SUCCESS_CB => {
                io.write_packet(ids_1_21::LOGIN_ACKNOWLEDGED_SB, &[])
                    .await?;
                break;
            }
            ids_1_21::LOGIN_DISCONNECT_CB => {
                return Err(proto_err("бэкенд отклонил вход на фазе Login (Disconnect)"));
            }
            ids_1_21::LOGIN_ENCRYPTION_REQUEST_CB => {
                // Захват работает только с offline-mode бэкендом (loopback). Шифрование не реализуем.
                return Err(proto_err(
                    "бэкенд требует шифрование (online-mode); для захвата нужен offline-mode бэкенд",
                ));
            }
            ids_1_21::LOGIN_PLUGIN_REQUEST_CB => {
                // Отвечаем «не поддержано»: VarInt message_id (эхо) + bool success=false.
                let mut r = ReadBuf::new(&body);
                let msg_id = r
                    .read_varint()
                    .ok_or_else(|| proto_err("битый LoginPluginRequest"))?;
                let mut resp = Vec::new();
                write_varint(&mut resp, msg_id);
                resp.push(0); // success = false
                io.write_packet(ids_1_21::LOGIN_PLUGIN_RESPONSE_SB, &resp)
                    .await?;
            }
            other => {
                tracing::trace!(
                    packet_id = other,
                    "capture login: игнорируем неизвестный пакет"
                );
            }
        }
    }

    // --- Фаза Configuration: отправляем ClientInformation, реагируем на KnownPacks/KeepAlive/Ping,
    //     захватываем КАЖДЫЙ клиентбаунд-кадр, пока не придёт FinishConfiguration. ---
    io.write_packet(
        ids_1_21::CONFIG_CLIENT_INFORMATION_SB,
        &client_information_body(),
    )
    .await?;

    let mut frames: Vec<Vec<u8>> = Vec::new();
    loop {
        let (id, body) = io.read_packet().await?;
        frames.push(frame_payload(id, &body));
        match id {
            ids_1_21::CONFIG_KNOWN_PACKS_CB => {
                // Эхо: подтверждаем, что «имеем» ровно те же паки, что и сервер.
                // NEEDS LIVE VERIFICATION: при эхо бэкенд может прислать МИНИМУМ RegistryData (клиент,
                // мол, уже имеет vanilla-данные). Для совпадающего vanilla-клиента это ок; если нужны
                // ПОЛНЫЕ реестры в захвате — шлите здесь ПУСТОЙ KnownPacks (VarInt(0)) вместо эха.
                io.write_packet(ids_1_21::CONFIG_KNOWN_PACKS_SB, &body)
                    .await?;
            }
            ids_1_21::CONFIG_KEEP_ALIVE_CB => {
                io.write_packet(ids_1_21::CONFIG_KEEP_ALIVE_SB, &body)
                    .await?;
            }
            ids_1_21::CONFIG_PING_CB => {
                io.write_packet(ids_1_21::CONFIG_PONG_SB, &body).await?;
            }
            ids_1_21::CONFIG_DISCONNECT_CB => {
                return Err(proto_err(
                    "бэкенд отклонил вход на фазе Configuration (Disconnect)",
                ));
            }
            ids_1_21::CONFIG_FINISH_CB => {
                io.write_packet(ids_1_21::CONFIG_FINISH_ACK_SB, &[]).await?;
                break;
            }
            _ => {
                // RegistryData / UpdateTags / FeatureFlags / ResourcePack-пакеты и т. п. — только захват.
            }
        }
    }

    // --- Фаза Play: первый пакет — LoginPlay. Захватываем и останавливаемся. ---
    let (id, body) = io.read_packet().await?;
    frames.push(frame_payload(id, &body));

    Ok(CapturedLogin {
        protocol,
        compression_threshold,
        clientbound_frames: frames,
    })
}

/// Тело сервербаунд `ClientInformation` для современного флоу (1.21.2+/1.21.11).
///
/// Поле `particle_status` (VarInt) в конце ОБЯЗАТЕЛЬНО начиная с 1.21.2 — без него сервер 1.21.11
/// отклоняет вход на фазе Configuration (проверено дампом живого 1.21.11, протокол 774).
fn client_information_body() -> Vec<u8> {
    let mut b = Vec::new();
    write_string(&mut b, "en_us"); // locale
    b.push(10); // view_distance (i8)
    write_varint(&mut b, 0); // chat_mode = enabled
    b.push(1); // chat_colors = true
    b.push(0x7f); // displayed_skin_parts = все
    write_varint(&mut b, 1); // main_hand = right
    b.push(0); // enable_text_filtering = false
    b.push(1); // allow_server_listings = true
    write_varint(&mut b, 0); // particle_status (1.21.2+): 0 = all
    b
}

/// Ленивый, потокобезопасный кэш [`CapturedLogin`]: захват делается ОДИН раз (на первом клиенте), а не на
/// каждое соединение. Неудача не кэшируется — следующий клиент попробует снова.
#[derive(Clone, Default)]
pub struct CaptureCache {
    inner: Arc<tokio::sync::Mutex<Option<Arc<CapturedLogin>>>>,
}

impl CaptureCache {
    /// Новый пустой кэш.
    pub fn new() -> Self {
        Self::default()
    }

    /// Возвращает захваченный логин, выполнив probe+capture при первом обращении. Последующие вызовы
    /// отдают закэшированное значение. `username` используется только для LoginStart при захвате.
    pub async fn get_or_capture(
        &self,
        backend: SocketAddr,
        username: &str,
    ) -> io::Result<Arc<CapturedLogin>> {
        // Держим async-мьютекс на время захвата: сериализует первых клиентов и исключает двойной захват.
        let mut guard = self.inner.lock().await;
        if let Some(cached) = guard.as_ref() {
            return Ok(cached.clone());
        }
        let addr = backend.to_string();
        let protocol = probe_protocol(&addr).await?;
        tracing::info!(backend = %addr, protocol, "capture-limbo: определён протокол бэкенда");
        let captured = capture_login(&addr, protocol, username).await?;
        tracing::info!(
            backend = %addr,
            protocol,
            frames = captured.clientbound_frames.len(),
            "capture-limbo: логин захвачен"
        );
        let arc = Arc::new(captured);
        *guard = Some(arc.clone());
        Ok(arc)
    }
}

/// Цикл удержания в capture-лимбо: раз в ~10с шлём клиентбаунд Play `KeepAlive` со свежим id, читаем
/// сервербаунд и игнорируем. Завершается при обрыве/ошибке.
///
/// NEEDS LIVE VERIFICATION: id KeepAlive фазы Play — в [`ids_1_21`]; удержание реального клиента в мире
/// (возможно, нужна синхронизация позиции) проверяется только живым клиентом.
pub async fn capture_hold<S>(io: &mut PacketIo<S>) -> io::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut keepalive = interval(Duration::from_secs(10));
    keepalive.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut next_id: i64 = 1;
    loop {
        tokio::select! {
            _ = keepalive.tick() => {
                let mut body = Vec::new();
                write_i64(&mut body, next_id);
                io.write_packet(ids_1_21::PLAY_KEEP_ALIVE_CB, &body).await?;
                next_id = next_id.wrapping_add(1);
            }
            packet = io.read_packet() => {
                let (_id, _body) = packet?;
                // Движение, сервербаунд KeepAlive и прочее в лимбо нам не нужны — читаем и игнорируем.
            }
        }
    }
}

/// Разбивает `"host:port"` на `(host, port)`. При отсутствии/битом порте порт = 25565 (для полей
/// Handshake, которые сервер в Status обычно не валидирует).
fn split_host_port(addr: &str) -> (String, u16) {
    if let Ok(sa) = addr.parse::<SocketAddr>() {
        return (sa.ip().to_string(), sa.port());
    }
    match addr.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().unwrap_or(25565)),
        None => (addr.to_string(), 25565),
    }
}

/// Извлекает `version.protocol` из статус-JSON без serde: находит объект `"version"`, затем в нём
/// число после `"protocol"`.
pub fn extract_protocol(json: &str) -> Option<i64> {
    // Ограничиваемся областью после ключа "version", чтобы не поймать "protocol" из другого места.
    let version_at = json.find("\"version\"")?;
    json_number_after(&json[version_at..], "protocol")
}

/// Находит `"key"` в `json`, пропускает `:` и пробелы и парсит целое (с опциональным знаком).
fn json_number_after(json: &str, key: &str) -> Option<i64> {
    let needle = format!("\"{key}\"");
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let digits: String = after
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    digits.parse::<i64>().ok()
}

fn proto_err(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- извлечение протокола из статус-JSON ----

    #[test]
    fn extract_protocol_standard() {
        let j = r#"{"version":{"name":"1.21.11","protocol":772},"players":{"max":20,"online":0}}"#;
        assert_eq!(extract_protocol(j), Some(772));
    }

    #[test]
    fn extract_protocol_whitespace_and_order() {
        let j = r#"{ "version" : { "protocol" :  765 , "name":"1.20.4" } }"#;
        assert_eq!(extract_protocol(j), Some(765));
    }

    #[test]
    fn extract_protocol_ignores_protocol_outside_version() {
        // "protocol" в другом месте не должен сбить — область ограничена объектом version.
        let j = r#"{"description":{"protocol":"fake"},"version":{"name":"x","protocol":47}}"#;
        assert_eq!(extract_protocol(j), Some(47));
    }

    #[test]
    fn extract_protocol_missing_is_none() {
        assert_eq!(extract_protocol(r#"{"players":{"max":20}}"#), None);
        assert_eq!(extract_protocol(r#"{"version":{"name":"x"}}"#), None);
    }

    #[test]
    fn json_number_after_negative() {
        assert_eq!(json_number_after(r#""a":-5,"b":1"#, "a"), Some(-5));
    }

    // ---- нагрузка кадра: сборка/разбор ----

    #[test]
    fn frame_payload_round_trip() {
        let p = frame_payload(0x29, &[1, 2, 3]);
        // VarInt(0x29)=0x29, затем тело.
        assert_eq!(p, vec![0x29, 1, 2, 3]);
        let (id, body) = split_payload(&p).unwrap();
        assert_eq!(id, 0x29);
        assert_eq!(body, &[1, 2, 3]);
    }

    #[test]
    fn frame_payload_multibyte_varint_id() {
        // id с двухбайтовым VarInt (например 300 -> 0xAC,0x02).
        let p = frame_payload(300, &[9, 9]);
        let (id, body) = split_payload(&p).unwrap();
        assert_eq!(id, 300);
        assert_eq!(body, &[9, 9]);
    }

    #[test]
    fn split_payload_empty_is_err() {
        assert!(split_payload(&[]).is_err());
    }

    #[test]
    fn split_login_play_takes_last() {
        let cap = CapturedLogin {
            protocol: 772,
            compression_threshold: None,
            clientbound_frames: vec![
                frame_payload(0x0E, b"knownpacks"),
                frame_payload(0x07, b"registry"),
                frame_payload(0x2B, b"loginplay"),
            ],
        };
        let (config, play) = cap.split_login_play().unwrap();
        assert_eq!(config.len(), 2);
        let (pid, pbody) = split_payload(play).unwrap();
        assert_eq!(pid, 0x2B);
        assert_eq!(pbody, b"loginplay");
    }

    #[test]
    fn split_login_play_empty_is_none() {
        let cap = CapturedLogin {
            protocol: 0,
            compression_threshold: None,
            clientbound_frames: vec![],
        };
        assert!(cap.split_login_play().is_none());
    }

    // ---- re-framing: захват кадров бэкенда и переигрывание клиенту ----

    /// Набор тестовых кадров (id, body) разной формы, включая большой сжимаемый.
    fn sample_frames() -> Vec<(i32, Vec<u8>)> {
        vec![
            (0x0E, b"known-packs-payload".to_vec()),
            (0x07, vec![0xABu8; 4096]), // большой -> сожмётся при включённом сжатии
            (0x03, Vec::new()),         // пустое тело (FinishConfiguration)
            (0x2B, b"login-play-body".to_vec()),
        ]
    }

    /// Прогоняет кадры: бэкенд пишет -> мы захватываем payload-ы -> сервер переигрывает -> клиент читает.
    /// `backend_thr`/`client_thr` — независимые пороги сжатия на двух «ногах».
    async fn reframe_round_trip(backend_thr: Option<usize>, client_thr: Option<usize>) {
        let frames = sample_frames();

        // Нога 1: «бэкенд -> захват».
        let (ba, bb) = tokio::io::duplex(1 << 20);
        let mut backend = PacketIo::new(ba, DEFAULT_MAX_PACKET);
        let mut capture = PacketIo::new(bb, DEFAULT_MAX_PACKET);
        backend.set_compression(backend_thr);
        capture.set_compression(backend_thr);

        // Нога 2: «сервер (переигрывание) -> клиент».
        let (sa, sb) = tokio::io::duplex(1 << 20);
        let mut server = PacketIo::new(sa, DEFAULT_MAX_PACKET);
        let mut client = PacketIo::new(sb, DEFAULT_MAX_PACKET);
        server.set_compression(client_thr);
        client.set_compression(client_thr);

        // Пер-пакетно, чтобы не переполнить буфер duplex: write -> capture -> replay -> read.
        for (id, body) in &frames {
            backend.write_packet(*id, body).await.unwrap();
            let (cap_id, cap_body) = capture.read_packet().await.unwrap();
            assert_eq!(cap_id, *id);
            let payload = frame_payload(cap_id, &cap_body);

            // Переигрывание одним кадром через replay_frames.
            replay_frames(&mut server, std::slice::from_ref(&payload))
                .await
                .unwrap();
            let (got_id, got_body) = client.read_packet().await.unwrap();
            assert_eq!(got_id, *id, "id после переигрывания");
            assert_eq!(&got_body, body, "тело после переигрывания");
        }
    }

    #[tokio::test]
    async fn reframe_no_compression_either_leg() {
        reframe_round_trip(None, None).await;
    }

    #[tokio::test]
    async fn reframe_backend_compressed_client_plain() {
        // Бэкенд сжимал, клиент — нет: переигрывание должно дать исходные байты (кадры хранятся разжатыми).
        reframe_round_trip(Some(256), None).await;
    }

    #[tokio::test]
    async fn reframe_backend_plain_client_compressed() {
        reframe_round_trip(None, Some(256)).await;
    }

    #[tokio::test]
    async fn reframe_both_compressed_different_thresholds() {
        reframe_round_trip(Some(128), Some(512)).await;
    }

    // ---- probe_protocol против локального игрушечного Status-сервера (Status не версионируется) ----

    #[tokio::test]
    async fn probe_protocol_reads_backend_version() {
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        // Игрушечный бэкенд: Handshake(next=1) -> StatusRequest -> StatusResponse(JSON с protocol=772).
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut io = PacketIo::new(stream, DEFAULT_MAX_PACKET);
            let (hid, hbody) = io.read_packet().await.unwrap();
            assert_eq!(hid, handshake::Handshake::ID);
            let hs = handshake::Handshake::decode(&hbody).unwrap();
            assert_eq!(hs.next_state, 1, "probe должен запросить Status");
            let (sid, _sbody) = io.read_packet().await.unwrap();
            assert_eq!(sid, status::StatusRequest::ID);
            let json = r#"{"version":{"name":"Leaf 1.21.11","protocol":772},"players":{"max":20,"online":0,"sample":[]},"description":{"text":"x"}}"#;
            io.write_packet(
                status::STATUS_RESPONSE_ID,
                &status::encode_status_response(json),
            )
            .await
            .unwrap();
        });

        let protocol = probe_protocol(&addr.to_string()).await.unwrap();
        assert_eq!(protocol, 772);
    }

    #[test]
    fn split_host_port_variants() {
        assert_eq!(
            split_host_port("127.0.0.1:25599"),
            ("127.0.0.1".to_string(), 25599)
        );
        assert_eq!(
            split_host_port("example.com:25565"),
            ("example.com".to_string(), 25565)
        );
        assert_eq!(split_host_port("hostonly"), ("hostonly".to_string(), 25565));
    }
}
