// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.packets;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.systematic.protocol.PacketBuffer;
import java.util.List;
import java.util.UUID;
import org.junit.jupiter.api.Test;

/** Порт тестов {@code packets/login.rs}, включая детали 765 (LoginSuccess без хвостового булева). */
class LoginTest {

    @Test
    void loginStartDecode() {
        PacketBuffer body = new PacketBuffer();
        body.writeString("Steve");
        body.writeUuid(new UUID(0L, 0x1234L));
        Login.LoginStart ls = Login.LoginStart.decode(body.toByteArray());
        assertEquals("Steve", ls.name());
        assertEquals(new UUID(0L, 0x1234L), ls.uuid());
    }

    @Test
    void loginSuccessNoPropertiesBytes() {
        byte[] body = Login.encodeLoginSuccess(new UUID(0L, 0L), "Steve", List.of());
        // 16 байт UUID (все нули) + VarInt(5)+"Steve" + VarInt(0) свойств, БЕЗ хвостового булева.
        PacketBuffer expected = new PacketBuffer();
        for (int i = 0; i < 16; i++) {
            expected.writeByte(0);
        }
        expected.writeByte(5);
        expected.writeBytes("Steve".getBytes(java.nio.charset.StandardCharsets.UTF_8));
        expected.writeByte(0); // property count
        assertArrayEquals(expected.toByteArray(), body);
        // Критично для 765: длина ровно 16+1+5+1, без лишнего байта.
        assertEquals(16 + 1 + 5 + 1, body.length);
    }

    @Test
    void loginSuccessWithSignedProperty() {
        List<Login.Property> props = List.of(new Login.Property("textures", "base64data", "sig"));
        byte[] body = Login.encodeLoginSuccess(new UUID(0L, 0L), "A", props);
        PacketBuffer r = PacketBuffer.wrap(body);
        assertEquals(new UUID(0L, 0L), r.readUuid());
        assertEquals("A", r.readString(PacketBuffer.MAX_STRING_BYTES));
        assertEquals(1, r.readVarInt());
        assertEquals("textures", r.readString(PacketBuffer.MAX_STRING_BYTES));
        assertEquals("base64data", r.readString(PacketBuffer.MAX_STRING_BYTES));
        assertTrue(r.readBoolean());
        assertEquals("sig", r.readString(PacketBuffer.MAX_STRING_BYTES));
        assertTrue(r.isEmpty());
    }

    @Test
    void setCompressionBytes() {
        assertArrayEquals(new byte[] {(byte) 0x80, 0x02}, Login.encodeSetCompression(256));
    }

    @Test
    void loginAcknowledgedEmpty() {
        assertTrue(Login.decodeLoginAcknowledged(new byte[] {}));
        assertFalse(Login.decodeLoginAcknowledged(new byte[] {1}));
    }
}
