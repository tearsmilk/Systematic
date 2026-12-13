//! Примитивы протокола поверх `Vec<u8>` (запись) и курсора [`ReadBuf`] (чтение).
//!
//! Minecraft использует big-endian для всех фиксированных целых и чисел с плавающей точкой. Строки —
//! VarInt-длина (в БАЙТАХ UTF-8) + сами байты. UUID — 16 байт big-endian (u128). Запись пишет в конец
//! буфера и не может провалиться; чтение идёт через [`ReadBuf`], который на нехватке данных возвращает
//! `None`, а не паникует — все байты от пира недоверенные.

use crate::varint::{read_varint, write_varint};

/// Потолок на длину строки при ЧТЕНИИ (в байтах UTF-8), чтобы враждебный пир не заставил выделить гигабайты.
/// Minecraft ограничивает большинство строк 32767 code points; в байтах с запасом берём ×4 + немного.
pub const MAX_STRING_BYTES: usize = 32767 * 4 + 3;

// ---- запись -------------------------------------------------------------------------------------

/// Пишет один байт-булев (0/1).
pub fn write_bool(buf: &mut Vec<u8>, v: bool) {
    buf.push(if v { 1 } else { 0 });
}

pub fn write_u8(buf: &mut Vec<u8>, v: u8) {
    buf.push(v);
}

pub fn write_i8(buf: &mut Vec<u8>, v: i8) {
    buf.push(v as u8);
}

pub fn write_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

pub fn write_i16(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

pub fn write_i32(buf: &mut Vec<u8>, v: i32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

pub fn write_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_be_bytes());
}

pub fn write_i64(buf: &mut Vec<u8>, v: i64) {
    buf.extend_from_slice(&v.to_be_bytes());
}

