// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.kernel;

import com.systematic.adapters.Adapters;
import com.systematic.adapters.LaunchContext;
import com.systematic.adapters.LaunchPlan;
import com.systematic.api.ServerId;
import com.systematic.api.ServerState;
import com.systematic.api.SystematicException;
import com.systematic.api.VirtualPort;
import com.systematic.config.Config;
import com.systematic.config.SchedulerMode;
import com.systematic.config.Sizes;
import com.systematic.gateway.Gateway;
import com.systematic.gateway.GatewayConfig;
import com.systematic.gateway.SessionsHandle;
import com.systematic.memory.Admission;
import com.systematic.memory.AdmissionRequest;
import com.systematic.memory.Memory;
import com.systematic.memory.SystemMemory;
import com.systematic.process.LaunchSpec;
import com.systematic.process.ProcessHandle;
import com.systematic.process.ProcessManager;
import com.systematic.process.RestartPolicy;
import com.systematic.provision.ViaProvisioner;
import com.systematic.scheduler.Affinity;
import com.systematic.scheduler.CpuMode;
import com.systematic.scheduler.CpuTopology;
import com.systematic.scheduler.Load;
import com.systematic.scheduler.Plan;
import com.systematic.scheduler.Planner;
import com.systematic.scheduler.ServerCpuRequest;
import com.systematic.scheduler.Utilization;
import com.systematic.transfer.TargetFacts;
import com.systematic.transfer.TransferDecision;
import com.systematic.transfer.TransferTarget;
import com.systematic.transfer.Transfers;
import com.systematic.transport.Endpoint;
import com.systematic.transport.Listener;
import com.systematic.vnet.AdapterInfo;
import com.systematic.vnet.VirtualNetwork;

import java.io.IOException;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.TreeSet;

/**
 * The Systematic kernel: configuration plus the registry of microservers, and the integration hub for every
 * subsystem — process manager, CPU scheduler, memory manager, virtual network + ICP, the Minecraft gateway and
 * transfers. Blocking/synchronous; the bootstrap drives it. Long-running loops (gateway/ICP accept) run on
 * virtual threads.
 *
 * <p>The {@link VirtualNetwork} is not thread-safe: every access synchronizes on the shared {@code vnet}
 * monitor (the same one the ICP server and the gateway's directory use).
 */
public final class Kernel {
    private Config config;
    private final TreeMap<ServerId, ServerRecord> servers = new TreeMap<>();
    private final ProcessManager process = new ProcessManager();
    private Path baseDir = Path.of("servers");
    private final CpuTopology topology = CpuTopology.detect();
    private final TreeSet<Integer> reserved;
    private final VirtualNetwork vnet = new VirtualNetwork(1000, 65000);
    private final Map<ServerId, String> tokens = new TreeMap<>();
    private Endpoint icpEndpoint;
    private SessionsHandle gatewaySessions;
    private InetSocketAddress gatewayAddr;
    private final long startNanos = System.nanoTime();

    public Kernel(Config config) {
        this.config = config;
        this.reserved = new TreeSet<>(config.scheduler().reservedCpus());
        for (var e : config.servers().entrySet()) {
            ServerId id = ServerId.of(e.getKey());
            servers.put(id, recordFromConfig(id, e.getValue()));
        }
        // Register every configured server's virtual port and mint its ICP auth token.
        for (var e : config.servers().entrySet()) {
            try {
                String token = vnet.registerStatic(e.getKey(), e.getValue().virtualPort().value());
                tokens.put(ServerId.of(e.getKey()), token);
            } catch (SystematicException ex) {
                System.getLogger("systematic.kernel").log(System.Logger.Level.WARNING,
                        "виртуальная сеть: " + e.getKey() + ": " + ex.getMessage());
            }
        }
    }

    public Kernel withBaseDir(Path dir) {
        this.baseDir = dir;
        return this;
    }

    // ---- Minecraft gateway ----

