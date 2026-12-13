//! Фаза Configuration (протокол 765), введена в 1.20.2.
//!
//! Клиентбаунд: `Disconnect` (0x01, текстовый компонент как сетевой NBT), `FinishConfiguration`
//! (0x02, пустой), `KeepAlive` (0x03, `i64`), `RegistryData` (0x05, сетевой NBT-компаунд).
//! Сервербаунд: `ClientInformation` (0x00), `PluginMessage` (0x01), `FinishConfigurationAck` (0x02,
//! пустой), `KeepAlive` (0x03, `i64`).
//!
//! Сервербаунд-пакеты, которые шлюзу не нужны разбирать, можно принять как «сырьё» через
//! [`RawPacket::tolerant`] — без паники на незнакомом содержимом.

use crate::nbt::{self, Nbt};
use crate::types::{write_i64, ReadBuf};

// ---- клиентбаунд --------------------------------------------------------------------------------

/// Клиентбаунд `Disconnect` (0x01): причина как текстовый компонент (сетевой NBT), а не JSON-строка.
pub const DISCONNECT_ID: i32 = 0x01;

/// Кодирует Disconnect из уже готовых байт NBT текстового компонента.
pub fn encode_disconnect_nbt(text_component_nbt: &[u8]) -> Vec<u8> {
    text_component_nbt.to_vec()
}

/// Удобно: Disconnect из простого текста (`{text:...}`).
pub fn encode_disconnect_text(text: &str) -> Vec<u8> {
    nbt::text_component_network(text)
}

/// Клиентбаунд `FinishConfiguration` (0x02): пустое тело; сервер просит клиента войти в Play.
pub const FINISH_CONFIGURATION_ID: i32 = 0x02;

pub fn encode_finish_configuration() -> Vec<u8> {
    Vec::new()
}

/// Клиентбаунд `KeepAlive` (0x03): `i64`.
pub const KEEP_ALIVE_ID: i32 = 0x03;

pub fn encode_keep_alive(id: i64) -> Vec<u8> {
    let mut body = Vec::new();
    write_i64(&mut body, id);
    body
}

/// Клиентбаунд `RegistryData` (0x05): сетевой NBT-компаунд с кодеком реестров/измерений.
///
/// Содержимое реестров зависит от версии и велико; здесь только кодирование переданных полей. Корректность
/// самих данных реестра проверяется живым клиентом (см. доку крейта).
pub const REGISTRY_DATA_ID: i32 = 0x05;

pub fn encode_registry_data(fields: &[(String, Nbt)]) -> Vec<u8> {
    let mut body = Vec::new();
    nbt::write_network_compound(&mut body, fields);
    body
}

// ---- сервербаунд --------------------------------------------------------------------------------

/// Сервербаунд `ClientInformation` (0x00): настройки клиента.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientInformation {
    pub locale: String,
    pub view_distance: i8,
    pub chat_mode: i32,
    pub chat_colors: bool,
    pub displayed_skin_parts: u8,
    pub main_hand: i32,
    pub enable_text_filtering: bool,
    pub allow_server_listings: bool,
}

impl ClientInformation {
    pub const ID: i32 = 0x00;

    pub fn decode(body: &[u8]) -> Option<Self> {
        let mut r = ReadBuf::new(body);
        let locale = r.read_string()?;
        let view_distance = r.read_i8()?;
        let chat_mode = r.read_varint()?;
        let chat_colors = r.read_bool()?;
        let displayed_skin_parts = r.read_u8()?;
        let main_hand = r.read_varint()?;
        let enable_text_filtering = r.read_bool()?;
        let allow_server_listings = r.read_bool()?;
        Some(Self {
            locale,
            view_distance,
            chat_mode,
            chat_colors,
            displayed_skin_parts,
            main_hand,
            enable_text_filtering,
            allow_server_listings,
        })
    }
}

