//! The Systematic kernel.
//!
//! In stage 1 the kernel is the lifecycle owner and the registry of microservers: it reads the config, builds a
//! record per configured server (all in [`ServerState::Created`]), and answers the console's queries. Later stages
//! plug the real subsystems into it — the process manager (stage 2), the CPU scheduler and memory manager
//! (stage 3), the virtual network and ICP (stage 4), the Minecraft gateway (stage 5) and transfers (stage 7).
//!
//! It holds no async state yet; it is a plain, synchronous core that the bootstrap drives.

use std::collections::BTreeMap;
use std::time::Instant;

use systematic_api::{Error, Result, ServerId, ServerState, VirtualPort};
use systematic_config::{Config, ServerConfig};

/// A live view of one microserver the kernel knows about.
#[derive(Clone, Debug)]
pub struct ServerRecord {
    pub id: ServerId,
    pub core: String,
    pub virtual_port: VirtualPort,
    pub auto_start: bool,
    pub mc_version: Option<String>,
    pub state: ServerState,
}

/// The kernel: configuration plus the registry of microservers.
pub struct Kernel {
    config: Config,
    servers: BTreeMap<ServerId, ServerRecord>,
    started_at: Instant,
}

impl Kernel {
    /// Builds a kernel from a validated config, seeding one record per configured server.
    pub fn new(config: Config) -> Result<Self> {
        let mut servers = BTreeMap::new();
        for (name, sc) in &config.servers {
            let id = ServerId::new(name.clone())?;
            servers.insert(id.clone(), record_from_config(id, sc));
        }
        Ok(Self {
            config,
            servers,
            started_at: Instant::now(),
        })
    }

    /// The loaded configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// How long the kernel has been up.
    pub fn uptime(&self) -> std::time::Duration {
        self.started_at.elapsed()
    }

    /// All microserver records, ordered by id.
    pub fn servers(&self) -> impl Iterator<Item = &ServerRecord> {
        self.servers.values()
    }

    /// Number of configured microservers.
    pub fn server_count(&self) -> usize {
        self.servers.len()
    }

    /// Looks up a microserver by id.
    pub fn server(&self, id: &str) -> Result<&ServerRecord> {
        let id = ServerId::new(id.to_string())?;
        self.servers
            .get(&id)
            .ok_or_else(|| Error::UnknownServer(id.to_string()))
    }

    /// Looks up a microserver by its virtual port.
    pub fn server_by_virtual_port(&self, vp: u16) -> Option<&ServerRecord> {
        self.servers.values().find(|r| r.virtual_port.get() == vp)
    }

    /// The servers marked `auto-start: true`, in id order (what stage 2 will launch at boot).
    pub fn auto_start_servers(&self) -> impl Iterator<Item = &ServerRecord> {
        self.servers.values().filter(|r| r.auto_start)
    }

    /// Replaces the configuration (console `reload`), rebuilding records while preserving the live state of
    /// servers that still exist. Returns the number of servers after reload.
    pub fn reload(&mut self, config: Config) -> Result<usize> {
        let mut next = BTreeMap::new();
        for (name, sc) in &config.servers {
            let id = ServerId::new(name.clone())?;
            let mut rec = record_from_config(id.clone(), sc);
            // Keep the runtime state of a server that was already known (process lifecycle lives across reloads).
            if let Some(prev) = self.servers.get(&id) {
                rec.state = prev.state;
            }
            next.insert(id, rec);
        }
        self.servers = next;
        self.config = config;
        Ok(self.servers.len())
    }
}

fn record_from_config(id: ServerId, sc: &ServerConfig) -> ServerRecord {
    ServerRecord {
        id,
        core: sc.core.clone(),
        virtual_port: VirtualPort(sc.virtual_port),
        auto_start: sc.auto_start,
        mc_version: sc.mc_version.clone(),
        state: ServerState::Created,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config::from_yaml(
            r#"
servers:
  lobby:  { core: paper, virtual-port: 1000, auto-start: true }
  prison: { core: paper, virtual-port: 1001, auto-start: true }
  rpg:    { core: fabric, virtual-port: 1003, auto-start: false }
"#,
        )
        .unwrap()
    }

    #[test]
    fn seeds_records_in_created_state() {
        let k = Kernel::new(cfg()).unwrap();
        assert_eq!(k.server_count(), 3);
        assert_eq!(k.server("lobby").unwrap().state, ServerState::Created);
        assert_eq!(k.server("prison").unwrap().virtual_port, VirtualPort(1001));
        assert!(k.server("ghost").is_err());
    }

    #[test]
    fn lookup_by_virtual_port_and_auto_start() {
        let k = Kernel::new(cfg()).unwrap();
        assert_eq!(k.server_by_virtual_port(1003).unwrap().id.as_str(), "rpg");
        let auto: Vec<_> = k.auto_start_servers().map(|r| r.id.as_str().to_string()).collect();
        assert_eq!(auto, vec!["lobby", "prison"]);
    }

    #[test]
    fn reload_preserves_state_of_surviving_servers() {
        let mut k = Kernel::new(cfg()).unwrap();
        // Simulate a running lobby, then reload with a config that drops rpg and keeps lobby.
        k.servers.get_mut(&ServerId::new("lobby").unwrap()).unwrap().state = ServerState::Running;
        let next = Config::from_yaml(
            r#"
servers:
  lobby:  { core: paper, virtual-port: 1000, auto-start: true }
  prison: { core: paper, virtual-port: 1001, auto-start: true }
"#,
        )
        .unwrap();
        let n = k.reload(next).unwrap();
        assert_eq!(n, 2);
        assert_eq!(k.server("lobby").unwrap().state, ServerState::Running);
        assert!(k.server("rpg").is_err());
    }
}
