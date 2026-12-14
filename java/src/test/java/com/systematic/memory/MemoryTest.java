// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.memory;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;
import java.util.Map;
import org.junit.jupiter.api.Test;

class MemoryTest {

    private static final String MEMINFO = String.join("\n",
            "MemTotal:       16384000 kB",
            "MemFree:         1048576 kB",
            "MemAvailable:    8192000 kB",
            "Buffers:          102400 kB",
            "Cached:          4096000 kB",
            "");

    @Test
    void parseMeminfoExtractsTotalAndAvailable() {
        SystemMemory m = Memory.parseMeminfo(MEMINFO);
        assertEquals(16_384_000L * 1024, m.total());
        assertEquals(8_192_000L * 1024, m.available());
    }

    @Test
    void parseMeminfoMissingAvailableIsNull() {
        assertNull(Memory.parseMeminfo("MemTotal: 16384000 kB\nMemFree: 1048576 kB\n"));
    }

    @Test
    void parseMeminfoGarbageIsNull() {
        assertNull(Memory.parseMeminfo("MemTotal: xyz kB\nMemAvailable: 8192000 kB\n"));
    }

    @Test
    void parseMeminfoEmptyIsNull() {
        assertNull(Memory.parseMeminfo(""));
    }

    @Test
    void parseVmRssExtractsBytes() {
        String status = String.join("\n",
                "Name:   java", "Pid:    4242", "VmPeak:   900000 kB",
                "VmRSS:    512000 kB", "Threads:  40", "");
        assertEquals(512_000L * 1024, Memory.parseVmRss(status));
    }

    @Test
    void parseVmRssMissingIsNull() {
        assertNull(Memory.parseVmRss("Name: java\nPid: 1\n"));
    }

    @Test
    void parseVmRssGarbageIsNull() {
        assertNull(Memory.parseVmRss("VmRSS:   notanumber kB\n"));
    }

    @Test
    void admitOkWhenEnough() {
        AdmissionRequest req = new AdmissionRequest(
                2L * 1024 * 1024 * 1024, 4L * 1024 * 1024 * 1024,
                2L * 1024 * 1024 * 1024, 512L * 1024 * 1024);
        long available = 3L * 1024 * 1024 * 1024;
        assertTrue(Memory.admit(available, req).admitted());
    }

    @Test
    void admitInsufficientReportsNeedAndAvailable() {
        AdmissionRequest req = new AdmissionRequest(0, 0,
                2L * 1024 * 1024 * 1024, 1024L * 1024 * 1024);
        long available = 2L * 1024 * 1024 * 1024;
        Admission a = Memory.admit(available, req);
        assertFalse(a.admitted());
        assertEquals(3L * 1024 * 1024 * 1024, a.need());
        assertEquals(available, a.available());
    }

    @Test
    void admitExactFitIsOk() {
        assertTrue(Memory.admit(2048, new AdmissionRequest(0, 0, 1024, 1024)).admitted());
    }

    @Test
    void admitHandlesOverflowWithoutException() {
        AdmissionRequest req = new AdmissionRequest(0, 0, Long.MAX_VALUE, Long.MAX_VALUE);
        Admission a = Memory.admit(1024, req);
        assertFalse(a.admitted());
        assertEquals(Long.MAX_VALUE, a.need());
    }

    @Test
    void jvmMemoryArgsBoth() {
        assertEquals(List.of("-Xms1G", "-Xmx2G"),
                Memory.jvmMemoryArgs(1L * 1024 * 1024 * 1024, 2L * 1024 * 1024 * 1024));
    }

    @Test
    void jvmMemoryArgsOnlyXmx() {
        assertEquals(List.of("-Xmx2G"), Memory.jvmMemoryArgs(null, 2L * 1024 * 1024 * 1024));
    }

    @Test
    void jvmMemoryArgsNone() {
        assertTrue(Memory.jvmMemoryArgs(null, null).isEmpty());
    }

    @Test
    void defaultGcFlagsHeavyCoresUseG1() {
        for (String core : List.of("paper", "Spigot", "BUKKIT", "purpur", "leaf")) {
            List<String> flags = Memory.defaultGcFlags(core);
            assertTrue(flags.contains("-XX:+UseG1GC"), core + " должен получить G1");
            assertTrue(flags.stream().anyMatch(f -> f.contains("G1HeapRegionSize")),
                    core + " должен получить тяжёлый G1-набор");
        }
    }

    @Test
    void defaultGcFlagsOtherCoreIsLighter() {
        List<String> flags = Memory.defaultGcFlags("fabric");
        assertTrue(flags.contains("-XX:+UseG1GC"));
        assertFalse(flags.stream().anyMatch(f -> f.contains("G1HeapRegionSize")));
    }

