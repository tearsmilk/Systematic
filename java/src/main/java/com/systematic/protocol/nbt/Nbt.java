// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.nbt;

import java.util.List;

/**
 * Значение NBT (дерево). Строится вручную, затем сериализуется через {@link NbtWriter}.
 *
 * <p>Порт Rust-энума {@code Nbt} из {@code nbt.rs}: запечатанный интерфейс с вариантами-записями.
 * Поддержаны теги Byte, Short, Int, Long, Float, Double, ByteArray, String, List, Compound, IntArray,
 * LongArray. Порядок полей в {@link Compound} сохраняется (детерминированная сериализация). Для списка
 * тип элемента берётся из первого; пустой список кодируется типом {@code TAG_End}, как требует формат.
 */
public sealed interface Nbt
        permits Nbt.Byte, Nbt.Short, Nbt.Int, Nbt.Long, Nbt.Float, Nbt.Double,
                Nbt.ByteArray, Nbt.Str, Nbt.List_, Nbt.Compound, Nbt.IntArray, Nbt.LongArray {

    /** Числовой id тега NBT. */
    int tagId();

    record Byte(byte value) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_BYTE;
        }
    }

    record Short(short value) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_SHORT;
        }
    }

    record Int(int value) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_INT;
        }
    }

    record Long(long value) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_LONG;
        }
    }

    record Float(float value) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_FLOAT;
        }
    }

    record Double(double value) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_DOUBLE;
        }
    }

    record ByteArray(byte[] values) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_BYTE_ARRAY;
        }
    }

    /** TAG_String. Назван {@code Str}, чтобы не конфликтовать с {@link java.lang.String}. */
    record Str(String value) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_STRING;
        }
    }

    /** TAG_List. Назван {@code List_}, чтобы не конфликтовать с {@link java.util.List}. */
    record List_(List<Nbt> items) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_LIST;
        }
    }

    /** TAG_Compound: упорядоченные пары «имя → значение». */
    record Compound(List<Field> fields) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_COMPOUND;
        }
    }

    record IntArray(int[] values) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_INT_ARRAY;
        }
    }

    record LongArray(long[] values) implements Nbt {
        public int tagId() {
            return NbtWriter.TAG_LONG_ARRAY;
        }
    }

    /** Одно именованное поле внутри {@link Compound}. */
    record Field(String name, Nbt value) {
    }
}
