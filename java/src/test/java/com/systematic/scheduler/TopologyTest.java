// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;
import java.util.TreeSet;
import org.junit.jupiter.api.Test;

class TopologyTest {

    @Test
    void parseGroupsCpusByPhysicalCore() {
        int[][] pairs = {{0, 0}, {1, 1}, {2, 0}, {3, 1}};
        CpuTopology t = CpuTopology.parseTopology(4, pairs);
        assertEquals(4, t.logical());
        assertEquals(2, t.physical());
        assertEquals(2, t.cores().size());
        assertEquals(0, t.cores().get(0).physicalId());
        assertEquals(List.of(0, 2), t.cores().get(0).logicalCpus());
        assertEquals(List.of(1, 3), t.cores().get(1).logicalCpus());
    }

    @Test
    void isSmtTrueWhenThreadsShareCore() {
        assertTrue(CpuTopology.parseTopology(4, new int[][]{{0, 0}, {1, 0}, {2, 1}, {3, 1}}).isSmt());
        assertFalse(CpuTopology.parseTopology(4, new int[][]{{0, 0}, {1, 1}, {2, 2}, {3, 3}}).isSmt());
    }

    @Test
    void isSmtFallsBackToCountsWhenCoresEmpty() {
        assertTrue(new CpuTopology(8, 4, List.of()).isSmt());
    }

    @Test
    void allCpusIsTheUnion() {
        CpuTopology t = CpuTopology.parseTopology(4, new int[][]{{0, 0}, {2, 0}, {1, 1}, {3, 1}});
        assertEquals(new TreeSet<>(List.of(0, 1, 2, 3)), t.allCpus());
    }

    @Test
    void allCpusDegradesToRangeWithoutCores() {
        assertEquals(new TreeSet<>(List.of(0, 1, 2)), new CpuTopology(3, 0, List.of()).allCpus());
    }

    @Test
    void siblingOfReturnsCoreMatesWithoutSelf() {
        CpuTopology t = CpuTopology.parseTopology(4, new int[][]{{0, 0}, {4, 0}, {1, 1}});
        assertEquals(List.of(4), t.siblingOf(0));
        assertEquals(List.of(0), t.siblingOf(4));
        assertTrue(t.siblingOf(1).isEmpty());
        assertTrue(t.siblingOf(99).isEmpty());
    }

    @Test
    void detectIsSelfConsistent() {
        CpuTopology t = CpuTopology.detect();
        assertTrue(t.logical() >= 1);
        assertTrue(t.physical() >= 1);
    }
}
