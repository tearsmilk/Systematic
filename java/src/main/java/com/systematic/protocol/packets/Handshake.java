// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.packets;

import com.systematic.protocol.PacketBuffer;
import com.systematic.protocol.ProtocolDecodeException;

/**
 * Фаза Handshake (протокол 765). Единственный пакет — сервербаунд {@code Handshake} (0x00): первый
 * пакет соединения. Порт {@code packets/handshake.rs}.
 *
 * <p>{@code nextState}: 1 = Status, 2 = Login (3 = Transfer в 1.20.5+, здесь не трогаем).
 */
public record Handshake(int protocol, String serverAddress, int serverPort, int nextState) {

    /** ID пакета в фазе Handshake. */
    public static final int ID = 0x00;

    /** Разбирает тело пакета. {@code null} при нехватке/битых данных. */
    public static Handshake decode(byte[] body) {
        PacketBuffer r = PacketBuffer.wrap(body);
        try {
            int protocol = r.readVarInt();
            String serverAddress = r.readString(PacketBuffer.MAX_STRING_BYTES);
            int serverPort = r.readUnsignedShort();
            int nextState = r.readVarInt();
            return new Handshake(protocol, serverAddress, serverPort, nextState);
        } catch (ProtocolDecodeException e) {
            return null;
        }
    }
}
