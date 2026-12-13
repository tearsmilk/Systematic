// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Systematic CPU scheduler (stage 3, CPU side).
//!
//! This crate decides *which logical CPUs each microserver runs on* and applies that decision to real
//! processes. It is the CPU half of stage 3 (the memory half lives in `systematic-memory`). Systematic does
//! not replace the Linux scheduler — it only constrains where the kernel is allowed to run each child, via
//! `taskset` affinity and, when available, cgroup v2 cpusets.
//!
//! # Pure core vs. probes
//!
//! Every non-trivial decision is **pure** (takes plain values / `&str`, returns data, no I/O) so it is fully
//! unit-tested with synthetic data and is identical on any platform:
//!
//! - [`topology::parse_topology`] — build a core/SMT map from a flat `(cpu, core_key)` table.
//! - [`load::parse_proc_stat`] / [`load::utilization`] — parse `/proc/stat` and diff two snapshots into busy
//!   fractions.
//! - [`plan::plan`] — turn a topology + reserved set + per-server requests into a deterministic CPU assignment.
//! - [`affinity::cpu_list`] / [`affinity::launch_prefix`] — format a CPU set for `taskset`.
//! - [`cgroup::sanitize_scope_name`] — derive a safe cgroup leaf name.
//!
//! The **probes** are thin wrappers around the OS, `cfg`-guarded so the crate still compiles on non-Linux:
//!
//! - [`topology::CpuTopology::detect`] — read `/sys/devices/system/cpu/*/topology/`.
//! - [`load::read_proc_stat`] — read `/proc/stat`.
//! - [`affinity::taskset_available`] / [`affinity::apply_to_pid`] — shell out to `taskset(1)`.
//! - [`cgroup::detect`] and [`cgroup::Scope`] — write the cgroup v2 filesystem.
//!
//! # Degradation
//!
//! The scheduler never makes a missing capability fatal:
//!
//! - **No `taskset`** (missing binary or no privilege): [`affinity::apply_to_pid`] returns a soft
//!   [`systematic_api::Error::Config`]; pins are simply not applied and the Linux scheduler is left to balance.
//! - **No cgroup v2** (not mounted, as in this container): [`cgroup::detect`] returns `None`; there is no hard
//!   CPU/memory ceiling and Systematic relies on `taskset` affinity alone.
//!
//! In both cases planning still runs and the console can still report the intended layout.

pub mod affinity;
pub mod cgroup;
pub mod load;
pub mod plan;
pub mod topology;
