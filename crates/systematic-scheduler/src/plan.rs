//! CPU assignment planning. PURE — no probes here.
//!
//! [`plan`] takes a [`CpuTopology`](crate::topology::CpuTopology), the set of reserved CPUs, and a list of
//! per-server requests, and produces a deterministic [`Plan`]: a CPU set per server plus human-readable
//! warnings (in Russian) about anything it had to drop or resolve. Every decision is reproducible from its
//! inputs, so the whole module is unit-tested with fake topologies.
//!
//! Mode semantics:
//! - **Static** pins to the request's explicit affinity (a pin, not exclusive ownership).
//! - **Exclusive** claims its affinity — or `min_cpus` from the free pool when none is given — and those CPUs
//!   are removed from every other server's shared pool. Two exclusives that want the same CPU: first wins.
//! - **Shared** receives the whole shared pool.
//! - **Dynamic** receives `min_cpus` (default 1) taken from the shared pool.
//! - **Auto** sizes itself by core kind (folia gets a larger share; paper/spigot/bukkit/purpur/vanilla/leaf
//!   get about two), weighting by priority when the pool is too small to satisfy everyone.
//!
//! Invariant: every server ends up with at least one CPU whenever the available pool is non-empty.

use std::collections::{BTreeMap, BTreeSet};

use crate::topology::CpuTopology;

/// The scheduling mode for one server (mirrors `systematic-config`'s `SchedulerMode`, kept independent so this
/// crate needs no config dependency).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuMode {
    Static,
    Dynamic,
    Exclusive,
    Shared,
    Auto,
}

/// One server's CPU request, as the kernel assembles it from config.
#[derive(Clone, Debug)]
pub struct ServerCpuRequest {
    pub id: String,
    pub mode: CpuMode,
    /// Explicit CPUs for static/exclusive modes.
    pub affinity: Vec<usize>,
    pub min_cpus: Option<usize>,
    pub max_cpus: Option<usize>,
    /// The adapter/core kind, lower-cased by the planner (e.g. "paper", "folia").
    pub core_kind: String,
    pub priority: i32,
}

/// The computed assignment: a CPU set per server id, plus any warnings raised while planning.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub assignments: BTreeMap<String, BTreeSet<usize>>,
    pub warnings: Vec<String>,
}

/// Plans CPU assignments for `requests` over `topo`, never touching `reserved`. PURE and deterministic.
pub fn plan(topo: &CpuTopology, reserved: &BTreeSet<usize>, requests: &[ServerCpuRequest]) -> Plan {
    let all = topo.all_cpus();
    // Universe = every CPU that exists and is not reserved.
    let universe: BTreeSet<usize> = all.difference(reserved).copied().collect();

    let mut plan = Plan::default();
    let mut exclusive_claimed: BTreeSet<usize> = BTreeSet::new();

    // Pass A: resolve the CPU-claiming modes (Static pins, Exclusive owns) in request order.
    for req in requests {
        let valid = validate_affinity(req, &all, reserved, &mut plan.warnings);
        match req.mode {
            CpuMode::Static => {
                plan.assignments.insert(req.id.clone(), valid);
            }
            CpuMode::Exclusive => {
                let claim = if valid.is_empty() {
                    // No explicit affinity: take min_cpus from whatever is still free.
                    let want = capped(req.min_cpus.unwrap_or(1), req.max_cpus).max(1);
                    let free: BTreeSet<usize> =
                        universe.difference(&exclusive_claimed).copied().collect();
                    if free.is_empty() {
                        plan.warnings.push(format!(
                            "сервер {}: нет свободных CPU для эксклюзивного режима",
                            req.id
                        ));
                    }
                    take_lowest(&free, want)
                } else {
                    // Explicit affinity: first exclusive wins any contested CPU.
                    let mut claim = BTreeSet::new();
                    for cpu in valid {
                        if exclusive_claimed.contains(&cpu) {
                            plan.warnings.push(format!(
                                "сервер {}: CPU {cpu} уже занят эксклюзивно другим сервером — пропущен (первый выигрывает)",
                                req.id
                            ));
                        } else {
                            claim.insert(cpu);
                        }
                    }
                    claim
                };
                exclusive_claimed.extend(claim.iter().copied());
                plan.assignments.insert(req.id.clone(), claim);
            }
            // Shared/Dynamic/Auto draw from the shared pool, computed after exclusives are known.
            _ => {}
        }
    }

    // The shared pool is everything not exclusively owned.
    let shared: BTreeSet<usize> = universe.difference(&exclusive_claimed).copied().collect();

    // Pre-compute Auto sizes so priority weighting sees all auto requests at once.
    let auto_sizes = auto_sizes(requests, shared.len());

    // Pass B: the pool-drawing modes.
    for req in requests {
        match req.mode {
            CpuMode::Shared => {
                plan.assignments.insert(req.id.clone(), shared.clone());
            }
            CpuMode::Dynamic => {
                let want = capped(req.min_cpus.unwrap_or(1), req.max_cpus).max(1);
                plan.assignments
                    .insert(req.id.clone(), take_lowest(&shared, want));
            }
            CpuMode::Auto => {
                let want = auto_sizes.get(&req.id).copied().unwrap_or(1);
                plan.assignments
                    .insert(req.id.clone(), take_lowest(&shared, want));
            }
            _ => {}
        }
    }

    // Invariant: at least one CPU each when the universe is non-empty.
    ensure_minimum(&mut plan, requests, &universe, &shared);

    plan
}

