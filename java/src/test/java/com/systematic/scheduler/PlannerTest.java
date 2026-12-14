// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;
import java.util.TreeSet;
import org.junit.jupiter.api.Test;

class PlannerTest {

    private static CpuTopology topo8() {
        int[][] pairs = new int[8][2];
        for (int c = 0; c < 8; c++) {
            pairs[c][0] = c;
            pairs[c][1] = c;
        }
        return CpuTopology.parseTopology(8, pairs);
    }

    private static ServerCpuRequest req(String id, CpuMode mode) {
        return new ServerCpuRequest(id, mode, List.of(), null, null, "paper", 0);
    }

    private static TreeSet<Integer> set(int... xs) {
        TreeSet<Integer> s = new TreeSet<>();
        for (int x : xs) {
            s.add(x);
        }
        return s;
    }

    @Test
    void reservedIsNeverAssigned() {
        Plan p = Planner.plan(topo8(), set(0, 1), List.of(req("a", CpuMode.SHARED)));
        TreeSet<Integer> a = p.assignments().get("a");
        assertFalse(a.contains(0) || a.contains(1));
        assertEquals(set(2, 3, 4, 5, 6, 7), a);
    }

    @Test
    void staticUsesExplicitAffinityAndDropsInvalid() {
        ServerCpuRequest r = new ServerCpuRequest("a", CpuMode.STATIC, List.of(0, 2, 3, 99),
                null, null, "paper", 0);
        Plan p = Planner.plan(topo8(), set(0), List.of(r));
        assertEquals(set(2, 3), p.assignments().get("a"));
        assertEquals(2, p.warnings().size());
        assertTrue(p.warnings().stream().anyMatch(w -> w.contains("зарезервирован")));
        assertTrue(p.warnings().stream().anyMatch(w -> w.contains("вне топологии")));
    }

    @Test
    void exclusiveRemovesCpusFromSharedPool() {
        ServerCpuRequest ex = new ServerCpuRequest("ex", CpuMode.EXCLUSIVE, List.of(0, 1),
                null, null, "paper", 0);
        Plan p = Planner.plan(topo8(), set(), List.of(ex, req("sh", CpuMode.SHARED)));
        assertEquals(set(0, 1), p.assignments().get("ex"));
        TreeSet<Integer> shared = p.assignments().get("sh");
        assertFalse(shared.contains(0) || shared.contains(1));
        assertEquals(6, shared.size());
    }

    @Test
    void exclusiveOverlapFirstWinsWithWarning() {
        ServerCpuRequest a = new ServerCpuRequest("a", CpuMode.EXCLUSIVE, List.of(2, 3),
                null, null, "paper", 0);
        ServerCpuRequest b = new ServerCpuRequest("b", CpuMode.EXCLUSIVE, List.of(3, 4),
                null, null, "paper", 0);
        Plan p = Planner.plan(topo8(), set(), List.of(a, b));
        assertEquals(set(2, 3), p.assignments().get("a"));
        assertEquals(set(4), p.assignments().get("b"));
        assertTrue(p.warnings().stream().anyMatch(w -> w.contains("первый выигрывает")));
    }

    @Test
    void exclusiveWithoutAffinityTakesMinCpusFromFreePool() {
        ServerCpuRequest a = new ServerCpuRequest("a", CpuMode.EXCLUSIVE, List.of(), 3, null, "paper", 0);
        Plan p = Planner.plan(topo8(), set(), List.of(a));
        assertEquals(set(0, 1, 2), p.assignments().get("a"));
    }

    @Test
    void dynamicTakesMinCpusDefaultOne() {
        ServerCpuRequest d2 = new ServerCpuRequest("d2", CpuMode.DYNAMIC, List.of(), 3, null, "paper", 0);
        Plan p = Planner.plan(topo8(), set(), List.of(req("d1", CpuMode.DYNAMIC), d2));
        assertEquals(set(0), p.assignments().get("d1"));
        assertEquals(set(0, 1, 2), p.assignments().get("d2"));
    }

    @Test
    void dynamicRespectsMaxCpus() {
        ServerCpuRequest d = new ServerCpuRequest("d", CpuMode.DYNAMIC, List.of(), 5, 2, "paper", 0);
        Plan p = Planner.plan(topo8(), set(), List.of(d));
        assertEquals(2, p.assignments().get("d").size());
    }

    @Test
    void autoPaperGetsAboutTwoFoliaMore() {
        ServerCpuRequest paper = new ServerCpuRequest("paper", CpuMode.AUTO, List.of(), null, null, "paper", 0);
        Plan p1 = Planner.plan(topo8(), set(), List.of(paper));
        assertEquals(2, p1.assignments().get("paper").size());
        ServerCpuRequest folia = new ServerCpuRequest("folia", CpuMode.AUTO, List.of(), null, null, "folia", 0);
        Plan p2 = Planner.plan(topo8(), set(), List.of(folia));
        assertTrue(p2.assignments().get("folia").size() > 2);
    }

    @Test
    void autoWeightsByPriorityWhenTight() {
        int[][] pairs = new int[4][2];
        for (int c = 0; c < 4; c++) {
            pairs[c][0] = c;
            pairs[c][1] = c;
        }
        CpuTopology topo = CpuTopology.parseTopology(4, pairs);
        ServerCpuRequest hi = new ServerCpuRequest("hi", CpuMode.AUTO, List.of(), null, null, "paper", 10);
        ServerCpuRequest lo1 = new ServerCpuRequest("lo1", CpuMode.AUTO, List.of(), null, null, "paper", 1);
        ServerCpuRequest lo2 = new ServerCpuRequest("lo2", CpuMode.AUTO, List.of(), null, null, "paper", 1);
        Plan p = Planner.plan(topo, set(), List.of(hi, lo1, lo2));
        assertTrue(p.assignments().get("hi").size() >= p.assignments().get("lo1").size());
        assertTrue(p.assignments().values().stream().noneMatch(TreeSet::isEmpty));
    }

    @Test
    void everyServerGetsAtLeastOneCpu() {
        int[][] pairs = {{0, 0}, {1, 1}};
        CpuTopology topo = CpuTopology.parseTopology(2, pairs);
        ServerCpuRequest ex = new ServerCpuRequest("ex", CpuMode.EXCLUSIVE, List.of(0, 1),
                null, null, "paper", 0);
        Plan p = Planner.plan(topo, set(), List.of(ex, req("sh", CpuMode.SHARED)));
        assertFalse(p.assignments().get("sh").isEmpty());
    }

    @Test
    void allReservedLeavesEmptyAssignmentWithWarning() {
        Plan p = Planner.plan(topo8(), set(0, 1, 2, 3, 4, 5, 6, 7), List.of(req("a", CpuMode.SHARED)));
        assertTrue(p.assignments().get("a").isEmpty());
        assertTrue(p.warnings().stream().anyMatch(w -> w.contains("нет доступных CPU")));
    }

    @Test
    void planIsDeterministic() {
        ServerCpuRequest a = new ServerCpuRequest("a", CpuMode.AUTO, List.of(), null, null, "folia", 3);
        ServerCpuRequest b = req("b", CpuMode.DYNAMIC);
        ServerCpuRequest c = new ServerCpuRequest("c", CpuMode.STATIC, List.of(6, 7), null, null, "paper", 0);
        List<ServerCpuRequest> reqs = List.of(a, b, c);
        assertEquals(Planner.plan(topo8(), set(1), reqs), Planner.plan(topo8(), set(1), reqs));
    }
}
