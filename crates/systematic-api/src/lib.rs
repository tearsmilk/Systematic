// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Shared contracts for Systematic.
//!
//! This crate holds the small, stable vocabulary every other crate agrees on: how a microserver is named
//! ([`ServerId`]), how it is addressed inside the proxy ([`VirtualPort`]), the lifecycle it moves through
//! ([`ServerState`]), and the common error type ([`Error`]). It deliberately contains no logic and no heavy
//! dependencies, so it can sit at the bottom of the dependency graph.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A microserver's stable identifier (its key in the config and on disk, e.g. `"lobby"`).
///
/// Validated to a conservative charset so it is always safe to use as a directory name and in log lines:
/// ASCII letters, digits, `-` and `_`, 1..=64 chars.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ServerId(String);

impl ServerId {
    /// The maximum length of a server id.
    pub const MAX_LEN: usize = 64;

    /// Creates a validated id, or returns [`Error::InvalidServerId`].
    pub fn new(raw: impl Into<String>) -> Result<Self, Error> {
        let raw = raw.into();
        let ok = (1..=Self::MAX_LEN).contains(&raw.len())
            && raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if ok {
            Ok(Self(raw))
        } else {
            Err(Error::InvalidServerId(raw))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ServerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for ServerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ServerId({})", self.0)
    }
}

/// An internal logical address of a microserver inside Systematic.
///
/// A virtual port is NOT an operating-system TCP port: it is an identifier the proxy uses to route sessions
/// (e.g. Lobby = 1000, Prison = 1001). It is never reachable from the internet.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct VirtualPort(pub u16);

impl VirtualPort {
    pub fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for VirtualPort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VP{}", self.0)
    }
}

impl fmt::Debug for VirtualPort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VirtualPort({})", self.0)
    }
}

/// The lifecycle of a microserver, as supervised by the process manager (stage 2).
///
/// Transitions (the happy path and the failure edges):
/// `Created -> Installing? -> Starting -> Running -> Stopping -> Stopped`,
/// with `Starting`/`Running` able to drop to `Crashed`, and any start attempt able to end in `Failed`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ServerState {
    /// Known from config, nothing started yet.
    Created,
    /// Downloading/preparing the core jar or files.
    Installing,
    /// Child JVM launched, not yet ready.
    Starting,
    /// Ready and accepting sessions.
    Running,
    /// A graceful stop is in progress.
    Stopping,
    /// Not running (clean).
    Stopped,
    /// The process died unexpectedly while starting or running.
    Crashed,
    /// A start attempt failed and will not be retried automatically.
    Failed,
}

impl ServerState {
    /// Whether the microserver is currently live (process up).
    pub fn is_live(self) -> bool {
        matches!(
            self,
            ServerState::Starting | ServerState::Running | ServerState::Stopping
        )
    }

    /// Whether this is a terminal "it went wrong" state.
    pub fn is_failure(self) -> bool {
        matches!(self, ServerState::Crashed | ServerState::Failed)
    }

    /// Lowercase label for the console.
    pub fn label(self) -> &'static str {
        match self {
            ServerState::Created => "created",
            ServerState::Installing => "installing",
            ServerState::Starting => "starting",
            ServerState::Running => "running",
            ServerState::Stopping => "stopping",
            ServerState::Stopped => "stopped",
            ServerState::Crashed => "crashed",
            ServerState::Failed => "failed",
        }
    }
}

impl fmt::Display for ServerState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// The common error type shared across Systematic crates.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid server id {0:?}: use 1..=64 of [A-Za-z0-9_-]")]
    InvalidServerId(String),

    #[error("invalid config: {0}")]
    Config(String),

    #[error("no such server: {0}")]
    UnknownServer(String),

    #[error("virtual port {0} is already in use by {1}")]
    DuplicateVirtualPort(u16, String),

    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// Convenience alias.
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_id_accepts_valid_and_rejects_invalid() {
        assert!(ServerId::new("lobby").is_ok());
        assert!(ServerId::new("prison-1_v2").is_ok());
        assert!(ServerId::new("").is_err());
        assert!(ServerId::new("bad name").is_err());
        assert!(ServerId::new("слэш/").is_err());
        assert!(ServerId::new("a".repeat(65)).is_err());
    }

    #[test]
    fn state_flags() {
        assert!(ServerState::Running.is_live());
        assert!(!ServerState::Stopped.is_live());
        assert!(ServerState::Crashed.is_failure());
        assert_eq!(ServerState::Running.label(), "running");
    }

    #[test]
    fn virtual_port_display() {
        assert_eq!(VirtualPort(1001).to_string(), "VP1001");
    }
}