    /** Binds the single public TCP port and runs the gateway on a virtual thread. Returns the bound address. */
    public InetSocketAddress startGateway() throws IOException {
        Config.NetworkConfig net = config.network();
        ServerSocket listener = new ServerSocket();
        listener.setReuseAddress(true);
        listener.bind(new InetSocketAddress(net.bind(), net.port()));
        InetSocketAddress addr = (InetSocketAddress) listener.getLocalSocketAddress();

        GatewayConfig cfg = new GatewayConfig("Systematic", 100, net.onlineMode(), null);
        Map<String, String[]> accepts = new LinkedHashMap<>();
        for (var e : config.servers().entrySet()) {
            accepts.put(e.getKey(), new String[]{e.getValue().mcVersion(), e.getValue().accepts()});
        }
        KernelDirectory directory = new KernelDirectory(vnet, accepts, this::clockMs, 15_000);
        Gateway gateway = Gateway.withDirectory(cfg, directory);
        this.gatewaySessions = gateway.sessions();
        this.gatewayAddr = addr;
        Thread.ofVirtual().name("systematic-gateway").start(() -> gateway.serve(listener));
        return addr;
    }

    /** Resolves a transfer target string for the console, as if a 765 client requested it. Informational. */
    public String resolveTransfer(String target) {
        TransferTarget t;
        try {
            t = new TransferTarget.VirtualPort(Integer.parseInt(target.trim()));
            if (((TransferTarget.VirtualPort) t).port() < 0 || ((TransferTarget.VirtualPort) t).port() > 65535) {
                t = new TransferTarget.Name(target);
            }
        } catch (NumberFormatException e) {
            t = new TransferTarget.Name(target);
        }
        TargetFacts facts = buildFacts(t, 765);
        TransferDecision d = Transfers.decide(t, facts);
        return switch (d) {
            case TransferDecision.Proceed p -> "переход разрешён: " + p.server() + " (VP" + p.virtualPort() + ")";
            case TransferDecision.Reject r -> "отказ: " + r.reason();
        };
    }

    private TargetFacts buildFacts(TransferTarget t, int clientProtocol) {
        long now = clockMs();
        String name;
        Integer vp;
        synchronized (vnet) {
            if (t instanceof TransferTarget.Name n) {
                VirtualPort p = vnet.virtualPortOf(n.name());
                name = (p == null) ? null : n.name();
                vp = (p == null) ? null : p.value();
            } else {
                int port = ((TransferTarget.VirtualPort) t).port();
                name = vnet.byVirtualPort(port);
                vp = port;
            }
            boolean available = name != null && vnet.isAvailable(name, now, 15_000);
            boolean accepts = false;
            if (name != null) {
                Config.ServerConfig sc = config.servers().get(name);
                accepts = versionAccepts(sc == null ? null : sc.mcVersion(),
                        sc == null ? null : sc.accepts(), clientProtocol);
            }
            return new TargetFacts(name != null, name, vp, available, accepts, false);
        }
    }

    /** Players currently held by the gateway (limbo), as (name, uuid) pairs. */
    public List<String[]> players() {
        return (gatewaySessions == null) ? List.of() : gatewaySessions.list();
    }

    public InetSocketAddress gatewayAddr() {
        return gatewayAddr;
    }

    // ---- virtual network + ICP ----

    /** Milliseconds since the kernel started (monotonic clock for the virtual network). */
    public long clockMs() {
        return (System.nanoTime() - startNanos) / 1_000_000L;
    }

    private Endpoint defaultIcpEndpoint() {
        boolean wantUnix = "unix".equalsIgnoreCase(config.transport().preferred());
        if (wantUnix) {
            return new Endpoint.Unix(Path.of("runtime", "icp.sock"));
        }
        return new Endpoint.Tcp(new InetSocketAddress("127.0.0.1", 0));
    }

    /** Binds the ICP listener and spawns its accept loop on a virtual thread. Returns the resolved endpoint. */
    public Endpoint startIcp() throws IOException {
        Endpoint ep = defaultIcpEndpoint();
        if (ep instanceof Endpoint.Unix u && u.path().getParent() != null) {
            Files.createDirectories(u.path().getParent());
        }
        Listener listener = Listener.bind(ep);
        Endpoint resolved = listener.endpoint();
        Thread.ofVirtual().name("systematic-icp-accept").start(() -> Icp.serve(listener, vnet, startNanos));
        this.icpEndpoint = resolved;
        return resolved;
    }

