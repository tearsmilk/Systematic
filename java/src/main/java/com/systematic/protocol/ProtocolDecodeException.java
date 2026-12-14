// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol;

/**
 * Непроверяемое исключение, которым {@link PacketBuffer} сигнализирует о невозможности прочитать
 * запрошенное значение из недоверенного тела пакета: нехватка байт (underrun), переполнение VarInt,
 * превышение потолка длины строки или некорректный UTF-8.
 *
 * <p>В Rust-кодеке эти случаи выражены через {@code Option::None}; в Java-порту {@code read*}-методы
 * буфера бросают это исключение, а {@code decode(...)}-методы пакетов ловят его и возвращают
 * {@code null} (эквивалент {@code None}). Так сохраняется семантика «никакой паники на битом вводе».
 */
public final class ProtocolDecodeException extends RuntimeException {

    public ProtocolDecodeException(String message) {
        super(message);
    }
}
