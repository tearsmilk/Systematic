//! Обработчик одного соединения: конечный автомат протокола 765 поверх [`PacketIo`].
//!
//! Путь: Handshake → (Status | Login → Configuration → Play/лимбо). Все байты от клиента недоверенные:
//! чтение кадра возвращает [`std::io::Result`], декодирование тел — `Option`; на любом битом вводе
//! соединение корректно закрывается ([`ConnError`]), без паник.

use std::sync::{Arc, Once};
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::time::{interval, MissedTickBehavior};

use systematic_mc_protocol::frame::{PacketIo, DEFAULT_MAX_PACKET};
use systematic_mc_protocol::packets::{
    configuration, handshake, login, play, status, PROTOCOL_VERSION, VERSION_NAME,
};

use crate::capture::{self, CaptureCache};
use crate::md5::{format_uuid, offline_uuid};
use crate::registry::registry_codec;
use crate::{GatewayConfig, SessionsHandle};
use systematic_mc_protocol::types::ReadBuf;
use systematic_transfer::{parse_command, ServerDirectory, TransferDecision};

/// Serverbound Play packet ids (protocol 765) the limbo loop reacts to.
const CHAT_COMMAND_ID: i32 = 0x04;
const CHAT_MESSAGE_ID: i32 = 0x05;

/// Предупреждение об online-mode печатаем один раз на процесс, а не на каждое соединение.
static ONLINE_MODE_WARNING: Once = Once::new();