/// Keeps only the request's affinity CPUs that exist and are not reserved; warns about the rest.
fn validate_affinity(
    req: &ServerCpuRequest,
    all: &BTreeSet<usize>,
    reserved: &BTreeSet<usize>,
    warnings: &mut Vec<String>,
) -> BTreeSet<usize> {
    let mut ok = BTreeSet::new();
    for &cpu in &req.affinity {
        if reserved.contains(&cpu) {
            warnings.push(format!(
                "сервер {}: CPU {cpu} зарезервирован — пропущен",
                req.id
            ));
        } else if !all.contains(&cpu) {
            warnings.push(format!(
                "сервер {}: CPU {cpu} вне топологии — пропущен",
                req.id
            ));
        } else {
            ok.insert(cpu);
        }
    }
    ok
}

/// Deterministic Auto sizing across all auto requests, keyed by server id.
fn auto_sizes(requests: &[ServerCpuRequest], pool: usize) -> BTreeMap<String, usize> {
    let autos: Vec<&ServerCpuRequest> = requests
        .iter()
        .filter(|r| r.mode == CpuMode::Auto)
        .collect();
    let mut out = BTreeMap::new();
    if autos.is_empty() {
        return out;
    }

    // Base desire per auto server, clamped by its explicit min/max and the pool size.
    let bases: Vec<usize> = autos
        .iter()
        .map(|r| {
            let base = auto_base(&r.core_kind, pool);
            let want = clamp_band(base, r.min_cpus, r.max_cpus);
            want.min(pool).max(if pool == 0 { 0 } else { 1 })
        })
        .collect();

    let total_base: usize = bases.iter().sum();
    if pool == 0 {
        for r in &autos {
            out.insert(r.id.clone(), 0);
        }
        return out;
    }

    if total_base <= pool {
        // Not tight: everyone gets what they asked for.
        for (r, &b) in autos.iter().zip(bases.iter()) {
            out.insert(r.id.clone(), b.max(1));
        }
    } else {
        // Tight: split the pool by priority (largest-remainder, deterministic by request order).
        let shares = weighted_split(&autos, pool);
        for (r, s) in autos.iter().zip(shares.iter()) {
            out.insert(r.id.clone(), (*s).max(1));
        }
    }
    out
}

/// A core kind's baseline CPU appetite. Folia scales out (threaded regions); the rest want about two.
fn auto_base(core_kind: &str, pool: usize) -> usize {
    match core_kind.to_ascii_lowercase().as_str() {
        "folia" => (pool / 2).max(2),
        // paper/spigot/bukkit/purpur/vanilla/leaf and any unknown core: a modest, fixed share.
        _ => 2,
    }
}

/// Largest-remainder apportionment of `pool` CPUs weighted by priority (min weight 1). Deterministic.
fn weighted_split(autos: &[&ServerCpuRequest], pool: usize) -> Vec<usize> {
    let weights: Vec<u64> = autos.iter().map(|r| r.priority.max(1) as u64).collect();
    let sum: u64 = weights.iter().sum();
    if sum == 0 {
        return vec![0; autos.len()];
    }

    let pool_u = pool as u64;
    let mut floors: Vec<u64> = Vec::with_capacity(autos.len());
    let mut remainders: Vec<(usize, u64)> = Vec::with_capacity(autos.len());
    for (i, &w) in weights.iter().enumerate() {
        let scaled = pool_u * w;
        floors.push(scaled / sum);
        remainders.push((i, scaled % sum));
    }
    let assigned: u64 = floors.iter().sum();
    let mut leftover = pool_u.saturating_sub(assigned);

    // Hand out the leftover to the largest remainders; ties broken by lower index (stable sort).
    remainders.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for &(i, _) in &remainders {
        if leftover == 0 {
            break;
        }
        floors[i] += 1;
        leftover -= 1;
    }
    floors.into_iter().map(|f| f as usize).collect()
}

