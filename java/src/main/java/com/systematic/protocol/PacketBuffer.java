// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol;

import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.UUID;

/**
 * Примитивы протокола поверх самописного буфера в памяти (запись в конец) и курсора по байтам (чтение).
 *
 * <p>Minecraft использует big-endian для всех фиксированных целых и чисел с плавающей точкой. Строки —
 * VarInt-длина (в БАЙТАХ UTF-8) + сами байты. UUID — 16 байт big-endian. Запись пишет в конец буфера и
 * не может провалиться; чтение на нехватке данных бросает {@link ProtocolDecodeException} (эквивалент
 * Rust {@code None}), не сдвигая курсор — все байты от пира недоверенные.
 *
 * <p>Порт Rust-типов {@code ReadBuf} и функций {@code write_*} из {@code types.rs}: один класс совмещает
 * писатель (растущий буфер) и читатель (курсор над тем же массивом).
 */
public final class PacketBuffer {

    /**
     * Потолок на длину строки при ЧТЕНИИ (в байтах UTF-8), чтобы враждебный пир не заставил выделить
     * гигабайты. Minecraft ограничивает большинство строк 32767 code points; в байтах с запасом берём
     * ×4 + немного (совпадает с Rust {@code MAX_STRING_BYTES}).
     */
    public static final int MAX_STRING_BYTES = 32767 * 4 + 3;

    private byte[] buf;
    private int len;
    private int pos;

    /** Пустой буфер для записи. */
    public PacketBuffer() {
        this.buf = new byte[64];
        this.len = 0;
        this.pos = 0;
    }

    private PacketBuffer(byte[] data) {
        this.buf = data;
        this.len = data.length;
        this.pos = 0;
    }

    /** Оборачивает существующий массив для ЧТЕНИЯ (курсор в начале). Массив не копируется. */
    public static PacketBuffer wrap(byte[] data) {
        return new PacketBuffer(data);
    }

    // ---- запись ---------------------------------------------------------------------------------

    private void ensure(int extra) {
        if (len + extra > buf.length) {
            int cap = buf.length;
            while (cap < len + extra) {
                cap = cap == 0 ? 16 : cap * 2;
            }
            buf = Arrays.copyOf(buf, cap);
        }
    }

    private void push(int b) {
        ensure(1);
        buf[len++] = (byte) b;
    }

    public void writeVarInt(int value) {
        int v = value;
        while (true) {
            if ((v & ~0x7F) == 0) {
                push(v & 0xFF);
                return;
            }
            push((v & 0x7F) | 0x80);
            v >>>= 7;
        }
    }

    public void writeVarLong(long value) {
        long v = value;
        while (true) {
            if ((v & ~0x7FL) == 0) {
                push((int) (v & 0xFF));
                return;
            }
            push((int) ((v & 0x7F) | 0x80));
            v >>>= 7;
        }
    }

    public void writeBoolean(boolean v) {
        push(v ? 1 : 0);
    }

    /** Пишет один байт (младшие 8 бит). Покрывает и {@code u8}, и {@code i8} из Rust. */
    public void writeByte(int v) {
        push(v & 0xFF);
    }

    public void writeUnsignedShort(int v) {
        push((v >>> 8) & 0xFF);
        push(v & 0xFF);
    }

    public void writeInt(int v) {
        push((v >>> 24) & 0xFF);
        push((v >>> 16) & 0xFF);
        push((v >>> 8) & 0xFF);
        push(v & 0xFF);
    }

    public void writeLong(long v) {
        push((int) ((v >>> 56) & 0xFF));
        push((int) ((v >>> 48) & 0xFF));
        push((int) ((v >>> 40) & 0xFF));
        push((int) ((v >>> 32) & 0xFF));
        push((int) ((v >>> 24) & 0xFF));
        push((int) ((v >>> 16) & 0xFF));
        push((int) ((v >>> 8) & 0xFF));
        push((int) (v & 0xFF));
    }

    public void writeFloat(float v) {
        writeInt(Float.floatToRawIntBits(v));
    }

    public void writeDouble(double v) {
        writeLong(Double.doubleToRawLongBits(v));
    }

