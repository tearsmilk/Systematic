// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.memory;

/**
 * Verdict of a start-admission check. When {@link #admitted()} is false, {@link #need()} bytes were
 * required but only {@link #available()} were free.
 */
public record Admission(boolean admitted, long need, long available) {
    public static Admission ok(long need, long available) {
        return new Admission(true, need, available);
    }

    public static Admission insufficient(long need, long available) {
        return new Admission(false, need, available);
    }
}
