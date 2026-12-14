// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.packets;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

/** Порт тестов {@code packets/status.rs}. */
class StatusTest {

    @Test
    void statusJsonShape() {
        String j = Status.statusJson("1.20.4", 765, 100, 3, "Systematic");
        assertEquals(
                "{\"version\":{\"name\":\"1.20.4\",\"protocol\":765},"
                        + "\"players\":{\"max\":100,\"online\":3,\"sample\":[]},"
                        + "\"description\":{\"text\":\"Systematic\"}}",
                j);
    }

    @Test
    void statusJsonEscapes() {
        String j = Status.statusJson("1.20.4", 765, 20, 0, "line\"one\\two");
        assertTrue(j.contains("\\\"one\\\\two"));
    }

    @Test
    void pingRoundTrip() {
        byte[] body = Status.encodePongResponse(0x0123_4567_89ab_cdefL);
        Status.PingRequest got = Status.PingRequest.decode(body);
        assertEquals(0x0123_4567_89ab_cdefL, got.payload());
    }

    @Test
    void statusRequestEmptyOnly() {
        assertTrue(Status.decodeStatusRequest(new byte[] {}));
        assertFalse(Status.decodeStatusRequest(new byte[] {0}));
    }

    @Test
    void statusResponseIsLengthPrefixedString() {
        byte[] body = Status.encodeStatusResponse("{}");
        // VarInt(2) + "{}"
        assertArrayEquals(new byte[] {0x02, '{', '}'}, body);
    }
}
