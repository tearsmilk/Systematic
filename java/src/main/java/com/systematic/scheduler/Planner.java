// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import java.util.ArrayList;
import java.util.List;
import java.util.TreeMap;
import java.util.TreeSet;

/**
 * CPU assignment planning. PURE — no probes. {@link #plan} turns a topology + reserved set + per-server
 * requests into a deterministic {@link Plan}. Mode semantics mirror the Rust edition:
 * Static pins to explicit affinity; Exclusive claims (and removes from the shared pool); Shared gets the
 * whole shared pool; Dynamic gets {@code minCpus} (default 1); Auto sizes by core kind, weighting by
 * priority when the pool is tight. Invariant: every server gets ≥1 CPU when the pool is non-empty.
 */
public final class Planner {
    private Planner() {
    }

    public static Plan plan(CpuTopology topo, TreeSet<Integer> reserved, List<ServerCpuRequest> requests) {
        TreeSet<Integer> all = topo.allCpus();
        TreeSet<Integer> universe = new TreeSet<>(all);
        universe.removeAll(reserved);

        TreeMap<String, TreeSet<Integer>> assignments = new TreeMap<>();
        List<String> warnings = new ArrayList<>();
        TreeSet<Integer> exclusiveClaimed = new TreeSet<>();

        // Pass A: CPU-claiming modes (Static pins, Exclusive owns) in request order.
        for (ServerCpuRequest req : requests) {
            TreeSet<Integer> valid = validateAffinity(req, all, reserved, warnings);
            switch (req.mode()) {
                case STATIC -> assignments.put(req.id(), valid);
                case EXCLUSIVE -> {
                    TreeSet<Integer> claim;
                    if (valid.isEmpty()) {
                        int want = Math.max(1, capped(req.minCpus() == null ? 1 : req.minCpus(), req.maxCpus()));
                        TreeSet<Integer> free = new TreeSet<>(universe);
                        free.removeAll(exclusiveClaimed);
                        if (free.isEmpty()) {
                            warnings.add("сервер " + req.id() + ": нет свободных CPU для эксклюзивного режима");
                        }
                        claim = takeLowest(free, want);
                    } else {
                        claim = new TreeSet<>();
                        for (int cpu : valid) {
                            if (exclusiveClaimed.contains(cpu)) {
                                warnings.add("сервер " + req.id() + ": CPU " + cpu
                                        + " уже занят эксклюзивно другим сервером — пропущен (первый выигрывает)");
                            } else {
                                claim.add(cpu);
                            }
                        }
                    }
                    exclusiveClaimed.addAll(claim);
                    assignments.put(req.id(), claim);
                }
                default -> {
                    // Shared/Dynamic/Auto handled in pass B.
                }
            }
        }

        // The shared pool is everything not exclusively owned.
        TreeSet<Integer> shared = new TreeSet<>(universe);
        shared.removeAll(exclusiveClaimed);

        TreeMap<String, Integer> autoSizes = autoSizes(requests, shared.size());

        // Pass B: pool-drawing modes.
        for (ServerCpuRequest req : requests) {
            switch (req.mode()) {
                case SHARED -> assignments.put(req.id(), new TreeSet<>(shared));
                case DYNAMIC -> {
                    int want = Math.max(1, capped(req.minCpus() == null ? 1 : req.minCpus(), req.maxCpus()));
                    assignments.put(req.id(), takeLowest(shared, want));
                }
                case AUTO -> {
                    int want = autoSizes.getOrDefault(req.id(), 1);
                    assignments.put(req.id(), takeLowest(shared, want));
                }
                default -> {
                    // Static/Exclusive handled in pass A.
                }
            }
        }

        ensureMinimum(assignments, warnings, requests, universe, shared);
        return new Plan(assignments, warnings);
    }

    private static TreeSet<Integer> validateAffinity(ServerCpuRequest req, TreeSet<Integer> all,
                                                     TreeSet<Integer> reserved, List<String> warnings) {
        TreeSet<Integer> ok = new TreeSet<>();
        for (int cpu : req.affinity()) {
            if (reserved.contains(cpu)) {
                warnings.add("сервер " + req.id() + ": CPU " + cpu + " зарезервирован — пропущен");
            } else if (!all.contains(cpu)) {
                warnings.add("сервер " + req.id() + ": CPU " + cpu + " вне топологии — пропущен");
            } else {
                ok.add(cpu);
            }
        }
        return ok;
    }

