// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.adapters;

import com.systematic.api.SystematicException;

import java.io.IOException;
import java.io.InputStream;
import java.io.Reader;
import java.io.StringReader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

import org.yaml.snakeyaml.LoaderOptions;
import org.yaml.snakeyaml.Yaml;
import org.yaml.snakeyaml.constructor.SafeConstructor;

/**
 * Game-core adapters for Systematic (stage 6). A declarative, extensible adapter system: how to
 * launch a core, its JVM args, how to prepare configs, how to stop it, and how forwarding/ready
 * detection work. A core description is a YAML document; the built-ins are bundled as classpath
 * resources under {@code /adapters/<name>.yml} and a user {@code adapters/<name>.yml} file overrides
 * the built-in. Faithful port of the Rust {@code systematic-adapters} crate.
 */
public final class Adapters {

    private Adapters() {
    }

    /** Built-in adapter names, in the Rust {@code BUILTINS} table order. */
    private static final List<String> BUILTIN_NAMES = List.of(
            "vanilla", "bukkit", "spigot", "paper", "purpur", "leaf",
            "folia", "fabric", "forge", "neoforge", "archlight", "custom");

    /** Names of all built-in adapters. */
    public static List<String> builtinNames() {
        return new ArrayList<>(BUILTIN_NAMES);
    }

    /**
     * Parses the built-in YAML for the given core type, if any; null when there is no such built-in.
     * Built-in YAML is valid at build time; a parse error returns null rather than throwing (mirrors
     * the Rust {@code parse_spec(...).ok()}).
     */
    public static AdapterSpec builtin(String name) {
        if (!BUILTIN_NAMES.contains(name)) {
            return null;
        }
        String yaml = loadBuiltinResource(name);
        if (yaml == null) {
            return null;
        }
        try {
            return parseSpec(yaml);
        } catch (RuntimeException e) {
            return null;
        }
    }

    private static String loadBuiltinResource(String name) {
        String resource = "/adapters/" + name + ".yml";
        try (InputStream in = Adapters.class.getResourceAsStream(resource)) {
            if (in == null) {
                return null;
            }
            return new String(in.readAllBytes(), StandardCharsets.UTF_8);
        } catch (IOException e) {
            return null;
        }
    }

    /** Parses an {@link AdapterSpec} from a YAML string. */
    public static AdapterSpec parseSpec(String yaml) {
        LoaderOptions opts = new LoaderOptions();
        opts.setMaxAliasesForCollections(50);
        Yaml y = new Yaml(new SafeConstructor(opts));
        Object root;
        try (Reader r = new StringReader(yaml)) {
            root = y.load(r);
        } catch (Exception e) {
            throw new SystematicException("некорректный YAML адаптера: " + e.getMessage(), e);
        }
        if (root == null) {
            return new AdapterSpec();
        }
        if (!(root instanceof Map<?, ?> map)) {
            throw new SystematicException("некорректный YAML адаптера: корень должен быть отображением");
        }
        return fromMap(cast(map));
    }

    /**
     * Resolves an adapter by name: a file {@code adaptersDir/<name>.yml} overrides the built-in; else
     * the built-in; else an "unknown core" error. The only I/O is the attempt to read the file; a
     * missing directory/file simply falls back to the built-in.
     */
    public static AdapterSpec resolve(String name, Path adaptersDir) {
        // A user file overrides the built-in — but only for a safe name (no path traversal).
        if (isSafeName(name)) {
            Path path = adaptersDir.resolve(name + ".yml");
            try {
                String text = Files.readString(path, StandardCharsets.UTF_8);
                return parseSpec(text);
            } catch (NoSuchFileException | java.io.FileNotFoundException e) {
                // fall through to built-in
            } catch (IOException e) {
                throw new SystematicException("ошибка ввода-вывода при чтении " + path + ": " + e.getMessage(), e);
            }
        }
        AdapterSpec spec = builtin(name);
        if (spec == null) {
            throw new SystematicException(
                    "неизвестное ядро \"" + name + "\": нет встроенного адаптера и файла " + name + ".yml");
        }
        return spec;
    }

