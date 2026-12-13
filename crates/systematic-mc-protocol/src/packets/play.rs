//! Фаза Play (протокол 765). Шлюз в лимбо ТОЛЬКО пишет клиентбаунд-пакеты (encode) и читает немного
//! сервербаунд (KeepAlive), остальное толерантно игнорирует.
//!
//! Внимание к версии: id пакетов Play специфичны для 765 и сверены с таблицей протокола 1.20.4. Они не
//! проверяются живым клиентом в этих тестах — тесты фиксируют лишь НАШУ байтовую раскладку. См. доку крейта
//! о том, что требует живой валидации.

use crate::nbt;
use crate::types::{
    write_bool, write_f32, write_f64, write_i64, write_i8, write_string, write_u8, ReadBuf,
};
use crate::varint::write_varint;

/// Клиентбаунд `Login (play)` (0x29 в протоколе 765). Может потребовать живой проверки на другой сборке.
pub const LOGIN_PLAY_ID: i32 = 0x29;
/// Клиентбаунд `KeepAlive` (0x24 в протоколе 765).
pub const KEEP_ALIVE_ID: i32 = 0x24;
/// Клиентбаунд `Disconnect (play)` (0x1B в протоколе 765): причина как текстовый компонент (NBT).
pub const DISCONNECT_ID: i32 = 0x1B;
/// Клиентбаунд `System Chat Message` (0x69 в протоколе 765).
pub const SYSTEM_CHAT_ID: i32 = 0x69;
/// Клиентбаунд `Synchronize Player Position` (0x3E в протоколе 765).
pub const SYNC_PLAYER_POSITION_ID: i32 = 0x3E;

/// Параметры клиентбаунд `Login (play)` для 765.
///
/// Раскладка полей: entity_id `i32`, is_hardcore `bool`, массив имён измерений (VarInt + строки),
/// max_players VarInt, view_distance VarInt, simulation_distance VarInt, reduced_debug `bool`,
/// enable_respawn_screen `bool`, do_limited_crafting `bool`, dimension_type (String), dimension_name
/// (String), hashed_seed `i64`, game_mode `u8`, previous_game_mode `i8`, is_debug `bool`, is_flat `bool`,
/// has_death_location `bool` (здесь всегда `false`, поля смерти не пишем), portal_cooldown VarInt.
#[derive(Clone, Debug)]
pub struct LoginPlay {
    pub entity_id: i32,
    pub is_hardcore: bool,
    pub dimension_names: Vec<String>,
    pub max_players: i32,
    pub view_distance: i32,
    pub simulation_distance: i32,
    pub reduced_debug_info: bool,
    pub enable_respawn_screen: bool,
    pub do_limited_crafting: bool,
    pub dimension_type: String,
    pub dimension_name: String,
    pub hashed_seed: i64,
    pub game_mode: u8,
    pub previous_game_mode: i8,
    pub is_debug: bool,
    pub is_flat: bool,
    pub portal_cooldown: i32,
}

impl LoginPlay {
    pub const ID: i32 = LOGIN_PLAY_ID;

    pub fn encode(&self) -> Vec<u8> {
        let mut body = Vec::new();
        crate::types::write_i32(&mut body, self.entity_id);
        write_bool(&mut body, self.is_hardcore);
        write_varint(&mut body, self.dimension_names.len() as i32);
        for name in &self.dimension_names {
            write_string(&mut body, name);
        }
        write_varint(&mut body, self.max_players);
        write_varint(&mut body, self.view_distance);
        write_varint(&mut body, self.simulation_distance);
        write_bool(&mut body, self.reduced_debug_info);
        write_bool(&mut body, self.enable_respawn_screen);
        write_bool(&mut body, self.do_limited_crafting);
        write_string(&mut body, &self.dimension_type);
        write_string(&mut body, &self.dimension_name);
        write_i64(&mut body, self.hashed_seed);
        write_u8(&mut body, self.game_mode);
        write_i8(&mut body, self.previous_game_mode);
        write_bool(&mut body, self.is_debug);
        write_bool(&mut body, self.is_flat);
        write_bool(&mut body, false); // has_death_location = false -> поля смерти не пишем
        write_varint(&mut body, self.portal_cooldown);
        body
    }
}

/// Клиентбаунд `KeepAlive` (0x24): `i64`.
pub fn encode_keep_alive(id: i64) -> Vec<u8> {
    let mut body = Vec::new();
    write_i64(&mut body, id);
    body
}

/// Клиентбаунд `Disconnect (play)` (0x1B): причина как текстовый компонент (сетевой NBT).
pub fn encode_disconnect_text(text: &str) -> Vec<u8> {
    nbt::text_component_network(text)
}

/// Клиентбаунд `System Chat Message` (0x69): текстовый компонент (сетевой NBT) + флаг overlay (action bar).
pub fn encode_system_chat(text: &str, overlay: bool) -> Vec<u8> {
    let mut body = nbt::text_component_network(text);
    write_bool(&mut body, overlay);
    body
}

