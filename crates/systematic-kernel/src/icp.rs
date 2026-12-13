//! The ICP server: Systematic's side of the Internal Core Protocol.
//!
//! It accepts adapter connections on the internal transport (Unix socket or loopback TCP), authenticates each by
//! the per-server token, and keeps the [`VirtualNetwork`] registry live: marks the adapter connected, answers
//! heartbeats, records console output. Game packets and transfer/session messages are accepted and plumbed here
//! but acted on in later stages (the gateway and transfer manager). This is the control plane only.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use systematic_ipc::{read_message, write_message, IcpMessage, MAX_MESSAGE_SIZE, PROTOCOL_VERSION};
use systematic_transport::{Conn, Listener};
use systematic_virtual_network::VirtualNetwork;
use tracing::{info, warn};

/// Accept loop: one task per connection. Runs until the listener errors (Systematic shutdown).
pub async fn serve(listener: Listener, vnet: Arc<Mutex<VirtualNetwork>>, start: Instant) {
    loop {
        match listener.accept().await {
            Ok(conn) => {
                let vnet = vnet.clone();
                tokio::spawn(handle(conn, vnet, start));
            }
            Err(e) => {
                warn!("ICP: приём соединений остановлен: {e}");
                break;
            }
        }
    }
}

fn now_ms(start: Instant) -> u64 {
    start.elapsed().as_millis() as u64
}

async fn handle(mut conn: Conn, vnet: Arc<Mutex<VirtualNetwork>>, start: Instant) {
    let mut server_name: Option<String> = None;
    loop {
        let msg = match read_message(&mut conn, MAX_MESSAGE_SIZE).await {
            Ok(m) => m,
            Err(_) => break,
        };
        match msg {
            IcpMessage::Hello { protocol } => {
                let _ = write_message(
                    &mut conn,
                    &IcpMessage::Hello {
                        protocol: PROTOCOL_VERSION,
                    },
                )
                .await;
                if protocol != PROTOCOL_VERSION {
                    let _ = write_message(
                        &mut conn,
                        &IcpMessage::Error {
                            code: 1,
                            message: format!("несовместимая версия ICP: {protocol} (ожидается {PROTOCOL_VERSION})"),
                        },
                    )
                    .await;
                    break;
                }
            }
            IcpMessage::Register {
                server, token, pid, ..
            } => {
                let authed = vnet.lock().unwrap().authenticate(&server, &token);
                if !authed {
                    let _ = write_message(
                        &mut conn,
                        &IcpMessage::RegisterNack {
                            reason: "неверный токен или имя сервера".into(),
                        },
                    )
                    .await;
                    warn!(server = %server, "ICP: отказ в регистрации (аутентификация не пройдена)");
                    break;
                }
                let vp = {
                    let mut g = vnet.lock().unwrap();
                    g.on_connected(&server, pid, now_ms(start));
                    g.on_heartbeat(&server, now_ms(start));
                    g.virtual_port_of(&server).map(|v| v.get())
                };
                match vp {
                    Some(vp) => {
                        server_name = Some(server.clone());
                        let _ = write_message(
                            &mut conn,
                            &IcpMessage::RegisterAck {
                                virtual_port: vp,
                                session_token: token,
                            },
                        )
                        .await;
                        info!(server = %server, vp, "ICP: адаптер зарегистрирован");
                    }
                    None => {
                        let _ = write_message(
                            &mut conn,
                            &IcpMessage::RegisterNack {
                                reason: "виртуальный порт не назначен".into(),
                            },
                        )
                        .await;
                        break;
                    }
                }
            }
            IcpMessage::Heartbeat { seq } => {
                if let Some(s) = &server_name {
                    vnet.lock().unwrap().on_heartbeat(s, now_ms(start));
                }
                let _ = write_message(&mut conn, &IcpMessage::HeartbeatAck { seq }).await;
            }
            IcpMessage::ConsoleOutput { line } => {
                if let Some(s) = &server_name {
                    info!(server = %s, "{line}");
                }
            }
            IcpMessage::Shutdown => break,
            // Metrics, Command/CommandAck, PlayerSession*, TransferRequest, GamePacket: accepted and plumbed here;
            // acted on by the monitoring/gateway/transfer stages.
            _ => {}
        }
    }
    if let Some(s) = server_name {
        vnet.lock().unwrap().on_disconnected(&s);
        info!(server = %s, "ICP: адаптер отключился");
    }
}
