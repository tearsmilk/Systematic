// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import org.junit.jupiter.api.Test;

/** Порт тестов {@code varint.rs}: VarInt/VarLong по эталонным байтам, round-trip, отбраковка overlong. */
class VarIntsTest {

    private static byte[] enc(int value) throws IOException {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        VarInts.writeVarInt(b, value);
        return b.toByteArray();
    }

    private static byte[] encLong(long value) throws IOException {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        VarInts.writeVarLong(b, value);
        return b.toByteArray();
    }

    private static int dec(byte[] bytes) throws IOException {
        return VarInts.readVarInt(new ByteArrayInputStream(bytes));
    }

    @Test
    void varintKnownBytes() throws IOException {
        assertArrayEquals(new byte[] {0x00}, enc(0));
        assertArrayEquals(new byte[] {0x01}, enc(1));
        assertArrayEquals(new byte[] {0x02}, enc(2));
        assertArrayEquals(new byte[] {0x7f}, enc(127));
        assertArrayEquals(new byte[] {(byte) 0x80, 0x01}, enc(128));
        assertArrayEquals(new byte[] {(byte) 0xff, 0x01}, enc(255));
        assertArrayEquals(new byte[] {(byte) 0xdd, (byte) 0xc7, 0x01}, enc(25565));
        assertArrayEquals(new byte[] {(byte) 0xff, (byte) 0xff, 0x7f}, enc(2097151));
        assertArrayEquals(new byte[] {(byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff, 0x07}, enc(2147483647));
        assertArrayEquals(new byte[] {(byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff, 0x0f}, enc(-1));
        assertArrayEquals(new byte[] {(byte) 0x80, (byte) 0x80, (byte) 0x80, (byte) 0x80, 0x08}, enc(-2147483648));
    }

    @Test
    void varintRoundTrip() throws IOException {
        int[] values = {0, 1, 127, 128, 255, 25565, 2097151, 2147483647, -1, Integer.MIN_VALUE};
        for (int v : values) {
            byte[] bytes = enc(v);
            assertEquals(v, dec(bytes));
            assertEquals(bytes.length, VarInts.varIntSize(v));
        }
    }

    @Test
    void varintRejectsOverlongAndIncomplete() {
        // 6 байт с продолжением — переполнение.
        assertThrows(IOException.class,
                () -> dec(new byte[] {(byte) 0x80, (byte) 0x80, (byte) 0x80, (byte) 0x80, (byte) 0x80, 0x01}));
        // Обрыв на середине.
        assertThrows(IOException.class, () -> dec(new byte[] {(byte) 0x80}));
        // Пустой буфер.
        assertThrows(IOException.class, () -> dec(new byte[] {}));
    }

    @Test
    void varlongKnownBytes() throws IOException {
        assertArrayEquals(new byte[] {0x00}, encLong(0));
        assertArrayEquals(new byte[] {0x7f}, encLong(127));
        assertArrayEquals(new byte[] {(byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff, 0x07}, encLong(2147483647));
        assertArrayEquals(
                new byte[] {(byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff,
                        (byte) 0xff, (byte) 0xff, 0x7f},
                encLong(9223372036854775807L));
        assertArrayEquals(
                new byte[] {(byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff,
                        (byte) 0xff, (byte) 0xff, (byte) 0xff, 0x01},
                encLong(-1));
    }

    @Test
    void varlongRoundTrip() throws IOException {
        long[] values = {0L, 1, 127, 128, 255, 2147483647L, Long.MAX_VALUE, -1, Long.MIN_VALUE};
        for (long v : values) {
            byte[] bytes = encLong(v);
            assertEquals(v, VarInts.readVarLong(new ByteArrayInputStream(bytes)));
        }
    }

    @Test
    void varlongRejectsOverlong() {
        byte[] bad = {(byte) 0x80, (byte) 0x80, (byte) 0x80, (byte) 0x80, (byte) 0x80, (byte) 0x80,
                (byte) 0x80, (byte) 0x80, (byte) 0x80, (byte) 0x80, 0x01};
        assertThrows(IOException.class, () -> VarInts.readVarLong(new ByteArrayInputStream(bad)));
    }

    @Test
    void streamVarintReadsExactBytes() throws IOException {
        int[] values = {0, 1, 127, 128, 25565, 2147483647, -1, Integer.MIN_VALUE};
        for (int v : values) {
            byte[] bytes = enc(v);
            ByteArrayInputStream in = new ByteArrayInputStream(bytes);
            assertEquals(v, VarInts.readVarInt(in));
            assertEquals(0, in.available(), "должны прочитать ровно VarInt");
        }
    }

    @Test
    void streamVarintOverlongErrors() {
        byte[] bad = {(byte) 0x80, (byte) 0x80, (byte) 0x80, (byte) 0x80, (byte) 0x80, 0x01};
        assertThrows(IOException.class, () -> VarInts.readVarInt(new ByteArrayInputStream(bad)));
    }

    @Test
    void streamVarlongReadsExactBytes() throws IOException {
        long[] values = {0L, 1, 127, 2147483647L, Long.MAX_VALUE, -1, Long.MIN_VALUE};
        for (long v : values) {
            byte[] bytes = encLong(v);
            ByteArrayInputStream in = new ByteArrayInputStream(bytes);
            assertEquals(v, VarInts.readVarLong(in));
            assertEquals(0, in.available());
        }
    }
}
