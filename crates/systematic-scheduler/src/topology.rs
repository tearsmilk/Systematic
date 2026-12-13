//! CPU topology: logical vs physical cores and SMT (hyper-threading) siblings.
//!
//! The pure core is [`parse_topology`], which turns a flat `(cpu, physical_core_key)` table into a
//! [`CpuTopology`] and is exercised with synthetic data in the tests. The only probe is
//! [`CpuTopology::detect`], a thin wrapper that reads `/sys/devices/system/cpu/*/topology/` on Linux and
//! degrades to a flat "every CPU is its own core" view elsewhere (or when sysfs cannot be read).

use std::collections::{BTreeMap, BTreeSet};

/// One physical core and the logical CPUs that live on it (more than one means SMT).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreInfo {
    /// A stable identifier of the physical core (its grouping key; not necessarily contiguous).
    pub physical_id: usize,
    /// The logical CPU numbers on this core, ascending.
    pub logical_cpus: Vec<usize>,
}

/// A snapshot of the machine's CPU topology.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpuTopology {
    /// Number of logical CPUs (hardware threads).
    pub logical: usize,
    /// Number of distinct physical cores.
    pub physical: usize,
    /// The physical cores, ordered by `physical_id`.
    pub cores: Vec<CoreInfo>,
}

impl CpuTopology {
    /// Probes the real machine topology. Linux reads sysfs; other platforms (or an unreadable sysfs) fall
    /// back to a flat view where each logical CPU is treated as its own physical core.
    pub fn detect() -> CpuTopology {
        detect_impl()
    }

    /// Whether the machine uses simultaneous multithreading (more logical CPUs than physical cores).
    pub fn is_smt(&self) -> bool {
        self.cores.iter().any(|c| c.logical_cpus.len() > 1)
            || (self.physical > 0 && self.logical > self.physical)
    }

    /// The set of all logical CPUs accounted for in the topology.
    ///
    /// Falls back to `0..logical` only if no cores were recorded (an empty probe), so callers always get a
    /// usable universe to plan over.
    pub fn all_cpus(&self) -> BTreeSet<usize> {
        let mut set = BTreeSet::new();
        for core in &self.cores {
            set.extend(core.logical_cpus.iter().copied());
        }
        if set.is_empty() {
            set.extend(0..self.logical);
        }
        set
    }

    /// The other logical CPUs sharing a physical core with `cpu` (its SMT siblings), ascending.
    ///
    /// Returns an empty vector if `cpu` is unknown or has no siblings.
    pub fn sibling_of(&self, cpu: usize) -> Vec<usize> {
        for core in &self.cores {
            if core.logical_cpus.contains(&cpu) {
                return core
                    .logical_cpus
                    .iter()
                    .copied()
                    .filter(|&c| c != cpu)
                    .collect();
            }
        }
        Vec::new()
    }
}

/// Builds a [`CpuTopology`] from a flat table of `(cpu, physical_core_key)` pairs. PURE.
///
/// CPUs that share the same `physical_core_key` are grouped onto one [`CoreInfo`] whose `physical_id` is that
/// key. `logical_count` is reported verbatim as [`CpuTopology::logical`]; `physical` is the number of distinct
/// keys. The result is deterministic: cores are ordered by key, CPUs within a core ascending.
pub fn parse_topology(logical_count: usize, per_cpu_core_key: &[(usize, usize)]) -> CpuTopology {
    let mut by_core: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &(cpu, key) in per_cpu_core_key {
        by_core.entry(key).or_default().insert(cpu);
    }
    let cores: Vec<CoreInfo> = by_core
        .into_iter()
        .map(|(physical_id, cpus)| CoreInfo {
            physical_id,
            logical_cpus: cpus.into_iter().collect(),
        })
        .collect();
    let physical = cores.len();
    CpuTopology {
        logical: logical_count,
        physical,
        cores,
    }
}

/// A flat fallback topology: `n` logical CPUs, each its own physical core, no SMT.
fn flat_fallback() -> CpuTopology {
    let n = std::thread::available_parallelism()
        .map(|p| p.get())
        .unwrap_or(1);
    let pairs: Vec<(usize, usize)> = (0..n).map(|c| (c, c)).collect();
    parse_topology(n, &pairs)
}

#[cfg(target_os = "linux")]
fn detect_impl() -> CpuTopology {
    match detect_linux() {
        Some(t) if t.logical > 0 => t,
        _ => flat_fallback(),
    }
}