    public String icpEndpoint() {
        return (icpEndpoint == null) ? null : icpEndpoint.toString();
    }

    public List<AdapterInfo> vnetList() {
        synchronized (vnet) {
            return vnet.list(clockMs());
        }
    }

    public String serverToken(String id) {
        return tokens.get(ServerId.of(id));
    }

    // ---- process lifecycle ----

    public ServerState effectiveState(ServerRecord rec) {
        ServerState s = process.stateIfKnown(rec.id);
        return (s == null) ? rec.state : s;
    }

    public ServerState effectiveStateOf(String id) {
        return effectiveState(server(id));
    }

    private LaunchSpec[] launchHolder = null; // unused; kept for clarity of structure

    private record Launch(LaunchSpec spec, RestartPolicy policy) {
    }

    private Launch launchFor(ServerId id) {
        Config.ServerConfig sc = config.servers().get(id.value());
        if (sc == null) {
            throw new SystematicException("неизвестный сервер: " + id);
        }
        Path serverDir = baseDir.resolve(id.value());

        // Path A: an explicit launch block in config takes precedence.
        if (sc.launch() != null) {
            Config.LaunchConfig lc = sc.launch();
            Map<String, String> env = new LinkedHashMap<>(lc.env());
            injectIcpEnv(id, env);
            LaunchSpec spec = new LaunchSpec(lc.program(), serverDir)
                    .args(lc.args())
                    .env(env)
                    .readyMarker(lc.readyMarker())
                    .stopCommand(lc.stopCommand())
                    .stopTimeout(Duration.ofSeconds(Math.max(1, lc.stopTimeoutSeconds())));
            Config.RestartConfig r = lc.restart();
            RestartPolicy policy = new RestartPolicy(r.enabled(), r.maxRetries(),
                    Duration.ofSeconds(Math.max(1, r.backoffSeconds())),
                    Duration.ofSeconds(Math.max(1, r.backoffMaxSeconds())),
                    Duration.ofSeconds(Math.max(1, r.stableAfterSeconds())));
            return new Launch(spec, policy);
        }

        // Path B: resolve a core adapter (built-in or adapters/<core>.yml) and build the launch from it.
        var specDef = Adapters.resolve(sc.core(), Path.of("adapters"));
        try {
            Files.createDirectories(serverDir);
        } catch (IOException e) {
            throw new SystematicException(id + ": не удалось создать каталог сервера: " + e.getMessage(), e);
        }
        LaunchContext ctx = new LaunchContext(
                id.value(), serverDir,
                sc.memory().minBytes(), sc.memory().maxBytes(),
                backendPort(id.value()),
                tokens.getOrDefault(id, ""),
                icpEndpoint(), tokens.get(id));
        LaunchPlan plan = Adapters.buildPlan(specDef, ctx);
        Adapters.writeFiles(plan, serverDir);
        Map<String, String> env = new LinkedHashMap<>(plan.env());
        injectIcpEnv(id, env);
        LaunchSpec spec = new LaunchSpec(plan.program(), serverDir)
                .args(plan.args())
                .env(env)
                .readyMarker(plan.readyMarker())
                .stopCommand(plan.stopCommand())
                .stopTimeout(Duration.ofSeconds(Math.max(1, plan.stopTimeoutSeconds())));
        return new Launch(spec, RestartPolicy.defaults());
    }

    /** A stable, unique loopback port for a server's backend (where the gateway connects for transfers). */
    private int backendPort(String id) {
        int idx = 0;
        int i = 0;
        for (String key : config.servers().keySet()) {
            if (key.equals(id)) {
                idx = i;
                break;
            }
            i++;
        }
        return Math.min(65535, 30000 + idx);
    }

    private void injectIcpEnv(ServerId id, Map<String, String> env) {
        env.putIfAbsent("SYSTEMATIC_SERVER", id.value());
        String token = tokens.get(id);
        if (token != null) {
            env.putIfAbsent("SYSTEMATIC_TOKEN", token);
        }
        if (icpEndpoint != null) {
            env.putIfAbsent("SYSTEMATIC_ICP", icpEndpoint.toString());
        }
    }

