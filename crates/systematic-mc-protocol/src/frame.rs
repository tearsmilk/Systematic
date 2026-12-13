//! Кадрирование пакетов поверх любого асинхронного потока, с опциональным сжатием.
//!
//! Формат кадра Minecraft Java:
//!
//! * **Без сжатия** (`threshold == None`): `VarInt(len)` + `VarInt(id)` + `body`, где `len` — длина
//!   `VarInt(id)+body` в байтах.
//! * **Со сжатием** (`threshold == Some(t)`): `VarInt(packet_len)` + `VarInt(data_len)` + payload.
//!   `data_len` — РАЗжатый размер `id+body`; `0` означает «меньше порога, хранится как есть».
//!   При `data_len == 0` payload — это `id+body` без сжатия; иначе payload — zlib от `id+body`.
//!   `packet_len` — длина `VarInt(data_len)+payload`.
//!
//! Все длины, пришедшие от пира, недоверенные: кадр длиннее `max` отбраковывается ошибкой ввода-вывода
//! БЕЗ выделения памяти под него, и распаковка никогда не аллоцирует больше `max` (защита от zlib-бомбы).

use std::io::{self, Read, Write};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::types::ReadBuf;
use crate::varint::{read_varint_async, write_varint};

/// Разумный потолок по умолчанию на размер кадра (совпадает с верхней границей VarInt-длины у клиента).
pub const DEFAULT_MAX_PACKET: usize = 2 * 1024 * 1024;

/// Кадровщик пакетов над потоком `S`.
pub struct PacketIo<S> {
    inner: S,
    threshold: Option<usize>,
    max: usize,
}

impl<S> PacketIo<S>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    /// Создаёт кадровщик без сжатия с лимитом кадра `max` байт.
    pub fn new(inner: S, max: usize) -> Self {
        Self {
            inner,
            threshold: None,
            max,
        }
    }

    /// Включает/выключает сжатие. `Some(t)` — пакеты размером `id+body >= t` сжимаются; `None` — выключено.
    pub fn set_compression(&mut self, threshold: Option<usize>) {
        self.threshold = threshold;
    }

    /// Текущий порог сжатия.
    pub fn compression(&self) -> Option<usize> {
        self.threshold
    }

    /// Разбирает ссылку на внутренний поток (например, чтобы отдать его дальше после фазы логина).
    pub fn into_inner(self) -> S {
        self.inner
    }

    /// Доступ к внутреннему потоку.
    pub fn get_mut(&mut self) -> &mut S {
        &mut self.inner
    }

    /// Читает один пакет, возвращая `(id, body)`. Лимит кадра и разжатого размера — `max`.
    pub async fn read_packet(&mut self) -> io::Result<(i32, Vec<u8>)> {
        let packet_len = read_varint_async(&mut self.inner).await?;
        if packet_len <= 0 {
            // Пустой кадр не может содержать даже VarInt(id).
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "некорректная длина кадра (<= 0)",
            ));
        }
        let packet_len = packet_len as usize;
        if packet_len > self.max {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("кадр превышает лимит: {} > {}", packet_len, self.max),
            ));
        }
        let mut frame = vec![0u8; packet_len];
        self.inner.read_exact(&mut frame).await?;

        match self.threshold {
            None => Self::split_id_body(&frame),
            Some(_) => {
                let mut rb = ReadBuf::new(&frame);
                let data_len = rb
                    .read_varint()
                    .ok_or_else(|| invalid("битый VarInt data_len"))?;
                if data_len < 0 {
                    return Err(invalid("отрицательный data_len"));
                }
                let data_len = data_len as usize;
                let payload = rb.rest();
                if data_len == 0 {
                    // Хранится без сжатия.
                    Self::split_id_body(payload)
                } else {
                    if data_len > self.max {
                        return Err(invalid("разжатый размер превышает лимит"));
                    }
                    // Распаковываем ровно data_len байт — больше max не аллоцируем (анти-бомба).
                    let mut out = vec![0u8; data_len];
                    let mut dec = ZlibDecoder::new(payload);
                    dec.read_exact(&mut out)?;
                    Self::split_id_body(&out)
                }
            }
        }
    }

    /// Пишет один пакет `(id, body)`, кадрируя и при необходимости сжимая.
    pub async fn write_packet(&mut self, id: i32, body: &[u8]) -> io::Result<()> {
        // payload = VarInt(id) + body
        let mut payload = Vec::with_capacity(body.len() + 2);
        write_varint(&mut payload, id);
        payload.extend_from_slice(body);

        let mut frame = Vec::new();
        match self.threshold {
            None => {
                write_varint(&mut frame, payload.len() as i32);
                frame.extend_from_slice(&payload);
            }
            Some(t) => {
                let mut inner = Vec::new();
                if payload.len() >= t {
                    // Сжимаем: data_len = разжатый размер.
                    write_varint(&mut inner, payload.len() as i32);
                    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
                    enc.write_all(&payload)?;
                    let compressed = enc.finish()?;
                    inner.extend_from_slice(&compressed);
                } else {
                    // Ниже порога: data_len = 0, тело без сжатия.
                    write_varint(&mut inner, 0);
                    inner.extend_from_slice(&payload);
                }
                write_varint(&mut frame, inner.len() as i32);
                frame.extend_from_slice(&inner);
            }
        }

        if frame.len() > self.max {
            return Err(invalid("исходящий кадр превышает лимит"));
        }
        self.inner.write_all(&frame).await?;
        self.inner.flush().await?;
        Ok(())
    }

    fn split_id_body(buf: &[u8]) -> io::Result<(i32, Vec<u8>)> {
        let mut rb = ReadBuf::new(buf);
        let id = rb.read_varint().ok_or_else(|| invalid("битый VarInt id"))?;
        Ok((id, rb.rest().to_vec()))
    }
}

fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn round_trip_uncompressed() {
        let (a, b) = tokio::io::duplex(4096);
        let mut client = PacketIo::new(a, DEFAULT_MAX_PACKET);
        let mut server = PacketIo::new(b, DEFAULT_MAX_PACKET);

        let body = vec![1u8, 2, 3, 4, 5];
        client.write_packet(0x2a, &body).await.unwrap();
        let (id, got) = server.read_packet().await.unwrap();
        assert_eq!(id, 0x2a);
        assert_eq!(got, body);
    }

    #[tokio::test]
    async fn round_trip_compressed_small_stays_uncompressed() {
        let (a, b) = tokio::io::duplex(1 << 20);
        let mut client = PacketIo::new(a, DEFAULT_MAX_PACKET);
        let mut server = PacketIo::new(b, DEFAULT_MAX_PACKET);
        client.set_compression(Some(64));
        server.set_compression(Some(64));

        // Маленький пакет: ниже порога, data_len == 0, без сжатия.
        let body = vec![7u8; 10];
        client.write_packet(0x05, &body).await.unwrap();
        let (id, got) = server.read_packet().await.unwrap();
        assert_eq!(id, 0x05);
        assert_eq!(got, body);
    }

    #[tokio::test]
    async fn round_trip_compressed_large_is_zlib() {
        let (a, b) = tokio::io::duplex(1 << 20);
        let mut client = PacketIo::new(a, DEFAULT_MAX_PACKET);
        let mut server = PacketIo::new(b, DEFAULT_MAX_PACKET);
        client.set_compression(Some(64));
        server.set_compression(Some(64));

        // Большой, хорошо сжимаемый пакет: выше порога -> zlib.
        let body = vec![0xabu8; 5000];
        client.write_packet(0x29, &body).await.unwrap();
        let (id, got) = server.read_packet().await.unwrap();
        assert_eq!(id, 0x29);
        assert_eq!(got, body);
    }

    #[tokio::test]
    async fn both_modes_mixed_sequence() {
        let (a, b) = tokio::io::duplex(1 << 20);
        let mut client = PacketIo::new(a, DEFAULT_MAX_PACKET);
        let mut server = PacketIo::new(b, DEFAULT_MAX_PACKET);
        client.set_compression(Some(256));
        server.set_compression(Some(256));

        let small = vec![1u8; 10];
        let large = (0..1000u32)
            .flat_map(|v| v.to_be_bytes())
            .collect::<Vec<u8>>();
        client.write_packet(1, &small).await.unwrap();
        client.write_packet(2, &large).await.unwrap();

        let (id1, g1) = server.read_packet().await.unwrap();
        let (id2, g2) = server.read_packet().await.unwrap();
        assert_eq!((id1, g1), (1, small));
        assert_eq!((id2, g2), (2, large));
    }

    #[tokio::test]
    async fn oversize_frame_is_rejected_without_hang() {
        // Пишем вручную VarInt огромной длины в поток; читатель должен отбить это ошибкой.
        let (mut a, b) = tokio::io::duplex(64);
        let mut server = PacketIo::new(b, 1024);
        // VarInt(1_000_000) = заведомо больше max=1024.
        let mut hdr = Vec::new();
        write_varint(&mut hdr, 1_000_000);
        a.write_all(&hdr).await.unwrap();
        a.flush().await.unwrap();
        let err = server.read_packet().await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn empty_frame_is_rejected() {
        let (mut a, b) = tokio::io::duplex(64);
        let mut server = PacketIo::new(b, 1024);
        let mut hdr = Vec::new();
        write_varint(&mut hdr, 0);
        a.write_all(&hdr).await.unwrap();
        a.flush().await.unwrap();
        let err = server.read_packet().await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}
