// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.nbt;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;

import java.io.ByteArrayOutputStream;
import java.util.List;
import org.junit.jupiter.api.Test;

/** Порт тестов {@code nbt.rs}: named/network-компаунды, пустой список, списки, текстовый компонент, int-array. */
class NbtTest {

    @Test
    void namedCompoundKnownBytes() {
        // Эталон из вики NBT: Compound "hello world" { String "name" = "Bananrama" }.
        ByteArrayOutputStream buf = new ByteArrayOutputStream();
        NbtWriter.writeNamedCompound(buf, "hello world",
                List.of(new Nbt.Field("name", new Nbt.Str("Bananrama"))));
        byte[] expected = {
                0x0a, // TAG_Compound
                0x00, 0x0b, // имя длиной 11
                'h', 'e', 'l', 'l', 'o', ' ', 'w', 'o', 'r', 'l', 'd',
                0x08, // TAG_String
                0x00, 0x04, // имя длиной 4
                'n', 'a', 'm', 'e',
                0x00, 0x09, // значение длиной 9
                'B', 'a', 'n', 'a', 'n', 'r', 'a', 'm', 'a',
                0x00 // TAG_End корня
        };
        assertArrayEquals(expected, buf.toByteArray());
    }

    @Test
    void networkCompoundHasNoRootName() {
        ByteArrayOutputStream buf = new ByteArrayOutputStream();
        NbtWriter.writeNetworkCompound(buf, List.of(new Nbt.Field("a", new Nbt.Byte((byte) 1))));
        // 0x0A, затем СРАЗУ поля (без u16-имени корня): TAG_Byte, имя "a", значение 1, TAG_End.
        assertArrayEquals(new byte[] {0x0a, 0x01, 0x00, 0x01, 'a', 0x01, 0x00}, buf.toByteArray());
    }

    @Test
    void emptyListUsesTagEnd() {
        ByteArrayOutputStream buf = new ByteArrayOutputStream();
        NbtWriter.writeNetworkCompound(buf, List.of(new Nbt.Field("l", new Nbt.List_(List.of()))));
        assertArrayEquals(new byte[] {
                0x0a, // корень
                0x09, 0x00, 0x01, 'l', // TAG_List, имя "l"
                0x00, // тип элемента = TAG_End
                0x00, 0x00, 0x00, 0x00, // длина 0
                0x00 // TAG_End корня
        }, buf.toByteArray());
    }

    @Test
    void listOfInts() {
        ByteArrayOutputStream buf = new ByteArrayOutputStream();
        NbtWriter.writeNetworkCompound(buf, List.of(new Nbt.Field("root",
                new Nbt.List_(List.of(new Nbt.Int(1), new Nbt.Int(258))))));
        assertArrayEquals(new byte[] {
                0x0a, 0x09, 0x00, 0x04, 'r', 'o', 'o', 't', // TAG_List "root"
                0x03, // тип элемента = TAG_Int
                0x00, 0x00, 0x00, 0x02, // длина 2
                0x00, 0x00, 0x00, 0x01, // Int 1
                0x00, 0x00, 0x01, 0x02, // Int 258
                0x00 // TAG_End корня
        }, buf.toByteArray());
    }

    @Test
    void textComponentRoundShape() {
        byte[] bytes = NbtWriter.textComponentNetwork("hi");
        assertArrayEquals(new byte[] {
                0x0a, // корень
                0x08, 0x00, 0x04, 't', 'e', 'x', 't', // TAG_String "text"
                0x00, 0x02, 'h', 'i', // значение "hi"
                0x00 // TAG_End
        }, bytes);
    }

    @Test
    void intArrayBytes() {
        ByteArrayOutputStream buf = new ByteArrayOutputStream();
        NbtWriter.writeNetworkCompound(buf, List.of(new Nbt.Field("ia", new Nbt.IntArray(new int[] {1, -1}))));
        assertArrayEquals(new byte[] {
                0x0a, 0x0b, 0x00, 0x02, 'i', 'a', // TAG_Int_Array "ia"
                0x00, 0x00, 0x00, 0x02, // длина 2
                0x00, 0x00, 0x00, 0x01, // 1
                (byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff, // -1
                0x00
        }, buf.toByteArray());
    }
}
