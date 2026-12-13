// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! The **Internal Core Protocol** (ICP): Systematic's control-plane message set and its wire framing.
//!
//! # Две плоскости
//!
//! ICP is the **control plane** between Systematic and its adapters: registration, authorization, heartbeat,
//! metrics, console output, commands, player-session and transfer orchestration, and lifecycle. It is *not* the
//! data plane — real Minecraft game packets flow directly between client, gateway and backend over loopback TCP
//! and are never parsed here. ICP only carries opaque game bytes as a plumbed [`IcpMessage::GamePacket`]
//! payload (stage 5); this crate never interprets them.
//!
//! # Framing
//!
//! Every message is a length-prefixed frame: a big-endian `u32` byte length followed by the
//! [`bincode`]-encoded [`IcpMessage`]. [`write_message`] refuses to emit a frame larger than
//! [`MAX_MESSAGE_SIZE`]; [`read_message`] refuses to accept one, because every byte from a peer is untrusted.
//!
//! # Чистая логика против ввода-вывода
//!
//! Encoding and decoding are pure over any [`AsyncRead`]/[`AsyncWrite`], so they are exercised with
//! `tokio::io::duplex` in-memory pipes: round-trips, oversize rejection, truncation, garbage and EOF.

use std::io;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The ICP wire version. Bumped on any incompatible change to [`IcpMessage`] or the framing.
pub const PROTOCOL_VERSION: u16 = 1;

/// The hard cap on a single encoded ICP message, in bytes (8 MiB).
///
/// Both directions enforce it: a peer can neither make us allocate an unbounded buffer nor send us an
/// over-large frame.
pub const MAX_MESSAGE_SIZE: usize = 8 * 1024 * 1024;

/// A single ICP control-plane message.
///
/// All variants are plain owned data so the enum round-trips cleanly through [`bincode`]. `GamePacket` is the
/// lone data-plane carrier: opaque bytes plumbed through without interpretation.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum IcpMessage {
    /// First frame from a peer, announcing its protocol version.
    Hello { protocol: u16 },
    /// An adapter asks to register a microserver with Systematic.
    Register {
        server: String,
        token: String,
        core_kind: String,
        mc_version: Option<String>,
        pid: Option<u32>,
    },
    /// Registration accepted: here is your virtual port and a session token.
    RegisterAck {
        virtual_port: u16,
        session_token: String,
    },
    /// Registration refused, with a human-readable reason (Russian).
    RegisterNack { reason: String },
    /// Liveness probe.
    Heartbeat { seq: u64 },
    /// Liveness probe reply echoing the sequence number.
    HeartbeatAck { seq: u64 },
    /// Periodic runtime metrics from an adapter.
    Metrics {
        tps: Option<f64>,
        players: u32,
        used_bytes: u64,
    },
    /// A line captured from the microserver's console.
    ConsoleOutput { line: String },
    /// A command to run on the microserver's console.
    Command { id: u64, line: String },
    /// Acknowledgement that a [`IcpMessage::Command`] was delivered.
    CommandAck { id: u64 },
    /// A player joined a microserver's session.
    PlayerSessionStart { player: String, uuid: String },
    /// A player left a microserver's session.
    PlayerSessionEnd { player: String, uuid: String },
    /// Orchestration: move a player to another microserver by its virtual port.
    TransferRequest {
        uuid: String,
        target_virtual_port: u16,
    },
    /// Opaque data-plane payload, plumbed only (stage 5). Never parsed by ICP.
    GamePacket { bytes: Vec<u8> },
    /// Orderly shutdown request.
    Shutdown,
    /// A protocol-level error, with a numeric code and a message.
    Error { code: u16, message: String },
}

/// Internal codec failures, mapped to [`io::Error`] at the public boundary.
#[derive(Debug, thiserror::Error)]
enum CodecError {
    #[error("сообщение ICP превышает лимит: {len} > {max} байт")]
    TooLarge { len: usize, max: usize },
    #[error("не удалось закодировать сообщение ICP: {0}")]
    Encode(bincode::Error),
    #[error("не удалось декодировать сообщение ICP: {0}")]
    Decode(bincode::Error),
}

impl From<CodecError> for io::Error {
    fn from(e: CodecError) -> Self {
        io::Error::new(io::ErrorKind::InvalidData, e)
    }
}

/// Writes one framed [`IcpMessage`]: a big-endian `u32` length followed by its [`bincode`] encoding.
///
/// Returns [`io::ErrorKind::InvalidData`] if the encoded message exceeds [`MAX_MESSAGE_SIZE`] (so a buggy or
/// hostile local component cannot blast an oversize frame) or cannot be serialized. The caller is responsible
/// for flushing if buffering matters.
pub async fn write_message<W>(w: &mut W, msg: &IcpMessage) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    let bytes = bincode::serialize(msg).map_err(CodecError::Encode)?;
    if bytes.len() > MAX_MESSAGE_SIZE {
        return Err(CodecError::TooLarge {
            len: bytes.len(),
            max: MAX_MESSAGE_SIZE,
        }
        .into());
    }
    // len <= MAX_MESSAGE_SIZE (8 MiB), so the cast to u32 cannot truncate.
    let len = bytes.len() as u32;
    w.write_all(&len.to_be_bytes()).await?;
    w.write_all(&bytes).await?;
    Ok(())
}

