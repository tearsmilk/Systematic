// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.TreeMap;

/**
 * CPU load from {@code /proc/stat} deltas. {@link #parseProcStat} and {@link #utilization} are pure;
 * {@link #readProcStat} is the only probe (Linux-only).
 */
public final class Load {
    private Load() {
    }

    /** Parsed {@code /proc/stat}: the aggregate {@code cpu} line (nullable) and per-CPU lines, ascending. */
    public record ProcStat(CpuTimes aggregate, List<CpuTimes> perCpu) {
    }

    /** Parses {@code /proc/stat} text. PURE. Unknown trailing fields ignored; missing fields default to 0. */
    public static ProcStat parseProcStat(String text) {
        CpuTimes aggregate = null;
        TreeMap<Integer, CpuTimes> perCpu = new TreeMap<>();
        for (String line : text.split("\n")) {
            String[] parts = line.trim().split("\\s+");
            if (parts.length == 0 || !parts[0].startsWith("cpu")) {
                continue;
            }
            String rest = parts[0].substring(3);
            CpuTimes times = parseFields(parts);
            if (rest.isEmpty()) {
                aggregate = times;
            } else {
                try {
                    perCpu.put(Integer.parseInt(rest), times);
                } catch (NumberFormatException ignored) {
                    // not a per-cpu line
                }
            }
        }
        return new ProcStat(aggregate, new ArrayList<>(perCpu.values()));
    }

    private static CpuTimes parseFields(String[] parts) {
        long[] v = new long[10];
        for (int i = 0; i < 10 && (i + 1) < parts.length; i++) {
            try {
                v[i] = Long.parseLong(parts[i + 1]);
            } catch (NumberFormatException e) {
                v[i] = 0;
            }
        }
        return new CpuTimes(v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9]);
    }

    /** Busy fractions from two {@code /proc/stat} snapshots. PURE. A non-advancing window yields 0.0. */
    public static Utilization utilization(String prev, String next) {
        ProcStat p = parseProcStat(prev);
        ProcStat n = parseProcStat(next);
        double total = (p.aggregate() != null && n.aggregate() != null)
                ? busyFraction(p.aggregate(), n.aggregate()) : 0.0;
        List<Double> perCpu = new ArrayList<>();
        int k = Math.min(p.perCpu().size(), n.perCpu().size());
        for (int i = 0; i < k; i++) {
            perCpu.add(busyFraction(p.perCpu().get(i), n.perCpu().get(i)));
        }
        return new Utilization(total, perCpu);
    }

    private static double busyFraction(CpuTimes prev, CpuTimes next) {
        long total = Math.max(0, next.total() - prev.total());
        if (total == 0) {
            return 0.0;
        }
        long idle = Math.max(0, next.idleTicks() - prev.idleTicks());
        long busy = Math.max(0, total - idle);
        double f = (double) busy / (double) total;
        return Math.max(0.0, Math.min(1.0, f));
    }

    /** Reads {@code /proc/stat}; {@code null} off Linux or when unreadable (caller degrades). */
    public static String readProcStat() {
        try {
            Path p = Path.of("/proc/stat");
            return Files.isReadable(p) ? Files.readString(p) : null;
        } catch (Exception e) {
            return null;
        }
    }
}
