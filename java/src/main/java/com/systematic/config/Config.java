// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.config;

import com.systematic.api.SystematicException;
import com.systematic.api.VirtualPort;

import java.io.Reader;
import java.io.StringReader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.TreeSet;

import org.yaml.snakeyaml.LoaderOptions;
import org.yaml.snakeyaml.Yaml;
import org.yaml.snakeyaml.constructor.SafeConstructor;

/**
 * The central Systematic configuration, parsed from YAML with SnakeYAML (a universal serialization
 * library) but mapped and validated by self-written code. Mirrors the Rust edition's {@code Config}.
 */
public record Config(
        NetworkConfig network,
        SchedulerConfig scheduler,
        MemoryConfig memory,
        TransportConfig transport,
        LinkedHashMap<String, ServerConfig> servers) {

    // ---- nested shapes ----

    public record NetworkConfig(String bind, int port, boolean onlineMode, int defaultVirtualPort) {
    }

    public record SchedulerConfig(boolean enabled, SchedulerMode mode, TreeSet<Integer> reservedCpus) {
    }

    /** {@code reserved} may be null when the operator did not pin a reservation. */
    public record MemoryConfig(Long reservedBytes) {
    }

    public record TransportConfig(String preferred, boolean allowLocalTcpFallback) {
    }

    public record CpuConfig(SchedulerMode mode, List<Integer> affinity, Integer minCpus, Integer maxCpus) {
    }

    /** min/max JVM heap in bytes; null when unset. */
    public record ServerMemory(Long minBytes, Long maxBytes) {
    }

    public record RestartConfig(boolean enabled, int maxRetries, long backoffSeconds,
                                long backoffMaxSeconds, long stableAfterSeconds) {
        public static RestartConfig defaults() {
            return new RestartConfig(true, 5, 2, 60, 30);
        }
    }

    public record LaunchConfig(String program, List<String> args, Map<String, String> env,
                               String readyMarker, String stopCommand, long stopTimeoutSeconds,
                               RestartConfig restart) {
    }

    public record ServerConfig(String core, VirtualPort virtualPort, boolean autoStart,
                               String mcVersion, String accepts, CpuConfig cpu,
                               ServerMemory memory, LaunchConfig launch, boolean autoVia) {
    }

    // ---- loading ----

    public static Config load(Path path) {
        try {
            String text = Files.readString(path, StandardCharsets.UTF_8);
            return parse(text);
        } catch (java.io.IOException e) {
            throw new SystematicException("не удалось прочитать конфиг " + path + ": " + e.getMessage(), e);
        }
    }

    public static Config parse(String yaml) {
        LoaderOptions opts = new LoaderOptions();
        opts.setMaxAliasesForCollections(50);
        Yaml y = new Yaml(new SafeConstructor(opts));
        Object root;
        try (Reader r = new StringReader(yaml)) {
            root = y.load(r);
        } catch (Exception e) {
            throw new SystematicException("ошибка разбора YAML: " + e.getMessage(), e);
        }
        if (!(root instanceof Map<?, ?> map)) {
            throw new SystematicException("корень конфига должен быть отображением (mapping)");
        }
        Config cfg = fromMap(cast(map));
        cfg.validate();
        return cfg;
    }

    @SuppressWarnings("unchecked")
    private static Map<String, Object> cast(Map<?, ?> m) {
        return (Map<String, Object>) m;
    }

    private static Config fromMap(Map<String, Object> root) {
        Map<String, Object> net = childMap(root, "network");
        NetworkConfig network = new NetworkConfig(
                str(net, "bind", "0.0.0.0"),
                intVal(net, "port", 25565),
                bool(net, "online-mode", true),
                intVal(net, "default-virtual-port", 1000));

        Map<String, Object> sch = childMap(root, "scheduler");
        TreeSet<Integer> reserved = new TreeSet<>();
        for (Object o : list(sch, "reserved-cpus")) {
            reserved.add(((Number) o).intValue());
        }
        SchedulerConfig scheduler = new SchedulerConfig(
                bool(sch, "enabled", true),
                SchedulerMode.parse(str(sch, "mode", "auto")),
                reserved);

        Map<String, Object> mem = childMap(root, "memory");
        Long reservedBytes = mem.containsKey("reserved") ? Sizes.parseSize(str(mem, "reserved", null)) : null;
        MemoryConfig memory = new MemoryConfig(reservedBytes);

        Map<String, Object> tr = childMap(root, "transport");
        TransportConfig transport = new TransportConfig(
                str(tr, "preferred", "unix"),
                bool(tr, "allow-local-tcp-fallback", true));

        LinkedHashMap<String, ServerConfig> servers = new LinkedHashMap<>();
        Map<String, Object> srvRoot = childMap(root, "servers");
        for (Map.Entry<String, Object> e : srvRoot.entrySet()) {
            if (!(e.getValue() instanceof Map<?, ?> sm)) {
                throw new SystematicException("сервер '" + e.getKey() + "' должен быть отображением");
            }
            servers.put(e.getKey(), serverFromMap(e.getKey(), cast(sm)));
        }

        return new Config(network, scheduler, memory, transport, servers);
    }

    private static ServerConfig serverFromMap(String name, Map<String, Object> m) {
        String core = str(m, "core", null);
        if (core == null || core.isBlank()) {
            throw new SystematicException("сервер '" + name + "': не указано ядро (core)");
        }
        int vp = intVal(m, "virtual-port", -1);
        if (vp < 0) {
            throw new SystematicException("сервер '" + name + "': не указан virtual-port");
        }
        boolean autoStart = bool(m, "auto-start", false);
        String mcVersion = str(m, "mc-version", null);
        String accepts = str(m, "accepts", null);

        CpuConfig cpu = null;
        if (m.get("cpu") instanceof Map<?, ?> cm0) {
            Map<String, Object> cm = cast(cm0);
            List<Integer> aff = new ArrayList<>();
            for (Object o : list(cm, "affinity")) {
                aff.add(((Number) o).intValue());
            }
            cpu = new CpuConfig(
                    SchedulerMode.parse(str(cm, "mode", "auto")),
                    aff,
                    (cm.get("min-cpus") instanceof Number n) ? n.intValue() : null,
                    (cm.get("max-cpus") instanceof Number n) ? n.intValue() : null);
        }

        ServerMemory memory = new ServerMemory(null, null);
        if (m.get("memory") instanceof Map<?, ?> mm0) {
            Map<String, Object> mm = cast(mm0);
            Long min = mm.containsKey("min") ? Sizes.parseSize(str(mm, "min", null)) : null;
            Long max = mm.containsKey("max") ? Sizes.parseSize(str(mm, "max", null)) : null;
            memory = new ServerMemory(min, max);
        }

        LaunchConfig launch = null;
        if (m.get("launch") instanceof Map<?, ?> lm0) {
            launch = launchFromMap(name, cast(lm0));
        }

        boolean autoVia = bool(m, "auto-via", false);

        return new ServerConfig(core, new VirtualPort(vp), autoStart, mcVersion, accepts, cpu, memory,
                launch, autoVia);
    }

    private static LaunchConfig launchFromMap(String name, Map<String, Object> lm) {
        String program = str(lm, "program", null);
        if (program == null || program.isBlank()) {
            throw new SystematicException("сервер '" + name + "': launch.program не задан");
        }
        List<String> args = new ArrayList<>();
        for (Object o : list(lm, "args")) {
            args.add(String.valueOf(o));
        }
        Map<String, String> env = new LinkedHashMap<>();
        if (lm.get("env") instanceof Map<?, ?> em) {
            for (Map.Entry<?, ?> e : em.entrySet()) {
                env.put(String.valueOf(e.getKey()), String.valueOf(e.getValue()));
            }
        }
        RestartConfig restart = RestartConfig.defaults();
        if (lm.get("restart") instanceof Map<?, ?> rm0) {
            Map<String, Object> rm = cast(rm0);
            restart = new RestartConfig(
                    bool(rm, "enabled", true),
                    intVal(rm, "max-retries", 5),
                    longVal(rm, "backoff-seconds", 2),
                    longVal(rm, "backoff-max-seconds", 60),
                    longVal(rm, "stable-after-seconds", 30));
        }
        return new LaunchConfig(
                program, args, env,
                str(lm, "ready-marker", null),
                str(lm, "stop-command", null),
                longVal(lm, "stop-timeout-seconds", 30),
                restart);
    }

    // ---- validation ----

    public void validate() {
        if (network.port() < 1 || network.port() > 65535) {
            throw new SystematicException("network.port вне диапазона 1..65535: " + network.port());
        }
        TreeSet<Integer> seenVp = new TreeSet<>();
        for (Map.Entry<String, ServerConfig> e : servers.entrySet()) {
            ServerConfig s = e.getValue();
            if (!seenVp.add(s.virtualPort().value())) {
                throw new SystematicException(
                        "виртуальный порт " + s.virtualPort() + " занят более чем одним сервером");
            }
            if (s.memory().minBytes() != null && s.memory().maxBytes() != null
                    && s.memory().minBytes() > s.memory().maxBytes()) {
                throw new SystematicException(
                        "сервер '" + e.getKey() + "': memory.min больше memory.max");
            }
        }
    }

    // ---- small typed accessors over the raw YAML maps ----

    private static Map<String, Object> childMap(Map<String, Object> m, String key) {
        Object v = m.get(key);
        if (v == null) {
            return new LinkedHashMap<>();
        }
        if (v instanceof Map<?, ?> cm) {
            return cast(cm);
        }
        throw new SystematicException("поле '" + key + "' должно быть отображением");
    }

    private static List<Object> list(Map<String, Object> m, String key) {
        Object v = m.get(key);
        if (v == null) {
            return List.of();
        }
        if (v instanceof List<?> l) {
            return new ArrayList<>(l);
        }
        throw new SystematicException("поле '" + key + "' должно быть списком");
    }

    private static String str(Map<String, Object> m, String key, String dflt) {
        Object v = m.get(key);
        return (v == null) ? dflt : String.valueOf(v);
    }

    private static int intVal(Map<String, Object> m, String key, int dflt) {
        Object v = m.get(key);
        if (v == null) {
            return dflt;
        }
        if (v instanceof Number n) {
            return n.intValue();
        }
        throw new SystematicException("поле '" + key + "' должно быть числом");
    }

    private static long longVal(Map<String, Object> m, String key, long dflt) {
        Object v = m.get(key);
        if (v == null) {
            return dflt;
        }
        if (v instanceof Number n) {
            return n.longValue();
        }
        throw new SystematicException("поле '" + key + "' должно быть числом");
    }

    private static boolean bool(Map<String, Object> m, String key, boolean dflt) {
        Object v = m.get(key);
        if (v == null) {
            return dflt;
        }
        if (v instanceof Boolean b) {
            return b;
        }
        throw new SystematicException("поле '" + key + "' должно быть булевым");
    }

    /** The bundled default configuration, used when no {@code config.yml} exists yet. */
    public static String defaultYaml() {
        return DEFAULT_YAML;
    }

    private static final String DEFAULT_YAML = String.join("\n",
            "# Systematic — центральная конфигурация (Java-издание).",
            "network:",
            "  bind: \"0.0.0.0\"",
            "  port: 25565",
            "  online-mode: true",
            "  default-virtual-port: 1000",
            "",
            "scheduler:",
            "  enabled: true",
            "  mode: auto",
            "  reserved-cpus: [0]",
            "",
            "memory:",
            "  reserved: 512M",
            "",
            "transport:",
            "  preferred: tcp",
            "  allow-local-tcp-fallback: true",
            "",
            "servers:",
            "  lobby:",
            "    core: paper",
            "    virtual-port: 1000",
            "    auto-start: false",
            "    mc-version: \"1.21.4\"",
            "    accepts: \"1.8-1.21.4\"",
            "    memory:",
            "      min: 1G",
            "      max: 2G",
            "");

    @Override
    public String toString() {
        return "Config{servers=" + servers.keySet() + ", port=" + network.port() + "}";
    }

    static {
        Objects.requireNonNull(DEFAULT_YAML);
    }
}
