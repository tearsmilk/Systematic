// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.ipc;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

/**
 * Self-written ICP wire codec: a length-prefixed frame (big-endian {@code u32} byte length followed by a
 * tagged binary body). Both directions enforce {@link #MAX_MESSAGE_SIZE} because every byte from a peer is
 * untrusted. Oversize/garbage surfaces as {@link IOException}; a short/empty stream as {@link java.io.EOFException}.
 */
public final class IcpCodec {
    /** The ICP wire version. Bumped on any incompatible change. */
    public static final int PROTOCOL_VERSION = 1;

    /** Hard cap on a single encoded ICP message (8 MiB). */
    public static final int MAX_MESSAGE_SIZE = 8 * 1024 * 1024;

    private IcpCodec() {
    }

    /** Writes one framed message. Refuses (before writing anything) to emit a frame over the size cap. */
    public static void writeMessage(OutputStream out, IcpMessage msg) throws IOException {
        ByteArrayOutputStream body = new ByteArrayOutputStream();
        encode(new DataOutputStream(body), msg);
        byte[] b = body.toByteArray();
        if (b.length > MAX_MESSAGE_SIZE) {
            throw new IOException("сообщение ICP превышает лимит: " + b.length + " > " + MAX_MESSAGE_SIZE + " байт");
        }
        DataOutputStream d = new DataOutputStream(out);
        d.writeInt(b.length);
        d.write(b);
        d.flush();
    }

    /** Reads one framed message, rejecting a declared length above {@code maxLen} without allocating it. */
    public static IcpMessage readMessage(InputStream in, int maxLen) throws IOException {
        DataInputStream dis = new DataInputStream(in);
        int lenRaw = dis.readInt(); // EOFException here = clean EOF before a frame
        long len = lenRaw & 0xFFFFFFFFL;
        if (len > maxLen) {
            throw new IOException("длина кадра ICP превышает лимит: " + len + " > " + maxLen);
        }
        byte[] buf = new byte[(int) len];
        dis.readFully(buf); // EOFException here = truncated frame
        return decode(buf);
    }

    // ---- encoding ----

    private static void encode(DataOutputStream d, IcpMessage msg) throws IOException {
        switch (msg) {
            case IcpMessage.Hello m -> {
                d.writeByte(0);
                d.writeInt(m.protocol());
            }
            case IcpMessage.Register m -> {
                d.writeByte(1);
                writeStr(d, m.server());
                writeStr(d, m.token());
                writeStr(d, m.coreKind());
                writeOptStr(d, m.mcVersion());
                writeOptInt(d, m.pid());
            }
            case IcpMessage.RegisterAck m -> {
                d.writeByte(2);
                d.writeInt(m.virtualPort());
                writeStr(d, m.sessionToken());
            }
            case IcpMessage.RegisterNack m -> {
                d.writeByte(3);
                writeStr(d, m.reason());
            }
            case IcpMessage.Heartbeat m -> {
                d.writeByte(4);
                d.writeLong(m.seq());
            }
            case IcpMessage.HeartbeatAck m -> {
                d.writeByte(5);
                d.writeLong(m.seq());
            }
            case IcpMessage.Metrics m -> {
                d.writeByte(6);
                writeOptDouble(d, m.tps());
                d.writeInt(m.players());
                d.writeLong(m.usedBytes());
            }
            case IcpMessage.ConsoleOutput m -> {
                d.writeByte(7);
                writeStr(d, m.line());
            }
            case IcpMessage.Command m -> {
                d.writeByte(8);
                d.writeLong(m.id());
                writeStr(d, m.line());
            }
            case IcpMessage.CommandAck m -> {
                d.writeByte(9);
                d.writeLong(m.id());
            }
            case IcpMessage.PlayerSessionStart m -> {
                d.writeByte(10);
                writeStr(d, m.player());
                writeStr(d, m.uuid());
            }
            case IcpMessage.PlayerSessionEnd m -> {
                d.writeByte(11);
                writeStr(d, m.player());
                writeStr(d, m.uuid());
            }
            case IcpMessage.TransferRequest m -> {
                d.writeByte(12);
                writeStr(d, m.uuid());
                d.writeInt(m.targetVirtualPort());
            }
            case IcpMessage.GamePacket m -> {
                d.writeByte(13);
                byte[] b = m.bytes();
                d.writeInt(b.length);
                d.write(b);
            }
            case IcpMessage.Shutdown m -> d.writeByte(14);
            case IcpMessage.Error m -> {
                d.writeByte(15);
                d.writeInt(m.code());
                writeStr(d, m.message());
            }
        }
    }

