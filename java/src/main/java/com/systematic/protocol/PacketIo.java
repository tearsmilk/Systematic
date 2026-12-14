// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol;

import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.zip.DataFormatException;
import java.util.zip.Deflater;
import java.util.zip.Inflater;

/**
 * Кадрирование пакетов поверх блокирующего потока, с опциональным сжатием (zlib).
 *
 * <p>Формат кадра Minecraft Java:
 * <ul>
 *   <li><b>Без сжатия</b> ({@code threshold} выключен): {@code VarInt(len)} + payload, где {@code len} —
 *       длина payload в байтах. payload = {@code VarInt(id)+body}.</li>
 *   <li><b>Со сжатием</b> ({@code threshold >= 0}): {@code VarInt(packet_len)} + {@code VarInt(data_len)} +
 *       данные. {@code data_len} — РАЗжатый размер payload; {@code 0} означает «меньше порога, хранится
 *       как есть». При {@code data_len == 0} данные — это payload без сжатия; иначе данные — zlib от
 *       payload. {@code packet_len} — длина {@code VarInt(data_len)+данные}.</li>
 * </ul>
 *
 * <p>Шлюз на Java использует блокирующий ввод-вывод на виртуальных потоках (НЕ async). В отличие от
 * Rust-версии, которая возвращала/принимала {@code (id, body)} раздельно, здесь {@link #readPacket()}
 * возвращает весь payload (первые байты — VarInt id, как «сырое тело» после распаковки в Rust), а
 * {@link #writePacket(byte[])} принимает уже готовый payload (id + body). Разбор/сборка VarInt id —
 * ответственность вызывающего шлюза.
 *
 * <p>Все длины от пира недоверенные: кадр длиннее {@code max} отбраковывается ошибкой БЕЗ выделения
 * памяти под него, и распаковка никогда не аллоцирует больше {@code max} (защита от zlib-бомбы). Порт
 * {@code frame.rs}.
 */
public final class PacketIo {

    /** Разумный потолок по умолчанию на размер кадра. */
    public static final int DEFAULT_MAX_PACKET = 2 * 1024 * 1024;

    private final InputStream in;
    private final OutputStream out;
    private final int max;
    /** {@code < 0} — сжатие выключено; иначе порог. */
    private int threshold = -1;

    public PacketIo(InputStream in, OutputStream out) {
        this(in, out, DEFAULT_MAX_PACKET);
    }

    public PacketIo(InputStream in, OutputStream out, int max) {
        this.in = in instanceof BufferedInputStream ? in : new BufferedInputStream(in);
        this.out = out instanceof BufferedOutputStream ? out : new BufferedOutputStream(out);
        this.max = max;
    }

    /** Включает сжатие: пакеты с payload {@code >= threshold} байт сжимаются. */
    public void enableCompression(int threshold) {
        this.threshold = threshold;
    }

    /** Выключает сжатие. */
    public void disableCompression() {
        this.threshold = -1;
    }

    /** Включено ли сжатие. */
    public boolean compressionEnabled() {
        return threshold >= 0;
    }

    /** Текущий порог сжатия, либо {@code -1}, если сжатие выключено. */
    public int compressionThreshold() {
        return threshold;
    }

    /**
     * Читает один кадрированный пакет и возвращает его распакованный payload (первые байты — VarInt id).
     * Лимит кадра и разжатого размера — {@code max}.
     */
    public byte[] readPacket() throws IOException {
        int packetLen = VarInts.readVarInt(in);
        if (packetLen <= 0) {
            // Пустой кадр не может содержать даже VarInt(id).
            throw new IOException("некорректная длина кадра (<= 0)");
        }
        if (packetLen > max) {
            throw new IOException("кадр превышает лимит: " + packetLen + " > " + max);
        }
        byte[] frame = readFully(packetLen);

        if (threshold < 0) {
            return frame;
        }

        PacketBuffer rb = PacketBuffer.wrap(frame);
        int dataLen;
        try {
            dataLen = rb.readVarInt();
        } catch (ProtocolDecodeException e) {
            throw new IOException("битый VarInt data_len");
        }
        if (dataLen < 0) {
            throw new IOException("отрицательный data_len");
        }
        byte[] payload = rb.readRemaining();
        if (dataLen == 0) {
            // Хранится без сжатия.
            return payload;
        }
        if (dataLen > max) {
            throw new IOException("разжатый размер превышает лимит");
        }
        // Распаковываем ровно data_len байт — больше max не аллоцируем (анти-бомба).
        return inflateExact(payload, dataLen);
    }

    /** Пишет один payload ({@code VarInt(id)+body}), кадрируя и при необходимости сжимая, затем flush. */
    public void writePacket(byte[] payload) throws IOException {
        byte[] frame;
        if (threshold < 0) {
            ByteArrayOutputStream f = new ByteArrayOutputStream(payload.length + 5);
            VarInts.writeVarInt(f, payload.length);
            f.write(payload);
            frame = f.toByteArray();
        } else {
            ByteArrayOutputStream inner = new ByteArrayOutputStream(payload.length + 5);
            if (payload.length >= threshold) {
                // Сжимаем: data_len = разжатый размер.
                VarInts.writeVarInt(inner, payload.length);
                inner.write(deflate(payload));
            } else {
                // Ниже порога: data_len = 0, тело без сжатия.
                VarInts.writeVarInt(inner, 0);
                inner.write(payload);
            }
            byte[] innerBytes = inner.toByteArray();
            ByteArrayOutputStream f = new ByteArrayOutputStream(innerBytes.length + 5);
            VarInts.writeVarInt(f, innerBytes.length);
            f.write(innerBytes);
            frame = f.toByteArray();
        }

        if (frame.length > max) {
            throw new IOException("исходящий кадр превышает лимит");
        }
        out.write(frame);
        out.flush();
    }

    private byte[] readFully(int n) throws IOException {
        byte[] data = new byte[n];
        int off = 0;
        while (off < n) {
            int r = in.read(data, off, n - off);
            if (r < 0) {
                throw new IOException("обрыв потока: ожидалось " + n + " байт, получено " + off);
            }
            off += r;
        }
        return data;
    }

    private static byte[] deflate(byte[] input) {
        Deflater deflater = new Deflater(Deflater.DEFAULT_COMPRESSION);
        try {
            deflater.setInput(input);
            deflater.finish();
            ByteArrayOutputStream bos = new ByteArrayOutputStream(input.length);
            byte[] tmp = new byte[8192];
            while (!deflater.finished()) {
                int n = deflater.deflate(tmp);
                bos.write(tmp, 0, n);
            }
            return bos.toByteArray();
        } finally {
            deflater.end();
        }
    }

    private byte[] inflateExact(byte[] input, int dataLen) throws IOException {
        Inflater inflater = new Inflater();
        try {
            inflater.setInput(input);
            byte[] out = new byte[dataLen];
            int off = 0;
            while (off < dataLen) {
                int n = inflater.inflate(out, off, dataLen - off);
                if (n == 0) {
                    if (inflater.finished() || inflater.needsDictionary()) {
                        throw new IOException("разжатых байт меньше заявленного data_len");
                    }
                    if (inflater.needsInput()) {
                        throw new IOException("усечённый zlib-поток");
                    }
                }
                off += n;
            }
            return out;
        } catch (DataFormatException e) {
            throw new IOException("битый zlib-поток", e);
        } finally {
            inflater.end();
        }
    }
}
