//! VarInt / VarLong — переменно-длинные целые в стиле Minecraft (LEB128 над two's-complement).
//!
//! Это НЕ zigzag: `i32`/`i64` кодируются как беззнаковое two's-complement представление, по 7 бит на байт,
//! младший байт первым, старший бит каждого байта (`0x80`) — признак продолжения. Отсюда `-1` занимает
//! максимальную длину (5 байт для VarInt, 10 для VarLong).
//!
//! Все функции здесь чистые/безопасные: синхронные `read_*` возвращают [`Option`] и никогда не паникуют и
//! не читают больше допустимого (VarInt ≤ 5 байт, VarLong ≤ 10 байт). Асинхронные варианты читают строго
//! столько байт, сколько нужно, и дают `io::Error` на переполнение или обрыв.

use std::io;

use tokio::io::{AsyncRead, AsyncReadExt};

/// Максимальное число байт в корректном VarInt.
pub const MAX_VARINT_LEN: usize = 5;
/// Максимальное число байт в корректном VarLong.
pub const MAX_VARLONG_LEN: usize = 10;

const CONTINUE_BIT: u8 = 0x80;
const SEGMENT_BITS: u8 = 0x7F;

/// Записывает `value` как VarInt в конец `buf`.
pub fn write_varint(buf: &mut Vec<u8>, value: i32) {
    // Беззнаковое представление, чтобы сдвиг был логическим (не арифметическим).
    let mut v = value as u32;
    loop {
        if v & !(SEGMENT_BITS as u32) == 0 {
            buf.push(v as u8);
            return;
        }
        buf.push((v as u8 & SEGMENT_BITS) | CONTINUE_BIT);
        v >>= 7;
    }
}

/// Читает VarInt из начала `buf`.
///
/// Возвращает `(значение, сколько_байт_прочитано)`, или `None`, если данных не хватает или VarInt длиннее
/// пяти байт (враждебный пир не заставит нас крутить бесконечный цикл).
pub fn read_varint(buf: &[u8]) -> Option<(i32, usize)> {
    let mut result: u32 = 0;
    let mut shift = 0u32;
    for (i, &byte) in buf.iter().enumerate() {
        if i >= MAX_VARINT_LEN {
            return None;
        }
        result |= ((byte & SEGMENT_BITS) as u32) << shift;
        if byte & CONTINUE_BIT == 0 {
            return Some((result as i32, i + 1));
        }
        shift += 7;
    }
    None
}

/// Асинхронно читает один VarInt, забирая из `r` ровно столько байт, сколько он занимает.
///
/// Переполнение (6-й байт) даёт [`io::ErrorKind::InvalidData`]; обрыв потока — ошибку чтения.
pub async fn read_varint_async<R>(r: &mut R) -> io::Result<i32>
where
    R: AsyncRead + Unpin,
{
    let mut result: u32 = 0;
    let mut shift = 0u32;
    for i in 0..MAX_VARINT_LEN {
        let byte = r.read_u8().await?;
        result |= ((byte & SEGMENT_BITS) as u32) << shift;
        if byte & CONTINUE_BIT == 0 {
            return Ok(result as i32);
        }
        shift += 7;
        let _ = i;
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "VarInt слишком длинный (> 5 байт)",
    ))
}

/// Записывает `value` как VarLong в конец `buf`.
pub fn write_varlong(buf: &mut Vec<u8>, value: i64) {
    let mut v = value as u64;
    loop {
        if v & !(SEGMENT_BITS as u64) == 0 {
            buf.push(v as u8);
            return;
        }
        buf.push((v as u8 & SEGMENT_BITS) | CONTINUE_BIT);
        v >>= 7;
    }
}

/// Читает VarLong из начала `buf`.
///
/// `None`, если данных не хватает или VarLong длиннее десяти байт.
pub fn read_varlong(buf: &[u8]) -> Option<(i64, usize)> {
    let mut result: u64 = 0;
    let mut shift = 0u32;
    for (i, &byte) in buf.iter().enumerate() {
        if i >= MAX_VARLONG_LEN {
            return None;
        }
        result |= ((byte & SEGMENT_BITS) as u64) << shift;
        if byte & CONTINUE_BIT == 0 {
            return Some((result as i64, i + 1));
        }
        shift += 7;
    }
    None
}