    private static TreeMap<String, Integer> autoSizes(List<ServerCpuRequest> requests, int pool) {
        List<ServerCpuRequest> autos = new ArrayList<>();
        for (ServerCpuRequest r : requests) {
            if (r.mode() == CpuMode.AUTO) {
                autos.add(r);
            }
        }
        TreeMap<String, Integer> out = new TreeMap<>();
        if (autos.isEmpty()) {
            return out;
        }
        if (pool == 0) {
            for (ServerCpuRequest r : autos) {
                out.put(r.id(), 0);
            }
            return out;
        }

        List<Integer> bases = new ArrayList<>();
        for (ServerCpuRequest r : autos) {
            int base = autoBase(r.coreKind(), pool);
            int want = clampBand(base, r.minCpus(), r.maxCpus());
            bases.add(Math.max(1, Math.min(want, pool)));
        }
        int totalBase = bases.stream().mapToInt(Integer::intValue).sum();

        if (totalBase <= pool) {
            for (int i = 0; i < autos.size(); i++) {
                out.put(autos.get(i).id(), Math.max(1, bases.get(i)));
            }
        } else {
            List<Integer> shares = weightedSplit(autos, pool);
            for (int i = 0; i < autos.size(); i++) {
                out.put(autos.get(i).id(), Math.max(1, shares.get(i)));
            }
        }
        return out;
    }

    private static int autoBase(String coreKind, int pool) {
        String kind = coreKind == null ? "" : coreKind.toLowerCase();
        if (kind.equals("folia")) {
            return Math.max(2, pool / 2);
        }
        return 2;
    }

    private static List<Integer> weightedSplit(List<ServerCpuRequest> autos, int pool) {
        long[] weights = new long[autos.size()];
        long sum = 0;
        for (int i = 0; i < autos.size(); i++) {
            weights[i] = Math.max(1, autos.get(i).priority());
            sum += weights[i];
        }
        List<Integer> result = new ArrayList<>();
        if (sum == 0) {
            for (int i = 0; i < autos.size(); i++) {
                result.add(0);
            }
            return result;
        }
        long poolU = pool;
        long[] floors = new long[autos.size()];
        // (index, remainder) pairs for largest-remainder apportionment.
        List<long[]> remainders = new ArrayList<>();
        long assigned = 0;
        for (int i = 0; i < autos.size(); i++) {
            long scaled = poolU * weights[i];
            floors[i] = scaled / sum;
            assigned += floors[i];
            remainders.add(new long[]{i, scaled % sum});
        }
        long leftover = Math.max(0, poolU - assigned);
        remainders.sort((a, b) -> {
            int c = Long.compare(b[1], a[1]);
            return c != 0 ? c : Long.compare(a[0], b[0]);
        });
        for (long[] pair : remainders) {
            if (leftover == 0) {
                break;
            }
            floors[(int) pair[0]]++;
            leftover--;
        }
        for (long f : floors) {
            result.add((int) f);
        }
        return result;
    }

    private static void ensureMinimum(TreeMap<String, TreeSet<Integer>> assignments, List<String> warnings,
                                      List<ServerCpuRequest> requests, TreeSet<Integer> universe,
                                      TreeSet<Integer> shared) {
        Integer fallback = !shared.isEmpty() ? shared.first() : (!universe.isEmpty() ? universe.first() : null);
        for (ServerCpuRequest req : requests) {
            TreeSet<Integer> cur = assignments.get(req.id());
            boolean empty = (cur == null || cur.isEmpty());
            if (!empty) {
                continue;
            }
            if (fallback != null) {
                assignments.computeIfAbsent(req.id(), k -> new TreeSet<>()).add(fallback);
            } else {
                assignments.computeIfAbsent(req.id(), k -> new TreeSet<>());
                warnings.add("сервер " + req.id()
                        + ": нет доступных CPU (все зарезервированы?) — назначение пустое");
            }
        }
    }

    private static int clampBand(int value, Integer min, Integer max) {
        int v = value;
        if (min != null) {
            v = Math.max(v, min);
        }
        if (max != null) {
            v = Math.min(v, max);
        }
        return v;
    }

    private static int capped(int want, Integer max) {
        return (max != null) ? Math.min(want, max) : want;
    }

    private static TreeSet<Integer> takeLowest(TreeSet<Integer> pool, int n) {
        TreeSet<Integer> out = new TreeSet<>();
        int i = 0;
        for (int cpu : pool) {
            if (i++ >= n) {
                break;
            }
            out.add(cpu);
        }
        return out;
    }
}
