// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.gateway;

import com.systematic.protocol.nbt.Nbt;

import java.util.ArrayList;
import java.util.List;

/**
 * A minimal but spec-valid 1.20.4 registry codec for the {@code RegistryData} packet (Configuration phase).
 * In 1.20.2+ the server sends one network NBT compound where each key is a registry id and the value is
 * {@code { type, value: [ { name, id, element } ] }}. The client requires at least {@code dimension_type},
 * {@code worldgen/biome}, {@code damage_type} and {@code chat_type}, and the dimension the player joins must
 * be present with all required 1.20.4 fields.
 *
 * <p>HONEST: this only serializes the tree to NBT (the protocol codec is unit-tested); whether the registry
 * CONTENT is complete enough for a real client to enter the world is validated only by a live client.
 */
public final class Registry {
    private Registry() {
    }

    private static Nbt.Field f(String name, Nbt value) {
        return new Nbt.Field(name, value);
    }

    private static Nbt s(String v) {
        return new Nbt.Str(v);
    }

    /** One registry entry {@code { name, id, element }}. */
    private record Entry(String name, int id, Nbt element) {
    }

    /** Wraps entries into {@code { type, value: [ ... ] }}. */
    private static Nbt registry(String regId, List<Entry> entries) {
        List<Nbt> values = new ArrayList<>();
        for (Entry e : entries) {
            values.add(new Nbt.Compound(List.of(
                    f("name", new Nbt.Str(e.name())),
                    f("id", new Nbt.Int(e.id())),
                    f("element", e.element()))));
        }
        return new Nbt.Compound(List.of(
                f("type", s(regId)),
                f("value", new Nbt.List_(values))));
    }

    private static Nbt dimensionTypeRegistry() {
        Nbt overworld = new Nbt.Compound(List.of(
                f("has_skylight", new Nbt.Byte((byte) 1)),
                f("has_ceiling", new Nbt.Byte((byte) 0)),
                f("ultrawarm", new Nbt.Byte((byte) 0)),
                f("natural", new Nbt.Byte((byte) 1)),
                f("coordinate_scale", new Nbt.Double(1.0)),
                f("bed_works", new Nbt.Byte((byte) 1)),
                f("respawn_anchor_works", new Nbt.Byte((byte) 0)),
                f("min_y", new Nbt.Int(-64)),
                f("height", new Nbt.Int(384)),
                f("logical_height", new Nbt.Int(384)),
                f("infiniburn", s("#minecraft:infiniburn_overworld")),
                f("effects", s("minecraft:overworld")),
                f("ambient_light", new Nbt.Float(0.0f)),
                f("piglin_safe", new Nbt.Byte((byte) 0)),
                f("has_raids", new Nbt.Byte((byte) 1)),
                f("monster_spawn_light_level", new Nbt.Int(0)),
                f("monster_spawn_block_light_limit", new Nbt.Int(0))));
        return registry("minecraft:dimension_type", List.of(new Entry("minecraft:overworld", 0, overworld)));
    }

    private static Nbt biomeRegistry() {
        Nbt moodSound = new Nbt.Compound(List.of(
                f("tick_delay", new Nbt.Int(6000)),
                f("offset", new Nbt.Double(2.0)),
                f("sound", s("minecraft:ambient.cave")),
                f("block_search_extent", new Nbt.Int(8))));
        Nbt effects = new Nbt.Compound(List.of(
                f("sky_color", new Nbt.Int(7_907_327)),
                f("water_fog_color", new Nbt.Int(329_011)),
                f("fog_color", new Nbt.Int(12_638_463)),
                f("water_color", new Nbt.Int(4_159_204)),
                f("mood_sound", moodSound)));
        Nbt plains = new Nbt.Compound(List.of(
                f("has_precipitation", new Nbt.Byte((byte) 1)),
                f("temperature", new Nbt.Float(0.8f)),
                f("downfall", new Nbt.Float(0.4f)),
                f("effects", effects)));
        return registry("minecraft:worldgen/biome", List.of(new Entry("minecraft:plains", 0, plains)));
    }

    private static Nbt damageElement(String shortName) {
        return new Nbt.Compound(List.of(
                f("message_id", s(shortName)),
                f("exhaustion", new Nbt.Float(0.1f)),
                f("scaling", s("when_caused_by_living_non_player"))));
    }

    private static Nbt damageTypeRegistry() {
        String[] names = {
                "arrow", "bad_respawn_point", "cactus", "cramming", "dragon_breath", "drown", "dry_out",
                "explosion", "fall", "falling_anvil", "falling_block", "falling_stalactite", "fireball",
                "fireworks", "fly_into_wall", "freeze", "generic", "generic_kill", "hot_floor", "in_fire",
                "in_wall", "indirect_magic", "lava", "lightning_bolt", "magic", "mob_attack",
                "mob_attack_no_aggro", "mob_projectile", "on_fire", "out_of_world", "outside_border",
                "player_attack", "player_explosion", "sonic_boom", "spit", "stalagmite", "starve", "sting",
                "sweet_berry_bush", "thorns", "thrown", "trident", "unattributed_fireball", "wither",
                "wither_skull"};
        List<Entry> entries = new ArrayList<>();
        for (int i = 0; i < names.length; i++) {
            entries.add(new Entry("minecraft:" + names[i], i, damageElement(names[i])));
        }
        return registry("minecraft:damage_type", entries);
    }

    private static Nbt chatDecoration(String key) {
        return new Nbt.Compound(List.of(
                f("translation_key", s(key)),
                f("parameters", new Nbt.List_(List.of(s("sender"), s("content"))))));
    }

    private static Nbt chatElement(String chatKey, String narrationKey) {
        return new Nbt.Compound(List.of(
                f("chat", chatDecoration(chatKey)),
                f("narration", chatDecoration(narrationKey))));
    }

    private static Nbt chatTypeRegistry() {
        String[][] types = {
                {"minecraft:chat", "chat.type.text", "chat.type.text.narrate"},
                {"minecraft:emote_command", "chat.type.emote", "chat.type.emote"},
                {"minecraft:msg_command_incoming", "commands.message.display.incoming", "chat.type.text.narrate"},
                {"minecraft:msg_command_outgoing", "commands.message.display.outgoing", "chat.type.text.narrate"},
                {"minecraft:say_command", "chat.type.announcement", "chat.type.text.narrate"},
                {"minecraft:team_msg_command_incoming", "chat.type.team.text", "chat.type.text.narrate"},
                {"minecraft:team_msg_command_outgoing", "chat.type.team.sent", "chat.type.text.narrate"}};
        List<Entry> entries = new ArrayList<>();
        for (int i = 0; i < types.length; i++) {
            entries.add(new Entry(types[i][0], i, chatElement(types[i][1], types[i][2])));
        }
        return registry("minecraft:chat_type", entries);
    }

    /** The full registry codec for {@code RegistryData}: dimension_type + biome + damage_type + chat_type. */
    public static List<Nbt.Field> registryCodec() {
        return List.of(
                f("minecraft:dimension_type", dimensionTypeRegistry()),
                f("minecraft:worldgen/biome", biomeRegistry()),
                f("minecraft:damage_type", damageTypeRegistry()),
                f("minecraft:chat_type", chatTypeRegistry()));
    }
}
