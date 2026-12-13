//! Минимальный, но валидный по спецификации кодек реестров 1.20.4 для пакета `RegistryData`
//! (фаза Configuration).
//!
//! В 1.20.2+ сервер в фазе Configuration присылает единый сетевой NBT-компаунд, где каждый ключ — id
//! реестра, а значение — `{ type: <id>, value: [ { name, id, element } ] }`. Клиент требует, чтобы были
//! определены как минимум `minecraft:dimension_type`, `minecraft:worldgen/biome`, `minecraft:damage_type`
//! и `minecraft:chat_type`; измерение, в которое входит игрок, обязано присутствовать в
//! `dimension_type` со всеми обязательными полями кодека 1.20.4.
//!
//! ЧЕСТНО: сам кодек лишь сериализует это дерево в NBT (проверено юнит-тестами крейта протокола), а вот
//! полнота и корректность СОДЕРЖИМОГО реестра для входа реального клиента в мир подтверждается только живым
//! клиентом (см. доку `systematic-mc-protocol`). Здесь собраны поля по таблице протокола 765.

use systematic_mc_protocol::nbt::Nbt;

/// Короткая обёртка для строкового NBT.
fn s(v: &str) -> Nbt {
    Nbt::String(v.to_string())
}

/// Оборачивает записи реестра в структуру `{ type, value: [ { name, id, element } ] }`.
fn registry(reg_id: &str, entries: Vec<(String, i32, Nbt)>) -> Nbt {
    let values = entries
        .into_iter()
        .map(|(name, id, element)| {
            Nbt::Compound(vec![
                ("name".into(), Nbt::String(name)),
                ("id".into(), Nbt::Int(id)),
                ("element".into(), element),
            ])
        })
        .collect::<Vec<_>>();
    Nbt::Compound(vec![
        ("type".into(), s(reg_id)),
        ("value".into(), Nbt::List(values)),
    ])
}

/// `minecraft:dimension_type` с единственным измерением `minecraft:overworld` (все обязательные поля 1.20.4).
fn dimension_type_registry() -> Nbt {
    let overworld = Nbt::Compound(vec![
        ("has_skylight".into(), Nbt::Byte(1)),
        ("has_ceiling".into(), Nbt::Byte(0)),
        ("ultrawarm".into(), Nbt::Byte(0)),
        ("natural".into(), Nbt::Byte(1)),
        ("coordinate_scale".into(), Nbt::Double(1.0)),
        ("bed_works".into(), Nbt::Byte(1)),
        ("respawn_anchor_works".into(), Nbt::Byte(0)),
        ("min_y".into(), Nbt::Int(-64)),
        ("height".into(), Nbt::Int(384)),
        ("logical_height".into(), Nbt::Int(384)),
        ("infiniburn".into(), s("#minecraft:infiniburn_overworld")),
        ("effects".into(), s("minecraft:overworld")),
        ("ambient_light".into(), Nbt::Float(0.0)),
        ("piglin_safe".into(), Nbt::Byte(0)),
        ("has_raids".into(), Nbt::Byte(1)),
        // monster_spawn_light_level — IntProvider; константный int принимается кодеком.
        ("monster_spawn_light_level".into(), Nbt::Int(0)),
        ("monster_spawn_block_light_limit".into(), Nbt::Int(0)),
    ]);
    registry(
        "minecraft:dimension_type",
        vec![("minecraft:overworld".to_string(), 0, overworld)],
    )
}

/// `minecraft:worldgen/biome` с одним биомом `minecraft:plains` (обязательные поля биома 1.20.4).
fn biome_registry() -> Nbt {
    let mood_sound = Nbt::Compound(vec![
        ("tick_delay".into(), Nbt::Int(6000)),
        ("offset".into(), Nbt::Double(2.0)),
        ("sound".into(), s("minecraft:ambient.cave")),
        ("block_search_extent".into(), Nbt::Int(8)),
    ]);
    let effects = Nbt::Compound(vec![
        ("sky_color".into(), Nbt::Int(7_907_327)),
        ("water_fog_color".into(), Nbt::Int(329_011)),
        ("fog_color".into(), Nbt::Int(12_638_463)),
        ("water_color".into(), Nbt::Int(4_159_204)),
        ("mood_sound".into(), mood_sound),
    ]);
    let plains = Nbt::Compound(vec![
        ("has_precipitation".into(), Nbt::Byte(1)),
        ("temperature".into(), Nbt::Float(0.8)),
        ("downfall".into(), Nbt::Float(0.4)),
        ("effects".into(), effects),
    ]);
    registry(
        "minecraft:worldgen/biome",
        vec![("minecraft:plains".to_string(), 0, plains)],
    )
}

