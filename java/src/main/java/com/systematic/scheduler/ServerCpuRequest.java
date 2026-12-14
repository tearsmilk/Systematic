// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import java.util.List;

/**
 * One server's CPU request, as the kernel assembles it from config. {@code affinity} is for
 * static/exclusive modes; {@code minCpus}/{@code maxCpus} may be null; {@code coreKind} is lower-cased by
 * the planner.
 */
public record ServerCpuRequest(String id, CpuMode mode, List<Integer> affinity,
                               Integer minCpus, Integer maxCpus, String coreKind, int priority) {

    /** Convenience constructor with defaults (empty affinity, no bands, priority 0). */
    public static ServerCpuRequest of(String id, CpuMode mode, String coreKind) {
        return new ServerCpuRequest(id, mode, List.of(), null, null, coreKind, 0);
    }
}
