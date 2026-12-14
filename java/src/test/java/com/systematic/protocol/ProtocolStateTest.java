// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotEquals;

import org.junit.jupiter.api.Test;

/** Порт тестов {@code state.rs}: метки фаз. */
class ProtocolStateTest {

    @Test
    void labels() {
        assertEquals("handshake", ProtocolState.HANDSHAKE.label());
        assertEquals("play", ProtocolState.PLAY.label());
        assertNotEquals(ProtocolState.STATUS, ProtocolState.LOGIN);
    }
}