/// Reads one framed [`IcpMessage`].
///
/// Reads the big-endian `u32` length; if it exceeds `max_len` the frame is rejected with
/// [`io::ErrorKind::InvalidData`] (the peer is untrusted and must not drive an unbounded allocation). Then reads
/// exactly that many bytes and [`bincode`]-decodes them, mapping malformed data to [`io::ErrorKind::InvalidData`].
///
/// A clean end of stream before the next frame surfaces as [`io::ErrorKind::UnexpectedEof`].
pub async fn read_message<R>(r: &mut R, max_len: usize) -> io::Result<IcpMessage>
where
    R: AsyncRead + Unpin,
{
    let mut len_buf = [0u8; 4];
    r.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > max_len {
        return Err(CodecError::TooLarge { len, max: max_len }.into());
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await?;
    let msg = bincode::deserialize(&buf).map_err(CodecError::Decode)?;
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_messages() -> Vec<IcpMessage> {
        vec![
            IcpMessage::Hello {
                protocol: PROTOCOL_VERSION,
            },
            IcpMessage::Register {
                server: "lobby".into(),
                token: "secret".into(),
                core_kind: "paper".into(),
                mc_version: Some("1.21.1".into()),
                pid: Some(4242),
            },
            IcpMessage::RegisterAck {
                virtual_port: 1000,
                session_token: "sess".into(),
            },
            IcpMessage::RegisterNack {
                reason: "неизвестный токен".into(),
            },
            IcpMessage::Heartbeat { seq: 7 },
            IcpMessage::HeartbeatAck { seq: 7 },
            IcpMessage::Metrics {
                tps: Some(19.98),
                players: 12,
                used_bytes: 1_234_567,
            },
            IcpMessage::ConsoleOutput {
                line: "Done (1.234s)!".into(),
            },
            IcpMessage::Command {
                id: 1,
                line: "say привет".into(),
            },
            IcpMessage::CommandAck { id: 1 },
            IcpMessage::PlayerSessionStart {
                player: "Steve".into(),
                uuid: "00000000-0000-0000-0000-000000000001".into(),
            },
            IcpMessage::PlayerSessionEnd {
                player: "Steve".into(),
                uuid: "00000000-0000-0000-0000-000000000001".into(),
            },
            IcpMessage::TransferRequest {
                uuid: "00000000-0000-0000-0000-000000000001".into(),
                target_virtual_port: 1001,
            },
            IcpMessage::GamePacket {
                bytes: vec![0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0xFF],
            },
            IcpMessage::Shutdown,
            IcpMessage::Error {
                code: 42,
                message: "сбой".into(),
            },
        ]
    }

    #[tokio::test]
    async fn round_trips_every_variant() {
        for msg in sample_messages() {
            let (mut a, mut b) = tokio::io::duplex(1024);
            write_message(&mut a, &msg).await.expect("write");
            let got = read_message(&mut b, MAX_MESSAGE_SIZE).await.expect("read");
            assert_eq!(got, msg);
        }
    }

    #[tokio::test]
    async fn game_packet_bytes_survive() {
        let payload: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
        let msg = IcpMessage::GamePacket {
            bytes: payload.clone(),
        };
        let (mut a, mut b) = tokio::io::duplex(8192);
        write_message(&mut a, &msg).await.expect("write");
        match read_message(&mut b, MAX_MESSAGE_SIZE).await.expect("read") {
            IcpMessage::GamePacket { bytes } => assert_eq!(bytes, payload),
            other => panic!("expected GamePacket, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn write_rejects_oversize_message() {
        // A payload whose encoding exceeds MAX_MESSAGE_SIZE must be refused before hitting the wire.
        let msg = IcpMessage::GamePacket {
            bytes: vec![0u8; MAX_MESSAGE_SIZE + 1],
        };
        let mut sink = Vec::new();
        let err = write_message(&mut sink, &msg).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(
            sink.is_empty(),
            "nothing should be written for an oversize frame"
        );
    }

    #[tokio::test]
    async fn read_rejects_oversize_length() {
        // Hand-craft a frame whose declared length is absurd; the reader must reject it without allocating.
        let mut framed = Vec::new();
        framed.extend_from_slice(&(10_000u32).to_be_bytes());
        framed.extend_from_slice(&[0u8; 16]);
        let mut cursor = &framed[..];
        let err = read_message(&mut cursor, 1024).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn read_rejects_garbage_payload() {
        // Correct length prefix, but the body is not a valid bincode IcpMessage.
        let garbage = [0xFFu8; 32];
        let mut framed = Vec::new();
        framed.extend_from_slice(&(garbage.len() as u32).to_be_bytes());
        framed.extend_from_slice(&garbage);
        let mut cursor = &framed[..];
        let err = read_message(&mut cursor, MAX_MESSAGE_SIZE)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn read_handles_truncated_frame() {
        // Length says 100 bytes but only 4 follow: an unexpected EOF, not a panic.
        let mut framed = Vec::new();
        framed.extend_from_slice(&(100u32).to_be_bytes());
        framed.extend_from_slice(&[1, 2, 3, 4]);
        let mut cursor = &framed[..];
        let err = read_message(&mut cursor, MAX_MESSAGE_SIZE)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[tokio::test]
    async fn read_handles_clean_eof() {
        // Empty stream: the first length read hits EOF immediately.
        let empty: &[u8] = &[];
        let mut cursor = empty;
        let err = read_message(&mut cursor, MAX_MESSAGE_SIZE)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }
}
