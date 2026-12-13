//! CPU load from `/proc/stat` deltas.
//!
//! All of the arithmetic is pure: [`parse_proc_stat`] turns a snapshot's text into tick counters, and
//! [`utilization`] diffs two snapshots into busy fractions in `0.0..=1.0`. Both are unit-tested with synthetic
//! snapshots. The only probe is [`read_proc_stat`], which reads the file on Linux and is a clear error
//! elsewhere.

use std::collections::BTreeMap;

/// Jiffy counters for one CPU line of `/proc/stat`.
///
/// `guest`/`guest_nice` are already folded into `user`/`nice` by the kernel, so they are stored for
/// completeness but left out of [`CpuTimes::total`] to avoid double counting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
    pub guest: u64,
    pub guest_nice: u64,
}

impl CpuTimes {
    /// Ticks counted as idle (idle + iowait).
    pub fn idle_ticks(&self) -> u64 {
        self.idle.saturating_add(self.iowait)
    }

    /// Total ticks in the window (idle plus every busy class, excluding the guest aliases).
    pub fn total(&self) -> u64 {
        self.user
            .saturating_add(self.nice)
            .saturating_add(self.system)
            .saturating_add(self.idle)
            .saturating_add(self.iowait)
            .saturating_add(self.irq)
            .saturating_add(self.softirq)
            .saturating_add(self.steal)
    }
}

/// Parses `/proc/stat` text into the aggregate `cpu` line (if present) and the per-CPU lines in ascending
/// index order. PURE. Unknown trailing fields are ignored; missing fields default to zero.
pub fn parse_proc_stat(text: &str) -> (Option<CpuTimes>, Vec<CpuTimes>) {
    let mut aggregate: Option<CpuTimes> = None;
    let mut per_cpu: BTreeMap<usize, CpuTimes> = BTreeMap::new();

    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(label) = parts.next() else { continue };
        let Some(rest) = label.strip_prefix("cpu") else {
            continue;
        };
        let times = parse_fields(parts);
        if rest.is_empty() {
            aggregate = Some(times);
        } else if let Ok(idx) = rest.parse::<usize>() {
            per_cpu.insert(idx, times);
        }
    }

    let per_cpu = per_cpu.into_values().collect();
    (aggregate, per_cpu)
}

fn parse_fields<'a, I: Iterator<Item = &'a str>>(fields: I) -> CpuTimes {
    let mut vals = [0u64; 10];
    for (slot, tok) in vals.iter_mut().zip(fields) {
        *slot = tok.parse().unwrap_or(0);
    }
    CpuTimes {
        user: vals[0],
        nice: vals[1],
        system: vals[2],
        idle: vals[3],
        iowait: vals[4],
        irq: vals[5],
        softirq: vals[6],
        steal: vals[7],
        guest: vals[8],
        guest_nice: vals[9],
    }
}

/// A utilization reading. `total` is the whole-machine busy fraction; `per_cpu` holds one fraction per logical
/// CPU, each clamped to `0.0..=1.0`.
#[derive(Clone, Debug, PartialEq)]
pub struct Utilization {
    pub total: f64,
    pub per_cpu: Vec<f64>,
}

/// Computes busy fractions from two `/proc/stat` snapshots (`prev` then `next`). PURE.
///
/// A zero or negative window (counters that did not advance) yields `0.0` rather than a panic or NaN.
pub fn utilization(prev_proc_stat: &str, next_proc_stat: &str) -> Utilization {
    let (prev_agg, prev_cpu) = parse_proc_stat(prev_proc_stat);
    let (next_agg, next_cpu) = parse_proc_stat(next_proc_stat);

    let total = match (prev_agg, next_agg) {
        (Some(p), Some(n)) => busy_fraction(&p, &n),
        _ => 0.0,
    };
    let per_cpu = prev_cpu
        .iter()
        .zip(next_cpu.iter())
        .map(|(p, n)| busy_fraction(p, n))
        .collect();

    Utilization { total, per_cpu }
}

