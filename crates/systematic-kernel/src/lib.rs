// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! The Systematic kernel.
//!
//! In stage 1 the kernel is the lifecycle owner and the registry of microservers: it reads the config, builds a
//! record per configured server (all in [`ServerState::Created`]), and answers the console's queries. Later stages
//! plug the real subsystems into it — the process manager (stage 2), the CPU scheduler and memory manager
//! (stage 3), the virtual network and ICP (stage 4), the Minecraft gateway (stage 5) and transfers (stage 7).
//!
//! It holds no async state yet; it is a plain, synchronous core that the bootstrap drives.

mod icp;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use std::path::Path;
use systematic_adapters as adapters;
use systematic_api::{Error, Result, ServerId, ServerState, VirtualPort};
use systematic_config::{Config, ServerConfig};
use systematic_gateway::{Gateway, GatewayConfig, SessionsHandle};
use systematic_memory as mem;
use systematic_process::{LaunchSpec, ProcessManager, RestartPolicy};
use systematic_scheduler::affinity;
use systematic_scheduler::load::Utilization;
use systematic_scheduler::plan::{plan as cpu_plan, CpuMode, Plan, ServerCpuRequest};
use systematic_scheduler::topology::CpuTopology;
use systematic_transfer::{decide, ServerDirectory, TargetFacts, TransferDecision, TransferTarget};
use systematic_transport::{Endpoint, Listener};
use systematic_virtual_network::{AdapterInfo, VirtualNetwork};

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
    process: ProcessManager,
    /// Base directory holding each microserver's folder (`servers/<id>`).
    base_dir: PathBuf,
    topology: CpuTopology,
    reserved: BTreeSet<usize>,
    vnet: Arc<Mutex<VirtualNetwork>>,
    tokens: BTreeMap<ServerId, String>,
    icp_endpoint: Option<Endpoint>,
    gateway_sessions: Option<SessionsHandle>,
    gateway_addr: Option<std::net::SocketAddr>,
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
        let reserved: BTreeSet<usize> = config.scheduler.reserved_cpus.iter().copied().collect();

        // Register every configured server's virtual port and mint its ICP auth token.
        let mut vnet = VirtualNetwork::new(1000..=65000);
        let mut tokens = BTreeMap::new();
        for (name, sc) in &config.servers {
            match vnet.register_static(name, sc.virtual_port) {
                Ok(token) => {
                    if let Ok(id) = ServerId::new(name.clone()) {
                        tokens.insert(id, token);
                    }
                }
                Err(e) => {
                    tracing::warn!("виртуальная сеть: {name}: {e}");
                }
            }
        }

        Ok(Self {
            config,
            servers,
            process: ProcessManager::new(),
            base_dir: PathBuf::from("servers"),
            topology: CpuTopology::detect(),
            reserved,
            vnet: Arc::new(Mutex::new(vnet)),
            tokens,
            icp_endpoint: None,
            gateway_sessions: None,
            gateway_addr: None,
            started_at: Instant::now(),
        })
    }

    // ---- Minecraft gateway (stage 5) ----

    /// Binds the single public TCP port and runs the Minecraft gateway (server list, login, limbo). Call within a
    /// runtime. Returns the bound address.
    pub async fn start_gateway(&mut self) -> std::io::Result<std::net::SocketAddr> {
        let net = &self.config.network;
        let listener = tokio::net::TcpListener::bind(format!("{}:{}", net.bind, net.port)).await?;
        let addr = listener.local_addr()?;
        // Capture-limbo: разбираем адрес бэкенда из конфига (loopback). Битый адрес — предупреждение и
        // откат на встроенное лимбо 765.
        let capture_backend = self.config.capture_limbo.backend.as_deref().and_then(|s| {
            match s.parse::<std::net::SocketAddr>() {
                Ok(addr) => Some(addr),
                Err(e) => {
                    tracing::warn!("capture-limbo: не удалось разобрать backend '{s}': {e}");
                    None
                }
            }
        });
        if let Some(backend) = capture_backend {
            tracing::info!(%backend, "capture-limbo включён: логин будет захвачен у бэкенда");
        }
        let cfg = GatewayConfig {
            motd: "Systematic".to_string(),
            max_players: 100,
            online_mode: net.online_mode,
            compression_threshold: None,
            capture_backend,
        };
        let accepts: BTreeMap<String, (Option<String>, Option<String>)> = self
            .config
            .servers
            .iter()
            .map(|(name, sc)| (name.clone(), (sc.mc_version.clone(), sc.accepts.clone())))
            .collect();
        let directory = std::sync::Arc::new(KernelDirectory {
            vnet: self.vnet.clone(),
            accepts,
            started_at: self.started_at,
            stale_ms: 15_000,
        });
        let gateway = Gateway::with_directory(cfg, directory);
        self.gateway_sessions = Some(gateway.sessions());
        self.gateway_addr = Some(addr);
        tokio::spawn(gateway.serve(listener));
        Ok(addr)
    }

    /// Resolves a transfer target string (a server name or a virtual-port number) for the console, as if a 765
    /// client requested it. Informational — does not move anyone.
    pub fn resolve_transfer(&self, target: &str) -> String {
        let t = target
            .parse::<u16>()
            .map(TransferTarget::VirtualPort)
            .unwrap_or_else(|_| TransferTarget::Name(target.to_string()));
        let now = self.started_at.elapsed().as_millis() as u64;
        let net = self.vnet.lock().unwrap();
        let (name, vp): (Option<String>, Option<u16>) = match &t {
            TransferTarget::Name(n) => (
                net.virtual_port_of(n).map(|_| n.clone()),
                net.virtual_port_of(n).map(|v| v.get()),
            ),
            TransferTarget::VirtualPort(p) => {
                (net.by_virtual_port(*p).map(|s| s.to_string()), Some(*p))
            }
        };
        let backend_available = name
            .as_deref()
            .map(|n| net.is_available(n, now, 15_000))
            .unwrap_or(false);
        let accepts_client = name
            .as_deref()
            .map(|n| {
                let sc = self.config.servers.get(n);
                version_accepts(
                    sc.and_then(|s| s.mc_version.as_deref()),
                    sc.and_then(|s| s.accepts.as_deref()),
                    765,
                )
            })
            .unwrap_or(false);
        let facts = TargetFacts {
            exists: name.is_some(),
            server_name: name,
            virtual_port: vp,
            backend_available,
            accepts_client,
            already_there: false,
        };
        match decide(&t, &facts) {
            TransferDecision::Proceed {
                server,
                virtual_port,
            } => format!("переход разрешён: {server} (VP{virtual_port})"),
            TransferDecision::Reject { reason } => format!("отказ: {reason}"),
        }
    }

    /// Players currently held by the gateway (limbo), as (name, uuid).
    pub fn players(&self) -> Vec<(String, String)> {
        self.gateway_sessions
            .as_ref()
            .map(|s| s.list())
            .unwrap_or_default()
    }

    /// The bound public address of the gateway, once started.
    pub fn gateway_addr(&self) -> Option<std::net::SocketAddr> {
        self.gateway_addr
    }

    // ---- virtual network + ICP (stage 4) ----

    /// Milliseconds since the kernel started (monotonic clock for the virtual network).
    pub fn clock_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    /// The chosen ICP endpoint (Unix socket on Linux, else loopback TCP).
    fn default_icp_endpoint(&self) -> Endpoint {
        use systematic_config::TransportKind;
        let want_unix = matches!(self.config.transport.preferred, TransportKind::Unix);
        #[cfg(unix)]
        if want_unix {
            return Endpoint::Unix(PathBuf::from("runtime").join("icp.sock"));
        }
        let _ = want_unix;
        Endpoint::Tcp(std::net::SocketAddr::from(([127, 0, 0, 1], 0)))
    }

    /// Binds the ICP listener and spawns its accept loop. Returns the resolved endpoint. Call within a runtime.
    pub async fn start_icp(&mut self) -> std::io::Result<Endpoint> {
        let ep = self.default_icp_endpoint();
        if let Endpoint::Unix(path) = &ep {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
        }
        let listener = Listener::bind(&ep).await?;
        let resolved = listener.endpoint().clone();
        tokio::spawn(icp::serve(listener, self.vnet.clone(), self.started_at));
        self.icp_endpoint = Some(resolved.clone());
        Ok(resolved)
    }

    /// The ICP endpoint as a string, once started.
    pub fn icp_endpoint(&self) -> Option<String> {
        self.icp_endpoint.as_ref().map(|e| e.to_string())
    }

    /// A snapshot of the virtual network (adapters, availability, sessions, traffic).
    pub fn vnet_list(&self) -> Vec<AdapterInfo> {
        self.vnet.lock().unwrap().list(self.clock_ms())
    }

    /// The ICP auth token a server's adapter must present (also passed to the child via SYSTEMATIC_TOKEN).
    pub fn server_token(&self, id: &str) -> Option<String> {
        let id = ServerId::new(id.to_string()).ok()?;
        self.tokens.get(&id).cloned()
    }

    /// Overrides the base directory for server folders (default `servers`). Chainable.
    pub fn with_base_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.base_dir = dir.into();
        self
    }

    // ---- process lifecycle (stage 2) ----

    /// The state to show for a server: the live process state if the manager knows it, else the record's state.
    pub fn effective_state(&self, rec: &ServerRecord) -> ServerState {
        self.process.state_if_known(&rec.id).unwrap_or(rec.state)
    }

    /// The live process state for a server id (for the console).
    pub fn effective_state_of(&self, id: &str) -> Result<ServerState> {
        let rec = self.server(id)?;
        Ok(self.effective_state(rec))
    }

    /// Builds the launch recipe for a server from its config. Errors if there is neither a `launch` block nor a
    /// core adapter yet (adapters are stage 6).
    fn launch_for(&self, id: &ServerId) -> Result<(LaunchSpec, RestartPolicy)> {
        let sc = self
            .config
            .servers
            .get(id.as_str())
            .ok_or_else(|| Error::UnknownServer(id.to_string()))?;
        let server_dir = self.base_dir.join(id.as_str());

        // Path A: an explicit `launch` block in config takes precedence.
        if let Some(lc) = sc.launch.as_ref() {
            let mut spec = LaunchSpec::new(lc.program.clone(), server_dir).args(lc.args.clone());
            spec.env = lc.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            spec.ready_marker = lc.ready_marker.clone();
            spec.stop_command = lc.stop_command.clone();
            spec.stop_timeout = Duration::from_secs(lc.stop_timeout_seconds.max(1));
            self.inject_icp_env(id, &mut spec.env);
            let r = &lc.restart;
            let policy = RestartPolicy {
                enabled: r.enabled,
                max_retries: r.max_retries,
                backoff_initial: Duration::from_secs(r.backoff_seconds.max(1)),
                backoff_max: Duration::from_secs(r.backoff_max_seconds.max(1)),
                stable_after: Duration::from_secs(r.stable_after_seconds.max(1)),
            };
            return Ok((spec, policy));
        }

        // Path B: resolve a core adapter (built-in or adapters/<core>.yml) and build the launch from it.
        let spec_def = adapters::resolve(&sc.core, Path::new("adapters")).map_err(|_| {
            Error::Config(format!(
                "{id}: неизвестное ядро '{}'; добавьте adapters/{}.yml или секцию launch:",
                sc.core, sc.core
            ))
        })?;
        std::fs::create_dir_all(&server_dir)?;
        let ctx = adapters::LaunchContext {
            server_name: id.as_str().to_string(),
            server_dir: server_dir.clone(),
            xms: sc
                .memory
                .min
                .as_deref()
                .and_then(|s| systematic_config::parse_size(s).ok()),
            xmx: sc
                .memory
                .max
                .as_deref()
                .and_then(|s| systematic_config::parse_size(s).ok()),
            backend_port: self.backend_port(id.as_str()),
            forwarding_secret: self.tokens.get(id).cloned().unwrap_or_default(),
            icp_endpoint: self.icp_endpoint(),
            icp_token: self.tokens.get(id).cloned(),
        };
        let plan = adapters::build_plan(&spec_def, &ctx);
        adapters::write_files(&plan, &server_dir)
            .map_err(|e| Error::Config(format!("{id}: подготовка конфигов: {e}")))?;
        let mut spec = LaunchSpec::new(plan.program, server_dir).args(plan.args);
        spec.env = plan.env;
        spec.ready_marker = plan.ready_marker;
        spec.stop_command = plan.stop_command;
        spec.stop_timeout = Duration::from_secs(plan.stop_timeout_seconds.max(1));
        self.inject_icp_env(id, &mut spec.env);
        Ok((spec, RestartPolicy::default()))
    }

    /// A stable, unique loopback port for a server's backend (where the gateway will connect in stage 7).
    fn backend_port(&self, id: &str) -> u16 {
        let idx = self
            .config
            .servers
            .keys()
            .position(|k| k == id)
            .unwrap_or(0) as u16;
        30000u16.saturating_add(idx)
    }

    /// Adds SYSTEMATIC_ICP / _TOKEN / _SERVER to a child's env (idempotent-ish; adapters may already add some).
    fn inject_icp_env(&self, id: &ServerId, env: &mut Vec<(String, String)>) {
        let has = |env: &Vec<(String, String)>, k: &str| env.iter().any(|(ek, _)| ek == k);
        if !has(env, "SYSTEMATIC_SERVER") {
            env.push(("SYSTEMATIC_SERVER".to_string(), id.as_str().to_string()));
        }
        if let Some(token) = self.tokens.get(id) {
            if !has(env, "SYSTEMATIC_TOKEN") {
                env.push(("SYSTEMATIC_TOKEN".to_string(), token.clone()));
            }
        }
        if let Some(ep) = &self.icp_endpoint {
            if !has(env, "SYSTEMATIC_ICP") {
                env.push(("SYSTEMATIC_ICP".to_string(), ep.to_string()));
            }
        }
    }

    /// Starts a microserver's process. Must be called from within a Tokio runtime.
    pub fn start_server(&mut self, id: &str) -> Result<()> {
        let id = ServerId::new(id.to_string())?;
        if !self.servers.contains_key(&id) {
            return Err(Error::UnknownServer(id.to_string()));
        }
        // Memory admission: refuse to start if there is not enough free RAM (reserve + already-running Xmx + this).
        self.check_memory_admission(&id)?;

        let (mut spec, policy) = self.launch_for(&id)?;
        std::fs::create_dir_all(&spec.work_dir)?;

        // CPU affinity: wrap the launch in `taskset -c <cpus>` so the JVM and its threads start pinned.
        let cpus = self
            .cpu_plan()
            .assignments
            .get(id.as_str())
            .cloned()
            .unwrap_or_default();
        if !cpus.is_empty() && affinity::taskset_available() {
            let prefix = affinity::launch_prefix(&cpus); // ["taskset","-c","2,3"]
            if let Some((program, rest)) = prefix.split_first() {
                let mut args: Vec<String> = rest.to_vec();
                args.push(spec.program.clone());
                args.extend(spec.args.clone());
                spec.program = program.clone();
                spec.args = args;
            }
        }

        self.process.start(id.clone(), spec, policy)?;
        if let Some(r) = self.servers.get_mut(&id) {
            r.state = ServerState::Starting;
        }
        // Backup: also apply affinity to the live PID (covers any threads not covered by the launch wrap).
        if !cpus.is_empty() && affinity::taskset_available() {
            if let Some(pid) = self.process.handle(&id).and_then(|h| h.pid()) {
                let _ = affinity::apply_to_pid(pid, &cpus);
            }
        }
        Ok(())
    }

    // ---- CPU scheduler (stage 3) ----

    /// The detected CPU topology.
    pub fn topology(&self) -> &CpuTopology {
        &self.topology
    }

    /// The CPUs reserved for Systematic itself.
    pub fn reserved_cpus(&self) -> &BTreeSet<usize> {
        &self.reserved
    }

    /// Builds the per-server CPU requests from config.
    fn cpu_requests(&self) -> Vec<ServerCpuRequest> {
        self.config
            .servers
            .iter()
            .map(|(name, sc)| ServerCpuRequest {
                id: name.clone(),
                mode: map_mode(sc.cpu.mode),
                affinity: sc.cpu.affinity.clone(),
                min_cpus: sc.cpu.min_cpus,
                max_cpus: sc.cpu.max_cpus,
                core_kind: sc.core.clone(),
                priority: 0,
            })
            .collect()
    }

    /// The current CPU assignment plan for all servers.
    pub fn cpu_plan(&self) -> Plan {
        cpu_plan(&self.topology, &self.reserved, &self.cpu_requests())
    }

    /// Samples CPU utilization over a short window (blocking ~150ms; None off Linux).
    pub fn sample_cpu_usage(&self) -> Option<Utilization> {
        let a = systematic_scheduler::load::read_proc_stat().ok()?;
        std::thread::sleep(Duration::from_millis(150));
        let b = systematic_scheduler::load::read_proc_stat().ok()?;
        Some(systematic_scheduler::load::utilization(&a, &b))
    }

    /// The live PID of a server's process, if running.
    pub fn server_pid(&self, id: &str) -> Option<u32> {
        let id = ServerId::new(id.to_string()).ok()?;
        self.process.handle(&id).and_then(|h| h.pid())
    }

    /// Re-applies the current plan's affinity to every running server. Returns per-server result lines.
    pub fn rebalance(&self) -> Vec<String> {
        let plan = self.cpu_plan();
        let mut out = Vec::new();
        for w in &plan.warnings {
            out.push(format!("предупреждение планировщика: {w}"));
        }
        for (name, cpus) in &plan.assignments {
            let id = match ServerId::new(name.clone()) {
                Ok(i) => i,
                Err(_) => continue,
            };
            let pid = self.process.handle(&id).and_then(|h| h.pid());
            match pid {
                Some(pid) if !cpus.is_empty() && affinity::taskset_available() => {
                    match affinity::apply_to_pid(pid, cpus) {
                        Ok(()) => out.push(format!(
                            "{name}: привязан к CPU [{}]",
                            affinity::cpu_list(cpus)
                        )),
                        Err(e) => out.push(format!("{name}: не удалось привязать: {e}")),
                    }
                }
                Some(_) => out.push(format!("{name}: пропущен (нет taskset или пустой набор)")),
                None => {}
            }
        }
        if out.is_empty() {
            out.push("нет запущенных серверов для перебалансировки".to_string());
        }
        out
    }

    /// Sets a running server's CPU affinity now (API/console override).
    pub fn set_affinity(&self, id: &str, cpus: &BTreeSet<usize>) -> Result<()> {
        let id = ServerId::new(id.to_string())?;
        let pid = self
            .process
            .handle(&id)
            .and_then(|h| h.pid())
            .ok_or_else(|| Error::Config(format!("{id} не запущен")))?;
        affinity::apply_to_pid(pid, cpus)
    }

    // ---- Memory manager (stage 3) ----

    /// System memory, if readable. cgroup-aware: prefers the container's cgroup limit over host RAM, so the
    /// admission check does not over-admit on a panel slot (falls back to `/proc/meminfo` when uncapped).
    pub fn system_memory(&self) -> Option<mem::SystemMemory> {
        mem::read_effective_memory()
    }

    /// Bytes reserved for Systematic (config memory.reserved), or 0.
    pub fn reserved_bytes(&self) -> u64 {
        self.config
            .memory
            .reserved
            .as_deref()
            .and_then(|s| systematic_config::parse_size(s).ok())
            .unwrap_or(0)
    }

    /// A server's configured Xmx in bytes, if set.
    pub fn server_xmx_bytes(&self, id: &str) -> Option<u64> {
        let sc = self.config.servers.get(id)?;
        sc.memory
            .max
            .as_deref()
            .and_then(|s| systematic_config::parse_size(s).ok())
    }

    /// Resident memory (RSS) of a server's process, if running.
    pub fn server_rss(&self, id: &str) -> Option<u64> {
        let pid = self.server_pid(id)?;
        mem::process_rss(pid)
    }

    /// Sum of configured Xmx of all currently-live servers (for admission accounting).
    fn committed_xmx(&self) -> u64 {
        self.servers
            .values()
            .filter(|r| {
                self.process
                    .state_if_known(&r.id)
                    .map(|s| s.is_live())
                    .unwrap_or(false)
            })
            .filter_map(|r| self.server_xmx_bytes(r.id.as_str()))
            .sum()
    }

    /// Refuses to start a server when free RAM cannot cover reserve + running Xmx + this server's Xmx + headroom.
    fn check_memory_admission(&self, id: &ServerId) -> Result<()> {
        let Some(request_xmx) = self.server_xmx_bytes(id.as_str()) else {
            return Ok(()); // no Xmx configured — nothing to admit against
        };
        let Some(sysmem) = self.system_memory() else {
            return Ok(()); // cannot read system memory (non-Linux) — do not block
        };
        let reserved = self.reserved_bytes();
        let others = self.committed_xmx();
        let headroom = (request_xmx / 4).max(512 * 1024 * 1024);
        let effective_available = sysmem
            .available
            .saturating_sub(reserved.saturating_add(others));
        let req = mem::AdmissionRequest {
            reserved,
            others_committed_xmx: others,
            request_xmx,
            headroom,
        };
        match mem::admit(effective_available, &req) {
            mem::Admission::Ok => Ok(()),
            mem::Admission::Insufficient { need, available } => Err(Error::Config(format!(
                "{id}: недостаточно памяти для запуска — нужно ~{}, свободно ~{} (резерв {}, уже занято Xmx {})",
                mem::human_bytes(need),
                mem::human_bytes(available),
                mem::human_bytes(reserved),
                mem::human_bytes(others),
            ))),
        }
    }

    /// Stops a microserver's process gracefully.
    pub async fn stop_server(&mut self, id: &str) -> Result<()> {
        let id = ServerId::new(id.to_string())?;
        self.process.stop(&id).await?;
        if let Some(r) = self.servers.get_mut(&id) {
            r.state = ServerState::Stopped;
        }
        Ok(())
    }

    /// Restarts a microserver (stop then start).
    pub async fn restart_server(&mut self, id: &str) -> Result<()> {
        self.stop_server(id).await?;
        self.start_server(id)
    }

    /// Sends a console line to a microserver's stdin.
    pub async fn send_console(&self, id: &str, line: &str) -> Result<()> {
        let id = ServerId::new(id.to_string())?;
        self.process.send_line(&id, line.to_string()).await
    }

    /// Recent output lines of a microserver's process, if it has one.
    pub fn recent_logs(&self, id: &str) -> Result<Vec<String>> {
        let id = ServerId::new(id.to_string())?;
        Ok(self.process.recent_logs(&id).unwrap_or_default())
    }

    /// Stops every live microserver (Systematic shutdown).
    pub async fn stop_all(&self) {
        self.process.stop_all().await;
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

/// The kernel's implementation of the transfer `ServerDirectory`: resolves a target against the live virtual
/// network and the per-server accepted client versions. Held (as Arc) by the gateway.
struct KernelDirectory {
    vnet: Arc<Mutex<VirtualNetwork>>,
    /// server name -> (mc_version, accepts) from config, for the version gate.
    accepts: BTreeMap<String, (Option<String>, Option<String>)>,
    started_at: Instant,
    stale_ms: u64,
}

impl ServerDirectory for KernelDirectory {
    fn resolve(&self, target: &TransferTarget, client_protocol: i32) -> TransferDecision {
        let now = self.started_at.elapsed().as_millis() as u64;
        let net = self.vnet.lock().unwrap();
        let (name, vp): (Option<String>, Option<u16>) = match target {
            TransferTarget::Name(n) => (
                net.virtual_port_of(n).map(|_| n.clone()),
                net.virtual_port_of(n).map(|v| v.get()),
            ),
            TransferTarget::VirtualPort(p) => {
                (net.by_virtual_port(*p).map(|s| s.to_string()), Some(*p))
            }
        };
        let exists = name.is_some();
        let backend_available = name
            .as_deref()
            .map(|n| net.is_available(n, now, self.stale_ms))
            .unwrap_or(false);
        let accepts_client = name
            .as_deref()
            .map(|n| {
                let (mv, acc) = self.accepts.get(n).cloned().unwrap_or((None, None));
                version_accepts(mv.as_deref(), acc.as_deref(), client_protocol)
            })
            .unwrap_or(false);
        let facts = TargetFacts {
            exists,
            server_name: name,
            virtual_port: vp,
            backend_available,
            accepts_client,
            already_there: false,
        };
        decide(target, &facts)
    }
}

/// Whether a server advertising `mc_version`/`accepts` admits a client on `client_protocol`.
///
/// Simplified for now: the gateway only speaks protocol 765 (Minecraft 1.20.4), so the client version is 1.20.4.
/// `accepts` may be a single version ("1.20.4") or a range ("1.8-1.21.4"); an absent gate is lenient. Full
/// protocol-number mapping (and ViaVersion-aware ranges) is future work.
fn version_accepts(mc_version: Option<&str>, accepts: Option<&str>, client_protocol: i32) -> bool {
    if client_protocol != 765 {
        return false;
    }
    let target = "1.20.4";
    if let Some(acc) = accepts {
        let acc = acc.trim();
        if let Some((lo, hi)) = acc.split_once('-') {
            return ver_le(lo.trim(), target) && ver_le(target, hi.trim());
        }
        return acc == target;
    }
    match mc_version {
        Some(mv) => mv.trim() == target,
        None => true,
    }
}

/// Dotted-version <= compare ("1.8" <= "1.20.4"). Non-numeric parts compare as 0.
fn ver_le(a: &str, b: &str) -> bool {
    let va: Vec<u32> = a.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let vb: Vec<u32> = b.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let n = va.len().max(vb.len());
    for i in 0..n {
        let x = va.get(i).copied().unwrap_or(0);
        let y = vb.get(i).copied().unwrap_or(0);
        if x != y {
            return x < y;
        }
    }
    true
}

fn map_mode(m: systematic_config::SchedulerMode) -> CpuMode {
    use systematic_config::SchedulerMode as S;
    match m {
        S::Static => CpuMode::Static,
        S::Dynamic => CpuMode::Dynamic,
        S::Exclusive => CpuMode::Exclusive,
        S::Shared => CpuMode::Shared,
        S::Auto => CpuMode::Auto,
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
        let auto: Vec<_> = k
            .auto_start_servers()
            .map(|r| r.id.as_str().to_string())
            .collect();
        assert_eq!(auto, vec!["lobby", "prison"]);
    }

    #[test]
    fn reload_preserves_state_of_surviving_servers() {
        let mut k = Kernel::new(cfg()).unwrap();
        // Simulate a running lobby, then reload with a config that drops rpg and keeps lobby.
        k.servers
            .get_mut(&ServerId::new("lobby").unwrap())
            .unwrap()
            .state = ServerState::Running;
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
