// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.vnet;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.systematic.api.SystematicException;
import com.systematic.api.VirtualPort;
import org.junit.jupiter.api.Test;

class VirtualNetworkTest {

    private static VirtualNetwork net() {
        return new VirtualNetwork(1000, 1003);
    }

    @Test
    void registerStaticReturnsTokenAndReservesPort() {
        VirtualNetwork vn = net();
        String token = vn.registerStatic("lobby", 1000);
        assertFalse(token.isEmpty());
        assertEquals(new VirtualPort(1000), vn.virtualPortOf("lobby"));
        assertEquals("lobby", vn.byVirtualPort(1000));
        assertFalse(vn.uniquenessOk(1000));
        assertTrue(vn.uniquenessOk(1001));
    }

    @Test
    void registerStaticRejectsDuplicateName() {
        VirtualNetwork vn = net();
        vn.registerStatic("lobby", 1000);
        assertThrows(SystematicException.class, () -> vn.registerStatic("lobby", 1001));
    }

    @Test
    void registerStaticRejectsDuplicateVirtualPort() {
        VirtualNetwork vn = net();
        vn.registerStatic("lobby", 1000);
        assertThrows(SystematicException.class, () -> vn.registerStatic("prison", 1000));
    }

    @Test
    void dynamicAllocationPicksFreePortsAndSkipsStatic() {
        VirtualNetwork vn = net();
        vn.registerStatic("static-one", 1001);
        assertEquals(new VirtualPort(1000), vn.allocateDynamic("a").port());
        assertEquals(new VirtualPort(1002), vn.allocateDynamic("b").port());
    }

    @Test
    void dynamicAllocationExhaustionThrows() {
        VirtualNetwork vn = new VirtualNetwork(1000, 1001);
        vn.allocateDynamic("a");
        vn.allocateDynamic("b");
        assertThrows(SystematicException.class, () -> vn.allocateDynamic("c"));
    }

    @Test
    void authenticateAcceptsOwnTokenRejectsOthers() {
        VirtualNetwork vn = net();
        String token = vn.registerStatic("lobby", 1000);
        assertTrue(vn.authenticate("lobby", token));
        assertFalse(vn.authenticate("lobby", "wrong"));
        assertFalse(vn.authenticate("ghost", token));
    }

    @Test
    void availabilityNeedsConnectedAndFreshHeartbeat() {
        VirtualNetwork vn = net();
        vn.registerStatic("lobby", 1000);
        assertFalse(vn.isAvailable("lobby", 1000, 5000));
        vn.onConnected("lobby", 4242, 1000);
        assertTrue(vn.isAvailable("lobby", 2000, 5000));   // 1s old, fresh
        assertFalse(vn.isAvailable("lobby", 9000, 5000));  // 8s old, stale
        vn.onHeartbeat("lobby", 9000);
        assertTrue(vn.isAvailable("lobby", 10000, 5000));
        vn.onDisconnected("lobby");
        assertFalse(vn.isAvailable("lobby", 10000, 5000));
    }

    @Test
    void sessionsTrackedPerServerAndMoveOnRebind() {
        VirtualNetwork vn = net();
        vn.registerStatic("lobby", 1000);
        vn.registerStatic("prison", 1001);
        vn.startSession("uuid-1", "lobby");
        vn.startSession("uuid-2", "lobby");
        assertEquals(2, vn.sessionCount("lobby"));
        assertEquals("lobby", vn.playerServer("uuid-1"));
        vn.startSession("uuid-1", "prison"); // move
        assertEquals(1, vn.sessionCount("lobby"));
        assertEquals(1, vn.sessionCount("prison"));
        vn.endSession("uuid-2");
        assertEquals(0, vn.sessionCount("lobby"));
        vn.endSession("nope"); // no-op
    }

    @Test
    void startSessionUnknownServerThrows() {
        VirtualNetwork vn = net();
        assertThrows(SystematicException.class, () -> vn.startSession("u", "ghost"));
    }

    @Test
    void trafficAccumulatesAndListIsOrdered() {
        VirtualNetwork vn = net();
        vn.registerStatic("b", 1002);
        vn.registerStatic("a", 1000);
        vn.addTraffic("a", 100, 50);
        vn.addTraffic("a", 10, 5);
        vn.setCoreInfo("a", "paper", "1.20.4");
        var list = vn.list(0);
        assertEquals(2, list.size());
        assertEquals(1000, list.get(0).virtualPort().value()); // ordered by vp
        assertEquals(110, list.get(0).bytesIn());
        assertEquals("paper", list.get(0).coreKind());
    }

    @Test
    void releaseFreesPort() {
        VirtualNetwork vn = net();
        vn.registerStatic("lobby", 1000);
        vn.release("lobby");
        assertTrue(vn.uniquenessOk(1000));
        assertNull(vn.virtualPortOf("lobby"));
    }
}