pub fn write_f32(buf: &mut Vec<u8>, v: f32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

pub fn write_f64(buf: &mut Vec<u8>, v: f64) {
    buf.extend_from_slice(&v.to_be_bytes());
}

/// Пишет строку: VarInt длины в байтах + UTF-8.
pub fn write_string(buf: &mut Vec<u8>, s: &str) {
    write_varint(buf, s.len() as i32);
    buf.extend_from_slice(s.as_bytes());
}

/// Пишет UUID как 16 байт big-endian.
pub fn write_uuid(buf: &mut Vec<u8>, uuid: u128) {
    buf.extend_from_slice(&uuid.to_be_bytes());
}

/// Пишет массив байт с VarInt-префиксом длины.
pub fn write_bytes(buf: &mut Vec<u8>, data: &[u8]) {
    write_varint(buf, data.len() as i32);
    buf.extend_from_slice(data);
}

// ---- чтение -------------------------------------------------------------------------------------

/// Курсор по срезу байт. Каждый `read_*` возвращает `None`, если данных не хватает (underrun), и никогда
/// не паникует.
pub struct ReadBuf<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ReadBuf<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// Сколько байт ещё не прочитано.
    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    /// Текущая позиция (сколько байт уже прочитано).
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Остаток как срез (например, чтобы вернуть «сырое тело» неразобранного пакета).
    pub fn rest(&self) -> &'a [u8] {
        &self.data[self.pos.min(self.data.len())..]
    }

    /// Пуст ли остаток.
    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        if end > self.data.len() {
            return None;
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Some(slice)
    }

    pub fn read_bool(&mut self) -> Option<bool> {
        Some(self.read_u8()? != 0)
    }

    pub fn read_u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    pub fn read_i8(&mut self) -> Option<i8> {
        Some(self.read_u8()? as i8)
    }

    pub fn read_u16(&mut self) -> Option<u16> {
        let b = self.take(2)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn read_i16(&mut self) -> Option<i16> {
        Some(self.read_u16()? as i16)
    }

    pub fn read_i32(&mut self) -> Option<i32> {
        let b = self.take(4)?;
        Some(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u64(&mut self) -> Option<u64> {
        let b = self.take(8)?;
        Some(u64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_i64(&mut self) -> Option<i64> {
        Some(self.read_u64()? as i64)
    }

    pub fn read_f32(&mut self) -> Option<f32> {
        Some(f32::from_bits(self.read_u32()?))
    }

    pub fn read_f64(&mut self) -> Option<f64> {
        Some(f64::from_bits(self.read_u64()?))
    }

    fn read_u32(&mut self) -> Option<u32> {
        let b = self.take(4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Читает VarInt, продвигая курсор.
    pub fn read_varint(&mut self) -> Option<i32> {
        let (value, used) = read_varint(&self.data[self.pos.min(self.data.len())..])?;
        self.pos += used;
        Some(value)
    }

    /// Читает строку с VarInt-префиксом; `None` при underrun, превышении [`MAX_STRING_BYTES`] или
    /// некорректном UTF-8.
    pub fn read_string(&mut self) -> Option<String> {
        let len = self.read_varint()?;
        if len < 0 || len as usize > MAX_STRING_BYTES {
            return None;
        }
        let bytes = self.take(len as usize)?;
        std::str::from_utf8(bytes).ok().map(|s| s.to_owned())
    }

    /// Читает UUID (16 байт).
    pub fn read_uuid(&mut self) -> Option<u128> {
        let b = self.take(16)?;
        let mut arr = [0u8; 16];
        arr.copy_from_slice(b);
        Some(u128::from_be_bytes(arr))
    }

    /// Читает массив байт с VarInt-префиксом длины, копируя его.
    pub fn read_bytes(&mut self) -> Option<Vec<u8>> {
        let len = self.read_varint()?;
        if len < 0 {
            return None;
        }
        Some(self.take(len as usize)?.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_round_trip_ascii() {
        let mut b = Vec::new();
        write_string(&mut b, "localhost");
        // VarInt(9) + "localhost"
        assert_eq!(b[0], 9);
        assert_eq!(&b[1..], b"localhost");
        let mut r = ReadBuf::new(&b);
        assert_eq!(r.read_string().unwrap(), "localhost");
        assert!(r.is_empty());
    }

    #[test]
    fn string_round_trip_multibyte() {
        // Кириллица: каждая буква 2 байта в UTF-8.
        let s = "Привет, мир";
        let mut b = Vec::new();
        write_string(&mut b, s);
        let byte_len = s.len();
        assert_eq!(b[0] as usize, byte_len);
        let mut r = ReadBuf::new(&b);
        assert_eq!(r.read_string().unwrap(), s);

        // Эмодзи (4 байта).
        let e = "mc✈🚀";
        let mut b2 = Vec::new();
        write_string(&mut b2, e);
        let mut r2 = ReadBuf::new(&b2);
        assert_eq!(r2.read_string().unwrap(), e);
    }

    #[test]
    fn string_rejects_bad_utf8() {
        // VarInt(2) + невалидный UTF-8.
        let b = [0x02u8, 0xff, 0xfe];
        let mut r = ReadBuf::new(&b);
        assert_eq!(r.read_string(), None);
    }

    #[test]
    fn uuid_round_trip_known_bytes() {
        let uuid: u128 = 0x0011_2233_4455_6677_8899_aabb_ccdd_eeff;
        let mut b = Vec::new();
        write_uuid(&mut b, uuid);
        assert_eq!(
            b,
            vec![
                0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
                0xee, 0xff
            ]
        );
        let mut r = ReadBuf::new(&b);
        assert_eq!(r.read_uuid().unwrap(), uuid);
    }

    #[test]
    fn fixed_ints_big_endian() {
        let mut b = Vec::new();
        write_u16(&mut b, 25565);
        assert_eq!(b, vec![0x63, 0xdd]);
        let mut r = ReadBuf::new(&b);
        assert_eq!(r.read_u16().unwrap(), 25565);

        let mut b2 = Vec::new();
        write_i64(&mut b2, -2);
        assert_eq!(b2, vec![0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfe]);
    }

    #[test]
    fn floats_round_trip() {
        let mut b = Vec::new();
        write_f32(&mut b, 1.5);
        write_f64(&mut b, -3.25);
        let mut r = ReadBuf::new(&b);
        assert_eq!(r.read_f32().unwrap(), 1.5);
        assert_eq!(r.read_f64().unwrap(), -3.25);
    }

    #[test]
    fn underrun_returns_none() {
        let b = [0x00u8, 0x01];
        let mut r = ReadBuf::new(&b);
        assert!(r.read_i32().is_none()); // нужно 4 байта, есть 2
                                         // курсор не должен сдвинуться на неудачном чтении
        assert_eq!(r.remaining(), 2);
    }

    #[test]
    fn bytes_prefixed_round_trip() {
        let mut b = Vec::new();
        write_bytes(&mut b, &[9, 8, 7]);
        assert_eq!(b, vec![3, 9, 8, 7]);
        let mut r = ReadBuf::new(&b);
        assert_eq!(r.read_bytes().unwrap(), vec![9, 8, 7]);
    }
}