/// Клиентбаунд `Synchronize Player Position` (0x3E), минимальная форма.
pub fn encode_sync_player_position(
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    flags: u8,
    teleport_id: i32,
) -> Vec<u8> {
    let mut body = Vec::new();
    write_f64(&mut body, x);
    write_f64(&mut body, y);
    write_f64(&mut body, z);
    write_f32(&mut body, yaw);
    write_f32(&mut body, pitch);
    write_u8(&mut body, flags);
    write_varint(&mut body, teleport_id);
    body
}

/// Сервербаунд `KeepAlive` (0x15 в протоколе 765): эхо `i64`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ServerboundKeepAlive {
    pub id: i64,
}

impl ServerboundKeepAlive {
    pub const ID: i32 = 0x15;

    pub fn decode(body: &[u8]) -> Option<Self> {
        let mut r = ReadBuf::new(body);
        Some(Self { id: r.read_i64()? })
    }
}

/// Толерантный приём любого сервербаунд-пакета Play, который шлюзу не нужно разбирать: сохраняет id и тело.
#[derive(Clone, Debug, PartialEq)]
pub struct RawServerbound {
    pub id: i32,
    pub body: Vec<u8>,
}

impl RawServerbound {
    pub fn read_and_ignore(id: i32, body: &[u8]) -> Self {
        Self {
            id,
            body: body.to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_play_byte_layout() {
        let lp = LoginPlay {
            entity_id: 1,
            is_hardcore: false,
            dimension_names: vec!["minecraft:overworld".to_string()],
            max_players: 20,
            view_distance: 10,
            simulation_distance: 10,
            reduced_debug_info: false,
            enable_respawn_screen: true,
            do_limited_crafting: false,
            dimension_type: "minecraft:overworld".to_string(),
            dimension_name: "minecraft:overworld".to_string(),
            hashed_seed: 0,
            game_mode: 2, // adventure
            previous_game_mode: -1,
            is_debug: false,
            is_flat: true,
            portal_cooldown: 0,
        };
        let body = lp.encode();

        // Разбираем обратно нашим же курсором и сверяем поля и порядок.
        let mut r = ReadBuf::new(&body);
        assert_eq!(r.read_i32().unwrap(), 1); // entity_id
        assert!(!r.read_bool().unwrap()); // is_hardcore
        assert_eq!(r.read_varint().unwrap(), 1); // dim count
        assert_eq!(r.read_string().unwrap(), "minecraft:overworld");
        assert_eq!(r.read_varint().unwrap(), 20); // max players
        assert_eq!(r.read_varint().unwrap(), 10); // view
        assert_eq!(r.read_varint().unwrap(), 10); // sim
        assert!(!r.read_bool().unwrap()); // reduced debug
        assert!(r.read_bool().unwrap()); // respawn screen
        assert!(!r.read_bool().unwrap()); // limited crafting
        assert_eq!(r.read_string().unwrap(), "minecraft:overworld"); // dim type
        assert_eq!(r.read_string().unwrap(), "minecraft:overworld"); // dim name
        assert_eq!(r.read_i64().unwrap(), 0); // hashed seed
        assert_eq!(r.read_u8().unwrap(), 2); // game mode
        assert_eq!(r.read_i8().unwrap(), -1); // prev game mode
        assert!(!r.read_bool().unwrap()); // is_debug
        assert!(r.read_bool().unwrap()); // is_flat
        assert!(!r.read_bool().unwrap()); // has_death_location = false
        assert_eq!(r.read_varint().unwrap(), 0); // portal cooldown
        assert!(r.is_empty(), "лишних байт быть не должно");
    }

    #[test]
    fn keep_alive_bytes() {
        let body = encode_keep_alive(0x0102_0304_0506_0708);
        assert_eq!(body, vec![0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08]);
        // сервербаунд эхо
        assert_eq!(
            ServerboundKeepAlive::decode(&body).unwrap().id,
            0x0102_0304_0506_0708
        );
    }

    #[test]
    fn system_chat_appends_overlay_flag() {
        let body = encode_system_chat("hi", true);
        // последний байт — булев overlay = 1
        assert_eq!(*body.last().unwrap(), 1);
        // предшествующий ему — закрывающий TAG_End компонента
        assert_eq!(body[body.len() - 2], 0x00);
        assert_eq!(body[0], 0x0a); // корневой компаунд
    }

    #[test]
    fn sync_position_layout() {
        let body = encode_sync_player_position(1.0, 64.0, -2.0, 90.0, 0.0, 0x00, 42);
        let mut r = ReadBuf::new(&body);
        assert_eq!(r.read_f64().unwrap(), 1.0);
        assert_eq!(r.read_f64().unwrap(), 64.0);
        assert_eq!(r.read_f64().unwrap(), -2.0);
        assert_eq!(r.read_f32().unwrap(), 90.0);
        assert_eq!(r.read_f32().unwrap(), 0.0);
        assert_eq!(r.read_u8().unwrap(), 0);
        assert_eq!(r.read_varint().unwrap(), 42);
        assert!(r.is_empty());
    }

    #[test]
    fn disconnect_play_is_nbt() {
        let body = encode_disconnect_text("kicked");
        assert_eq!(body[0], 0x0a);
    }

    #[test]
    fn raw_serverbound_keeps_bytes() {
        let raw = RawServerbound::read_and_ignore(0x1234, &[9, 9]);
        assert_eq!(raw.id, 0x1234);
        assert_eq!(raw.body, vec![9, 9]);
    }
}
