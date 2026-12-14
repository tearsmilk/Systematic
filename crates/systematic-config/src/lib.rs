// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Loading and validation of Systematic's `config.yml`.
//!
//! The shape mirrors the YAML in the spec: a `network` block, a `scheduler` block, a `memory` block, a
//! `transport` block and a map of named `servers`. Parsing is done with serde; [`Config::validate`] then checks
//! the cross-field invariants (unique virtual ports, sane values) that serde alone cannot.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use systematic_api::{Error, Result};

/// The whole configuration file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub network: Network,
    #[serde(default)]
    pub scheduler: Scheduler,
    #[serde(default)]
    pub memory: Memory,
    #[serde(default)]
    pub transport: Transport,
    /// Optional capture-limbo: when a `backend` address is set, the gateway captures that backend's login
    /// sequence and replays it to clients whose protocol matches it (stage 5, milestone 1).
    #[serde(default, rename = "capture-limbo")]
    pub capture_limbo: CaptureLimbo,
    #[serde(default)]
    pub servers: BTreeMap<String, ServerConfig>,
}

/// Capture-limbo settings. Absent/empty = disabled (built-in 765 limbo only).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CaptureLimbo {
    /// Loopback address of the backend to capture the login from, e.g. "127.0.0.1:25599". When unset,
    /// capture-limbo is disabled.
    #[serde(default)]
    pub backend: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Network {
    #[serde(default = "default_bind")]
    pub bind: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_true", rename = "online-mode")]
    pub online_mode: bool,
    #[serde(default = "default_default_vp", rename = "default-virtual-port")]
    pub default_virtual_port: u16,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            bind: default_bind(),
            port: default_port(),
            online_mode: true,
            default_virtual_port: default_default_vp(),
        }
    }
}

/// How the CPU scheduler (stage 3) distributes logical processors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SchedulerMode {
    Static,
    Dynamic,
    Exclusive,
    Shared,
    Auto,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scheduler {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_sched_mode")]
    pub mode: SchedulerMode,
    #[serde(default, rename = "reserved-cpus")]
    pub reserved_cpus: Vec<usize>,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: SchedulerMode::Auto,
            reserved_cpus: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Memory {
    /// Memory held back for Systematic itself, e.g. "2G". Stored as a string and parsed via [`parse_size`].
    #[serde(default)]
    pub reserved: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransportKind {
    Unix,
    Tcp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transport {
    #[serde(default = "default_transport")]
    pub preferred: TransportKind,
    #[serde(default = "default_true", rename = "allow-local-tcp-fallback")]
    pub allow_local_tcp_fallback: bool,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            preferred: TransportKind::Unix,
            allow_local_tcp_fallback: true,
        }
    }
}

/// One microserver entry under `servers:`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServerConfig {
    /// The adapter/core kind, e.g. "paper", "folia", "fabric", "vanilla".
    pub core: String,
    #[serde(rename = "virtual-port")]
    pub virtual_port: u16,
    #[serde(default, rename = "auto-start")]
    pub auto_start: bool,
    /// Native Minecraft version this core runs, e.g. "1.16.5" (informational + compatibility gate, stage 5+).
    #[serde(default, rename = "mc-version")]
    pub mc_version: Option<String>,
    /// Client protocol versions this server accepts (native, or wider via ViaVersion on the backend).
    /// A single version "1.16.5" or a range "1.8-1.21". Absent = only the native version.
    #[serde(default)]
    pub accepts: Option<String>,
    #[serde(default)]
    pub cpu: CpuConfig,
    #[serde(default)]
    pub memory: ServerMemory,
    /// Optional explicit launch command. Until core adapters exist (stage 6), this is how a server is actually
    /// started: a raw program + args + readiness/stop settings. A server with neither `launch` nor a known
    /// adapter cannot be started yet.
    #[serde(default)]
    pub launch: Option<LaunchConfig>,
}

/// An explicit launch recipe for a microserver process.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LaunchConfig {
    /// Executable, e.g. "java".
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Extra environment variables for the child.
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    /// A stdout/stderr substring meaning "ready" (e.g. "Done (" for Paper). Absent = ready at launch.
    #[serde(default, rename = "ready-marker")]
    pub ready_marker: Option<String>,
    /// Console line that asks the server to stop (default "stop"). Explicit null disables (kill only).
    #[serde(default = "default_stop_command", rename = "stop-command")]
    pub stop_command: Option<String>,
    #[serde(default = "default_stop_timeout", rename = "stop-timeout-seconds")]
    pub stop_timeout_seconds: u64,
    #[serde(default)]
    pub restart: RestartConfig,
}

