// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.adapters;

import com.systematic.api.SystematicException;

import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

/** Mirrors the Rust {@code systematic-adapters} unit tests. */
class AdaptersTest {

    private static final long GB = 1024L * 1024 * 1024;

    private static LaunchContext ctx() {
        return new LaunchContext(
                "lobby",
                Path.of("/srv/lobby"),
                GB,
                2 * GB,
                30001,
                "s3cr3t",
                "/run/systematic/icp.sock",
                "tok-123");
    }

    @Test
    void builtinNamesCoversAllTwelve() {
        List<String> names = Adapters.builtinNames();
        assertEquals(12, names.size());
        for (String expected : new String[] {
                "vanilla", "bukkit", "spigot", "paper", "purpur", "leaf",
                "folia", "fabric", "forge", "neoforge", "archlight", "custom"}) {
            assertTrue(names.contains(expected), "нет встроенного ядра " + expected);
        }
    }

    @Test
    void everyBuiltinParsesAndIsNonEmpty() {
        for (String name : Adapters.builtinNames()) {
            AdapterSpec spec = Adapters.builtin(name);
            assertNotNull(spec, "не разобрался builtin " + name);
            assertEquals(name, spec.getName(), "имя в YAML должно совпадать с ключом");
            assertFalse(spec.getProgram().isEmpty(), name + ": пустая программа");
            assertFalse(spec.getFamily().isEmpty(), name + ": пустое семейство");
            assertFalse(spec.getProgramArgs().isEmpty(), name + ": пустые program_args");
        }
    }

    @Test
    void buildPlanSubstitutesJarPortAndMemory() {
        AdapterSpec spec = Adapters.builtin("paper");
        LaunchPlan plan = Adapters.buildPlan(spec, ctx());
        // jar substituted into program_args.
        assertTrue(plan.args().stream().anyMatch(a -> a.equals("server.jar")));
        assertTrue(plan.args().stream().noneMatch(a -> a.contains("{jar}")));
        // -Xms/-Xmx added (they were not in jvm_args).
        assertTrue(plan.args().stream().anyMatch(a -> a.equals("-Xms1G")));
        assertTrue(plan.args().stream().anyMatch(a -> a.equals("-Xmx2G")));
        // g1 profile added UseG1GC exactly once.
        assertEquals(1, plan.args().stream().filter(a -> a.contains("UseG1GC")).count());
        // port substituted into server.properties.
        PreparedFile sp = plan.files().stream()
                .filter(f -> f.path().equals("server.properties"))
                .findFirst().orElseThrow(() -> new AssertionError("нет server.properties"));
        assertTrue(sp.contents().contains("server-port=30001"));
    }

    @Test
    void buildPlanPrependsXmxOnlyWhenMissing() {
        AdapterSpec spec = new AdapterSpec();
        spec.setName("x");
        spec.setJvmArgs(new ArrayList<>(List.of("-Xmx4G")));
        spec.setGc("none");
        spec.setJar("server.jar");
        spec.setProgramArgs(new ArrayList<>(List.of("-jar", "{jar}")));
        LaunchPlan plan = Adapters.buildPlan(spec, ctx());
        assertEquals(1, plan.args().stream().filter(a -> a.startsWith("-Xmx")).count());
        assertTrue(plan.args().stream().anyMatch(a -> a.equals("-Xmx4G")));
        assertTrue(plan.args().stream().noneMatch(a -> a.equals("-Xmx2G")));
        // -Xms also not added, since the user already set -Xmx.
        assertTrue(plan.args().stream().noneMatch(a -> a.startsWith("-Xms")));
    }

    @Test
    void buildPlanG1NotDuplicatedWhenPresent() {
        AdapterSpec spec = new AdapterSpec();
        spec.setName("x");
        spec.setJvmArgs(new ArrayList<>(List.of("-XX:+UseG1GC")));
        spec.setGc("g1");
        spec.setProgramArgs(new ArrayList<>(List.of("nogui")));
        LaunchPlan plan = Adapters.buildPlan(spec, ctx());
        assertEquals(1, plan.args().stream().filter(a -> a.contains("UseG1GC")).count());
    }

    @Test
    void paperPlanWritesServerPropertiesPreparedFile() {
        AdapterSpec spec = Adapters.builtin("paper");
        LaunchPlan plan = Adapters.buildPlan(spec, ctx());
        PreparedFile sp = plan.files().stream()
                .filter(f -> f.path().equals("server.properties"))
                .findFirst().orElseThrow();
        assertTrue(sp.contents().contains("server-port=30001"));
        assertTrue(sp.contents().contains("online-mode=false"));
        // velocity secret substituted into paper-global.yml.
        PreparedFile pg = plan.files().stream()
                .filter(f -> f.path().equals("config/paper-global.yml"))
                .findFirst().orElseThrow(() -> new AssertionError("нет paper-global.yml"));
        assertTrue(pg.contents().contains("secret: \"s3cr3t\""));
    }

    @Test
    void secretAndNameSubstitution() {
        AdapterSpec spec = new AdapterSpec();
        spec.setName("x");
        spec.setProgramArgs(new ArrayList<>(List.of("{name}", "{secret}")));
        LaunchPlan plan = Adapters.buildPlan(spec, ctx());
        assertTrue(plan.args().stream().anyMatch(a -> a.equals("lobby")));
        assertTrue(plan.args().stream().anyMatch(a -> a.equals("s3cr3t")));
    }

