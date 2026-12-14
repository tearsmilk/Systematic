// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Диагностика capture-лимбо: подключается к бэкенду, узнаёт протокол и захватывает login-последовательность,
//! печатая id и размер каждого кадра. Нужно, чтобы увидеть реальные id фазы Configuration конкретной версии.
//!
//! Запуск: `cargo run -p systematic-gateway --example capture_dump -- 127.0.0.1:25599`

use systematic_gateway::capture::{capture_login, probe_protocol, split_payload};

#[tokio::main]
async fn main() {
    let addr = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "127.0.0.1:25599".to_string());

    match probe_protocol(&addr).await {
        Ok(proto) => println!("protocol = {proto}"),
        Err(e) => {
            eprintln!("probe_protocol упал: {e}");
            std::process::exit(1);
        }
    }
    let proto = probe_protocol(&addr).await.unwrap();

    match capture_login(&addr, proto, "Probe").await {
        Ok(cap) => {
            println!(
                "compression = {:?}, frames = {}",
                cap.compression_threshold,
                cap.clientbound_frames.len()
            );
            for (i, f) in cap.clientbound_frames.iter().enumerate() {
                match split_payload(f) {
                    Ok((id, body)) => {
                        let tag = if i + 1 == cap.clientbound_frames.len() {
                            "  <- последний (должен быть LoginPlay)"
                        } else {
                            ""
                        };
                        println!("frame[{i:02}] id=0x{id:02x} ({id}) len={}{tag}", body.len());
                    }
                    Err(e) => println!("frame[{i:02}] битый: {e}"),
                }
            }
        }
        Err(e) => {
            eprintln!("capture_login упал: {e}");
            std::process::exit(2);
        }
    }
}
