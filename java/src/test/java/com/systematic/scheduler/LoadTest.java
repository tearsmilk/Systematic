// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

class LoadTest {

    private static final String SNAP_A = String.join("\n",
            "cpu  100 0 100 700 100 0 0 0 0 0",
            "cpu0 50 0 50 350 50 0 0 0 0 0",
            "cpu1 50 0 50 350 50 0 0 0 0 0",
            "intr 12345", "ctxt 6789", "");

    // Each CPU advanced by 100 busy ticks and 100 idle ticks => 50% busy.
    private static final String SNAP_B = String.join("\n",
            "cpu  200 0 200 800 200 0 0 0 0 0",
            "cpu0 100 0 100 400 100 0 0 0 0 0",
            "cpu1 100 0 100 400 100 0 0 0 0 0",
            "intr 20000", "");

    @Test
    void parsesAggregateAndPerCpu() {
        Load.ProcStat ps = Load.parseProcStat(SNAP_A);
        assertNotNull(ps.aggregate());
        assertEquals(100, ps.aggregate().user());
        assertEquals(2, ps.perCpu().size());
    }

    @Test
    void utilizationIsFiftyPercent() {
        Utilization u = Load.utilization(SNAP_A, SNAP_B);
        assertEquals(0.5, u.total(), 1e-9);
        assertEquals(2, u.perCpu().size());
        for (double f : u.perCpu()) {
            assertEquals(0.5, f, 1e-9);
        }
    }

    @Test
    void nonAdvancingWindowIsZero() {
        Utilization u = Load.utilization(SNAP_A, SNAP_A);
        assertEquals(0.0, u.total(), 1e-9);
    }

    @Test
    void readProcStatDoesNotThrow() {
        String s = Load.readProcStat();
        if (s != null) {
            assertTrue(s.contains("cpu"));
        }
    }
}