    /** PURE build of a launch plan: placeholder substitution and assembly of args/files. */
    public static LaunchPlan buildPlan(AdapterSpec spec, LaunchContext ctx) {
        List<Var> vars = placeholders(spec, ctx);

        List<String> jvmArgs = new ArrayList<>();
        for (String a : spec.getJvmArgs()) {
            jvmArgs.add(subst(a, vars));
        }
        List<String> programArgs = new ArrayList<>();
        for (String a : spec.getProgramArgs()) {
            programArgs.add(subst(a, vars));
        }

        List<String> prefix = new ArrayList<>();

        // GC: a short self-written G1 set (in the spirit of Aikar flags, not a copy), only if the core
        // asks for it and -XX:+UseG1GC is not already in jvm_args (the core/Memory Manager may supply
        // its own set — do not duplicate).
        if (spec.getGc().equalsIgnoreCase("g1") && jvmArgs.stream().noneMatch(a -> a.contains("UseG1GC"))) {
            prefix.addAll(g1Flags());
        }

        // Memory: add -Xms/-Xmx only when -Xmx is not already in jvm_args and the values are present.
        if (jvmArgs.stream().noneMatch(a -> a.startsWith("-Xmx"))) {
            if (ctx.xms() != null) {
                prefix.add("-Xms" + jvmSize(ctx.xms()));
            }
            if (ctx.xmx() != null) {
                prefix.add("-Xmx" + jvmSize(ctx.xmx()));
            }
        }

        List<String> args = new ArrayList<>(prefix);
        args.addAll(jvmArgs);
        args.addAll(programArgs);

        List<PreparedFile> files = new ArrayList<>();
        for (ConfigFileSpec cf : spec.getConfigFiles()) {
            files.add(prepareFile(cf, vars));
        }

        String readyMarker = spec.getReadyMarker() == null ? null : subst(spec.getReadyMarker(), vars);
        String stopCommand = spec.getStopCommand() == null ? null : subst(spec.getStopCommand(), vars);

        return new LaunchPlan(
                subst(spec.getProgram(), vars),
                args,
                launchEnv(ctx),
                readyMarker,
                stopCommand,
                spec.getStopTimeoutSeconds(),
                files);
    }

    /**
     * Writes/merges each {@link PreparedFile} into the server directory. The only I/O function of the
     * plan. For {@code *.properties} files it merges: existing (and unrelated) keys and comments are
     * kept, matching keys overwritten, new ones appended. Other files are written as-is.
     */
    public static void writeFiles(LaunchPlan plan, Path serverDir) {
        for (PreparedFile file : plan.files()) {
            Path full = safeJoin(serverDir, file.path());
            try {
                Path parent = full.getParent();
                if (parent != null) {
                    Files.createDirectories(parent);
                }
                if (isPropertiesPath(file.path())) {
                    String existing = "";
                    try {
                        existing = Files.readString(full, StandardCharsets.UTF_8);
                    } catch (IOException e) {
                        existing = "";
                    }
                    String merged = mergeProperties(existing, file.contents());
                    Files.writeString(full, merged, StandardCharsets.UTF_8);
                } else {
                    Files.writeString(full, file.contents(), StandardCharsets.UTF_8);
                }
            } catch (IOException e) {
                throw new SystematicException("не удалось записать " + full + ": " + e.getMessage(), e);
            }
        }
    }

    // --- YAML mapping --------------------------------------------------------------------------------

    @SuppressWarnings("unchecked")
    private static Map<String, Object> cast(Map<?, ?> m) {
        return (Map<String, Object>) m;
    }