    /** Starts a microserver's process (memory admission → launch recipe → CPU-pinned spawn). */
    public void startServer(String idStr) {
        ServerId id = ServerId.of(idStr);
        if (!servers.containsKey(id)) {
            throw new SystematicException("неизвестный сервер: " + id);
        }
        checkMemoryAdmission(id);

        Launch launch = launchFor(id);
        LaunchSpec spec = launch.spec();
        try {
            Files.createDirectories(spec.workDir());
        } catch (IOException e) {
            throw new SystematicException(id + ": не удалось создать каталог: " + e.getMessage(), e);
        }

        // Auto-provision Via* plugins into the backend's plugins/ so it accepts (almost) any client version
        // (version translation is the backend's job; the limbo only needs the client to reach the menu).
        Config.ServerConfig sc = config.servers().get(id.value());
        if (sc != null && sc.autoVia() && ViaProvisioner.supportsBukkitPlugins(sc.core())) {
            ViaProvisioner.ensure(spec.workDir().resolve("plugins"));
        }

        // CPU affinity: wrap the launch in `taskset -c <cpus>` so the JVM and its threads start pinned.
        TreeSet<Integer> cpus = cpuPlan().assignments().getOrDefault(id.value(), new TreeSet<>());
        if (!cpus.isEmpty() && Affinity.tasksetAvailable()) {
            List<String> prefix = Affinity.launchPrefix(cpus); // [taskset, -c, 2,3]
            List<String> args = new ArrayList<>(prefix.subList(1, prefix.size()));
            args.add(spec.program());
            args.addAll(spec.argsList());
            spec = new LaunchSpec(prefix.get(0), spec.workDir())
                    .args(args)
                    .env(spec.envMap())
                    .readyMarker(spec.readyMarkerOrNull())
                    .stopCommand(spec.stopCommandOrNull())
                    .stopTimeout(spec.stopTimeoutValue());
        }

        process.start(id, spec, launch.policy());
        ServerRecord r = servers.get(id);
        if (r != null) {
            r.state = ServerState.STARTING;
        }
        // Backup: also apply affinity to the live PID (threads the launch wrap may miss).
        if (!cpus.isEmpty() && Affinity.tasksetAvailable()) {
            ProcessHandle h = process.handle(id);
            Long pid = (h == null) ? null : h.pid();
            if (pid != null) {
                try {
                    Affinity.applyToPid(pid, cpus);
                } catch (SystematicException ignored) {
                    // soft-degrade: pinning is best-effort
                }
            }
        }
    }

    // ---- CPU scheduler ----

    public CpuTopology topology() {
        return topology;
    }

    public TreeSet<Integer> reservedCpus() {
        return reserved;
    }

    private List<ServerCpuRequest> cpuRequests() {
        List<ServerCpuRequest> out = new ArrayList<>();
        for (var e : config.servers().entrySet()) {
            Config.ServerConfig sc = e.getValue();
            Config.CpuConfig cpu = sc.cpu();
            CpuMode mode = (cpu == null) ? CpuMode.AUTO : mapMode(cpu.mode());
            List<Integer> affinity = (cpu == null) ? List.of() : cpu.affinity();
            Integer minCpus = (cpu == null) ? null : cpu.minCpus();
            Integer maxCpus = (cpu == null) ? null : cpu.maxCpus();
            out.add(new ServerCpuRequest(e.getKey(), mode, affinity, minCpus, maxCpus, sc.core(), 0));
        }
        return out;
    }

    public Plan cpuPlan() {
        return Planner.plan(topology, reserved, cpuRequests());
    }

    /** Samples CPU utilization over a short window (~150ms; null off Linux). */
    public Utilization sampleCpuUsage() {
        String a = Load.readProcStat();
        if (a == null) {
            return null;
        }
        try {
            Thread.sleep(150);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return null;
        }
        String b = Load.readProcStat();
        if (b == null) {
            return null;
        }
        return Load.utilization(a, b);
    }

