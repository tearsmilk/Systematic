//! Фаза Login (протокол 765).
//!
//! Сервербаунд: `LoginStart` (0x00: имя + UUID), `LoginAcknowledged` (0x03, пустой).
//! Клиентбаунд: `Disconnect` (0x00, JSON-строка), `SetCompression` (0x03, VarInt-порог),
//! `LoginSuccess` (0x02).
//!
//! Внимание к версии: в 765 `LoginSuccess` — это `uuid`, `name`, массив свойств (VarInt-счётчик + элементы).
//! Завершающего булева `strict_error_handling` в 765 НЕТ (он появился в 1.20.5 / протокол 766).

use crate::types::{write_bool, write_string, write_uuid, ReadBuf};
use crate::varint::write_varint;

/// Сервербаунд `LoginStart` (0x00): имя игрока и его UUID.
#[derive(Clone, Debug, PartialEq)]
pub struct LoginStart {
    pub name: String,
    pub uuid: u128,
}

impl LoginStart {
    pub const ID: i32 = 0x00;

    pub fn decode(body: &[u8]) -> Option<Self> {
        let mut r = ReadBuf::new(body);
        let name = r.read_string()?;
        let uuid = r.read_uuid()?;
        Some(Self { name, uuid })
    }
}

/// Сервербаунд `LoginAcknowledged` (0x03): пустое тело; клиент подтверждает переход в Configuration.
pub struct LoginAcknowledged;

impl LoginAcknowledged {
    pub const ID: i32 = 0x03;

    pub fn decode(body: &[u8]) -> Option<Self> {
        if body.is_empty() {
            Some(LoginAcknowledged)
        } else {
            None
        }
    }
}

/// Одно свойство профиля (для forwarding скина/подписи), используется в `LoginSuccess`.
#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

/// Клиентбаунд `Disconnect` (0x00): причина как JSON-строка (текстовый компонент).
pub const DISCONNECT_ID: i32 = 0x00;

pub fn encode_disconnect(reason_json: &str) -> Vec<u8> {
    let mut body = Vec::new();
    write_string(&mut body, reason_json);
    body
}

/// Клиентбаунд `SetCompression` (0x03): порог сжатия (VarInt). Значение < 0 отключает сжатие.
pub const SET_COMPRESSION_ID: i32 = 0x03;

pub fn encode_set_compression(threshold: i32) -> Vec<u8> {
    let mut body = Vec::new();
    write_varint(&mut body, threshold);
    body
}

/// Клиентбаунд `LoginSuccess` (0x02).
pub const LOGIN_SUCCESS_ID: i32 = 0x02;

/// Кодирует `LoginSuccess` для 765: `uuid`, `name`, VarInt-счётчик свойств, затем свойства.
/// Хвостового булева в 765 нет.
pub fn encode_login_success(uuid: u128, name: &str, properties: &[Property]) -> Vec<u8> {
    let mut body = Vec::new();
    write_uuid(&mut body, uuid);
    write_string(&mut body, name);
    write_varint(&mut body, properties.len() as i32);
    for p in properties {
        write_string(&mut body, &p.name);
        write_string(&mut body, &p.value);
        match &p.signature {
            Some(sig) => {
                write_bool(&mut body, true);
                write_string(&mut body, sig);
            }
            None => write_bool(&mut body, false),
        }
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{write_string, write_uuid};

    #[test]
    fn login_start_decode() {
        let mut body = Vec::new();
        write_string(&mut body, "Steve");
        write_uuid(&mut body, 0x1234);
        let ls = LoginStart::decode(&body).unwrap();
        assert_eq!(ls.name, "Steve");
        assert_eq!(ls.uuid, 0x1234);
    }

    #[test]
    fn login_success_no_properties_bytes() {
        let body = encode_login_success(0x00, "Steve", &[]);
        // 16 байт UUID (все нули) + VarInt(5)+"Steve" + VarInt(0) свойств, БЕЗ хвостового булева.
        let mut expected = vec![0u8; 16];
        expected.push(5);
        expected.extend_from_slice(b"Steve");
        expected.push(0); // property count
        assert_eq!(body, expected);
        // Критично для 765: длина ровно 16+1+5+1, без лишнего байта.
        assert_eq!(body.len(), 16 + 1 + 5 + 1);
    }

    #[test]
    fn login_success_with_signed_property() {
        let props = [Property {
            name: "textures".to_string(),
            value: "base64data".to_string(),
            signature: Some("sig".to_string()),
        }];
        let body = encode_login_success(0, "A", &props);
        let mut r = ReadBuf::new(&body);
        assert_eq!(r.read_uuid().unwrap(), 0);
        assert_eq!(r.read_string().unwrap(), "A");
        assert_eq!(r.read_varint().unwrap(), 1);
        assert_eq!(r.read_string().unwrap(), "textures");
        assert_eq!(r.read_string().unwrap(), "base64data");
        assert!(r.read_bool().unwrap());
        assert_eq!(r.read_string().unwrap(), "sig");
        assert!(r.is_empty());
    }

    #[test]
    fn set_compression_bytes() {
        assert_eq!(encode_set_compression(256), vec![0x80, 0x02]);
    }

    #[test]
    fn login_acknowledged_empty() {
        assert!(LoginAcknowledged::decode(&[]).is_some());
        assert!(LoginAcknowledged::decode(&[1]).is_none());
    }
}