/// Ошибка обработки соединения. Наружу не публикуется — только логируется в accept-лупе.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ConnError {
    #[error("ошибка ввода-вывода: {0}")]
    Io(#[from] std::io::Error),
    #[error("протокол: {0}")]
    Protocol(&'static str),
}

/// Точка входа одного подключения.
pub(crate) async fn handle_connection(
    stream: TcpStream,
    cfg: Arc<GatewayConfig>,
    sessions: SessionsHandle,
    directory: Arc<dyn ServerDirectory>,
    capture: CaptureCache,
) -> Result<(), ConnError> {
    // Низкая задержка для мелких пакетов (ping/keepalive).
    let _ = stream.set_nodelay(true);
    let mut io = PacketIo::new(stream, DEFAULT_MAX_PACKET);

    let (id, body) = io.read_packet().await?;
    if id != handshake::Handshake::ID {
        return Err(ConnError::Protocol("ожидался Handshake (0x00)"));
    }
    let hs = handshake::Handshake::decode(&body).ok_or(ConnError::Protocol("битый Handshake"))?;

    match hs.next_state {
        1 => handle_status(&mut io, &cfg, &sessions).await,
        2 => handle_login(&mut io, &cfg, &sessions, hs.protocol, directory, &capture).await,
        n => {
            tracing::debug!(next_state = n, "неизвестный next_state в Handshake");
            Ok(())
        }
    }
}

/// Фаза Status: пинг из списка серверов.
async fn handle_status(
    io: &mut PacketIo<TcpStream>,
    cfg: &GatewayConfig,
    sessions: &SessionsHandle,
) -> Result<(), ConnError> {
    let (id, _body) = io.read_packet().await?;
    if id != status::StatusRequest::ID {
        return Err(ConnError::Protocol("ожидался StatusRequest"));
    }

    let online = sessions.list().len() as i32;
    let json = status::status_json(
        VERSION_NAME,
        PROTOCOL_VERSION,
        cfg.max_players,
        online,
        &cfg.motd,
    );
    io.write_packet(
        status::STATUS_RESPONSE_ID,
        &status::encode_status_response(&json),
    )
    .await?;

    let (id, body) = io.read_packet().await?;
    if id != status::PingRequest::ID {
        return Err(ConnError::Protocol("ожидался PingRequest"));
    }
    let ping =
        status::PingRequest::decode(&body).ok_or(ConnError::Protocol("битый PingRequest"))?;
    io.write_packet(
        status::PONG_RESPONSE_ID,
        &status::encode_pong_response(ping.payload),
    )
    .await?;
    Ok(())
}

/// Фаза Login (offline-mode). Если включён capture-limbo — пытаемся переиграть захваченный у бэкенда
/// логин; иначе (или при неудаче захвата) — встроенное лимбо 765 с воротами по версии.
async fn handle_login(
    io: &mut PacketIo<TcpStream>,
    cfg: &GatewayConfig,
    sessions: &SessionsHandle,
    protocol: i32,
    directory: Arc<dyn ServerDirectory>,
    capture: &CaptureCache,
) -> Result<(), ConnError> {
    // Capture-limbo: ворота по версии НЕ применяем заранее — читаем LoginStart и сверяем протокол с
    // захваченным у бэкенда. При любой неудаче откатываемся на встроенный путь.
    if let Some(backend) = cfg.capture_backend {
        let (id, body) = io.read_packet().await?;
        if id != login::LoginStart::ID {
            return Err(ConnError::Protocol("ожидался LoginStart"));
        }
        let start =
            login::LoginStart::decode(&body).ok_or(ConnError::Protocol("битый LoginStart"))?;

        match capture.get_or_capture(backend, &start.name).await {
            Ok(cap) if cap.protocol == protocol => {
                return handle_login_capture(io, cfg, sessions, &start, &cap).await;
            }
            Ok(cap) => {
                tracing::debug!(
                    client = protocol,
                    backend = cap.protocol,
                    "capture-limbo: протокол клиента не совпадает с бэкендом; откат на встроенное лимбо"
                );
            }
            Err(err) => {
                tracing::warn!(error = %err, "capture-limbo: захват не удался; откат на встроенное лимбо 765");
            }
        }
        // Откат: встроенное лимбо 765 с уже прочитанным LoginStart.
        return builtin_limbo(io, cfg, sessions, start, protocol, directory).await;
    }

    // --- Путь по умолчанию: встроенное лимбо 765 с воротами по версии. ---
    if protocol != PROTOCOL_VERSION {
        let reason = text_component_json("Нужен Minecraft 1.20.4 (протокол 765)");
        io.write_packet(login::DISCONNECT_ID, &login::encode_disconnect(&reason))
            .await?;
        tracing::debug!(protocol, "отклонён вход: неподдерживаемая версия протокола");
        return Ok(());
    }

    let (id, body) = io.read_packet().await?;
    if id != login::LoginStart::ID {
        return Err(ConnError::Protocol("ожидался LoginStart"));
    }
    let start = login::LoginStart::decode(&body).ok_or(ConnError::Protocol("битый LoginStart"))?;
    builtin_limbo(io, cfg, sessions, start, protocol, directory).await
}

/// Общий префикс offline-логина: предупреждение online-mode, (опц.) SetCompression, LoginSuccess, приём
/// LoginAcknowledged. Возвращает `(uuid, uuid_str)`.
async fn do_offline_login(
    io: &mut PacketIo<TcpStream>,
    cfg: &GatewayConfig,
    start: &login::LoginStart,
) -> Result<(u128, String), ConnError> {
    if cfg.online_mode {
        // ЧЕСТНО: полноценная онлайн-аутентификация (шифрование + sessionserver Mojang) не реализована.
        // Не подделываем аутентификацию — явно продолжаем в offline-mode и предупреждаем об этом.
        ONLINE_MODE_WARNING.call_once(|| {
            tracing::warn!(
                "online-mode включён в конфиге, но онлайн-аутентификация (шифрование + Mojang \
                 sessionserver) ещё НЕ реализована; продолжаем в offline-mode"
            );
        });
    }

    let uuid = offline_uuid(&start.name);
    let uuid_str = format_uuid(uuid);

    if let Some(threshold) = cfg.compression_threshold {
        io.write_packet(
            login::SET_COMPRESSION_ID,
            &login::encode_set_compression(threshold as i32),
        )
        .await?;
        io.set_compression(Some(threshold));
    }

    io.write_packet(
        login::LOGIN_SUCCESS_ID,
        &login::encode_login_success(uuid, &start.name, &[]),
    )
    .await?;

    let (id, _body) = io.read_packet().await?;
    if id != login::LoginAcknowledged::ID {
        return Err(ConnError::Protocol("ожидался LoginAcknowledged"));
    }
    Ok((uuid, uuid_str))
}

/// Встроенное лимбо 765: offline-login + вручную собранная фаза Configuration + Play-лимбо.
async fn builtin_limbo(
    io: &mut PacketIo<TcpStream>,
    cfg: &GatewayConfig,
    sessions: &SessionsHandle,
    start: login::LoginStart,
    protocol: i32,
    directory: Arc<dyn ServerDirectory>,
) -> Result<(), ConnError> {
    let (_uuid, uuid_str) = do_offline_login(io, cfg, &start).await?;
    configure(io).await?;
    enter_limbo(
        io,
        cfg,
        sessions,
        &start.name,
        &uuid_str,
        protocol,
        directory,
    )
    .await
}

/// Capture-лимбо: offline-login, затем переигрывание захваченных у бэкенда кадров (Configuration +
/// LoginPlay) и цикл удержания (keepalive).
///
/// NEEDS LIVE VERIFICATION: сервербаунд-флоу фазы Configuration со стороны КЛИЕНТА (мы дренируем его
/// пакеты до FinishConfigurationAck, id которого версионно-зависим — см. [`capture::ids_1_21`]), а также
/// то, что реальный клиент войдёт в мир по переигранным кадрам.
async fn handle_login_capture(
    io: &mut PacketIo<TcpStream>,
    cfg: &GatewayConfig,
    sessions: &SessionsHandle,
    start: &login::LoginStart,
    cap: &capture::CapturedLogin,
) -> Result<(), ConnError> {
    let (_uuid, uuid_str) = do_offline_login(io, cfg, start).await?;

    let Some((config_frames, play_frame)) = cap.split_login_play() else {
        return Err(ConnError::Protocol("пустой захват логина (нет кадров)"));
    };

    // Переигрываем все клиентбаунд-кадры фазы Configuration (KnownPacks, RegistryData, FinishConfiguration
    // и т. п.) — клиент ответит своими сервербаунд-пакетами, которые мы дренируем ниже.
    capture::replay_frames(io, config_frames).await?;

    // Дренируем сервербаунд клиента фазы Configuration (ClientInformation, brand, эхо KnownPacks,
    // KeepAlive) до AcknowledgeFinishConfiguration.
    loop {
        let (id, _body) = io.read_packet().await?;
        if id == capture::ids_1_21::CONFIG_FINISH_ACK_SB {
            break;
        }
        tracing::trace!(
            packet_id = id,
            "capture-limbo: configuration, пропускаем сервербаунд клиента"
        );
    }

    // Переигрываем LoginPlay и входим в удержание.
    let play_vec = play_frame.to_vec();
    capture::replay_frames(io, std::slice::from_ref(&play_vec)).await?;

    tracing::info!(
        player = start.name,
        uuid = uuid_str,
        protocol = cap.protocol,
        "игрок вошёл в capture-лимбо"
    );
    sessions.add(&start.name, &uuid_str);
    let result = capture::capture_hold(io).await.map_err(ConnError::Io);
    sessions.remove(&uuid_str);
    tracing::info!(
        player = start.name,
        uuid = uuid_str,
        "игрок покинул capture-лимбо"
    );
    result
}

/// Фаза Configuration: отдаём реестры и ждём подтверждения входа в Play.
async fn configure(io: &mut PacketIo<TcpStream>) -> Result<(), ConnError> {
    io.write_packet(
        configuration::REGISTRY_DATA_ID,
        &configuration::encode_registry_data(&registry_codec()),
    )
    .await?;
    io.write_packet(
        configuration::FINISH_CONFIGURATION_ID,
        &configuration::encode_finish_configuration(),
    )
    .await?;

    // Клиент может прислать ClientInformation (0x00) / PluginMessage (0x01) / KeepAlive (0x03) до того,
    // как подтвердит FinishConfigurationAck (0x02) — толерантно пропускаем всё до него.
    loop {
        let (id, _body) = io.read_packet().await?;
        if id == configuration::FinishConfigurationAck::ID {
            return Ok(());
        }
        tracing::trace!(
            packet_id = id,
            "configuration: пропускаем сервербаунд-пакет"
        );
    }
}

/// Фаза Play: лимбо — пустой мир, игрок заморожен, периодический KeepAlive-удержание.
async fn enter_limbo(
    io: &mut PacketIo<TcpStream>,
    cfg: &GatewayConfig,
    sessions: &SessionsHandle,
    name: &str,
    uuid_str: &str,
    protocol: i32,
    directory: Arc<dyn ServerDirectory>,
) -> Result<(), ConnError> {
    // Выбор режима: spectator (game_mode 3). В пустом мире без чанков обычный игрок падал бы в бездну
    // и получал урон/движение; спектатор не подвержен гравитации и столкновениям — игрок эффективно
    // «заморожен» в точке спавна. is_flat=true, чанки НЕ отправляем (пустой мир = лимбо).
    let login_play = play::LoginPlay {
        entity_id: 1,
        is_hardcore: false,
        dimension_names: vec!["minecraft:overworld".to_string()],
        max_players: cfg.max_players,
        view_distance: 10,
        simulation_distance: 10,
        reduced_debug_info: false,
        enable_respawn_screen: true,
        do_limited_crafting: false,
        dimension_type: "minecraft:overworld".to_string(),
        dimension_name: "minecraft:overworld".to_string(),
        hashed_seed: 0,
        game_mode: 3,
        previous_game_mode: -1,
        is_debug: false,
        is_flat: true,
        portal_cooldown: 0,
    };
    io.write_packet(play::LOGIN_PLAY_ID, &login_play.encode())
        .await?;

    // Точка спавна (0, 64, 0); flags=0 (абсолютные координаты), teleport_id=1.
    io.write_packet(
        play::SYNC_PLAYER_POSITION_ID,
        &play::encode_sync_player_position(0.0, 64.0, 0.0, 0.0, 0.0, 0x00, 1),
    )
    .await?;

    // Приветствие в системный чат.
    io.write_packet(
        play::SYSTEM_CHAT_ID,
        &play::encode_system_chat("Вы в Systematic — выбор сервера появится здесь", false),
    )
    .await?;

    tracing::info!(player = name, uuid = uuid_str, "игрок вошёл в лимбо");
    sessions.add(name, uuid_str);

    // Удержание в лимбо: регистрацию снимаем при любом исходе цикла (ошибка/обрыв).
    let result = limbo_hold(io, protocol, directory.as_ref()).await;
    sessions.remove(uuid_str);
    tracing::info!(player = name, uuid = uuid_str, "игрок покинул лимбо");
    result
}

/// Цикл удержания: раз в ~10с шлём KeepAlive со свежим id и читаем сервербаунд-пакеты (валидируем
/// KeepAlive, остальное читаем-и-игнорируем). Завершается при обрыве/ошибке чтения.
async fn limbo_hold(
    io: &mut PacketIo<TcpStream>,
    protocol: i32,
    directory: &dyn ServerDirectory,
) -> Result<(), ConnError> {
    let mut keepalive = interval(Duration::from_secs(10));
    keepalive.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut next_id: i64 = 1;

    loop {
        tokio::select! {
            _ = keepalive.tick() => {
                io.write_packet(play::KEEP_ALIVE_ID, &play::encode_keep_alive(next_id)).await?;
                next_id = next_id.wrapping_add(1);
            }
            packet = io.read_packet() => {
                let (id, body) = packet?;
                if id == play::ServerboundKeepAlive::ID {
                    if play::ServerboundKeepAlive::decode(&body).is_none() {
                        return Err(ConnError::Protocol("битый serverbound KeepAlive"));
                    }
                } else if id == CHAT_COMMAND_ID || id == CHAT_MESSAGE_ID {
                    // Обе формы начинаются со строки: команда (0x04, без слэша) или сообщение (0x05).
                    if let Some(text) = ReadBuf::new(&body).read_string() {
                        handle_transfer_command(io, &text, protocol, directory).await?;
                    }
                } else {
                    // Движение и прочее нам в лимбо не нужно — читаем и игнорируем.
                    let _ignored = play::RawServerbound::read_and_ignore(id, &body);
                }
            }
        }
    }
}

/// Reacts to a /server or /vp connect command typed in limbo: resolve the target and reply with the decision.
/// The actual seamless backend switch (connect + login-replay + pump) is implemented at the data-plane layer and
/// needs a live backend/client; here we parse, decide and inform the player.
async fn handle_transfer_command(
    io: &mut PacketIo<TcpStream>,
    text: &str,
    protocol: i32,
    directory: &dyn ServerDirectory,
) -> Result<(), ConnError> {
    let Some(target) = parse_command(text) else {
        return Ok(());
    };
    let msg = match directory.resolve(&target, protocol) {
        TransferDecision::Proceed { server, virtual_port } => format!(
            "Переход на {server} (VP{virtual_port}) разрешён. Бесшовный переход включится с реальным бэкендом."
        ),
        TransferDecision::Reject { reason } => reason,
    };
    io.write_packet(play::SYSTEM_CHAT_ID, &play::encode_system_chat(&msg, false))
        .await?;
    Ok(())
}

/// Текстовый компонент как JSON-строка (для login Disconnect). Для фазы Login причина — именно JSON,
/// а не сетевой NBT.
fn text_component_json(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            c => escaped.push(c),
        }
    }
    format!("{{\"text\":\"{escaped}\"}}")
}
