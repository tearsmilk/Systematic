// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.memory;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Map;

/**
 * Memory manager for child microservers: how much memory exists and is available, how much a process
 * uses (RSS), whether a new server may start under current pressure, and how to build JVM heap/GC args.
 *
 * <p><b>Panel-aware (the reason this Java edition exists):</b> inside a container the physical
 * {@code /proc/meminfo} shows the WHOLE host, not the slot's cap, so admission would wildly
 * over-admit. {@link #readEffectiveMemory()} therefore prefers the cgroup limit (v2 {@code memory.max}
 * / v1 {@code memory.limit_in_bytes}) and falls back to {@code /proc/meminfo} only when no cap applies.
 *
 * <p>Honest caveats carried over from the Rust edition: {@code -Xmx} is not total JVM memory (metaspace,
 * thread stacks, direct buffers, JIT code and GC structures live outside the heap, so RSS exceeds -Xmx);
 * admission is a heuristic over the moving {@code MemAvailable}/usage estimate, not a guarantee; and
 * {@code -Xmx} cannot be resized on a live JVM — a memory change means a restart.
 *
 * <p>All text parsing is pure and unit-tested on synthetic data; file reads are thin wrappers that
 * return {@code null} when unavailable.
 */
public final class Memory {
    /** A cgroup limit at or above this is treated as "unlimited" (v1 sentinels, or >½ of long). */
    static final long UNLIMITED_THRESHOLD = Long.MAX_VALUE / 2;

    private Memory() {
    }

    // ---- /proc/meminfo ----

    /** Parses {@code /proc/meminfo} text into {@link SystemMemory}; {@code null} if a field is missing. */
    public static SystemMemory parseMeminfo(String text) {
        Long total = meminfoFieldBytes(text, "MemTotal");
        Long available = meminfoFieldBytes(text, "MemAvailable");
        if (total == null || available == null) {
            return null;
        }
        return new SystemMemory(total, available);
    }

    private static Long meminfoFieldBytes(String text, String key) {
        for (String line : text.split("\n")) {
            int colon = line.indexOf(':');
            if (colon < 0) {
                continue;
            }
            if (!line.substring(0, colon).trim().equals(key)) {
                continue;
            }
            String rest = line.substring(colon + 1).trim();
            String[] toks = rest.split("\\s+");
            if (toks.length == 0) {
                return null;
            }
            try {
                long kb = Long.parseLong(toks[0]);
                return Math.multiplyExact(kb, 1024L);
            } catch (NumberFormatException | ArithmeticException e) {
                return null;
            }
        }
        return null;
    }

    /** Reads {@code /proc/meminfo}; {@code null} off Linux or when unreadable. */
    public static SystemMemory readSystemMemory() {
        String text = readFile("/proc/meminfo");
        return (text == null) ? null : parseMeminfo(text);
    }

    // ---- /proc/<pid>/status VmRSS ----

    /** Parses {@code VmRSS} (in bytes) from {@code /proc/<pid>/status} text; {@code null} if absent. */
    public static Long parseVmRss(String statusText) {
        for (String line : statusText.split("\n")) {
            int colon = line.indexOf(':');
            if (colon < 0) {
                continue;
            }
            if (!line.substring(0, colon).trim().equals("VmRSS")) {
                continue;
            }
            String[] toks = line.substring(colon + 1).trim().split("\\s+");
            if (toks.length == 0) {
                return null;
            }
            try {
                return Math.multiplyExact(Long.parseLong(toks[0]), 1024L);
            } catch (NumberFormatException | ArithmeticException e) {
                return null;
            }
        }
        return null;
    }

    /** Resident set size of a process via {@code /proc/<pid>/status}; {@code null} if gone/unavailable. */
    public static Long processRss(long pid) {
        String text = readFile("/proc/" + pid + "/status");
        return (text == null) ? null : parseVmRss(text);
    }

    // ---- cgroup-aware effective memory (the panel fix) ----

