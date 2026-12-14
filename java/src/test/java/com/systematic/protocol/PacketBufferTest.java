// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.nio.charset.StandardCharsets;
import java.util.UUID;
import org.junit.jupiter.api.Test;

/** Порт тестов {@code types.rs}: строки, UUID, фиксированные целые, float, underrun, префиксные байты. */
class PacketBufferTest {

    @Test
    void stringRoundTripAscii() {
        PacketBuffer b = new PacketBuffer();
        b.writeString("localhost");
        byte[] bytes = b.toByteArray();
        // VarInt(9) + "localhost"
        assertEquals(9, bytes[0]);
        assertArrayEquals("localhost".getBytes(StandardCharsets.UTF_8),
                java.util.Arrays.copyOfRange(bytes, 1, bytes.length));
        PacketBuffer r = PacketBuffer.wrap(bytes);
        assertEquals("localhost", r.readString(PacketBuffer.MAX_STRING_BYTES));
        assertTrue(r.isEmpty());
    }

    @Test
    void stringRoundTripMultibyte() {
        // Кириллица: каждая буква 2 байта в UTF-8.
        String s = "Привет, мир";
        PacketBuffer b = new PacketBuffer();
        b.writeString(s);
        byte[] bytes = b.toByteArray();
        assertEquals(s.getBytes(StandardCharsets.UTF_8).length, bytes[0] & 0xFF);
        assertEquals(s, PacketBuffer.wrap(bytes).readString(PacketBuffer.MAX_STRING_BYTES));

        // Эмодзи (4 байта).
        String e = "mc✈🚀";
        PacketBuffer b2 = new PacketBuffer();
        b2.writeString(e);
        assertEquals(e, PacketBuffer.wrap(b2.toByteArray()).readString(PacketBuffer.MAX_STRING_BYTES));
    }

    @Test
    void stringRejectsBadUtf8() {
        // VarInt(2) + невалидный UTF-8.
        byte[] b = {0x02, (byte) 0xff, (byte) 0xfe};
        PacketBuffer r = PacketBuffer.wrap(b);
        assertThrows(ProtocolDecodeException.class, () -> r.readString(PacketBuffer.MAX_STRING_BYTES));
    }

    @Test
    void stringRejectsOverCapOnReadAndWrite() {
        // Чтение: VarInt-длина больше maxLen.
        PacketBuffer src = new PacketBuffer();
        src.writeString("abcdef");
        PacketBuffer r = PacketBuffer.wrap(src.toByteArray());
        assertThrows(ProtocolDecodeException.class, () -> r.readString(3));
        // Запись с проверкой потолка.
        PacketBuffer w = new PacketBuffer();
        assertThrows(IllegalArgumentException.class, () -> w.writeString("abcdef", 3));
    }

    @Test
    void uuidRoundTripKnownBytes() {
        UUID uuid = new UUID(0x0011_2233_4455_6677L, 0x8899_aabb_ccdd_eeffL);
        PacketBuffer b = new PacketBuffer();
        b.writeUuid(uuid);
        assertArrayEquals(new byte[] {
                0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77,
                (byte) 0x88, (byte) 0x99, (byte) 0xaa, (byte) 0xbb,
                (byte) 0xcc, (byte) 0xdd, (byte) 0xee, (byte) 0xff
        }, b.toByteArray());
        assertEquals(uuid, PacketBuffer.wrap(b.toByteArray()).readUuid());
    }

    @Test
    void fixedIntsBigEndian() {
        PacketBuffer b = new PacketBuffer();
        b.writeUnsignedShort(25565);
        assertArrayEquals(new byte[] {0x63, (byte) 0xdd}, b.toByteArray());
        assertEquals(25565, PacketBuffer.wrap(b.toByteArray()).readUnsignedShort());

        PacketBuffer b2 = new PacketBuffer();
        b2.writeLong(-2L);
        assertArrayEquals(new byte[] {(byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff,
                (byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xfe}, b2.toByteArray());
    }

    @Test
    void floatsRoundTrip() {
        PacketBuffer b = new PacketBuffer();
        b.writeFloat(1.5f);
        b.writeDouble(-3.25);
        PacketBuffer r = PacketBuffer.wrap(b.toByteArray());
        assertEquals(1.5f, r.readFloat());
        assertEquals(-3.25, r.readDouble());
    }

    @Test
    void underrunThrowsAndDoesNotAdvance() {
        byte[] b = {0x00, 0x01};
        PacketBuffer r = PacketBuffer.wrap(b);
        assertThrows(ProtocolDecodeException.class, r::readInt); // нужно 4 байта, есть 2
        // курсор не должен сдвинуться на неудачном чтении
        assertEquals(2, r.remaining());
    }

    @Test
    void prefixedBytesRoundTrip() {
        PacketBuffer b = new PacketBuffer();
        b.writePrefixedBytes(new byte[] {9, 8, 7});
        assertArrayEquals(new byte[] {3, 9, 8, 7}, b.toByteArray());
        assertArrayEquals(new byte[] {9, 8, 7}, PacketBuffer.wrap(b.toByteArray()).readPrefixedBytes());
    }

    @Test
    void signedAndUnsignedByte() {
        PacketBuffer b = new PacketBuffer();
        b.writeByte(-1); // 0xFF
        b.writeByte(0x7f);
        PacketBuffer r = PacketBuffer.wrap(b.toByteArray());
        assertEquals(255, r.readByte()); // unsigned
        assertEquals(0x7f, r.readByte());
        PacketBuffer r2 = PacketBuffer.wrap(b.toByteArray());
        assertEquals(-1, r2.readSignedByte()); // signed
    }
}