    @Test
    void minMbSubstitutionNotBrokenByMin() {
        AdapterSpec spec = new AdapterSpec();
        spec.setName("x");
        spec.setJvmArgs(new ArrayList<>(List.of("{min}", "{min_mb}", "{max_mb}")));
        spec.setGc("none");
        spec.setProgramArgs(new ArrayList<>());
        LaunchPlan plan = Adapters.buildPlan(spec, ctx());
        assertTrue(plan.args().stream().anyMatch(a -> a.equals("1G")));
        assertTrue(plan.args().stream().anyMatch(a -> a.equals("1024")));
        assertTrue(plan.args().stream().anyMatch(a -> a.equals("2048")));
    }

    @Test
    void resolvePrefersFileOverBuiltin(@TempDir Path dir) throws Exception {
        Path path = dir.resolve("paper.yml");
        Files.writeString(path,
                "name: paper\nfamily: bukkit\nprogram: java17\nprogram_args: [\"-jar\", \"{jar}\"]\n",
                StandardCharsets.UTF_8);
        AdapterSpec spec = Adapters.resolve("paper", dir);
        assertEquals("java17", spec.getProgram(), "файл должен перекрыть встроенный");
    }

    @Test
    void resolveFallsBackToBuiltinWhenNoFile(@TempDir Path dir) {
        Path missing = dir.resolve("nonexistent-dir-xyz");
        AdapterSpec spec = Adapters.resolve("paper", missing);
        assertEquals("paper", spec.getName());
        assertEquals("java", spec.getProgram());
    }

    @Test
    void resolveErrorsOnUnknownCore(@TempDir Path dir) {
        assertThrows(SystematicException.class, () -> Adapters.resolve("no-such-core-zzz", dir));
    }

    @Test
    void writeFilesMergesWithoutDroppingUnrelatedKeys(@TempDir Path dir) throws Exception {
        Path props = dir.resolve("server.properties");
        Files.writeString(props,
                "# заголовок\nmotd=Привет\nserver-port=25565\nview-distance=10\n",
                StandardCharsets.UTF_8);

        LaunchPlan plan = new LaunchPlan(
                "java", List.of(), java.util.Map.of(), null, null, 30,
                List.of(new PreparedFile("server.properties", "server-port=30001\nonline-mode=false\n")));
        Adapters.writeFiles(plan, dir);

        String result = Files.readString(props, StandardCharsets.UTF_8);
        // Unrelated keys and the comment kept.
        assertTrue(result.contains("# заголовок"));
        assertTrue(result.contains("motd=Привет"));
        assertTrue(result.contains("view-distance=10"));
        // Matching key overwritten.
        assertTrue(result.contains("server-port=30001"));
        assertFalse(result.contains("server-port=25565"));
        // New key appended.
        assertTrue(result.contains("online-mode=false"));
    }

    @Test
    void writeFilesWritesYamlInSubdir(@TempDir Path dir) throws Exception {
        LaunchPlan plan = new LaunchPlan(
                "java", List.of(), java.util.Map.of(), null, null, 30,
                List.of(new PreparedFile("config/paper-global.yml",
                        "proxies:\n  velocity:\n    enabled: true\n")));
        Adapters.writeFiles(plan, dir);
        String written = Files.readString(dir.resolve("config/paper-global.yml"), StandardCharsets.UTF_8);
        assertTrue(written.contains("enabled: true"));
    }

    @Test
    void writeFilesRejectsPathTraversal(@TempDir Path dir) {
        LaunchPlan plan = new LaunchPlan(
                "java", List.of(), java.util.Map.of(), null, null, 30,
                List.of(new PreparedFile("../evil.properties", "x=1\n")));
        assertThrows(SystematicException.class, () -> Adapters.writeFiles(plan, dir));
    }

    @Test
    void partialUserYamlParsesWithDefaults() {
        AdapterSpec spec = Adapters.parseSpec("name: myfork\nfamily: bukkit\n");
        assertEquals("myfork", spec.getName());
        assertEquals("java", spec.getProgram()); // default
        assertEquals("none", spec.getGc()); // default
        assertEquals("none", spec.getForwarding()); // default
        assertEquals(30, spec.getStopTimeoutSeconds()); // default
        assertFalse(spec.isOnlineMode());
        assertTrue(spec.getProgramArgs().isEmpty());
        assertNull(spec.getJar());
    }

    @Test
    void configFileSpecDefaults() {
        AdapterSpec spec = Adapters.parseSpec(
                "name: x\nconfig_files:\n  - path: server.properties\n    format: properties\n"
                        + "    set:\n      a: \"1\"\n");
        assertEquals(1, spec.getConfigFiles().size());
        ConfigFileSpec cf = spec.getConfigFiles().get(0);
        assertEquals("server.properties", cf.getPath());
        assertEquals("properties", cf.getFormat());
        assertNull(cf.getTemplate());
        assertEquals("1", cf.getSet().get("a"));
    }

    @Test
    void forgeJarIsNullAndUsesArgsFile() {
        AdapterSpec spec = Adapters.builtin("forge");
        assertNull(spec.getJar());
        assertTrue(spec.getProgramArgs().stream().anyMatch(a -> a.startsWith("@libraries")));
    }

    @Test
    void builtinReturnsNullForUnknown() {
        assertNull(Adapters.builtin("no-such-core-zzz"));
    }
}
