// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol;

import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * VarInt / VarLong — переменно-длинные целые в стиле Minecraft (LEB128 над two's-complement).
 *
 * <p>Это НЕ zigzag: {@code int}/{@code long} кодируются как беззнаковое two's-complement представление,
 * по 7 бит на байт, младший байт первым, старший бит каждого байта ({@code 0x80}) — признак продолжения.
 * Отсюда {@code -1} занимает максимальную длину (5 байт для VarInt, 10 для VarLong).
 *
 * <p>Стрим-ориентированные {@code read*} читают строго столько байт, сколько нужно, и бросают
 * {@link IOException} на переполнение (слишком длинный VarInt) или обрыв потока. Порт Rust-модуля
 * {@code varint.rs} (синхронные и асинхронные варианты объединены в блокирующие над потоком).
 */
public final class VarInts {

    /** Максимальное число байт в корректном VarInt. */
    public static final int MAX_VARINT_LEN = 5;
    /** Максимальное число байт в корректном VarLong. */
    public static final int MAX_VARLONG_LEN = 10;

    private static final int CONTINUE_BIT = 0x80;
    private static final int SEGMENT_BITS = 0x7F;

    private VarInts() {
    }

    /** Записывает {@code value} как VarInt в поток. */
    public static void writeVarInt(OutputStream out, int value) throws IOException {
        // Беззнаковое представление, чтобы сдвиг был логическим (не арифметическим).
        int v = value;
        while (true) {
            if ((v & ~SEGMENT_BITS) == 0) {
                out.write(v & 0xFF);
                return;
            }
            out.write((v & SEGMENT_BITS) | CONTINUE_BIT);
            v >>>= 7;
        }
    }

    /**
     * Читает один VarInt из потока, забирая ровно столько байт, сколько он занимает.
     *
     * <p>Переполнение (6-й байт) даёт {@link IOException}; обрыв потока — {@link EOFException}.
     */
    public static int readVarInt(InputStream in) throws IOException {
        int result = 0;
        int shift = 0;
        for (int i = 0; i < MAX_VARINT_LEN; i++) {
            int b = in.read();
            if (b < 0) {
                throw new EOFException("обрыв потока при чтении VarInt");
            }
            result |= (b & SEGMENT_BITS) << shift;
            if ((b & CONTINUE_BIT) == 0) {
                return result;
            }
            shift += 7;
        }
        throw new IOException("VarInt слишком длинный (> 5 байт)");
    }

    /** Записывает {@code value} как VarLong в поток. */
    public static void writeVarLong(OutputStream out, long value) throws IOException {
        long v = value;
        while (true) {
            if ((v & ~((long) SEGMENT_BITS)) == 0) {
                out.write((int) (v & 0xFF));
                return;
            }
            out.write((int) ((v & SEGMENT_BITS) | CONTINUE_BIT));
            v >>>= 7;
        }
    }

    /** Читает один VarLong из потока. Переполнение (11-й байт) — {@link IOException}. */
    public static long readVarLong(InputStream in) throws IOException {
        long result = 0;
        int shift = 0;
        for (int i = 0; i < MAX_VARLONG_LEN; i++) {
            int b = in.read();
            if (b < 0) {
                throw new EOFException("обрыв потока при чтении VarLong");
            }
            result |= ((long) (b & SEGMENT_BITS)) << shift;
            if ((b & CONTINUE_BIT) == 0) {
                return result;
            }
            shift += 7;
        }
        throw new IOException("VarLong слишком длинный (> 10 байт)");
    }

    /** Сколько байт займёт VarInt-кодирование {@code value}. */
    public static int varIntSize(int value) {
        int v = value;
        int size = 1;
        while ((v & ~SEGMENT_BITS) != 0) {
            v >>>= 7;
            size++;
        }
        return size;
    }
}