    @Test
    void humanBytesFormatsBinaryUnits() {
        assertEquals("512 B", Memory.humanBytes(512));
        assertEquals("1.0 KiB", Memory.humanBytes(1024));
        assertEquals("1.0 MiB", Memory.humanBytes(1024 * 1024));
        assertEquals("1.0 GiB", Memory.humanBytes(1024L * 1024 * 1024));
        assertEquals("1.5 GiB", Memory.humanBytes(1024L * 1024 * 1024 + 512L * 1024 * 1024));
    }

    @Test
    void formatSizePicksLargestEvenUnit() {
        assertEquals("2G", Memory.formatSize(2L * 1024 * 1024 * 1024));
        assertEquals("1536M", Memory.formatSize(1536L * 1024 * 1024));
        assertEquals("512K", Memory.formatSize(512L * 1024));
        assertEquals("123", Memory.formatSize(123));
        assertEquals("0", Memory.formatSize(0));
    }

    @Test
    void orderByPriorityHigherFirstThenId() {
        List<String> ordered = Memory.orderByPriority(List.of(
                Map.entry("lobby", 5), Map.entry("survival", 10),
                Map.entry("creative", 10), Map.entry("minigames", 1)));
        assertEquals(List.of("creative", "survival", "lobby", "minigames"), ordered);
    }

    @Test
    void orderByPriorityEmpty() {
        assertTrue(Memory.orderByPriority(List.of()).isEmpty());
    }

    // ---- cgroup-aware (the panel fix) ----

    @Test
    void parseCgroupV2MaxHandlesMaxAndNumbers() {
        assertNull(Memory.parseCgroupV2Max("max"));
        assertNull(Memory.parseCgroupV2Max(""));
        assertNull(Memory.parseCgroupV2Max(null));
        assertEquals(8L * 1024 * 1024 * 1024, Memory.parseCgroupV2Max("8589934592\n"));
        assertNull(Memory.parseCgroupV2Max("9223372036854771712")); // sentinel-large -> unlimited
    }

    @Test
    void parseCgroupLongReadsUsage() {
        assertEquals(1234567L, Memory.parseCgroupLong("1234567\n"));
        assertNull(Memory.parseCgroupLong("max"));
        assertNull(Memory.parseCgroupLong("garbage"));
    }

    @Test
    void effectiveMemoryPrefersCgroupCapOverHost() {
        SystemMemory host = new SystemMemory(16L * 1024 * 1024 * 1024, 12L * 1024 * 1024 * 1024);
        long cap = 8L * 1024 * 1024 * 1024;
        long usage = 2L * 1024 * 1024 * 1024;
        SystemMemory eff = Memory.effectiveMemory(host, cap, usage);
        assertEquals(cap, eff.total());
        // available = cap - usage = 6G, but clamped to host.available (12G) -> stays 6G
        assertEquals(6L * 1024 * 1024 * 1024, eff.available());
    }

    @Test
    void effectiveMemoryAvailableClampedToHostAvailable() {
        SystemMemory host = new SystemMemory(16L * 1024 * 1024 * 1024, 1L * 1024 * 1024 * 1024);
        long cap = 8L * 1024 * 1024 * 1024;
        SystemMemory eff = Memory.effectiveMemory(host, cap, 0L);
        // cap-usage = 8G, but host only reports 1G available -> clamp to 1G
        assertEquals(cap, eff.total());
        assertEquals(1L * 1024 * 1024 * 1024, eff.available());
    }

    @Test
    void effectiveMemoryIgnoresCapAtOrAboveHostTotal() {
        SystemMemory host = new SystemMemory(8L * 1024 * 1024 * 1024, 6L * 1024 * 1024 * 1024);
        // cap == host.total -> not a real bound -> fall back to host
        SystemMemory eff = Memory.effectiveMemory(host, 8L * 1024 * 1024 * 1024, 0L);
        assertEquals(host, eff);
    }

    @Test
    void effectiveMemoryNoCapReturnsHost() {
        SystemMemory host = new SystemMemory(8L * 1024 * 1024 * 1024, 6L * 1024 * 1024 * 1024);
        assertEquals(host, Memory.effectiveMemory(host, null, null));
    }

    @Test
    void readEffectiveMemoryDoesNotThrow() {
        // On this Linux container returns a snapshot; invariant: available <= total.
        SystemMemory m = Memory.readEffectiveMemory();
        if (m != null) {
            assertTrue(m.available() <= m.total());
        }
    }
}
