// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.packets;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import com.systematic.protocol.PacketBuffer;
import org.junit.jupiter.api.Test;

/** Порт тестов {@code packets/handshake.rs}. */
class HandshakeTest {

    @Test
    void decodeKnownHandshake() {
        // protocol 765, "localhost", port 25565, next_state 2 (login).
        PacketBuffer body = new PacketBuffer();
        body.writeVarInt(765);
        body.writeString("localhost");
        body.writeUnsignedShort(25565);
        body.writeVarInt(2);

        Handshake hs = Handshake.decode(body.toByteArray());
        assertEquals(new Handshake(765, "localhost", 25565, 2), hs);
    }

    @Test
    void decodeTruncatedIsNull() {
        PacketBuffer body = new PacketBuffer();
        body.writeVarInt(765);
        // обрываем до адреса
        assertNull(Handshake.decode(body.toByteArray()));
    }
}
