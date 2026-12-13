//! Фаза Status (протокол 765): пинг из списка серверов.
//!
//! Сервербаунд: `StatusRequest` (0x00, пустой), `PingRequest` (0x01, `i64`).
//! Клиентбаунд: `StatusResponse` (0x00, JSON-строка), `PongResponse` (0x01, `i64`).

use crate::types::{write_i64, write_string, ReadBuf};

/// Сервербаунд `StatusRequest` (0x00) — пустое тело.
pub struct StatusRequest;

impl StatusRequest {
    pub const ID: i32 = 0x00;

    /// Тело должно быть пустым; возвращает `Some(StatusRequest)` в этом случае.
    pub fn decode(body: &[u8]) -> Option<Self> {
        if body.is_empty() {
            Some(StatusRequest)
        } else {
            None
        }
    }
}

/// Сервербаунд `PingRequest` (0x01): произвольное `i64`, которое надо вернуть в `PongResponse`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PingRequest {
    pub payload: i64,
}

impl PingRequest {
    pub const ID: i32 = 0x01;

    pub fn decode(body: &[u8]) -> Option<Self> {
        let mut r = ReadBuf::new(body);
        Some(Self {
            payload: r.read_i64()?,
        })
    }
}

/// Клиентбаунд `StatusResponse` (0x00): JSON-строка статуса.
pub const STATUS_RESPONSE_ID: i32 = 0x00;

/// Кодирует `StatusResponse`: одна строка (JSON).
pub fn encode_status_response(json: &str) -> Vec<u8> {
    let mut body = Vec::new();
    write_string(&mut body, json);
    body
}

/// Клиентбаунд `PongResponse` (0x01): эхо `i64` из `PingRequest`.
pub const PONG_RESPONSE_ID: i32 = 0x01;

/// Кодирует `PongResponse`.
pub fn encode_pong_response(payload: i64) -> Vec<u8> {
    let mut body = Vec::new();
    write_i64(&mut body, payload);
    body
}

/// Экранирует строку для вставки в JSON (минимально достаточно для имён версий и MOTD).
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Собирает стандартный JSON статуса вручную (без serde_json):
/// `{"version":{...},"players":{...,"sample":[]},"description":{"text":...}}`.
pub fn status_json(version_name: &str, protocol: i32, max: i32, online: i32, motd: &str) -> String {
    format!(
        concat!(
            "{{\"version\":{{\"name\":\"{}\",\"protocol\":{}}},",
            "\"players\":{{\"max\":{},\"online\":{},\"sample\":[]}},",
            "\"description\":{{\"text\":\"{}\"}}}}"
        ),
        json_escape(version_name),
        protocol,
        max,
        online,
        json_escape(motd)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_json_shape() {
        let j = status_json("1.20.4", 765, 100, 3, "Systematic");
        assert_eq!(
            j,
            "{\"version\":{\"name\":\"1.20.4\",\"protocol\":765},\
             \"players\":{\"max\":100,\"online\":3,\"sample\":[]},\
             \"description\":{\"text\":\"Systematic\"}}"
        );
    }

    #[test]
    fn status_json_escapes() {
        let j = status_json("1.20.4", 765, 20, 0, "line\"one\\two");
        assert!(j.contains("\\\"one\\\\two"));
    }

    #[test]
    fn ping_round_trip() {
        let body = encode_pong_response(0x0123_4567_89ab_cdef);
        let got = PingRequest::decode(&body).unwrap();
        assert_eq!(got.payload, 0x0123_4567_89ab_cdef);
    }

    #[test]
    fn status_request_empty_only() {
        assert!(StatusRequest::decode(&[]).is_some());
        assert!(StatusRequest::decode(&[0]).is_none());
    }

    #[test]
    fn status_response_is_length_prefixed_string() {
        let body = encode_status_response("{}");
        // VarInt(2) + "{}"
        assert_eq!(body, vec![0x02, b'{', b'}']);
    }
}
