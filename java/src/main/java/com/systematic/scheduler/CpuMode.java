// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

/** The scheduling mode for one server (kept independent of config's {@code SchedulerMode}). */
public enum CpuMode {
    STATIC,
    DYNAMIC,
    EXCLUSIVE,
    SHARED,
    AUTO
}