/// Один элемент `damage_type` с обязательными полями `message_id`, `exhaustion`, `scaling`.
fn damage_element(short_name: &str) -> Nbt {
    Nbt::Compound(vec![
        ("message_id".into(), s(short_name)),
        ("exhaustion".into(), Nbt::Float(0.1)),
        ("scaling".into(), s("when_caused_by_living_non_player")),
    ])
}

/// `minecraft:damage_type` — полный ванильный набор 1.20.4 (чтобы бэкенд/клиент не ссылался на отсутствующий
/// тип урона). Урон в лимбо не наносится, элементы одинаково-нейтральные.
fn damage_type_registry() -> Nbt {
    const NAMES: &[&str] = &[
        "arrow",
        "bad_respawn_point",
        "cactus",
        "cramming",
        "dragon_breath",
        "drown",
        "dry_out",
        "explosion",
        "fall",
        "falling_anvil",
        "falling_block",
        "falling_stalactite",
        "fireball",
        "fireworks",
        "fly_into_wall",
        "freeze",
        "generic",
        "generic_kill",
        "hot_floor",
        "in_fire",
        "in_wall",
        "indirect_magic",
        "lava",
        "lightning_bolt",
        "magic",
        "mob_attack",
        "mob_attack_no_aggro",
        "mob_projectile",
        "on_fire",
        "out_of_world",
        "outside_border",
        "player_attack",
        "player_explosion",
        "sonic_boom",
        "spit",
        "stalagmite",
        "starve",
        "sting",
        "sweet_berry_bush",
        "thorns",
        "thrown",
        "trident",
        "unattributed_fireball",
        "wither",
        "wither_skull",
    ];
    let entries = NAMES
        .iter()
        .enumerate()
        .map(|(i, &name)| (format!("minecraft:{name}"), i as i32, damage_element(name)))
        .collect::<Vec<_>>();
    registry("minecraft:damage_type", entries)
}

/// Декорация чата: `{ translation_key, parameters: [sender, content] }`.
fn chat_decoration(key: &str) -> Nbt {
    Nbt::Compound(vec![
        ("translation_key".into(), s(key)),
        (
            "parameters".into(),
            Nbt::List(vec![s("sender"), s("content")]),
        ),
    ])
}

/// Один элемент `chat_type` с обязательными `chat` и `narration`.
fn chat_element(chat_key: &str, narration_key: &str) -> Nbt {
    Nbt::Compound(vec![
        ("chat".into(), chat_decoration(chat_key)),
        ("narration".into(), chat_decoration(narration_key)),
    ])
}

/// `minecraft:chat_type` — ванильный набор типов чата 1.20.4.
fn chat_type_registry() -> Nbt {
    let types = [
        ("minecraft:chat", "chat.type.text", "chat.type.text.narrate"),
        (
            "minecraft:emote_command",
            "chat.type.emote",
            "chat.type.emote",
        ),
        (
            "minecraft:msg_command_incoming",
            "commands.message.display.incoming",
            "chat.type.text.narrate",
        ),
        (
            "minecraft:msg_command_outgoing",
            "commands.message.display.outgoing",
            "chat.type.text.narrate",
        ),
        (
            "minecraft:say_command",
            "chat.type.announcement",
            "chat.type.text.narrate",
        ),
        (
            "minecraft:team_msg_command_incoming",
            "chat.type.team.text",
            "chat.type.text.narrate",
        ),
        (
            "minecraft:team_msg_command_outgoing",
            "chat.type.team.sent",
            "chat.type.text.narrate",
        ),
    ];
    let entries = types
        .iter()
        .enumerate()
        .map(|(i, &(name, chat_key, narr_key))| {
            (name.to_string(), i as i32, chat_element(chat_key, narr_key))
        })
        .collect::<Vec<_>>();
    registry("minecraft:chat_type", entries)
}

/// Полный кодек реестров для `RegistryData`: dimension_type + biome + damage_type + chat_type.
pub fn registry_codec() -> Vec<(String, Nbt)> {
    vec![
        ("minecraft:dimension_type".into(), dimension_type_registry()),
        ("minecraft:worldgen/biome".into(), biome_registry()),
        ("minecraft:damage_type".into(), damage_type_registry()),
        ("minecraft:chat_type".into(), chat_type_registry()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use systematic_mc_protocol::packets::configuration;

    #[test]
    fn codec_has_all_required_registries() {
        let codec = registry_codec();
        let keys: Vec<&str> = codec.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"minecraft:dimension_type"));
        assert!(keys.contains(&"minecraft:worldgen/biome"));
        assert!(keys.contains(&"minecraft:damage_type"));
        assert!(keys.contains(&"minecraft:chat_type"));
    }

    #[test]
    fn codec_serializes_as_network_nbt() {
        // Корневой тег — безымянный Compound (0x0A), как требует сетевой NBT 1.20.2+.
        let body = configuration::encode_registry_data(&registry_codec());
        assert_eq!(body[0], 0x0a);
        assert!(body.len() > 100, "реестр не должен быть пустым");
    }
}
