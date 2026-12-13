//! Фаза Handshake (протокол 765). Единственный пакет — сервербаунд `Handshake` (0x00).

use crate::types::ReadBuf;

/// Сервербаунд `Handshake` (0x00): первый пакет соединения.
///
/// `next_state`: 1 = Status, 2 = Login (3 = Transfer в 1.20.5+, здесь не трогаем).
#[derive(Clone, Debug, PartialEq)]
pub struct Handshake {
    pub protocol: i32,
    pub server_address: String,
    pub server_port: u16,
    pub next_state: i32,
}

impl Handshake {
    /// ID пакета в фазе Handshake.
    pub const ID: i32 = 0x00;

    /// Разбирает тело пакета. `None` при нехватке/битых данных.
    pub fn decode(body: &[u8]) -> Option<Self> {
        let mut r = ReadBuf::new(body);
        let protocol = r.read_varint()?;
        let server_address = r.read_string()?;
        let server_port = r.read_u16()?;
        let next_state = r.read_varint()?;
        Some(Self {
            protocol,
            server_address,
            server_port,
            next_state,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{write_string, write_u16};
    use crate::varint::write_varint;

    #[test]
    fn decode_known_handshake() {
        // protocol 765, "localhost", port 25565, next_state 2 (login).
        let mut body = Vec::new();
        write_varint(&mut body, 765);
        write_string(&mut body, "localhost");
        write_u16(&mut body, 25565);
        write_varint(&mut body, 2);

        let hs = Handshake::decode(&body).unwrap();
        assert_eq!(
            hs,
            Handshake {
                protocol: 765,
                server_address: "localhost".to_string(),
                server_port: 25565,
                next_state: 2,
            }
        );
    }

    #[test]
    fn decode_truncated_is_none() {
        let mut body = Vec::new();
        write_varint(&mut body, 765);
        // обрываем до адреса
        assert_eq!(Handshake::decode(&body), None);
    }
}