/// Auto-restart settings for a microserver.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RestartConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_max_retries", rename = "max-retries")]
    pub max_retries: u32,
    #[serde(default = "default_backoff", rename = "backoff-seconds")]
    pub backoff_seconds: u64,
    #[serde(default = "default_backoff_max", rename = "backoff-max-seconds")]
    pub backoff_max_seconds: u64,
    #[serde(default = "default_stable_after", rename = "stable-after-seconds")]
    pub stable_after_seconds: u64,
}

impl Default for RestartConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_retries: default_max_retries(),
            backoff_seconds: default_backoff(),
            backoff_max_seconds: default_backoff_max(),
            stable_after_seconds: default_stable_after(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CpuConfig {
    #[serde(default = "default_cpu_mode")]
    pub mode: SchedulerMode,
    /// For static/exclusive modes: the logical CPUs to pin to.
    #[serde(default)]
    pub affinity: Vec<usize>,
    /// For dynamic mode: the allowed band.
    #[serde(default, rename = "min-cpus")]
    pub min_cpus: Option<usize>,
    #[serde(default, rename = "max-cpus")]
    pub max_cpus: Option<usize>,
}

impl Default for CpuConfig {
    fn default() -> Self {
        Self {
            mode: SchedulerMode::Auto,
            affinity: Vec::new(),
            min_cpus: None,
            max_cpus: None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ServerMemory {
    /// Xms, e.g. "1G".
    #[serde(default)]
    pub min: Option<String>,
    /// Xmx, e.g. "2G".
    #[serde(default)]
    pub max: Option<String>,
}

impl Config {
    /// Loads and validates a config from a YAML file.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let text = std::fs::read_to_string(path.as_ref())?;
        Self::from_yaml(&text)
    }

    /// Parses and validates a config from a YAML string.
    pub fn from_yaml(text: &str) -> Result<Self> {
        let config: Config =
            serde_yaml::from_str(text).map_err(|e| Error::Config(e.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    /// Checks cross-field invariants that serde cannot.
    pub fn validate(&self) -> Result<()> {
        if self.network.port == 0 {
            return Err(Error::Config("network.port must not be 0".into()));
        }
        // Server ids must be valid, virtual ports must be unique, memory/cpu values must parse.
        let mut seen_vp: BTreeMap<u16, String> = BTreeMap::new();
        for (name, server) in &self.servers {
            systematic_api::ServerId::new(name.clone())?;
            if let Some(prev) = seen_vp.insert(server.virtual_port, name.clone()) {
                return Err(Error::DuplicateVirtualPort(server.virtual_port, prev));
            }
            if let Some(min) = &server.memory.min {
                parse_size(min)?;
            }
            if let Some(max) = &server.memory.max {
                parse_size(max)?;
            }
            if let (Some(lo), Some(hi)) = (
                server.memory.min.as_deref().map(parse_size).transpose()?,
                server.memory.max.as_deref().map(parse_size).transpose()?,
            ) {
                if lo > hi {
                    return Err(Error::Config(format!(
                        "server {name}: memory.min ({lo} B) exceeds memory.max ({hi} B)"
                    )));
                }
            }
        }
        if let Some(reserved) = &self.memory.reserved {
            parse_size(reserved)?;
        }
        Ok(())
    }

    /// The server whose virtual port matches, if any.
    pub fn server_by_virtual_port(&self, vp: u16) -> Option<(&str, &ServerConfig)> {
        self.servers
            .iter()
            .find(|(_, s)| s.virtual_port == vp)
            .map(|(n, s)| (n.as_str(), s))
    }
}

/// Parses a human memory size ("512M", "2G", "1024K", "2048") into bytes.
///
/// Suffixes: K/M/G/T (powers of 1024, case-insensitive), optional trailing `B`. No suffix = bytes.
pub fn parse_size(raw: &str) -> Result<u64> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(Error::Config("empty memory size".into()));
    }
    let bytes = s.strip_suffix(['b', 'B']).unwrap_or(s);
    let (digits, mult) = match bytes.chars().last() {
        Some(c) if c.is_ascii_alphabetic() => {
            let m = match c.to_ascii_uppercase() {
                'K' => 1024u64,
                'M' => 1024 * 1024,
                'G' => 1024 * 1024 * 1024,
                'T' => 1024u64 * 1024 * 1024 * 1024,
                other => {
                    return Err(Error::Config(format!(
                        "unknown size suffix '{other}' in {raw:?}"
                    )))
                }
            };
            (&bytes[..bytes.len() - 1], m)
        }
        _ => (bytes, 1),
    };
    let value: u64 = digits
        .trim()
        .parse()
        .map_err(|_| Error::Config(format!("not a number: {raw:?}")))?;
    value
        .checked_mul(mult)
        .ok_or_else(|| Error::Config(format!("size overflow: {raw:?}")))
}

fn default_bind() -> String {
    "0.0.0.0".to_string()
}
fn default_port() -> u16 {
    25565
}
fn default_true() -> bool {
    true
}
fn default_default_vp() -> u16 {
    1000
}
fn default_sched_mode() -> SchedulerMode {
    SchedulerMode::Auto
}
fn default_cpu_mode() -> SchedulerMode {
    SchedulerMode::Auto
}
fn default_transport() -> TransportKind {
    TransportKind::Unix
}
fn default_stop_command() -> Option<String> {
    Some("stop".to_string())
}
fn default_stop_timeout() -> u64 {
    30
}
fn default_max_retries() -> u32 {
    5
}
fn default_backoff() -> u64 {
    2
}
fn default_backoff_max() -> u64 {
    60
}
fn default_stable_after() -> u64 {
    60
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"
network:
  bind: "0.0.0.0"
  port: 25565
  online-mode: true
  default-virtual-port: 1000
scheduler:
  enabled: true
  mode: auto
  reserved-cpus: [0, 1]
memory:
  reserved: 2G
transport:
  preferred: unix
  allow-local-tcp-fallback: true
servers:
  lobby:
    core: paper
    virtual-port: 1000
    auto-start: true
    cpu:
      mode: static
      affinity: [2, 3]
    memory:
      min: 1G
      max: 2G
  prison:
    core: paper
    virtual-port: 1001
    auto-start: true
    cpu:
      mode: exclusive
      affinity: [4, 5, 6, 7]
    memory:
      min: 2G
      max: 8G
"#;

    #[test]
    fn parses_example() {
        let c = Config::from_yaml(EXAMPLE).expect("valid");
        assert_eq!(c.network.port, 25565);
        assert_eq!(c.scheduler.reserved_cpus, vec![0, 1]);
        assert_eq!(c.servers.len(), 2);
        let (name, prison) = c.server_by_virtual_port(1001).unwrap();
        assert_eq!(name, "prison");
        assert_eq!(prison.cpu.mode, SchedulerMode::Exclusive);
    }

    #[test]
    fn rejects_duplicate_virtual_port() {
        let yaml = r#"
servers:
  a: { core: paper, virtual-port: 1000 }
  b: { core: paper, virtual-port: 1000 }
"#;
        assert!(Config::from_yaml(yaml).is_err());
    }

    #[test]
    fn rejects_min_above_max() {
        let yaml = r#"
servers:
  a: { core: paper, virtual-port: 1000, memory: { min: 4G, max: 1G } }
"#;
        assert!(Config::from_yaml(yaml).is_err());
    }

    #[test]
    fn size_parser() {
        assert_eq!(parse_size("2048").unwrap(), 2048);
        assert_eq!(parse_size("1K").unwrap(), 1024);
        assert_eq!(parse_size("512M").unwrap(), 512 * 1024 * 1024);
        assert_eq!(parse_size("2G").unwrap(), 2 * 1024 * 1024 * 1024);
        assert_eq!(parse_size("1GB").unwrap(), 1024 * 1024 * 1024);
        assert!(parse_size("").is_err());
        assert!(parse_size("5X").is_err());
        assert!(parse_size("abc").is_err());
    }

    #[test]
    fn empty_config_is_valid() {
        let c = Config::from_yaml("{}").expect("empty ok");
        assert_eq!(c.network.port, 25565);
        assert!(c.servers.is_empty());
        // capture-limbo disabled by default.
        assert_eq!(c.capture_limbo.backend, None);
    }

    #[test]
    fn capture_limbo_backend_parses() {
        let c = Config::from_yaml(
            r#"
capture-limbo:
  backend: "127.0.0.1:25599"
"#,
        )
        .expect("valid");
        assert_eq!(c.capture_limbo.backend.as_deref(), Some("127.0.0.1:25599"));
    }
}
