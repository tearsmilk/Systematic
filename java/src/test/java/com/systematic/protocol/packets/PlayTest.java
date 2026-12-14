// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.packets;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.systematic.protocol.PacketBuffer;
import java.util.List;
import org.junit.jupiter.api.Test;

/** Порт тестов {@code packets/play.rs}: байтовая раскладка Login(play), KeepAlive, system chat, sync position. */
class PlayTest {

    @Test
    void loginPlayByteLayout() {
        Play.LoginPlay lp = new Play.LoginPlay(
                1, // entity_id
                false, // is_hardcore
                List.of("minecraft:overworld"),
                20, // max_players
                10, // view_distance
                10, // simulation_distance
                false, // reduced_debug_info
                true, // enable_respawn_screen
                false, // do_limited_crafting
                "minecraft:overworld", // dimension_type
                "minecraft:overworld", // dimension_name
                0L, // hashed_seed
                2, // game_mode (adventure)
                -1, // previous_game_mode
                false, // is_debug
                true, // is_flat
                0); // portal_cooldown
        byte[] body = lp.encode();

        // Разбираем обратно нашим же курсором и сверяем поля и порядок.
        PacketBuffer r = PacketBuffer.wrap(body);
        assertEquals(1, r.readInt()); // entity_id
        assertFalse(r.readBoolean()); // is_hardcore
        assertEquals(1, r.readVarInt()); // dim count
        assertEquals("minecraft:overworld", r.readString(PacketBuffer.MAX_STRING_BYTES));
        assertEquals(20, r.readVarInt()); // max players
        assertEquals(10, r.readVarInt()); // view
        assertEquals(10, r.readVarInt()); // sim
        assertFalse(r.readBoolean()); // reduced debug
        assertTrue(r.readBoolean()); // respawn screen
        assertFalse(r.readBoolean()); // limited crafting
        assertEquals("minecraft:overworld", r.readString(PacketBuffer.MAX_STRING_BYTES)); // dim type
        assertEquals("minecraft:overworld", r.readString(PacketBuffer.MAX_STRING_BYTES)); // dim name
        assertEquals(0L, r.readLong()); // hashed seed
        assertEquals(2, r.readByte()); // game mode
        assertEquals(-1, r.readSignedByte()); // prev game mode
        assertFalse(r.readBoolean()); // is_debug
        assertTrue(r.readBoolean()); // is_flat
        assertFalse(r.readBoolean()); // has_death_location = false
        assertEquals(0, r.readVarInt()); // portal cooldown
        assertTrue(r.isEmpty(), "лишних байт быть не должно");
    }

    @Test
    void keepAliveBytes() {
        byte[] body = Play.encodeKeepAlive(0x0102_0304_0506_0708L);
        assertArrayEquals(new byte[] {0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08}, body);
        // сервербаунд эхо
        assertEquals(0x0102_0304_0506_0708L, Play.ServerboundKeepAlive.decode(body).id());
    }

    @Test
    void systemChatAppendsOverlayFlag() {
        byte[] body = Play.encodeSystemChat("hi", true);
        // последний байт — булев overlay = 1
        assertEquals(1, body[body.length - 1]);
        // предшествующий ему — закрывающий TAG_End компонента
        assertEquals(0x00, body[body.length - 2]);
        assertEquals(0x0a, body[0]); // корневой компаунд
    }

    @Test
    void syncPositionLayout() {
        byte[] body = Play.encodeSyncPlayerPosition(1.0, 64.0, -2.0, 90.0f, 0.0f, 0x00, 42);
        PacketBuffer r = PacketBuffer.wrap(body);
        assertEquals(1.0, r.readDouble());
        assertEquals(64.0, r.readDouble());
        assertEquals(-2.0, r.readDouble());
        assertEquals(90.0f, r.readFloat());
        assertEquals(0.0f, r.readFloat());
        assertEquals(0, r.readByte());
        assertEquals(42, r.readVarInt());
        assertTrue(r.isEmpty());
    }

    @Test
    void disconnectPlayIsNbt() {
        byte[] body = Play.encodeDisconnectText("kicked");
        assertEquals(0x0a, body[0]);
    }

    @Test
    void rawServerboundKeepsBytes() {
        Play.RawServerbound raw = Play.RawServerbound.readAndIgnore(0x1234, new byte[] {9, 9});
        assertEquals(0x1234, raw.id());
        assertArrayEquals(new byte[] {9, 9}, raw.body());
    }
}