    public Long serverPid(String id) {
        ProcessHandle h = process.handle(ServerId.of(id));
        return (h == null) ? null : h.pid();
    }

    /** Re-applies the current plan's affinity to every running server. Returns per-server result lines. */
    public List<String> rebalance() {
        Plan plan = cpuPlan();
        List<String> out = new ArrayList<>();
        for (String w : plan.warnings()) {
            out.add("предупреждение планировщика: " + w);
        }
        for (var e : plan.assignments().entrySet()) {
            ServerId id = ServerId.of(e.getKey());
            TreeSet<Integer> cpus = e.getValue();
            ProcessHandle h = process.handle(id);
            Long pid = (h == null) ? null : h.pid();
            if (pid == null) {
                continue;
            }
            if (!cpus.isEmpty() && Affinity.tasksetAvailable()) {
                try {
                    Affinity.applyToPid(pid, cpus);
                    out.add(e.getKey() + ": привязан к CPU [" + Affinity.cpuList(cpus) + "]");
                } catch (SystematicException ex) {
                    out.add(e.getKey() + ": не удалось привязать: " + ex.getMessage());
                }
            } else {
                out.add(e.getKey() + ": пропущен (нет taskset или пустой набор)");
            }
        }
        if (out.isEmpty()) {
            out.add("нет запущенных серверов для перебалансировки");
        }
        return out;
    }

    public void setAffinity(String id, TreeSet<Integer> cpus) {
        ProcessHandle h = process.handle(ServerId.of(id));
        Long pid = (h == null) ? null : h.pid();
        if (pid == null) {
            throw new SystematicException(id + " не запущен");
        }
        Affinity.applyToPid(pid, cpus);
    }

    // ---- Memory manager (cgroup-aware) ----

    public SystemMemory systemMemory() {
        return Memory.readEffectiveMemory();
    }

    public long reservedBytes() {
        Long r = config.memory().reservedBytes();
        return (r == null) ? 0 : r;
    }

    public Long serverXmxBytes(String id) {
        Config.ServerConfig sc = config.servers().get(id);
        return (sc == null) ? null : sc.memory().maxBytes();
    }

    public Long serverRss(String id) {
        Long pid = serverPid(id);
        return (pid == null) ? null : Memory.processRss(pid);
    }

    private long committedXmx() {
        long sum = 0;
        for (ServerRecord r : servers.values()) {
            ServerState s = process.stateIfKnown(r.id);
            if (s != null && s.isLive()) {
                Long xmx = serverXmxBytes(r.id.value());
                if (xmx != null) {
                    sum += xmx;
                }
            }
        }
        return sum;
    }

    private void checkMemoryAdmission(ServerId id) {
        Long requestXmx = serverXmxBytes(id.value());
        if (requestXmx == null) {
            return; // no Xmx configured — nothing to admit against
        }
        SystemMemory sysmem = systemMemory();
        if (sysmem == null) {
            return; // cannot read memory — do not block
        }
        long reservedB = reservedBytes();
        long others = committedXmx();
        long headroom = Math.max(requestXmx / 4, 512L * 1024 * 1024);
        long effectiveAvailable = Math.max(0, sysmem.available() - (reservedB + others));
        Admission a = Memory.admit(effectiveAvailable,
                new AdmissionRequest(reservedB, others, requestXmx, headroom));
        if (!a.admitted()) {
            throw new SystematicException(id + ": недостаточно памяти для запуска — нужно ~"
                    + Memory.humanBytes(a.need()) + ", свободно ~" + Memory.humanBytes(a.available())
                    + " (резерв " + Memory.humanBytes(reservedB) + ", уже занято Xmx "
                    + Memory.humanBytes(others) + ")");
        }
    }

    public void stopServer(String id) {
        ServerId sid = ServerId.of(id);
        process.stop(sid);
        ServerRecord r = servers.get(sid);
        if (r != null) {
            r.state = ServerState.STOPPED;
        }
    }

    public void restartServer(String id) {
        stopServer(id);
        startServer(id);
    }

    public void sendConsole(String id, String line) {
        process.sendLine(ServerId.of(id), line);
    }