/// Сервербаунд `PluginMessage` (0x01): канал (идентификатор) + произвольные данные (остаток тела).
#[derive(Clone, Debug, PartialEq)]
pub struct PluginMessage {
    pub channel: String,
    pub data: Vec<u8>,
}

impl PluginMessage {
    pub const ID: i32 = 0x01;

    pub fn decode(body: &[u8]) -> Option<Self> {
        let mut r = ReadBuf::new(body);
        let channel = r.read_string()?;
        let data = r.rest().to_vec();
        Some(Self { channel, data })
    }
}

/// Сервербаунд `FinishConfigurationAck` (0x02): пустое тело; клиент подтвердил вход в Play.
pub struct FinishConfigurationAck;

impl FinishConfigurationAck {
    pub const ID: i32 = 0x02;

    pub fn decode(body: &[u8]) -> Option<Self> {
        if body.is_empty() {
            Some(FinishConfigurationAck)
        } else {
            None
        }
    }
}

/// Сервербаунд `KeepAlive` (0x03): эхо `i64`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeepAlive {
    pub id: i64,
}

impl KeepAlive {
    pub const ID: i32 = 0x03;

    pub fn decode(body: &[u8]) -> Option<Self> {
        let mut r = ReadBuf::new(body);
        Some(Self { id: r.read_i64()? })
    }
}

/// Толерантный приём незнакомого пакета: просто сохраняем id и сырое тело, ничего не разбирая.
#[derive(Clone, Debug, PartialEq)]
pub struct RawPacket {
    pub id: i32,
    pub body: Vec<u8>,
}

impl RawPacket {
    pub fn tolerant(id: i32, body: &[u8]) -> Self {
        Self {
            id,
            body: body.to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::write_string;

    #[test]
    fn keep_alive_round_trip() {
        let body = encode_keep_alive(-5);
        assert_eq!(KeepAlive::decode(&body).unwrap().id, -5);
    }

    #[test]
    fn finish_configuration_empty() {
        assert!(encode_finish_configuration().is_empty());
        assert!(FinishConfigurationAck::decode(&[]).is_some());
        assert!(FinishConfigurationAck::decode(&[9]).is_none());
    }

    #[test]
    fn plugin_message_decode() {
        let mut body = Vec::new();
        write_string(&mut body, "minecraft:brand");
        body.extend_from_slice(b"\x07vanilla");
        let pm = PluginMessage::decode(&body).unwrap();
        assert_eq!(pm.channel, "minecraft:brand");
        assert_eq!(pm.data, b"\x07vanilla");
    }

    #[test]
    fn client_information_decode() {
        let mut body = Vec::new();
        write_string(&mut body, "ru_ru");
        body.push(10i8 as u8); // view distance
        crate::varint::write_varint(&mut body, 0); // chat mode
        body.push(1); // chat colors
        body.push(0x7f); // skin parts
        crate::varint::write_varint(&mut body, 1); // main hand = right
        body.push(0); // text filtering
        body.push(1); // server listings
        let ci = ClientInformation::decode(&body).unwrap();
        assert_eq!(ci.locale, "ru_ru");
        assert_eq!(ci.view_distance, 10);
        assert_eq!(ci.main_hand, 1);
        assert!(ci.allow_server_listings);
    }

    #[test]
    fn disconnect_text_is_network_nbt() {
        let body = encode_disconnect_text("bye");
        // начинается с корневого TAG_Compound без имени
        assert_eq!(body[0], 0x0a);
    }

    #[test]
    fn registry_data_is_network_nbt() {
        let body = encode_registry_data(&[("x".to_string(), Nbt::Int(1))]);
        assert_eq!(body[0], 0x0a);
    }

    #[test]
    fn tolerant_raw_keeps_bytes() {
        let raw = RawPacket::tolerant(0x42, &[1, 2, 3]);
        assert_eq!(raw.id, 0x42);
        assert_eq!(raw.body, vec![1, 2, 3]);
    }
}