    /**
     * Parses a cgroup v2 {@code memory.max} value: a byte count, or {@code "max"} meaning unlimited
     * ({@code null}). {@code null} also on unparseable input.
     */
    public static Long parseCgroupV2Max(String text) {
        if (text == null) {
            return null;
        }
        String s = text.trim();
        if (s.isEmpty() || s.equals("max")) {
            return null;
        }
        try {
            long v = Long.parseLong(s);
            return (v <= 0 || v >= UNLIMITED_THRESHOLD) ? null : v;
        } catch (NumberFormatException e) {
            return null;
        }
    }

    /** Parses a single-number cgroup file (usage/limit); {@code null} if unparseable or sentinel-large. */
    public static Long parseCgroupLong(String text) {
        if (text == null) {
            return null;
        }
        String s = text.trim();
        if (s.isEmpty() || s.equals("max")) {
            return null;
        }
        try {
            long v = Long.parseLong(s.split("\\s+")[0]);
            return (v < 0 || v >= UNLIMITED_THRESHOLD) ? null : v;
        } catch (NumberFormatException e) {
            return null;
        }
    }

    /**
     * Pure combiner: given the host snapshot and an optional cgroup limit/usage, returns the effective
     * memory ceiling. The cgroup cap wins only when it is a real bound (present and, when the host total
     * is known, strictly below it); available is limit minus usage, never above the host's own available.
     */
    public static SystemMemory effectiveMemory(SystemMemory host, Long cgroupLimit, Long cgroupUsage) {
        boolean capApplies = cgroupLimit != null
                && (host == null || cgroupLimit < host.total());
        if (!capApplies) {
            return host;
        }
        long usage = (cgroupUsage == null) ? 0L : Math.max(0L, cgroupUsage);
        long avail = Math.max(0L, cgroupLimit - usage);
        if (host != null) {
            avail = Math.min(avail, host.available());
        }
        return new SystemMemory(cgroupLimit, avail);
    }

    /**
     * Effective memory for admission decisions: cgroup v2, then v1, then {@code /proc/meminfo}. This is
     * what the kernel should consult on a panel slot so it does not over-admit against host RAM.
     */
    public static SystemMemory readEffectiveMemory() {
        SystemMemory host = readSystemMemory();

        // cgroup v2 (unified hierarchy)
        Long v2Limit = parseCgroupV2Max(readFile("/sys/fs/cgroup/memory.max"));
        if (v2Limit != null) {
            Long v2Usage = parseCgroupLong(readFile("/sys/fs/cgroup/memory.current"));
            return effectiveMemory(host, v2Limit, v2Usage);
        }

        // cgroup v1
        Long v1Limit = parseCgroupLong(readFile("/sys/fs/cgroup/memory/memory.limit_in_bytes"));
        if (v1Limit != null) {
            Long v1Usage = parseCgroupLong(readFile("/sys/fs/cgroup/memory/memory.usage_in_bytes"));
            return effectiveMemory(host, v1Limit, v1Usage);
        }

        return host;
    }

    // ---- admission ----

    /**
     * Decides whether a new server may start given current available memory. Need is
     * {@code requestXmx + headroom}; if it exceeds {@code systemAvailable} the start is refused.
     * Saturating arithmetic avoids overflow. Pure function.
     */
    public static Admission admit(long systemAvailable, AdmissionRequest req) {
        long need = saturatingAdd(req.requestXmx(), req.headroom());
        if (need > systemAvailable) {
            return Admission.insufficient(need, systemAvailable);
        }
        return Admission.ok(need, systemAvailable);
    }

    private static long saturatingAdd(long a, long b) {
        long r = a + b;
        if (((a ^ r) & (b ^ r)) < 0) {
            return Long.MAX_VALUE;
        }
        return r;
    }

    // ---- JVM args ----

