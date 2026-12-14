// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.config;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.systematic.api.SystematicException;
import org.junit.jupiter.api.Test;

class ConfigTest {

    @Test
    void parsesSizes() {
        assertEquals(2L * 1024 * 1024 * 1024, Sizes.parseSize("2G"));
        assertEquals(512L * 1024 * 1024, Sizes.parseSize("512M"));
        assertEquals(1024L, Sizes.parseSize("1K"));
        assertEquals(1024L, Sizes.parseSize("1024"));
        assertEquals(2L * 1024 * 1024 * 1024, Sizes.parseSize("2GB"));
    }

    @Test
    void formatsSizes() {
        assertEquals("2G", Sizes.formatSize(2L * 1024 * 1024 * 1024));
        assertEquals("512M", Sizes.formatSize(512L * 1024 * 1024));
    }

    @Test
    void rejectsBadSize() {
        assertThrows(SystematicException.class, () -> Sizes.parseSize("2X"));
        assertThrows(SystematicException.class, () -> Sizes.parseSize("abc"));
    }

    @Test
    void parsesDefaultConfig() {
        Config cfg = Config.parse(Config.defaultYaml());
        assertEquals(25565, cfg.network().port());
        assertTrue(cfg.network().onlineMode());
        assertEquals(1000, cfg.network().defaultVirtualPort());
        assertTrue(cfg.scheduler().reservedCpus().contains(0));
        assertEquals(SchedulerMode.AUTO, cfg.scheduler().mode());
        assertEquals("tcp", cfg.transport().preferred());
        assertTrue(cfg.servers().containsKey("lobby"));
        Config.ServerConfig lobby = cfg.servers().get("lobby");
        assertEquals("paper", lobby.core());
        assertEquals(1000, lobby.virtualPort().value());
        assertFalse(lobby.autoStart());
        assertEquals("1.21.4", lobby.mcVersion());
        assertEquals(1L * 1024 * 1024 * 1024, lobby.memory().minBytes());
        assertEquals(2L * 1024 * 1024 * 1024, lobby.memory().maxBytes());
        assertNull(lobby.launch());
    }

    @Test
    void parsesFullConfigWithCpuAndLaunch() {
        String yaml = String.join("\n",
                "network: { port: 25565 }",
                "servers:",
                "  lobby:",
                "    core: paper",
                "    virtual-port: 1000",
                "    auto-start: true",
                "    cpu: { mode: static, affinity: [2, 3] }",
                "    memory: { min: 1G, max: 2G }",
                "    launch:",
                "      program: java",
                "      args: [\"-jar\", \"server.jar\", \"nogui\"]",
                "      ready-marker: \"Done (\"",
                "      stop-command: stop",
                "      restart: { enabled: true, max-retries: 3 }");
        Config cfg = Config.parse(yaml);
        Config.ServerConfig lobby = cfg.servers().get("lobby");
        assertEquals(SchedulerMode.STATIC, lobby.cpu().mode());
        assertEquals(java.util.List.of(2, 3), lobby.cpu().affinity());
        assertEquals("java", lobby.launch().program());
        assertEquals(java.util.List.of("-jar", "server.jar", "nogui"), lobby.launch().args());
        assertEquals("Done (", lobby.launch().readyMarker());
        assertEquals(3, lobby.launch().restart().maxRetries());
    }

    @Test
    void rejectsDuplicateVirtualPorts() {
        String yaml = String.join("\n",
                "servers:",
                "  a: { core: paper, virtual-port: 1000 }",
                "  b: { core: paper, virtual-port: 1000 }");
        assertThrows(SystematicException.class, () -> Config.parse(yaml));
    }

    @Test
    void rejectsMinOverMax() {
        String yaml = String.join("\n",
                "servers:",
                "  a: { core: paper, virtual-port: 1000, memory: { min: 4G, max: 2G } }");
        assertThrows(SystematicException.class, () -> Config.parse(yaml));
    }
}