    private static AdapterSpec fromMap(Map<String, Object> root) {
        AdapterSpec spec = new AdapterSpec();
        if (root.containsKey("name")) {
            spec.setName(str(root.get("name"), ""));
        }
        if (root.containsKey("family")) {
            spec.setFamily(str(root.get("family"), ""));
        }
        if (root.get("program") != null) {
            spec.setProgram(str(root.get("program"), "java"));
        }
        if (root.containsKey("jvm_args")) {
            spec.setJvmArgs(strList(root.get("jvm_args")));
        }
        if (root.get("gc") != null) {
            spec.setGc(str(root.get("gc"), "none"));
        }
        if (root.get("jar") != null) {
            spec.setJar(str(root.get("jar"), null));
        }
        if (root.containsKey("program_args")) {
            spec.setProgramArgs(strList(root.get("program_args")));
        }
        if (root.get("ready_marker") != null) {
            spec.setReadyMarker(str(root.get("ready_marker"), null));
        }
        if (root.get("stop_command") != null) {
            spec.setStopCommand(str(root.get("stop_command"), null));
        }
        if (root.get("stop_timeout_seconds") instanceof Number n) {
            spec.setStopTimeoutSeconds(n.longValue());
        }
        if (root.get("online_mode") instanceof Boolean b) {
            spec.setOnlineMode(b);
        }
        if (root.get("forwarding") != null) {
            spec.setForwarding(str(root.get("forwarding"), "none"));
        }
        if (root.get("accepts") != null) {
            spec.setAccepts(str(root.get("accepts"), null));
        }
        if (root.get("vanilla_compatible") instanceof Boolean b) {
            spec.setVanillaCompatible(b);
        }
        if (root.get("config_files") instanceof List<?> cfs) {
            List<ConfigFileSpec> out = new ArrayList<>();
            for (Object o : cfs) {
                if (o instanceof Map<?, ?> cm) {
                    out.add(configFileFromMap(cast(cm)));
                }
            }
            spec.setConfigFiles(out);
        }
        return spec;
    }

    private static ConfigFileSpec configFileFromMap(Map<String, Object> m) {
        ConfigFileSpec cf = new ConfigFileSpec();
        if (m.containsKey("path")) {
            cf.setPath(str(m.get("path"), ""));
        }
        if (m.get("format") != null) {
            cf.setFormat(str(m.get("format"), "properties"));
        }
        if (m.get("set") instanceof Map<?, ?> sm) {
            // TreeMap so render order is deterministic by key, like the Rust BTreeMap.
            Map<String, String> set = new TreeMap<>();
            for (Map.Entry<?, ?> e : sm.entrySet()) {
                set.put(String.valueOf(e.getKey()), str(e.getValue(), ""));
            }
            cf.setSet(set);
        }
        if (m.get("template") != null) {
            cf.setTemplate(str(m.get("template"), null));
        }
        return cf;
    }

    private static List<String> strList(Object v) {
        List<String> out = new ArrayList<>();
        if (v instanceof List<?> l) {
            for (Object o : l) {
                out.add(str(o, ""));
            }
        }
        return out;
    }

    private static String str(Object v, String dflt) {
        return (v == null) ? dflt : String.valueOf(v);
    }

    // --- internal (ports of the Rust helpers) --------------------------------------------------------

    /** One placeholder entry (key without braces, value). */
    private record Var(String key, String value) {
    }

    /** Builds the substitution table {@code (key-without-braces, value)}. */
    private static List<Var> placeholders(AdapterSpec spec, LaunchContext ctx) {
        List<Var> vars = new ArrayList<>();
        vars.add(new Var("jar", spec.getJar() == null ? "" : spec.getJar()));
        vars.add(new Var("min", ctx.xms() == null ? "" : jvmSize(ctx.xms())));
        vars.add(new Var("max", ctx.xmx() == null ? "" : jvmSize(ctx.xmx())));
        vars.add(new Var("min_mb", ctx.xms() == null ? "" : mb(ctx.xms())));
        vars.add(new Var("max_mb", ctx.xmx() == null ? "" : mb(ctx.xmx())));
        vars.add(new Var("port", Integer.toString(ctx.backendPort())));
        vars.add(new Var("secret", ctx.forwardingSecret()));
        vars.add(new Var("name", ctx.serverName()));
        vars.add(new Var("icp", ctx.icpEndpoint() == null ? "" : ctx.icpEndpoint()));
        vars.add(new Var("icp_token", ctx.icpToken() == null ? "" : ctx.icpToken()));
        vars.add(new Var("server_dir", ctx.serverDir().toString()));
        return vars;
    }