    /** Пишет строку: VarInt длины в байтах + UTF-8. Без ограничения длины (как Rust {@code write_string}). */
    public void writeString(String s) {
        byte[] bytes = s.getBytes(StandardCharsets.UTF_8);
        writeVarInt(bytes.length);
        ensure(bytes.length);
        System.arraycopy(bytes, 0, buf, len, bytes.length);
        len += bytes.length;
    }

    /** Пишет строку с проверкой потолка в байтах UTF-8; бросает при превышении. */
    public void writeString(String s, int maxLen) {
        byte[] bytes = s.getBytes(StandardCharsets.UTF_8);
        if (bytes.length > maxLen) {
            throw new IllegalArgumentException("строка превышает лимит: " + bytes.length + " > " + maxLen);
        }
        writeVarInt(bytes.length);
        ensure(bytes.length);
        System.arraycopy(bytes, 0, buf, len, bytes.length);
        len += bytes.length;
    }

    /** Пишет UUID как 16 байт big-endian. */
    public void writeUuid(UUID uuid) {
        writeLong(uuid.getMostSignificantBits());
        writeLong(uuid.getLeastSignificantBits());
    }

    /** Пишет сырые байты в конец буфера (без префикса длины). */
    public void writeBytes(byte[] data) {
        ensure(data.length);
        System.arraycopy(data, 0, buf, len, data.length);
        len += data.length;
    }

    /** Пишет массив байт с VarInt-префиксом длины (порт Rust {@code write_bytes}). */
    public void writePrefixedBytes(byte[] data) {
        writeVarInt(data.length);
        writeBytes(data);
    }

    // ---- чтение ---------------------------------------------------------------------------------

    /** Сколько байт ещё не прочитано. */
    public int remaining() {
        return Math.max(0, len - pos);
    }

    /** Текущая позиция (сколько байт уже прочитано). */
    public int position() {
        return pos;
    }

    /** Пуст ли остаток. */
    public boolean isEmpty() {
        return remaining() == 0;
    }

    private void checkAvailable(int n) {
        if (n < 0 || pos + n > len) {
            // Курсор НЕ сдвигаем на неудачном чтении (как Rust ReadBuf::take).
            throw new ProtocolDecodeException("нехватка байт в буфере");
        }
    }

    public boolean readBoolean() {
        return readByte() != 0;
    }

    /** Читает один байт как беззнаковый (0..255). Порт {@code read_u8}. */
    public int readByte() {
        checkAvailable(1);
        return buf[pos++] & 0xFF;
    }

    /** Читает один байт со знаком (-128..127). Порт {@code read_i8}. */
    public int readSignedByte() {
        checkAvailable(1);
        return buf[pos++];
    }

    /** Читает u16 big-endian как беззнаковый (0..65535). Порт {@code read_u16}. */
    public int readUnsignedShort() {
        checkAvailable(2);
        int hi = buf[pos++] & 0xFF;
        int lo = buf[pos++] & 0xFF;
        return (hi << 8) | lo;
    }

    public int readInt() {
        checkAvailable(4);
        int b0 = buf[pos++] & 0xFF;
        int b1 = buf[pos++] & 0xFF;
        int b2 = buf[pos++] & 0xFF;
        int b3 = buf[pos++] & 0xFF;
        return (b0 << 24) | (b1 << 16) | (b2 << 8) | b3;
    }

    public long readLong() {
        checkAvailable(8);
        long r = 0;
        for (int i = 0; i < 8; i++) {
            r = (r << 8) | (buf[pos++] & 0xFFL);
        }
        return r;
    }

    public float readFloat() {
        return Float.intBitsToFloat(readInt());
    }

    public double readDouble() {
        return Double.longBitsToDouble(readLong());
    }

    /** Читает VarInt, продвигая курсор. Бросает при переполнении/нехватке. */
    public int readVarInt() {
        int result = 0;
        int shift = 0;
        for (int i = 0; i < VarInts.MAX_VARINT_LEN; i++) {
            if (pos >= len) {
                throw new ProtocolDecodeException("нехватка байт в VarInt");
            }
            int b = buf[pos++] & 0xFF;
            result |= (b & 0x7F) << shift;
            if ((b & 0x80) == 0) {
                return result;
            }
            shift += 7;
        }
        throw new ProtocolDecodeException("VarInt слишком длинный (> 5 байт)");
    }

