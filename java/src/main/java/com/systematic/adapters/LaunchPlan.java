// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.adapters;

import java.util.List;
import java.util.Map;

/**
 * A ready launch plan: everything {@code systematic-process} needs to build a {@code LaunchSpec}.
 * Mirrors the Rust {@code LaunchPlan}. {@code readyMarker}/{@code stopCommand} are nullable.
 */
public record LaunchPlan(
        String program,
        List<String> args,
        Map<String, String> env,
        String readyMarker,
        String stopCommand,
        long stopTimeoutSeconds,
        List<PreparedFile> files) {
}