    /**
     * Substitutes {@code {key}} from the table. Longer keys are applied first so {@code {min}} does
     * not eat part of {@code {min_mb}}.
     */
    private static String subst(String input, List<Var> vars) {
        List<Var> ordered = new ArrayList<>(vars);
        ordered.sort(Comparator.comparingInt((Var v) -> v.key().length()).reversed());
        String out = input;
        for (Var v : ordered) {
            String pat = "{" + v.key() + "}";
            if (out.contains(pat)) {
                out = out.replace(pat, v.value());
            }
        }
        return out;
    }

    /** Environment variables with control-plane (ICP) coordinates and server identity. */
    private static Map<String, String> launchEnv(LaunchContext ctx) {
        Map<String, String> env = new LinkedHashMap<>();
        env.put("SYSTEMATIC_SERVER", ctx.serverName());
        env.put("SYSTEMATIC_BACKEND_PORT", Integer.toString(ctx.backendPort()));
        if (ctx.icpEndpoint() != null) {
            env.put("SYSTEMATIC_ICP_ENDPOINT", ctx.icpEndpoint());
        }
        if (ctx.icpToken() != null) {
            env.put("SYSTEMATIC_ICP_TOKEN", ctx.icpToken());
        }
        return env;
    }

    /** Prepares the contents of one config file. */
    private static PreparedFile prepareFile(ConfigFileSpec cf, List<Var> vars) {
        String contents;
        if (cf.getTemplate() != null) {
            contents = subst(cf.getTemplate(), vars);
        } else {
            contents = renderSet(cf.getFormat(), cf.getSet(), vars);
        }
        return new PreparedFile(subst(cf.getPath(), vars), contents);
    }

    /** Renders the {@code set} map by format. */
    private static String renderSet(String format, Map<String, String> set, List<Var> vars) {
        String sep = format.toLowerCase().equals("yaml") ? ": " : "=";
        StringBuilder out = new StringBuilder();
        for (Map.Entry<String, String> e : set.entrySet()) {
            out.append(e.getKey());
            out.append(sep);
            out.append(subst(e.getValue(), vars));
            out.append('\n');
        }
        return out.toString();
    }

    /**
     * Merges properties: keeps existing lines (comments and unrelated keys), overwrites matching keys,
     * appends new ones.
     */
    private static String mergeProperties(String existing, String incoming) {
        List<String[]> overrides = parseProperties(incoming);
        boolean[] applied = new boolean[overrides.size()];
        List<String> outLines = new ArrayList<>();

        for (String line : splitLines(existing)) {
            String key = propertyKey(line);
            if (key != null) {
                int idx = indexOfKey(overrides, key);
                if (idx >= 0) {
                    outLines.add(key + "=" + overrides.get(idx)[1]);
                    applied[idx] = true;
                    continue;
                }
            }
            outLines.add(line);
        }
        for (int idx = 0; idx < overrides.size(); idx++) {
            if (!applied[idx]) {
                outLines.add(overrides.get(idx)[0] + "=" + overrides.get(idx)[1]);
            }
        }

        return String.join("\n", outLines) + "\n";
    }

    private static int indexOfKey(List<String[]> pairs, String key) {
        for (int i = 0; i < pairs.size(); i++) {
            if (pairs.get(i)[0].equals(key)) {
                return i;
            }
        }
        return -1;
    }

    /** Parses properties text into an ordered list of pairs, skipping blank lines and comments. */
    private static List<String[]> parseProperties(String text) {
        List<String[]> pairs = new ArrayList<>();
        for (String line : splitLines(text)) {
            int eq = line.indexOf('=');
            if (eq >= 0) {
                String k = line.substring(0, eq).trim();
                if (k.isEmpty() || k.startsWith("#") || k.startsWith("!")) {
                    continue;
                }
                String v = line.substring(eq + 1).trim();
                pairs.add(new String[] {k, v});
            }
        }
        return pairs;
    }