    /** Builds {@code -Xms}/{@code -Xmx} for the given heap sizes (bytes); nulls are skipped. */
    public static List<String> jvmMemoryArgs(Long xms, Long xmx) {
        List<String> args = new ArrayList<>();
        if (xms != null) {
            args.add("-Xms" + formatSize(xms));
        }
        if (xmx != null) {
            args.add("-Xmx" + formatSize(xmx));
        }
        return args;
    }

    /**
     * Default GC flags per core kind. Heavy Bukkit-family cores (paper/spigot/bukkit/purpur/leaf) get a
     * tuned G1 set; others get a lighter universal set. Case-insensitive. Pure function.
     */
    public static List<String> defaultGcFlags(String coreKind) {
        String kind = (coreKind == null ? "" : coreKind.trim().toLowerCase());
        boolean heavy = switch (kind) {
            case "paper", "spigot", "bukkit", "purpur", "leaf" -> true;
            default -> false;
        };
        if (heavy) {
            return List.of(
                    "-XX:+UseG1GC",
                    "-XX:+ParallelRefProcEnabled",
                    "-XX:MaxGCPauseMillis=180",
                    "-XX:+UnlockExperimentalVMOptions",
                    "-XX:+DisableExplicitGC",
                    "-XX:G1HeapRegionSize=8M",
                    "-XX:G1NewSizePercent=30",
                    "-XX:G1MaxNewSizePercent=40",
                    "-XX:G1ReservePercent=20",
                    "-XX:InitiatingHeapOccupancyPercent=15",
                    "-XX:G1MixedGCCountTarget=4",
                    "-XX:+AlwaysPreTouch");
        }
        return List.of(
                "-XX:+UseG1GC",
                "-XX:+ParallelRefProcEnabled",
                "-XX:MaxGCPauseMillis=200",
                "-XX:+DisableExplicitGC");
    }

    // ---- formatting ----

    /** Human-readable binary size, e.g. {@code "1.5 GiB"}. Pure function. */
    public static String humanBytes(long bytes) {
        String[] units = {"B", "KiB", "MiB", "GiB", "TiB", "PiB"};
        if (bytes < 1024) {
            return bytes + " B";
        }
        double value = bytes;
        int unit = 0;
        while (value >= 1024.0 && unit < units.length - 1) {
            value /= 1024.0;
            unit++;
        }
        return String.format(java.util.Locale.ROOT, "%.1f %s", value, units[unit]);
    }

    /** JVM-friendly size: largest binary unit the value divides evenly into. {@code 0 -> "0"}. Pure. */
    public static String formatSize(long bytes) {
        long g = 1024L * 1024L * 1024L;
        long m = 1024L * 1024L;
        long k = 1024L;
        if (bytes == 0) {
            return "0";
        }
        if (bytes % g == 0) {
            return (bytes / g) + "G";
        }
        if (bytes % m == 0) {
            return (bytes / m) + "M";
        }
        if (bytes % k == 0) {
            return (bytes / k) + "K";
        }
        return Long.toString(bytes);
    }

    /**
     * Orders ids by priority (higher first), ties broken by ascending id — a stable, reproducible order
     * for start/admission queues. Pure function; input is not mutated.
     */
    public static List<String> orderByPriority(List<Map.Entry<String, Integer>> idsWithPriority) {
        List<Map.Entry<String, Integer>> items = new ArrayList<>(idsWithPriority);
        items.sort(Comparator.<Map.Entry<String, Integer>>comparingInt(e -> -e.getValue())
                .thenComparing(Map.Entry::getKey));
        List<String> out = new ArrayList<>(items.size());
        for (Map.Entry<String, Integer> e : items) {
            out.add(e.getKey());
        }
        return out;
    }

    // ---- file wrapper ----

    private static String readFile(String path) {
        try {
            Path p = Path.of(path);
            if (!Files.isReadable(p)) {
                return null;
            }
            return Files.readString(p);
        } catch (Exception e) {
            return null;
        }
    }
}