    /** Читает VarLong, продвигая курсор. */
    public long readVarLong() {
        long result = 0;
        int shift = 0;
        for (int i = 0; i < VarInts.MAX_VARLONG_LEN; i++) {
            if (pos >= len) {
                throw new ProtocolDecodeException("нехватка байт в VarLong");
            }
            int b = buf[pos++] & 0xFF;
            result |= ((long) (b & 0x7F)) << shift;
            if ((b & 0x80) == 0) {
                return result;
            }
            shift += 7;
        }
        throw new ProtocolDecodeException("VarLong слишком длинный (> 10 байт)");
    }

    /**
     * Читает строку с VarInt-префиксом; бросает при underrun, превышении {@code maxLen} или некорректном
     * UTF-8. Порт {@code read_string}.
     */
    public String readString(int maxLen) {
        int strLen = readVarInt();
        if (strLen < 0 || strLen > maxLen) {
            throw new ProtocolDecodeException("длина строки вне допустимого диапазона: " + strLen);
        }
        checkAvailable(strLen);
        int start = pos;
        pos += strLen;
        // Строгая проверка UTF-8: при некорректных байтах бросаем (эквивалент Rust str::from_utf8 -> None).
        if (!isValidUtf8(buf, start, strLen)) {
            throw new ProtocolDecodeException("некорректный UTF-8 в строке");
        }
        return new String(buf, start, strLen, StandardCharsets.UTF_8);
    }

    /** Читает UUID (16 байт). */
    public UUID readUuid() {
        long msb = readLong();
        long lsb = readLong();
        return new UUID(msb, lsb);
    }

    /** Читает ровно {@code n} сырых байт (копией). */
    public byte[] readBytes(int n) {
        checkAvailable(n);
        byte[] out = Arrays.copyOfRange(buf, pos, pos + n);
        pos += n;
        return out;
    }

    /** Читает массив байт с VarInt-префиксом длины (порт Rust {@code read_bytes}). */
    public byte[] readPrefixedBytes() {
        int n = readVarInt();
        if (n < 0) {
            throw new ProtocolDecodeException("отрицательная длина массива байт");
        }
        return readBytes(n);
    }

    /** Остаток как новый массив (например, «сырое тело» неразобранного пакета). Порт {@code rest()}. */
    public byte[] readRemaining() {
        return readBytes(remaining());
    }

    /** Содержимое буфера записи (или весь обёрнутый массив) как новый массив. */
    public byte[] toByteArray() {
        return Arrays.copyOf(buf, len);
    }

    private static boolean isValidUtf8(byte[] data, int off, int length) {
        int i = off;
        int end = off + length;
        while (i < end) {
            int b0 = data[i] & 0xFF;
            if (b0 < 0x80) {
                i++;
            } else if ((b0 & 0xE0) == 0xC0) {
                if (b0 < 0xC2) {
                    return false; // overlong
                }
                if (i + 1 >= end || !isCont(data[i + 1])) {
                    return false;
                }
                i += 2;
            } else if ((b0 & 0xF0) == 0xE0) {
                if (i + 2 >= end || !isCont(data[i + 1]) || !isCont(data[i + 2])) {
                    return false;
                }
                int b1 = data[i + 1] & 0xFF;
                if (b0 == 0xE0 && b1 < 0xA0) {
                    return false; // overlong
                }
                if (b0 == 0xED && b1 >= 0xA0) {
                    return false; // surrogate
                }
                i += 3;
            } else if ((b0 & 0xF8) == 0xF0) {
                if (b0 > 0xF4) {
                    return false;
                }
                if (i + 3 >= end || !isCont(data[i + 1]) || !isCont(data[i + 2]) || !isCont(data[i + 3])) {
                    return false;
                }
                int b1 = data[i + 1] & 0xFF;
                if (b0 == 0xF0 && b1 < 0x90) {
                    return false; // overlong
                }
                if (b0 == 0xF4 && b1 >= 0x90) {
                    return false; // > U+10FFFF
                }
                i += 4;
            } else {
                return false;
            }
        }
        return true;
    }

    private static boolean isCont(byte b) {
        return (b & 0xC0) == 0x80;
    }
}