    public List<String> recentLogs(String id) {
        List<String> logs = process.recentLogs(ServerId.of(id));
        return (logs == null) ? List.of() : logs;
    }

    public void stopAll() {
        process.stopAll();
    }

    public Config config() {
        return config;
    }

    public Duration uptime() {
        return Duration.ofNanos(System.nanoTime() - startNanos);
    }

    public List<ServerRecord> servers() {
        return new ArrayList<>(servers.values());
    }

    public int serverCount() {
        return servers.size();
    }

    public ServerRecord server(String id) {
        ServerRecord r = servers.get(ServerId.of(id));
        if (r == null) {
            throw new SystematicException("неизвестный сервер: " + id);
        }
        return r;
    }

    public ServerRecord serverByVirtualPort(int vp) {
        for (ServerRecord r : servers.values()) {
            if (r.virtualPort.value() == vp) {
                return r;
            }
        }
        return null;
    }

    public List<ServerRecord> autoStartServers() {
        List<ServerRecord> out = new ArrayList<>();
        for (ServerRecord r : servers.values()) {
            if (r.autoStart) {
                out.add(r);
            }
        }
        return out;
    }

    /**
     * Replaces the configuration (console {@code reload}), rebuilding records while preserving the live
     * state of servers that still exist. Returns the number of servers after reload.
     */
    public int reload(Config next) {
        TreeMap<ServerId, ServerRecord> rebuilt = new TreeMap<>();
        for (var e : next.servers().entrySet()) {
            ServerId id = ServerId.of(e.getKey());
            ServerRecord rec = recordFromConfig(id, e.getValue());
            ServerRecord prev = servers.get(id);
            if (prev != null) {
                rec.state = prev.state;
            }
            rebuilt.put(id, rec);
        }
        servers.clear();
        servers.putAll(rebuilt);
        this.config = next;
        return servers.size();
    }

    // ---- helpers ----

    private static CpuMode mapMode(SchedulerMode m) {
        return switch (m) {
            case STATIC -> CpuMode.STATIC;
            case DYNAMIC -> CpuMode.DYNAMIC;
            case EXCLUSIVE -> CpuMode.EXCLUSIVE;
            case SHARED -> CpuMode.SHARED;
            case AUTO -> CpuMode.AUTO;
        };
    }

    private static ServerRecord recordFromConfig(ServerId id, Config.ServerConfig sc) {
        return new ServerRecord(id, sc.core(), sc.virtualPort(), sc.autoStart(), sc.mcVersion(),
                ServerState.CREATED);
    }

    /**
     * Whether a server advertising {@code mcVersion}/{@code accepts} admits a client on {@code clientProtocol}.
     * The gateway only speaks protocol 765 (1.20.4); {@code accepts} may be a single version or a range;
     * an absent gate is lenient.
     */
    static boolean versionAccepts(String mcVersion, String accepts, int clientProtocol) {
        if (clientProtocol != 765) {
            return false;
        }
        String target = "1.20.4";
        if (accepts != null) {
            String acc = accepts.trim();
            int dash = acc.indexOf('-');
            if (dash > 0) {
                String lo = acc.substring(0, dash).trim();
                String hi = acc.substring(dash + 1).trim();
                return verLe(lo, target) && verLe(target, hi);
            }
            return acc.equals(target);
        }
        return mcVersion == null || mcVersion.trim().equals(target);
    }

    /** Dotted-version {@code <=} compare ("1.8" <= "1.20.4"). Non-numeric parts compare as 0. */
    static boolean verLe(String a, String b) {
        String[] pa = a.split("\\.");
        String[] pb = b.split("\\.");
        int n = Math.max(pa.length, pb.length);
        for (int i = 0; i < n; i++) {
            int x = i < pa.length ? parseOrZero(pa[i]) : 0;
            int y = i < pb.length ? parseOrZero(pb[i]) : 0;
            if (x != y) {
                return x < y;
            }
        }
        return true;
    }

    private static int parseOrZero(String s) {
        try {
            return Integer.parseInt(s.trim());
        } catch (NumberFormatException e) {
            return 0;
        }
    }
}
