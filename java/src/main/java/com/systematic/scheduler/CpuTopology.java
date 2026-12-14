// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.TreeMap;
import java.util.TreeSet;

/**
 * A snapshot of the machine's CPU topology: logical CPUs, distinct physical cores, and the SMT siblings
 * within each core. The pure core is {@link #parseTopology}; {@link #detect} is the only probe (reads
 * sysfs on Linux, degrades to a flat "each CPU is its own core" view otherwise).
 */
public record CpuTopology(int logical, int physical, List<CoreInfo> cores) {

    /** Whether the machine uses SMT (more logical CPUs than physical cores). */
    public boolean isSmt() {
        for (CoreInfo c : cores) {
            if (c.logicalCpus().size() > 1) {
                return true;
            }
        }
        return physical > 0 && logical > physical;
    }

    /** The set of all logical CPUs; falls back to {@code 0..logical} when no cores were recorded. */
    public TreeSet<Integer> allCpus() {
        TreeSet<Integer> set = new TreeSet<>();
        for (CoreInfo c : cores) {
            set.addAll(c.logicalCpus());
        }
        if (set.isEmpty()) {
            for (int i = 0; i < logical; i++) {
                set.add(i);
            }
        }
        return set;
    }

    /** The other logical CPUs sharing a physical core with {@code cpu}; empty if unknown/none. */
    public List<Integer> siblingOf(int cpu) {
        for (CoreInfo c : cores) {
            if (c.logicalCpus().contains(cpu)) {
                List<Integer> out = new ArrayList<>();
                for (int other : c.logicalCpus()) {
                    if (other != cpu) {
                        out.add(other);
                    }
                }
                return out;
            }
        }
        return new ArrayList<>();
    }

    /**
     * Builds a topology from a flat table of {@code [cpu, physicalCoreKey]} pairs. PURE and deterministic:
     * cores ordered by key, CPUs within a core ascending.
     */
    public static CpuTopology parseTopology(int logicalCount, int[][] perCpuCoreKey) {
        TreeMap<Integer, TreeSet<Integer>> byCore = new TreeMap<>();
        for (int[] pair : perCpuCoreKey) {
            byCore.computeIfAbsent(pair[1], k -> new TreeSet<>()).add(pair[0]);
        }
        List<CoreInfo> cores = new ArrayList<>();
        for (var e : byCore.entrySet()) {
            cores.add(new CoreInfo(e.getKey(), new ArrayList<>(e.getValue())));
        }
        return new CpuTopology(logicalCount, cores.size(), cores);
    }

    /** Probes the real machine topology (sysfs on Linux, else a flat fallback). */
    public static CpuTopology detect() {
        CpuTopology t = detectLinux();
        if (t != null && t.logical() > 0) {
            return t;
        }
        return flatFallback();
    }

    private static CpuTopology flatFallback() {
        int n = Math.max(1, Runtime.getRuntime().availableProcessors());
        int[][] pairs = new int[n][2];
        for (int c = 0; c < n; c++) {
            pairs[c][0] = c;
            pairs[c][1] = c;
        }
        return parseTopology(n, pairs);
    }

    private static CpuTopology detectLinux() {
        try {
            Path base = Path.of("/sys/devices/system/cpu");
            if (!Files.isDirectory(base)) {
                return null;
            }
            List<Integer> cpus = new ArrayList<>();
            try (var stream = Files.list(base)) {
                for (Path p : (Iterable<Path>) stream::iterator) {
                    String name = p.getFileName().toString();
                    if (name.startsWith("cpu")) {
                        String rest = name.substring(3);
                        if (!rest.isEmpty() && rest.chars().allMatch(Character::isDigit)) {
                            cpus.add(Integer.parseInt(rest));
                        }
                    }
                }
            }
            if (cpus.isEmpty()) {
                return null;
            }
            cpus.sort(Integer::compareTo);
            int[][] pairs = new int[cpus.size()][2];
            for (int i = 0; i < cpus.size(); i++) {
                int cpu = cpus.get(i);
                Path topo = base.resolve("cpu" + cpu).resolve("topology");
                int pkg = readIntFile(topo.resolve("physical_package_id"), 0);
                int core = readIntFile(topo.resolve("core_id"), cpu);
                // Fold (package, core) into one key; core_id fits well under 2^20 on real hardware.
                int key = pkg * (1 << 20) + core;
                pairs[i][0] = cpu;
                pairs[i][1] = key;
            }
            return parseTopology(cpus.size(), pairs);
        } catch (Exception e) {
            return null;
        }
    }

    private static int readIntFile(Path path, int dflt) {
        try {
            return Integer.parseInt(Files.readString(path).trim());
        } catch (Exception e) {
            return dflt;
        }
    }
}
