//! Интеграционные тесты шлюза: сырой TCP-клиент к локальному слушателю.
//!
//! Проверяется только то, что можно подтвердить без живого Minecraft-клиента: round-trip Status,
//! offline-Login с эталонным UUID и ворота по версии протокола. Полный вход в Play/лимбо здесь НЕ
//! проверяется (требует настоящего клиента) — см. доку крейта.

use systematic_gateway::{Gateway, GatewayConfig};
use systematic_mc_protocol::frame::{PacketIo, DEFAULT_MAX_PACKET};
use systematic_mc_protocol::types::{write_i64, write_string, write_u16, write_uuid, ReadBuf};
use systematic_mc_protocol::varint::write_varint;
use tokio::net::{TcpListener, TcpStream};

/// Offline-UUID игрока Notch (version-3 от `OfflinePlayer:Notch`).
const NOTCH_UUID: u128 = 0xb50a_d385_829d_3141_a216_7e7d_7539_ba7f;

fn handshake_body(protocol: i32, next_state: i32) -> Vec<u8> {
    let mut b = Vec::new();
    write_varint(&mut b, protocol);
    write_string(&mut b, "127.0.0.1");
    write_u16(&mut b, 25565);
    write_varint(&mut b, next_state);
    b
}

fn login_start_body(name: &str) -> Vec<u8> {
    let mut b = Vec::new();
    write_string(&mut b, name);
    write_uuid(&mut b, 0); // клиент шлёт свой UUID; offline-шлюз его игнорирует и считает свой
    b
}

/// Запускает шлюз на 127.0.0.1:0 и подключает к нему сырой TCP-клиент, завёрнутый в PacketIo.
async fn start_and_connect(cfg: GatewayConfig) -> PacketIo<TcpStream> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let gateway = Gateway::new(cfg);
    tokio::spawn(gateway.serve(listener));

    let stream = TcpStream::connect(addr).await.unwrap();
    PacketIo::new(stream, DEFAULT_MAX_PACKET)
}

#[tokio::test]
async fn status_round_trip() {
    let cfg = GatewayConfig {
        motd: "Systematic Лобби".to_string(),
        max_players: 77,
        ..Default::default()
    };
    let mut io = start_and_connect(cfg).await;

    // Handshake(next=1) + StatusRequest.
    io.write_packet(0x00, &handshake_body(765, 1))
        .await
        .unwrap();
    io.write_packet(0x00, &[]).await.unwrap();

    // StatusResponse: JSON со статусом.
    let (id, body) = io.read_packet().await.unwrap();
    assert_eq!(id, 0x00, "StatusResponse id");
    let mut r = ReadBuf::new(&body);
    let json = r.read_string().unwrap();
    assert!(json.contains("Systematic Лобби"), "MOTD в JSON: {json}");
    assert!(
        json.contains("\"protocol\":765"),
        "protocol:765 в JSON: {json}"
    );
    assert!(json.contains("\"max\":77"), "max players в JSON: {json}");

    // PingRequest(0x1234) -> PongResponse эхо.
    let mut ping = Vec::new();
    write_i64(&mut ping, 0x1234);
    io.write_packet(0x01, &ping).await.unwrap();
    let (id, body) = io.read_packet().await.unwrap();
    assert_eq!(id, 0x01, "PongResponse id");
    let mut r = ReadBuf::new(&body);
    assert_eq!(r.read_i64().unwrap(), 0x1234, "pong эхо");
}

#[tokio::test]
async fn login_offline_assigns_known_uuid() {
    // compression_threshold = None (по умолчанию) — LoginSuccess приходит без SetCompression.
    let mut io = start_and_connect(GatewayConfig::default()).await;

    io.write_packet(0x00, &handshake_body(765, 2))
        .await
        .unwrap();
    io.write_packet(0x00, &login_start_body("Notch"))
        .await
        .unwrap();

    let (uuid, name) = read_until_login_success(&mut io).await;
    assert_eq!(uuid, NOTCH_UUID, "offline UUID игрока Notch");
    assert_eq!(name, "Notch");
}

#[tokio::test]
async fn login_offline_with_compression() {
    // Низкий порог: LoginSuccess >= порога -> сервер шлёт SetCompression и затем сжатый кадр.
    let cfg = GatewayConfig {
        compression_threshold: Some(16),
        ..Default::default()
    };
    let mut io = start_and_connect(cfg).await;

    io.write_packet(0x00, &handshake_body(765, 2))
        .await
        .unwrap();
    io.write_packet(0x00, &login_start_body("Notch"))
        .await
        .unwrap();

    let (uuid, name) = read_until_login_success(&mut io).await;
    assert_eq!(uuid, NOTCH_UUID);
    assert_eq!(name, "Notch");
}

#[tokio::test]
async fn version_gate_rejects_wrong_protocol() {
    let mut io = start_and_connect(GatewayConfig::default()).await;

    // Протокол 764 (1.20.2) при next_state=2 — шлюз обязан прислать login Disconnect и закрыть.
    io.write_packet(0x00, &handshake_body(764, 2))
        .await
        .unwrap();

    let (id, body) = io.read_packet().await.unwrap();
    assert_eq!(id, 0x00, "login Disconnect id");
    let mut r = ReadBuf::new(&body);
    let reason = r.read_string().unwrap();
    assert!(!reason.is_empty(), "причина кика не пустая: {reason}");
}

/// Читает кадры login-фазы до LoginSuccess, прозрачно обрабатывая опциональный SetCompression.
async fn read_until_login_success(io: &mut PacketIo<TcpStream>) -> (u128, String) {
    loop {
        let (id, body) = io.read_packet().await.unwrap();
        match id {
            0x03 => {
                // SetCompression: включаем сжатие на клиентской стороне, чтобы прочитать LoginSuccess.
                let mut r = ReadBuf::new(&body);
                let threshold = r.read_varint().unwrap();
                io.set_compression(Some(threshold as usize));
            }
            0x02 => {
                // LoginSuccess: uuid + name + свойства.
                let mut r = ReadBuf::new(&body);
                let uuid = r.read_uuid().unwrap();
                let name = r.read_string().unwrap();
                return (uuid, name);
            }
            other => panic!("неожиданный пакет login-фазы: id={other:#x}"),
        }
    }
}