/// Ensures every requested server has at least one CPU when something is available to give.
fn ensure_minimum(
    plan: &mut Plan,
    requests: &[ServerCpuRequest],
    universe: &BTreeSet<usize>,
    shared: &BTreeSet<usize>,
) {
    // Prefer a shared CPU (overlap is fine); fall back to any universe CPU when the shared pool is empty.
    let fallback = shared.iter().next().or_else(|| universe.iter().next());
    for req in requests {
        let empty = plan
            .assignments
            .get(&req.id)
            .map(|s| s.is_empty())
            .unwrap_or(true);
        if !empty {
            continue;
        }
        match fallback {
            Some(&cpu) => {
                plan.assignments
                    .entry(req.id.clone())
                    .or_default()
                    .insert(cpu);
            }
            None => {
                plan.assignments.entry(req.id.clone()).or_default();
                plan.warnings.push(format!(
                    "сервер {}: нет доступных CPU (все зарезервированы?) — назначение пустое",
                    req.id
                ));
            }
        }
    }
}

/// `value` clamped to `[min, max]` where either bound may be absent.
fn clamp_band(value: usize, min: Option<usize>, max: Option<usize>) -> usize {
    let mut v = value;
    if let Some(lo) = min {
        v = v.max(lo);
    }
    if let Some(hi) = max {
        v = v.min(hi);
    }
    v
}

/// `want` capped from above by `max` if present.
fn capped(want: usize, max: Option<usize>) -> usize {
    match max {
        Some(hi) => want.min(hi),
        None => want,
    }
}