/// Асинхронно читает один VarLong.
pub async fn read_varlong_async<R>(r: &mut R) -> io::Result<i64>
where
    R: AsyncRead + Unpin,
{
    let mut result: u64 = 0;
    let mut shift = 0u32;
    for _ in 0..MAX_VARLONG_LEN {
        let byte = r.read_u8().await?;
        result |= ((byte & SEGMENT_BITS) as u64) << shift;
        if byte & CONTINUE_BIT == 0 {
            return Ok(result as i64);
        }
        shift += 7;
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "VarLong слишком длинный (> 10 байт)",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Эталонные байтовые кодировки из вики протокола Minecraft.
    fn enc(value: i32) -> Vec<u8> {
        let mut b = Vec::new();
        write_varint(&mut b, value);
        b
    }

    #[test]
    fn varint_known_bytes() {
        assert_eq!(enc(0), vec![0x00]);
        assert_eq!(enc(1), vec![0x01]);
        assert_eq!(enc(2), vec![0x02]);
        assert_eq!(enc(127), vec![0x7f]);
        assert_eq!(enc(128), vec![0x80, 0x01]);
        assert_eq!(enc(255), vec![0xff, 0x01]);
        assert_eq!(enc(25565), vec![0xdd, 0xc7, 0x01]);
        assert_eq!(enc(2097151), vec![0xff, 0xff, 0x7f]);
        assert_eq!(enc(2147483647), vec![0xff, 0xff, 0xff, 0xff, 0x07]);
        assert_eq!(enc(-1), vec![0xff, 0xff, 0xff, 0xff, 0x0f]);
        assert_eq!(enc(-2147483648), vec![0x80, 0x80, 0x80, 0x80, 0x08]);
    }

    #[test]
    fn varint_round_trip() {
        for v in [
            0i32,
            1,
            127,
            128,
            255,
            25565,
            2097151,
            2147483647,
            -1,
            i32::MIN,
        ] {
            let bytes = enc(v);
            let (got, n) = read_varint(&bytes).expect("должно прочитаться");
            assert_eq!(got, v);
            assert_eq!(n, bytes.len());
        }
    }

    #[test]
    fn varint_rejects_overlong_and_incomplete() {
        // 6 байт с продолжением — переполнение.
        assert_eq!(read_varint(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x01]), None);
        // Обрыв на середине.
        assert_eq!(read_varint(&[0x80]), None);
        // Пустой буфер.
        assert_eq!(read_varint(&[]), None);
    }

    #[test]
    fn varlong_known_bytes() {
        let mut b = Vec::new();
        write_varlong(&mut b, 0);
        assert_eq!(b, vec![0x00]);

        b.clear();
        write_varlong(&mut b, 127);
        assert_eq!(b, vec![0x7f]);

        b.clear();
        write_varlong(&mut b, 2147483647);
        assert_eq!(b, vec![0xff, 0xff, 0xff, 0xff, 0x07]);

        b.clear();
        write_varlong(&mut b, 9223372036854775807);
        assert_eq!(
            b,
            vec![0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f]
        );

        b.clear();
        write_varlong(&mut b, -1);
        assert_eq!(
            b,
            vec![0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]
        );
    }

    #[test]
    fn varlong_round_trip() {
        for v in [0i64, 1, 127, 128, 255, 2147483647, i64::MAX, -1, i64::MIN] {
            let mut b = Vec::new();
            write_varlong(&mut b, v);
            let (got, n) = read_varlong(&b).expect("должно прочитаться");
            assert_eq!(got, v);
            assert_eq!(n, b.len());
        }
    }

    #[test]
    fn varlong_rejects_overlong() {
        assert_eq!(
            read_varlong(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01]),
            None
        );
    }

    #[tokio::test]
    async fn async_varint_matches_sync() {
        for v in [0i32, 1, 127, 128, 25565, 2147483647, -1, i32::MIN] {
            let bytes = enc(v);
            let mut cursor = &bytes[..];
            let got = read_varint_async(&mut cursor).await.unwrap();
            assert_eq!(got, v);
            assert!(cursor.is_empty(), "должны прочитать ровно VarInt");
        }
    }

    #[tokio::test]
    async fn async_varint_overlong_errors() {
        let bad = [0x80u8, 0x80, 0x80, 0x80, 0x80, 0x01];
        let mut cursor = &bad[..];
        assert!(read_varint_async(&mut cursor).await.is_err());
    }

    #[tokio::test]
    async fn async_varlong_matches_sync() {
        for v in [0i64, 1, 127, 2147483647, i64::MAX, -1, i64::MIN] {
            let mut bytes = Vec::new();
            write_varlong(&mut bytes, v);
            let mut cursor = &bytes[..];
            let got = read_varlong_async(&mut cursor).await.unwrap();
            assert_eq!(got, v);
            assert!(cursor.is_empty());
        }
    }
}
