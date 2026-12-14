// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.memory;

/**
 * Snapshot of memory, in bytes. {@code total} is the effective ceiling (the container's cgroup limit
 * when one applies, otherwise physical {@code MemTotal}); {@code available} is the headroom estimate.
 */
public record SystemMemory(long total, long available) {
}
