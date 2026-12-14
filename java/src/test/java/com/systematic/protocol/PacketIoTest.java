// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import org.junit.jupiter.api.Test;

/**
 * Порт тестов {@code frame.rs}: round-trip без сжатия и со сжатием (малый несжатый / большой zlib),
 * смешанная последовательность, отбраковка кадра сверх лимита без зависания, отбраковка пустого кадра.
 *
 * <p>В Java-порту {@code readPacket()} возвращает весь payload (VarInt(id)+body), поэтому тесты
 * формируют payload из id+body и сверяют полный массив.
 */
class PacketIoTest {

    private static final InputStream EMPTY_IN = new ByteArrayInputStream(new byte[0]);
    private static final OutputStream NULL_OUT = OutputStream.nullOutputStream();

    private static byte[] payload(int id, byte[] body) throws IOException {
        ByteArrayOutputStream p = new ByteArrayOutputStream();
        VarInts.writeVarInt(p, id);
        p.write(body);
        return p.toByteArray();
    }

    /** Пишет один пакет через PacketIo (с нужным порогом) и возвращает сырые байты кадра. */
    private static byte[] frame(int id, byte[] body, int threshold) throws IOException {
        ByteArrayOutputStream sink = new ByteArrayOutputStream();
        PacketIo writer = new PacketIo(EMPTY_IN, sink);
        if (threshold >= 0) {
            writer.enableCompression(threshold);
        }
        writer.writePacket(payload(id, body));
        return sink.toByteArray();
    }

    private static PacketIo reader(byte[] frameBytes, int threshold) {
        PacketIo r = new PacketIo(new ByteArrayInputStream(frameBytes), NULL_OUT);
        if (threshold >= 0) {
            r.enableCompression(threshold);
        }
        return r;
    }

    @Test
    void roundTripUncompressed() throws IOException {
        byte[] body = {1, 2, 3, 4, 5};
        byte[] frame = frame(0x2a, body, -1);
        byte[] got = reader(frame, -1).readPacket();
        assertArrayEquals(payload(0x2a, body), got);
    }

    @Test
    void roundTripCompressedSmallStaysUncompressed() throws IOException {
        // Маленький пакет: ниже порога, data_len == 0, без сжатия.
        byte[] body = new byte[10];
        java.util.Arrays.fill(body, (byte) 7);
        byte[] frame = frame(0x05, body, 64);
        byte[] got = reader(frame, 64).readPacket();
        assertArrayEquals(payload(0x05, body), got);
    }

    @Test
    void roundTripCompressedLargeIsZlib() throws IOException {
        // Большой, хорошо сжимаемый пакет: выше порога -> zlib.
        byte[] body = new byte[5000];
        java.util.Arrays.fill(body, (byte) 0xab);
        byte[] frame = frame(0x29, body, 64);
        byte[] got = reader(frame, 64).readPacket();
        assertArrayEquals(payload(0x29, body), got);
    }

    @Test
    void bothModesMixedSequence() throws IOException {
        byte[] small = new byte[10];
        java.util.Arrays.fill(small, (byte) 1);
        byte[] large = new byte[4000];
        for (int i = 0; i < 1000; i++) {
            large[i * 4] = (byte) (i >>> 24);
            large[i * 4 + 1] = (byte) (i >>> 16);
            large[i * 4 + 2] = (byte) (i >>> 8);
            large[i * 4 + 3] = (byte) i;
        }

        ByteArrayOutputStream sink = new ByteArrayOutputStream();
        PacketIo writer = new PacketIo(EMPTY_IN, sink);
        writer.enableCompression(256);
        writer.writePacket(payload(1, small));
        writer.writePacket(payload(2, large));

        PacketIo r = reader(sink.toByteArray(), 256);
        assertArrayEquals(payload(1, small), r.readPacket());
        assertArrayEquals(payload(2, large), r.readPacket());
    }

    @Test
    void oversizeFrameIsRejectedWithoutHang() throws IOException {
        // VarInt(1_000_000) = заведомо больше max=1024.
        ByteArrayOutputStream hdr = new ByteArrayOutputStream();
        VarInts.writeVarInt(hdr, 1_000_000);
        PacketIo server = new PacketIo(new ByteArrayInputStream(hdr.toByteArray()), NULL_OUT, 1024);
        assertThrows(IOException.class, server::readPacket);
    }

    @Test
    void emptyFrameIsRejected() throws IOException {
        ByteArrayOutputStream hdr = new ByteArrayOutputStream();
        VarInts.writeVarInt(hdr, 0);
        PacketIo server = new PacketIo(new ByteArrayInputStream(hdr.toByteArray()), NULL_OUT, 1024);
        assertThrows(IOException.class, server::readPacket);
    }
}