fn busy_fraction(prev: &CpuTimes, next: &CpuTimes) -> f64 {
    let total = next.total().saturating_sub(prev.total());
    if total == 0 {
        return 0.0;
    }
    let idle = next.idle_ticks().saturating_sub(prev.idle_ticks());
    let busy = total.saturating_sub(idle);
    (busy as f64 / total as f64).clamp(0.0, 1.0)
}

/// Reads `/proc/stat`. Linux only; a clear [`std::io::Error`] elsewhere so the caller can degrade.
#[cfg(target_os = "linux")]
pub fn read_proc_stat() -> std::io::Result<String> {
    std::fs::read_to_string("/proc/stat")
}

/// Non-Linux stub: `/proc/stat` is a Linux interface.
#[cfg(not(target_os = "linux"))]
pub fn read_proc_stat() -> std::io::Result<String> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "/proc/stat доступен только на Linux",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SNAP_A: &str = "\
cpu  100 0 100 700 100 0 0 0 0 0
cpu0 50 0 50 350 50 0 0 0 0 0
cpu1 50 0 50 350 50 0 0 0 0 0
intr 12345
ctxt 6789
";

    // Each CPU advanced by 100 busy ticks and 100 idle ticks => 50% busy.
    const SNAP_B: &str = "\
cpu  200 0 200 800 200 0 0 0 0 0
cpu0 100 0 100 400 100 0 0 0 0 0
cpu1 100 0 100 400 100 0 0 0 0 0
intr 20000
";

    #[test]
    fn parses_aggregate_and_per_cpu() {
        let (agg, per) = parse_proc_stat(SNAP_A);
        let agg = agg.expect("aggregate present");
        assert_eq!(agg.user, 100);
        assert_eq!(agg.idle, 700);
        assert_eq!(agg.iowait, 100);
        assert_eq!(per.len(), 2);
        assert_eq!(per[0].user, 50);
    }

    #[test]
    fn ignores_non_cpu_lines_and_missing_aggregate() {
        let text = "intr 1\ncpu0 1 0 1 1 0 0 0 0 0 0\n";
        let (agg, per) = parse_proc_stat(text);
        assert!(agg.is_none());
        assert_eq!(per.len(), 1);
    }

    #[test]
    fn utilization_fifty_percent() {
        let u = utilization(SNAP_A, SNAP_B);
        assert!((u.total - 0.5).abs() < 1e-9, "total was {}", u.total);
        assert_eq!(u.per_cpu.len(), 2);
        for frac in &u.per_cpu {
            assert!((frac - 0.5).abs() < 1e-9, "per-cpu was {frac}");
        }
    }

    #[test]
    fn utilization_fully_busy_and_fully_idle() {
        let prev = "cpu 0 0 0 0 0 0 0 0 0 0\ncpu0 0 0 0 0 0 0 0 0 0 0\n";
        let busy = "cpu 100 0 0 0 0 0 0 0 0 0\ncpu0 100 0 0 0 0 0 0 0 0 0\n";
        let idle = "cpu 0 0 0 100 0 0 0 0 0 0\ncpu0 0 0 0 100 0 0 0 0 0 0\n";
        assert!((utilization(prev, busy).total - 1.0).abs() < 1e-9);
        assert_eq!(utilization(prev, idle).total, 0.0);
    }

    #[test]
    fn utilization_zero_window_is_zero_not_nan() {
        let u = utilization(SNAP_A, SNAP_A);
        assert_eq!(u.total, 0.0);
        assert!(u.per_cpu.iter().all(|f| *f == 0.0));
    }

    #[test]
    fn counters_going_backwards_do_not_panic() {
        // next < prev (e.g. a reset): saturating math keeps it at 0.0.
        let u = utilization(SNAP_B, SNAP_A);
        assert_eq!(u.total, 0.0);
    }
}
