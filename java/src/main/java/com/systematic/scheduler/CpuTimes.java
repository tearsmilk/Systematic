// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

/**
 * Jiffy counters for one CPU line of {@code /proc/stat}. {@code guest}/{@code guestNice} are already folded
 * into {@code user}/{@code nice} by the kernel, so they are kept for completeness but excluded from
 * {@link #total()} to avoid double counting.
 */
public record CpuTimes(long user, long nice, long system, long idle, long iowait,
                       long irq, long softirq, long steal, long guest, long guestNice) {

    /** Ticks counted as idle (idle + iowait). */
    public long idleTicks() {
        return idle + iowait;
    }

    /** Total ticks in the window (idle plus every busy class, excluding the guest aliases). */
    public long total() {
        return user + nice + system + idle + iowait + irq + softirq + steal;
    }
}
