// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.ipc;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertInstanceOf;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.EOFException;
import java.io.IOException;
import java.util.List;
import org.junit.jupiter.api.Test;

class IcpCodecTest {

    private static List<IcpMessage> sampleMessages() {
        return List.of(
                new IcpMessage.Hello(IcpCodec.PROTOCOL_VERSION),
                new IcpMessage.Register("lobby", "secret", "paper", "1.21.1", 4242),
                new IcpMessage.Register("x", "t", "fabric", null, null),
                new IcpMessage.RegisterAck(1000, "sess"),
                new IcpMessage.RegisterNack("неизвестный токен"),
                new IcpMessage.Heartbeat(7),
                new IcpMessage.HeartbeatAck(7),
                new IcpMessage.Metrics(19.98, 12, 1_234_567),
                new IcpMessage.Metrics(null, 0, 0),
                new IcpMessage.ConsoleOutput("Done (1.234s)!"),
                new IcpMessage.Command(1, "say привет"),
                new IcpMessage.CommandAck(1),
                new IcpMessage.PlayerSessionStart("Steve", "00000000-0000-0000-0000-000000000001"),
                new IcpMessage.PlayerSessionEnd("Steve", "00000000-0000-0000-0000-000000000001"),
                new IcpMessage.TransferRequest("00000000-0000-0000-0000-000000000001", 1001),
                new IcpMessage.Shutdown(),
                new IcpMessage.Error(42, "сбой"));
    }

    @Test
    void roundTripsEveryVariant() throws IOException {
        for (IcpMessage msg : sampleMessages()) {
            ByteArrayOutputStream buf = new ByteArrayOutputStream();
            IcpCodec.writeMessage(buf, msg);
            IcpMessage got = IcpCodec.readMessage(new ByteArrayInputStream(buf.toByteArray()), IcpCodec.MAX_MESSAGE_SIZE);
            assertEquals(msg, got);
        }
    }

    @Test
    void gamePacketBytesSurvive() throws IOException {
        byte[] payload = new byte[4096];
        for (int i = 0; i < payload.length; i++) {
            payload[i] = (byte) (i & 0xFF);
        }
        ByteArrayOutputStream buf = new ByteArrayOutputStream();
        IcpCodec.writeMessage(buf, new IcpMessage.GamePacket(payload));
        IcpMessage got = IcpCodec.readMessage(new ByteArrayInputStream(buf.toByteArray()), IcpCodec.MAX_MESSAGE_SIZE);
        assertInstanceOf(IcpMessage.GamePacket.class, got);
        assertArrayEquals(payload, ((IcpMessage.GamePacket) got).bytes());
    }

    @Test
    void writeRejectsOversizeMessage() {
        byte[] huge = new byte[IcpCodec.MAX_MESSAGE_SIZE + 1];
        ByteArrayOutputStream sink = new ByteArrayOutputStream();
        assertThrows(IOException.class,
                () -> IcpCodec.writeMessage(sink, new IcpMessage.GamePacket(huge)));
        assertTrue(sink.size() == 0, "ничего не должно писаться для слишком большого кадра");
    }

    @Test
    void readRejectsOversizeLength() {
        ByteArrayOutputStream framed = new ByteArrayOutputStream();
        framed.write(0);
        framed.write(0);
        framed.write(0x27);
        framed.write(0x10); // 10000
        for (int i = 0; i < 16; i++) {
            framed.write(0);
        }
        IOException e = assertThrows(IOException.class,
                () -> IcpCodec.readMessage(new ByteArrayInputStream(framed.toByteArray()), 1024));
        assertTrue(!(e instanceof EOFException));
    }

    @Test
    void readRejectsGarbagePayload() {
        byte[] garbage = new byte[32];
        java.util.Arrays.fill(garbage, (byte) 0xFF);
        ByteArrayOutputStream framed = new ByteArrayOutputStream();
        framed.write((garbage.length >>> 24) & 0xFF);
        framed.write((garbage.length >>> 16) & 0xFF);
        framed.write((garbage.length >>> 8) & 0xFF);
        framed.write(garbage.length & 0xFF);
        framed.writeBytes(garbage);
        assertThrows(IOException.class,
                () -> IcpCodec.readMessage(new ByteArrayInputStream(framed.toByteArray()), IcpCodec.MAX_MESSAGE_SIZE));
    }

    @Test
    void readHandlesTruncatedFrame() {
        ByteArrayOutputStream framed = new ByteArrayOutputStream();
        framed.write(0);
        framed.write(0);
        framed.write(0);
        framed.write(100); // declares 100 bytes
        framed.writeBytes(new byte[]{1, 2, 3, 4}); // only 4 follow
        assertThrows(EOFException.class,
                () -> IcpCodec.readMessage(new ByteArrayInputStream(framed.toByteArray()), IcpCodec.MAX_MESSAGE_SIZE));
    }

    @Test
    void readHandlesCleanEof() {
        assertThrows(EOFException.class,
                () -> IcpCodec.readMessage(new ByteArrayInputStream(new byte[0]), IcpCodec.MAX_MESSAGE_SIZE));
    }
}
