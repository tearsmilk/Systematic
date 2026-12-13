//! Applying a CPU set to a process via `taskset`.
//!
//! The JVM has no portable affinity API, so Systematic pins children with the `taskset(1)` tool (util-linux):
//! either as a launch prefix (`taskset -c <list> <program> …`) or after the fact against a running PID. The
//! list-formatting helpers ([`cpu_list`], [`launch_prefix`]) are pure and unit-tested; [`taskset_available`]
//! and [`apply_to_pid`] are thin probes that shell out and degrade softly (a Russian [`Error::Config`]) when
//! `taskset` is missing or lacks the privilege to repin.

use std::collections::BTreeSet;
use std::process::Command;

use systematic_api::{Error, Result};

/// Whether `taskset` is runnable on this host. Probe (soft-fails to `false`).
pub fn taskset_available() -> bool {
    Command::new("taskset")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Formats a CPU set as a `taskset`/cpuset list, e.g. `{2,3,4}` -> `"2,3,4"`. Empty set -> `""`. PURE.
pub fn cpu_list(cpus: &BTreeSet<usize>) -> String {
    cpus.iter()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// The command prefix that launches a program pinned to `cpus`, e.g. `["taskset","-c","2,3"]`.
///
/// An empty set yields an empty vector (no pinning, launch the program as-is). PURE.
pub fn launch_prefix(cpus: &BTreeSet<usize>) -> Vec<String> {
    if cpus.is_empty() {
        Vec::new()
    } else {
        vec!["taskset".to_string(), "-c".to_string(), cpu_list(cpus)]
    }
}

/// Repins an already-running process (and its threads, `-a`) to `cpus`. Best-effort probe.
///
/// An empty set is a no-op (`Ok`). On any failure — `taskset` missing, insufficient privilege, bad PID — this
/// returns [`Error::Config`] with a Russian message so the caller can log and continue (soft degradation) rather
/// than treat it as fatal.
pub fn apply_to_pid(pid: u32, cpus: &BTreeSet<usize>) -> Result<()> {
    if cpus.is_empty() {
        return Ok(());
    }
    let list = cpu_list(cpus);
    // util-linux form for repinning a running task's threads: `taskset -a -c -p <list> <pid>`
    // (-c sets list format; the cpu-list and pid are positional after the flags).
    let output = Command::new("taskset")
        .arg("-a")
        .arg("-c")
        .arg("-p")
        .arg(&list)
        .arg(pid.to_string())
        .output()
        .map_err(|e| Error::Config(format!("не удалось запустить taskset для PID {pid}: {e}")))?;

    if output.status.success() {
        tracing::debug!(pid, cpus = %list, "процесс закреплён за CPU через taskset");
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = format!(
            "taskset не смог закрепить PID {pid} за CPU [{list}]: {}",
            stderr.trim()
        );
        tracing::warn!("{msg}");
        Err(Error::Config(msg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_list_formats_ascending_csv() {
        assert_eq!(cpu_list(&BTreeSet::from([4, 2, 3])), "2,3,4");
        assert_eq!(cpu_list(&BTreeSet::new()), "");
        assert_eq!(cpu_list(&BTreeSet::from([7])), "7");
    }

    #[test]
    fn launch_prefix_builds_taskset_invocation() {
        assert_eq!(
            launch_prefix(&BTreeSet::from([2, 3])),
            vec!["taskset".to_string(), "-c".to_string(), "2,3".to_string()]
        );
        assert!(launch_prefix(&BTreeSet::new()).is_empty());
    }

    #[test]
    fn apply_to_empty_set_is_ok_noop() {
        assert!(apply_to_pid(1, &BTreeSet::new()).is_ok());
    }
}