    /** Returns the key of a {@code key=value} properties line, unless it is a comment/blank line. */
    private static String propertyKey(String line) {
        String trimmed = stripLeading(line);
        if (trimmed.isEmpty() || trimmed.startsWith("#") || trimmed.startsWith("!")) {
            return null;
        }
        int eq = line.indexOf('=');
        if (eq < 0) {
            return null;
        }
        return line.substring(0, eq).trim();
    }

    /** Splits into lines like Rust {@code str::lines} (no trailing empty element, handles \r\n). */
    private static List<String> splitLines(String text) {
        List<String> lines = new ArrayList<>();
        int start = 0;
        int n = text.length();
        for (int i = 0; i < n; i++) {
            char c = text.charAt(i);
            if (c == '\n') {
                int end = i;
                if (end > start && text.charAt(end - 1) == '\r') {
                    end--;
                }
                lines.add(text.substring(start, end));
                start = i + 1;
            }
        }
        if (start < n) {
            String last = text.substring(start);
            if (last.endsWith("\r")) {
                last = last.substring(0, last.length() - 1);
            }
            lines.add(last);
        }
        return lines;
    }

    private static String stripLeading(String s) {
        int i = 0;
        while (i < s.length() && Character.isWhitespace(s.charAt(i))) {
            i++;
        }
        return s.substring(i);
    }

    /** Safely joins the server directory with a relative file path (guards against path traversal). */
    private static Path safeJoin(Path serverDir, String rel) {
        Path p = Path.of(rel);
        if (p.isAbsolute()) {
            throw new SystematicException("абсолютный путь конфига запрещён: " + rel);
        }
        for (Path comp : p) {
            String name = comp.toString();
            if (name.equals("..")) {
                throw new SystematicException("небезопасный путь конфига (обход каталога): " + rel);
            }
        }
        return serverDir.resolve(p);
    }

    /** True when the path's file extension is {@code properties} (case-insensitive). */
    private static boolean isPropertiesPath(String path) {
        Path p = Path.of(path);
        Path fileName = p.getFileName();
        if (fileName == null) {
            return false;
        }
        String name = fileName.toString();
        int dot = name.lastIndexOf('.');
        if (dot < 0) {
            return false;
        }
        return name.substring(dot + 1).equalsIgnoreCase("properties");
    }

    /** Checks that a name is safe to use as a file name (no path traversal). */
    private static boolean isSafeName(String name) {
        if (name == null || name.isEmpty()) {
            return false;
        }
        for (int i = 0; i < name.length(); i++) {
            char c = name.charAt(i);
            boolean ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')
                    || (c >= '0' && c <= '9') || c == '-' || c == '_';
            if (!ok) {
                return false;
            }
        }
        return true;
    }

    /** Short self-written G1 set (in the spirit of Aikar flags, chosen, not copied). Kept compact. */
    private static List<String> g1Flags() {
        return List.of(
                "-XX:+UseG1GC",
                "-XX:+ParallelRefProcEnabled",
                "-XX:MaxGCPauseMillis=200",
                "-XX:+DisableExplicitGC");
    }

    /** Bytes to a JVM string ({@code "1G"}, {@code "1536M"}, {@code "512K"}, else bytes). Zero to "0". */
    private static String jvmSize(long bytes) {
        final long g = 1024L * 1024 * 1024;
        final long m = 1024L * 1024;
        final long k = 1024L;
        if (bytes == 0) {
            return "0";
        } else if (bytes % g == 0) {
            return (bytes / g) + "G";
        } else if (bytes % m == 0) {
            return (bytes / m) + "M";
        } else if (bytes % k == 0) {
            return (bytes / k) + "K";
        } else {
            return Long.toString(bytes);
        }
    }

    /** Bytes to a megabyte count (integer, rounding down). */
    private static String mb(long bytes) {
        return Long.toString(bytes / (1024 * 1024));
    }
}
