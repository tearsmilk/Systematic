// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import java.util.List;

/** One physical core and the logical CPUs on it (more than one means SMT/hyper-threading). */
public record CoreInfo(int physicalId, List<Integer> logicalCpus) {
}
