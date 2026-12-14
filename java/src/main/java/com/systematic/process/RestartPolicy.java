// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.process;

import java.time.Duration;

/**
 * Automatic-restart behaviour after an unexpected exit: capped exponential backoff up to {@code maxRetries},
 * with the retry counter reset once a process has run at least {@code stableAfter}.
 */
public record RestartPolicy(boolean enabled, int maxRetries, Duration backoffInitial,
                            Duration backoffMax, Duration stableAfter) {

    public static RestartPolicy defaults() {
        return new RestartPolicy(true, 5, Duration.ofSeconds(2), Duration.ofSeconds(60), Duration.ofSeconds(60));
    }

    /** A policy that never restarts (one-shot/manual processes and tests). */
    public static RestartPolicy never() {
        return new RestartPolicy(false, 5, Duration.ofSeconds(2), Duration.ofSeconds(60), Duration.ofSeconds(60));
    }
}