/// The `n` lowest-numbered CPUs of `pool` (which is already sorted).
fn take_lowest(pool: &BTreeSet<usize>, n: usize) -> BTreeSet<usize> {
    pool.iter().copied().take(n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology::parse_topology;

    fn topo8() -> CpuTopology {
        // 8 logical CPUs, 8 distinct cores (no SMT) for simple reasoning.
        let pairs: Vec<(usize, usize)> = (0..8).map(|c| (c, c)).collect();
        parse_topology(8, &pairs)
    }

    fn req(id: &str, mode: CpuMode) -> ServerCpuRequest {
        ServerCpuRequest {
            id: id.to_string(),
            mode,
            affinity: Vec::new(),
            min_cpus: None,
            max_cpus: None,
            core_kind: "paper".to_string(),
            priority: 0,
        }
    }

    #[test]
    fn reserved_is_never_assigned() {
        let reserved = BTreeSet::from([0, 1]);
        let mut r = req("a", CpuMode::Shared);
        r.core_kind = "paper".into();
        let p = plan(&topo8(), &reserved, &[r]);
        let a = &p.assignments["a"];
        assert!(!a.contains(&0) && !a.contains(&1));
        assert_eq!(*a, BTreeSet::from([2, 3, 4, 5, 6, 7]));
    }

    #[test]
    fn static_uses_explicit_affinity_and_drops_invalid() {
        let reserved = BTreeSet::from([0]);
        let mut r = req("a", CpuMode::Static);
        r.affinity = vec![0, 2, 3, 99]; // 0 reserved, 99 out of topology
        let p = plan(&topo8(), &reserved, &[r]);
        assert_eq!(p.assignments["a"], BTreeSet::from([2, 3]));
        assert_eq!(p.warnings.len(), 2);
        assert!(p.warnings.iter().any(|w| w.contains("зарезервирован")));
        assert!(p.warnings.iter().any(|w| w.contains("вне топологии")));
    }

    #[test]
    fn exclusive_removes_cpus_from_shared_pool() {
        let reserved = BTreeSet::new();
        let mut ex = req("ex", CpuMode::Exclusive);
        ex.affinity = vec![0, 1];
        let sh = req("sh", CpuMode::Shared);
        let p = plan(&topo8(), &reserved, &[ex, sh]);
        assert_eq!(p.assignments["ex"], BTreeSet::from([0, 1]));
        let shared = &p.assignments["sh"];
        assert!(!shared.contains(&0) && !shared.contains(&1));
        assert_eq!(shared.len(), 6);
    }

    #[test]
    fn exclusive_overlap_first_wins_with_warning() {
        let reserved = BTreeSet::new();
        let mut a = req("a", CpuMode::Exclusive);
        a.affinity = vec![2, 3];
        let mut b = req("b", CpuMode::Exclusive);
        b.affinity = vec![3, 4];
        let p = plan(&topo8(), &reserved, &[a, b]);
        assert_eq!(p.assignments["a"], BTreeSet::from([2, 3]));
        assert_eq!(p.assignments["b"], BTreeSet::from([4])); // 3 went to a
        assert!(p.warnings.iter().any(|w| w.contains("первый выигрывает")));
    }

    #[test]
    fn exclusive_without_affinity_takes_min_cpus_from_free_pool() {
        let reserved = BTreeSet::new();
        let mut a = req("a", CpuMode::Exclusive);
        a.min_cpus = Some(3);
        let p = plan(&topo8(), &reserved, &[a]);
        assert_eq!(p.assignments["a"], BTreeSet::from([0, 1, 2]));
    }

    #[test]
    fn dynamic_takes_min_cpus_default_one() {
        let reserved = BTreeSet::new();
        let d1 = req("d1", CpuMode::Dynamic);
        let mut d2 = req("d2", CpuMode::Dynamic);
        d2.min_cpus = Some(3);
        let p = plan(&topo8(), &reserved, &[d1, d2]);
        assert_eq!(p.assignments["d1"], BTreeSet::from([0]));
        assert_eq!(p.assignments["d2"], BTreeSet::from([0, 1, 2]));
    }

    #[test]
    fn dynamic_respects_max_cpus() {
        let reserved = BTreeSet::new();
        let mut d = req("d", CpuMode::Dynamic);
        d.min_cpus = Some(5);
        d.max_cpus = Some(2);
        let p = plan(&topo8(), &reserved, &[d]);
        assert_eq!(p.assignments["d"].len(), 2);
    }

    #[test]
    fn auto_paper_gets_about_two_folia_more() {
        let reserved = BTreeSet::new();
        let mut paper = req("paper", CpuMode::Auto);
        paper.core_kind = "paper".into();
        let mut folia = req("folia", CpuMode::Auto);
        folia.core_kind = "folia".into();
        // Plan them separately so the pool is not "tight".
        let p1 = plan(&topo8(), &reserved, &[paper]);
        assert_eq!(p1.assignments["paper"].len(), 2);
        let p2 = plan(&topo8(), &reserved, &[folia]);
        assert!(p2.assignments["folia"].len() > 2);
    }

    #[test]
    fn auto_weights_by_priority_when_tight() {
        // Tiny pool of 4, three auto paper servers each wanting ~2 => tight; priority decides.
        let pairs: Vec<(usize, usize)> = (0..4).map(|c| (c, c)).collect();
        let topo = parse_topology(4, &pairs);
        let reserved = BTreeSet::new();
        let mut hi = req("hi", CpuMode::Auto);
        hi.priority = 10;
        let mut lo1 = req("lo1", CpuMode::Auto);
        lo1.priority = 1;
        let mut lo2 = req("lo2", CpuMode::Auto);
        lo2.priority = 1;
        let p = plan(&topo, &reserved, &[hi, lo1, lo2]);
        let hi_n = p.assignments["hi"].len();
        let lo1_n = p.assignments["lo1"].len();
        assert!(hi_n >= lo1_n, "high priority {hi_n} < low {lo1_n}");
        // Everyone still gets at least one.
        assert!(p.assignments.values().all(|s| !s.is_empty()));
    }

    #[test]
    fn every_server_gets_at_least_one_cpu() {
        // One exclusive eats everything; a shared server must still get a (shared) CPU.
        let pairs: Vec<(usize, usize)> = (0..2).map(|c| (c, c)).collect();
        let topo = parse_topology(2, &pairs);
        let reserved = BTreeSet::new();
        let mut ex = req("ex", CpuMode::Exclusive);
        ex.affinity = vec![0, 1];
        let sh = req("sh", CpuMode::Shared);
        let p = plan(&topo, &reserved, &[ex, sh]);
        assert!(!p.assignments["sh"].is_empty());
    }

    #[test]
    fn all_reserved_leaves_empty_assignment_with_warning() {
        let reserved = BTreeSet::from([0, 1, 2, 3, 4, 5, 6, 7]);
        let p = plan(&topo8(), &reserved, &[req("a", CpuMode::Shared)]);
        assert!(p.assignments["a"].is_empty());
        assert!(p.warnings.iter().any(|w| w.contains("нет доступных CPU")));
    }

    #[test]
    fn plan_is_deterministic() {
        let reserved = BTreeSet::from([1]);
        let mut a = req("a", CpuMode::Auto);
        a.core_kind = "folia".into();
        a.priority = 3;
        let b = req("b", CpuMode::Dynamic);
        let mut c = req("c", CpuMode::Static);
        c.affinity = vec![6, 7];
        let reqs = vec![a, b, c];
        let p1 = plan(&topo8(), &reserved, &reqs);
        let p2 = plan(&topo8(), &reserved, &reqs);
        assert_eq!(p1, p2);
    }
}
