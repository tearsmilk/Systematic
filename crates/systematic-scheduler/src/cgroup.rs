//! Optional cgroup v2 limits (CPU set + memory ceiling) for child processes.
//!
//! cgroup v2 needs a mounted, delegated hierarchy and the privilege to write it. On this container it is **not
//! mounted**, so [`detect`] returns `None` and callers fall back to `taskset` pinning (see
//! [`crate::affinity`]) with no hard memory ceiling — a soft degradation, never a failure.
//!
//! Only the detection and the pure path helpers ([`sanitize_scope_name`]) are unit-tested here, because the
//! write paths cannot run without a real cgroup filesystem. A [`Scope`] wraps a leaf cgroup directory and
//! writes `cpuset.cpus`, `memory.max` and `cgroup.procs`; [`Scope::remove`] deletes the leaf.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use systematic_api::{Error, Result};

use crate::affinity::cpu_list;

/// The cgroup v2 mount Systematic writes under.
const CGROUP_ROOT: &str = "/sys/fs/cgroup";

/// A detected, usable cgroup v2 hierarchy. Construct it only through [`detect`].
#[derive(Clone, Copy, Debug)]
pub struct CgroupV2;

/// Detects a usable cgroup v2 mount. `None` when it is absent (the common unprivileged/container case).
pub fn detect() -> Option<CgroupV2> {
    detect_impl()
}

#[cfg(target_os = "linux")]
fn detect_impl() -> Option<CgroupV2> {
    // cgroup v2 presents a `cgroup.controllers` file at the unified mount root.
    if Path::new(CGROUP_ROOT).join("cgroup.controllers").is_file() {
        Some(CgroupV2)
    } else {
        None
    }
}

#[cfg(not(target_os = "linux"))]
fn detect_impl() -> Option<CgroupV2> {
    None
}

impl CgroupV2 {
    /// Creates (or opens) a leaf cgroup named for a server, e.g. `systematic-lobby.scope`.
    ///
    /// Requires privilege to create directories under the cgroup mount; the error is a Russian
    /// [`Error::Config`] so the caller can degrade to `taskset`.
    pub fn create_scope(&self, name: &str) -> Result<Scope> {
        let dir = PathBuf::from(CGROUP_ROOT).join(sanitize_scope_name(name));
        std::fs::create_dir_all(&dir).map_err(|e| {
            Error::Config(format!("не удалось создать cgroup {}: {e}", dir.display()))
        })?;
        Ok(Scope { dir })
    }
}

/// A single leaf cgroup that limits one child process.
#[derive(Clone, Debug)]
pub struct Scope {
    dir: PathBuf,
}

impl Scope {
    /// Restricts the cgroup to `cpus` by writing `cpuset.cpus`.
    pub fn set_cpus(&self, cpus: &BTreeSet<usize>) -> Result<()> {
        self.write("cpuset.cpus", &cpu_list(cpus))
    }

    /// Sets the memory high-water ceiling (`memory.max`) in bytes.
    pub fn set_memory_max(&self, bytes: u64) -> Result<()> {
        self.write("memory.max", &bytes.to_string())
    }

    /// Moves a process into the cgroup by writing its PID to `cgroup.procs`.
    pub fn add_pid(&self, pid: u32) -> Result<()> {
        self.write("cgroup.procs", &pid.to_string())
    }

    /// Removes the leaf cgroup directory (it must be empty of processes first).
    pub fn remove(self) -> Result<()> {
        std::fs::remove_dir(&self.dir).map_err(|e| {
            Error::Config(format!(
                "не удалось удалить cgroup {}: {e}",
                self.dir.display()
            ))
        })
    }

    fn write(&self, file: &str, value: &str) -> Result<()> {
        let path = self.dir.join(file);
        std::fs::write(&path, value).map_err(|e| {
            Error::Config(format!(
                "не удалось записать {} в cgroup: {e}",
                path.display()
            ))
        })
    }
}

/// Turns a server id into a safe cgroup leaf directory name: `systematic-<id>.scope`, with any character
/// outside `[A-Za-z0-9_-]` replaced by `_`. PURE.
pub fn sanitize_scope_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("systematic-{safe}.scope")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_is_environment_independent_and_never_panics() {
        // detect() must degrade cleanly: None where cgroup v2 is unavailable/undelegated (e.g. this container),
        // or Some on a host where it is mounted and writable (e.g. a CI runner). Either way it must not panic.
        // We only assert it returns a well-formed result; the concrete value depends on the host.
        let _ = detect();
    }

    #[test]
    fn sanitize_scope_name_is_safe() {
        assert_eq!(sanitize_scope_name("lobby"), "systematic-lobby.scope");
        assert_eq!(
            sanitize_scope_name("prison-1_v2"),
            "systematic-prison-1_v2.scope"
        );
        assert_eq!(
            sanitize_scope_name("bad/../name path"),
            "systematic-bad____name_path.scope"
        );
    }
}
