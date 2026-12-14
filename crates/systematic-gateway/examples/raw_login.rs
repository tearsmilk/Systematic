// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Сырой диагностический логин к бэкенду: печатает КАЖДЫЙ клиентбаунд-пакет (id, длину, и первые байты
//! тела) фаз Login и Configuration, чтобы прочитать реальные packet-id версии. На чтениях стоит таймаут,
//! чтобы не висеть, когда сервер ждёт наш ответ. Опционально шлёт ClientInformation.
//!
//! Запуск: `cargo run -p systematic-gateway --example raw_login -- 127.0.0.1:25599 774`

use std::time::Duration;

use systematic_mc_protocol::frame::{PacketIo, DEFAULT_MAX_PACKET};
use systematic_mc_protocol::packets::handshake;
use systematic_mc_protocol::types::{write_string, write_u16, write_uuid};
use systematic_mc_protocol::varint::write_varint;
use tokio::net::TcpStream;
use tokio::time::timeout;

#[tokio::main]
async fn main() {
    let addr = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "127.0.0.1:25599".into());
    let protocol: i32 = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(774);

    let stream = TcpStream::connect(&addr).await.unwrap();
    let _ = stream.set_nodelay(true);
    let mut io = PacketIo::new(stream, DEFAULT_MAX_PACKET);

    // Handshake(next=2 Login).
    let (host, port) = split(&addr);
    let mut hs = Vec::new();
    write_varint(&mut hs, protocol);
    write_string(&mut hs, &host);
    write_u16(&mut hs, port);
    write_varint(&mut hs, 2);
    io.write_packet(handshake::Handshake::ID, &hs)
        .await
        .unwrap();

    // LoginStart: name + offline uuid (uuid v3 "OfflinePlayer:Probe").
    let uuid = offline_uuid("Probe");
    let mut ls = Vec::new();
    write_string(&mut ls, "Probe");
    write_uuid(&mut ls, uuid);
    io.write_packet(0x00, &ls).await.unwrap();

    println!("=== LOGIN (clientbound) ===");
    loop {
        let (id, body) = match read_to(&mut io, 8).await {
            Some(x) => x,
            None => {
                println!("(login: таймаут/обрыв чтения)");
                return;
            }
        };
        println!("login id=0x{id:02x} len={} {}", body.len(), peek(&body));
        match id {
            0x03 => {
                // SetCompression
                let t = read_varint_body(&body);
                println!("  -> SetCompression threshold={t}");
                io.set_compression(if t >= 0 { Some(t as usize) } else { None });
            }
            0x02 => {
                // LoginSuccess -> шлём LoginAcknowledged (0x03) и выходим в Configuration.
                io.write_packet(0x03, &[]).await.unwrap();
                println!("  -> отправили LoginAcknowledged(0x03)");
                break;
            }
            0x00 => {
                println!("  -> Login Disconnect: {}", String::from_utf8_lossy(&body));
                return;
            }
            0x04 => {
                // LoginPluginRequest: ответ "не поддержано".
                let mid = read_varint_body(&body);
                let mut resp = Vec::new();
                write_varint(&mut resp, mid);
                resp.push(0);
                io.write_packet(0x02, &resp).await.unwrap();
            }
            _ => {}
        }
    }

    // Отправляем ClientInformation (0x00) с полем particle_status (1.21.2+).
    let send_ci = std::env::var("NO_CI").is_err();
    if send_ci {
        let mut ci = Vec::new();
        write_string(&mut ci, "en_us");
        ci.push(10); // view distance
        write_varint(&mut ci, 0); // chat mode
        ci.push(1); // chat colors
        ci.push(0x7f); // skin parts
        write_varint(&mut ci, 1); // main hand
        ci.push(0); // text filtering
        ci.push(1); // server listings
        write_varint(&mut ci, 0); // particle_status (1.21.2+)
        io.write_packet(0x00, &ci).await.unwrap();
        println!("=== отправили ClientInformation(0x00) с particle_status ===");
    }

    println!("=== CONFIGURATION (clientbound) ===");
    loop {
        let (id, body) = match read_to(&mut io, 8).await {
            Some(x) => x,
            None => {
                println!("(config: таймаут/обрыв — сервер, видимо, ждёт наш ответ)");
                return;
            }
        };
        println!("config id=0x{id:02x} len={} {}", body.len(), peek(&body));
        if body.len() < 300 && looks_like_text(&body) {
            println!("    текст: {}", String::from_utf8_lossy(&body));
        }
        // Отвечаем, чтобы продвинуть фазу: эхо KnownPacks (пробуем сервербаунд 0x07).
        if id == 0x0e {
            io.write_packet(0x07, &body).await.unwrap();
            println!("    -> эхо ServerboundKnownPacks(0x07)");
        }
        // FinishConfiguration (пустое тело, id 0x03) -> шлём ack и идём в Play.
        if id == 0x03 && body.is_empty() {
            io.write_packet(0x03, &[]).await.unwrap();
            println!("    -> FinishConfigurationAck(0x03), входим в Play");
            break;
        }
    }

    println!("=== PLAY (clientbound) — читаем ~20с, ищем LoginPlay и KeepAlive ===");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            println!("(play: 20с истекло)");
            break;
        }
        match timeout(left, io.read_packet()).await {
            Ok(Ok((id, body))) => {
                println!("play id=0x{id:02x} len={} {}", body.len(), peek(&body));
            }
            _ => {
                println!("(play: таймаут/обрыв)");
                break;
            }
        }
    }
}

async fn read_to(io: &mut PacketIo<TcpStream>, secs: u64) -> Option<(i32, Vec<u8>)> {
    match timeout(Duration::from_secs(secs), io.read_packet()).await {
        Ok(Ok(p)) => Some(p),
        _ => None,
    }
}

fn peek(b: &[u8]) -> String {
    let n = b.len().min(16);
    let hex: Vec<String> = b[..n].iter().map(|x| format!("{x:02x}")).collect();
    format!("[{}{}]", hex.join(" "), if b.len() > n { " …" } else { "" })
}

fn looks_like_text(b: &[u8]) -> bool {
    !b.is_empty() && b.iter().filter(|&&c| c == 0).count() < b.len() / 2
}

fn read_varint_body(b: &[u8]) -> i32 {
    systematic_mc_protocol::varint::read_varint(b)
        .map(|(v, _)| v)
        .unwrap_or(-1)
}

fn split(addr: &str) -> (String, u16) {
    match addr.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().unwrap_or(25565)),
        None => (addr.to_string(), 25565),
    }
}

fn offline_uuid(name: &str) -> u128 {
    // UUID v3 от "OfflinePlayer:<name>" — используем ту же реализацию, что и gateway.
    systematic_gateway::offline_uuid(name)
}
