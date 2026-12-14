// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import java.util.List;
import java.util.TreeMap;
import java.util.TreeSet;

/** The computed CPU assignment: a CPU set per server id, plus any planning warnings (Russian). */
public record Plan(TreeMap<String, TreeSet<Integer>> assignments, List<String> warnings) {
}