#[cfg(not(target_os = "linux"))]
fn detect_impl() -> CpuTopology {
    flat_fallback()
}

/// Reads sysfs topology. Each CPU is keyed by `(physical_package_id, core_id)` so SMT threads on one core
/// group together; the pair is folded into a single `usize` key for [`parse_topology`].
#[cfg(target_os = "linux")]
fn detect_linux() -> Option<CpuTopology> {
    let base = std::path::Path::new("/sys/devices/system/cpu");
    let mut cpus: Vec<usize> = Vec::new();
    for entry in std::fs::read_dir(base).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if let Some(rest) = name.strip_prefix("cpu") {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(n) = rest.parse::<usize>() {
                    cpus.push(n);
                }
            }
        }
    }
    if cpus.is_empty() {
        return None;
    }
    cpus.sort_unstable();

    let mut pairs: Vec<(usize, usize)> = Vec::with_capacity(cpus.len());
    for cpu in &cpus {
        let topo = base.join(format!("cpu{cpu}")).join("topology");
        let pkg = read_usize_file(&topo.join("physical_package_id")).unwrap_or(0);
        let core = read_usize_file(&topo.join("core_id")).unwrap_or(*cpu);
        // Fold (package, core) into one key; core_id fits well under 2^20 on real hardware.
        let key = pkg.wrapping_mul(1 << 20).wrapping_add(core);
        pairs.push((*cpu, key));
    }
    Some(parse_topology(cpus.len(), &pairs))
}

#[cfg(target_os = "linux")]
fn read_usize_file(path: &std::path::Path) -> Option<usize> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_groups_cpus_by_physical_core() {
        // 4 logical CPUs, 2 physical cores, SMT: cpus 0,2 on core key 0; cpus 1,3 on core key 1.
        let pairs = [(0usize, 0usize), (1, 1), (2, 0), (3, 1)];
        let topo = parse_topology(4, &pairs);
        assert_eq!(topo.logical, 4);
        assert_eq!(topo.physical, 2);
        assert_eq!(topo.cores.len(), 2);
        assert_eq!(topo.cores[0].physical_id, 0);
        assert_eq!(topo.cores[0].logical_cpus, vec![0, 2]);
        assert_eq!(topo.cores[1].logical_cpus, vec![1, 3]);
    }

    #[test]
    fn is_smt_true_when_threads_share_a_core() {
        let smt = parse_topology(4, &[(0, 0), (1, 0), (2, 1), (3, 1)]);
        assert!(smt.is_smt());
        let flat = parse_topology(4, &[(0, 0), (1, 1), (2, 2), (3, 3)]);
        assert!(!flat.is_smt());
    }

    #[test]
    fn is_smt_falls_back_to_counts_when_cores_empty() {
        let t = CpuTopology {
            logical: 8,
            physical: 4,
            cores: Vec::new(),
        };
        assert!(t.is_smt());
    }

    #[test]
    fn all_cpus_is_the_union() {
        let topo = parse_topology(4, &[(0, 0), (2, 0), (1, 1), (3, 1)]);
        assert_eq!(topo.all_cpus(), BTreeSet::from([0, 1, 2, 3]));
    }

    #[test]
    fn all_cpus_degrades_to_range_without_cores() {
        let t = CpuTopology {
            logical: 3,
            physical: 0,
            cores: Vec::new(),
        };
        assert_eq!(t.all_cpus(), BTreeSet::from([0, 1, 2]));
    }

    #[test]
    fn sibling_of_returns_core_mates_without_self() {
        let topo = parse_topology(4, &[(0, 0), (4, 0), (1, 1)]);
        assert_eq!(topo.sibling_of(0), vec![4]);
        assert_eq!(topo.sibling_of(4), vec![0]);
        assert_eq!(topo.sibling_of(1), Vec::<usize>::new());
        assert_eq!(topo.sibling_of(99), Vec::<usize>::new());
    }

    #[test]
    fn detect_is_self_consistent() {
        // detect() is a probe; we only assert structural invariants, never specific hardware.
        let t = CpuTopology::detect();
        assert!(t.logical >= 1);
        assert!(t.physical >= 1);
        assert!(t.all_cpus().len() <= t.logical.max(1) || !t.cores.is_empty());
    }
}
