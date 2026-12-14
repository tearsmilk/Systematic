// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;
import java.util.TreeSet;
import org.junit.jupiter.api.Test;

class AffinityCgroupTest {

    private static TreeSet<Integer> set(int... xs) {
        TreeSet<Integer> s = new TreeSet<>();
        for (int x : xs) {
            s.add(x);
        }
        return s;
    }

    @Test
    void cpuListFormatsAscendingCsv() {
        assertEquals("2,3,4", Affinity.cpuList(set(4, 2, 3)));
        assertEquals("", Affinity.cpuList(set()));
        assertEquals("7", Affinity.cpuList(set(7)));
    }

    @Test
    void launchPrefixBuildsTasksetInvocation() {
        assertEquals(List.of("taskset", "-c", "2,3"), Affinity.launchPrefix(set(2, 3)));
        assertTrue(Affinity.launchPrefix(set()).isEmpty());
    }

    @Test
    void applyToEmptySetIsNoop() {
        Affinity.applyToPid(1, set()); // must not throw
    }

    @Test
    void cgroupDetectNeverThrows() {
        // Environment-independent: true on a mounted host, false on a locked slot. Never throws.
        boolean ignored = Cgroup.available();
        assertTrue(ignored || !ignored);
    }

    @Test
    void sanitizeScopeNameIsSafe() {
        assertEquals("systematic-lobby.scope", Cgroup.sanitizeScopeName("lobby"));
        assertEquals("systematic-prison-1_v2.scope", Cgroup.sanitizeScopeName("prison-1_v2"));
        assertEquals("systematic-bad____name_path.scope", Cgroup.sanitizeScopeName("bad/../name path"));
    }
}