    // ---- decoding ----

    private static IcpMessage decode(byte[] buf) throws IOException {
        DataInputStream d = new DataInputStream(new ByteArrayInputStream(buf));
        int tag = d.readUnsignedByte();
        return switch (tag) {
            case 0 -> new IcpMessage.Hello(d.readInt());
            case 1 -> new IcpMessage.Register(readStr(d), readStr(d), readStr(d), readOptStr(d), readOptInt(d));
            case 2 -> new IcpMessage.RegisterAck(d.readInt(), readStr(d));
            case 3 -> new IcpMessage.RegisterNack(readStr(d));
            case 4 -> new IcpMessage.Heartbeat(d.readLong());
            case 5 -> new IcpMessage.HeartbeatAck(d.readLong());
            case 6 -> new IcpMessage.Metrics(readOptDouble(d), d.readInt(), d.readLong());
            case 7 -> new IcpMessage.ConsoleOutput(readStr(d));
            case 8 -> new IcpMessage.Command(d.readLong(), readStr(d));
            case 9 -> new IcpMessage.CommandAck(d.readLong());
            case 10 -> new IcpMessage.PlayerSessionStart(readStr(d), readStr(d));
            case 11 -> new IcpMessage.PlayerSessionEnd(readStr(d), readStr(d));
            case 12 -> new IcpMessage.TransferRequest(readStr(d), d.readInt());
            case 13 -> {
                int n = d.readInt();
                if (n < 0 || n > MAX_MESSAGE_SIZE) {
                    throw new IOException("длина GamePacket вне диапазона: " + n);
                }
                byte[] b = new byte[n];
                d.readFully(b);
                yield new IcpMessage.GamePacket(b);
            }
            case 14 -> new IcpMessage.Shutdown();
            case 15 -> new IcpMessage.Error(d.readInt(), readStr(d));
            default -> throw new IOException("неизвестный тег сообщения ICP: " + tag);
        };
    }

    // ---- field helpers ----

    private static void writeStr(DataOutputStream d, String s) throws IOException {
        byte[] b = s.getBytes(StandardCharsets.UTF_8);
        d.writeInt(b.length);
        d.write(b);
    }

    private static String readStr(DataInputStream d) throws IOException {
        int n = d.readInt();
        if (n < 0 || n > MAX_MESSAGE_SIZE) {
            throw new IOException("длина строки ICP вне диапазона: " + n);
        }
        byte[] b = new byte[n];
        d.readFully(b);
        return new String(b, StandardCharsets.UTF_8);
    }

    private static void writeOptStr(DataOutputStream d, String s) throws IOException {
        d.writeBoolean(s != null);
        if (s != null) {
            writeStr(d, s);
        }
    }

    private static String readOptStr(DataInputStream d) throws IOException {
        return d.readBoolean() ? readStr(d) : null;
    }

    private static void writeOptInt(DataOutputStream d, Integer v) throws IOException {
        d.writeBoolean(v != null);
        if (v != null) {
            d.writeInt(v);
        }
    }

    private static Integer readOptInt(DataInputStream d) throws IOException {
        return d.readBoolean() ? d.readInt() : null;
    }

    private static void writeOptDouble(DataOutputStream d, Double v) throws IOException {
        d.writeBoolean(v != null);
        if (v != null) {
            d.writeDouble(v);
        }
    }

    private static Double readOptDouble(DataInputStream d) throws IOException {
        return d.readBoolean() ? d.readDouble() : null;
    }
}
