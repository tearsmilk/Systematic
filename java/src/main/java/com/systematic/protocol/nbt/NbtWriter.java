// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.nbt;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.List;

/**
 * Минимальный ПИСАТЕЛЬ NBT, достаточный для данных реестров/измерений 1.20.4.
 *
 * <p>Читателя тут нет намеренно — шлюзу в лимбо нужно только СФОРМИРОВАТЬ {@code RegistryData} и
 * текстовые компоненты (как и в Rust {@code nbt.rs}, где читателя также нет).
 *
 * <p>Два корневых формата:
 * <ul>
 *   <li><b>named</b> ({@link #writeNamedCompound}) — классический: {@code 0x0A} + {@code u16}-имя +
 *       содержимое + {@code 0x00}.</li>
 *   <li><b>network</b> ({@link #writeNetworkCompound}) — формат 1.20.2+: у корневого Compound НЕТ имени,
 *       сразу {@code 0x0A} + содержимое + {@code 0x00}.</li>
 * </ul>
 *
 * <p>Строки NBT пишутся как {@code u16} (big-endian) длины в байтах + UTF-8.
 */
public final class NbtWriter {

    static final int TAG_END = 0;
    static final int TAG_BYTE = 1;
    static final int TAG_SHORT = 2;
    static final int TAG_INT = 3;
    static final int TAG_LONG = 4;
    static final int TAG_FLOAT = 5;
    static final int TAG_DOUBLE = 6;
    static final int TAG_BYTE_ARRAY = 7;
    static final int TAG_STRING = 8;
    static final int TAG_LIST = 9;
    static final int TAG_COMPOUND = 10;
    static final int TAG_INT_ARRAY = 11;
    static final int TAG_LONG_ARRAY = 12;

    private NbtWriter() {
    }

    /** Пишет корневой Compound в классическом (named) формате: {@code 0x0A} + имя + содержимое + {@code 0x00}. */
    public static void writeNamedCompound(ByteArrayOutputStream buf, String name, List<Nbt.Field> fields) {
        buf.write(TAG_COMPOUND);
        writeNbtString(buf, name);
        writePayload(buf, new Nbt.Compound(fields));
    }

    /** Пишет корневой Compound в сетевом (unnamed, 1.20.2+) формате: {@code 0x0A} + содержимое + {@code 0x00}. */
    public static void writeNetworkCompound(ByteArrayOutputStream buf, List<Nbt.Field> fields) {
        buf.write(TAG_COMPOUND);
        writePayload(buf, new Nbt.Compound(fields));
    }

    /**
     * Удобный помощник: сетевой текстовый компонент вида {@code { "text": <s> }} как NBT-байты.
     *
     * <p>В 1.20.2+ текстовые компоненты в игровых пакетах передаются как сетевой NBT, а не как
     * JSON-строка.
     */
    public static byte[] textComponentNetwork(String text) {
        ByteArrayOutputStream buf = new ByteArrayOutputStream();
        writeNetworkCompound(buf, List.of(new Nbt.Field("text", new Nbt.Str(text))));
        return buf.toByteArray();
    }

    private static void writeNbtString(ByteArrayOutputStream buf, String s) {
        // u16 длины в байтах + UTF-8. На всякий случай усекаем по байтам до u16::MAX (защита, не ожидаемый путь).
        byte[] bytes = s.getBytes(StandardCharsets.UTF_8);
        int len = Math.min(bytes.length, 0xFFFF);
        be16(buf, len);
        buf.write(bytes, 0, len);
    }

    /** Пишет только payload значения (без типа и имени). */
    private static void writePayload(ByteArrayOutputStream buf, Nbt value) {
        switch (value) {
            case Nbt.Byte v -> buf.write(v.value() & 0xFF);
            case Nbt.Short v -> be16(buf, v.value() & 0xFFFF);
            case Nbt.Int v -> be32(buf, v.value());
            case Nbt.Long v -> be64(buf, v.value());
            case Nbt.Float v -> be32(buf, java.lang.Float.floatToRawIntBits(v.value()));
            case Nbt.Double v -> be64(buf, java.lang.Double.doubleToRawLongBits(v.value()));
            case Nbt.ByteArray v -> {
                be32(buf, v.values().length);
                buf.write(v.values(), 0, v.values().length);
            }
            case Nbt.Str v -> writeNbtString(buf, v.value());
            case Nbt.List_ v -> {
                List<Nbt> items = v.items();
                int elemType = items.isEmpty() ? TAG_END : items.get(0).tagId();
                buf.write(elemType);
                be32(buf, items.size());
                for (Nbt item : items) {
                    // Все элементы считаем одного типа (ответственность строителя); пишем их payload.
                    writePayload(buf, item);
                }
            }
            case Nbt.Compound v -> {
                for (Nbt.Field field : v.fields()) {
                    buf.write(field.value().tagId());
                    writeNbtString(buf, field.name());
                    writePayload(buf, field.value());
                }
                buf.write(TAG_END);
            }
            case Nbt.IntArray v -> {
                be32(buf, v.values().length);
                for (int x : v.values()) {
                    be32(buf, x);
                }
            }
            case Nbt.LongArray v -> {
                be32(buf, v.values().length);
                for (long x : v.values()) {
                    be64(buf, x);
                }
            }
        }
    }

    private static void be16(ByteArrayOutputStream buf, int v) {
        buf.write((v >>> 8) & 0xFF);
        buf.write(v & 0xFF);
    }

    private static void be32(ByteArrayOutputStream buf, int v) {
        buf.write((v >>> 24) & 0xFF);
        buf.write((v >>> 16) & 0xFF);
        buf.write((v >>> 8) & 0xFF);
        buf.write(v & 0xFF);
    }

    private static void be64(ByteArrayOutputStream buf, long v) {
        buf.write((int) ((v >>> 56) & 0xFF));
        buf.write((int) ((v >>> 48) & 0xFF));
        buf.write((int) ((v >>> 40) & 0xFF));
        buf.write((int) ((v >>> 32) & 0xFF));
        buf.write((int) ((v >>> 24) & 0xFF));
        buf.write((int) ((v >>> 16) & 0xFF));
        buf.write((int) ((v >>> 8) & 0xFF));
        buf.write((int) (v & 0xFF));
    }
}
