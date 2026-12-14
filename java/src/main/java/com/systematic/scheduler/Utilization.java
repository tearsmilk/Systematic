// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import java.util.List;

/**
 * A utilization reading. {@code total} is the whole-machine busy fraction; {@code perCpu} holds one
 * fraction per logical CPU, each clamped to {@code 0.0..1.0}.
 */
public record Utilization(double total, List<Double> perCpu) {
}
