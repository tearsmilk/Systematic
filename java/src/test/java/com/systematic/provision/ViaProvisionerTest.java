// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.provision;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

class ViaProvisionerTest {

    @Test
    void supportsBukkitFamilyOnly() {
        for (String c : new String[]{"paper", "leaf", "purpur", "spigot", "bukkit", "folia", "LEAF"}) {
            assertTrue(ViaProvisioner.supportsBukkitPlugins(c), c);
        }
        for (String c : new String[]{"fabric", "forge", "neoforge", "vanilla", null, ""}) {
            assertFalse(ViaProvisioner.supportsBukkitPlugins(c), String.valueOf(c));
        }
    }

    @Test
    void parsesPrimaryFileFromModrinthJson() {
        // Trimmed shape of GET /v2/project/viaversion/version?loaders=["paper"]&limit=1
        String json = """
                [
                  {
                    "version_number": "5.13.1",
                    "loaders": ["folia", "paper", "velocity"],
                    "game_versions": ["1.21.1", "26.4"],
                    "files": [
                      {"primary": false, "filename": "sources.jar", "url": "https://cdn.modrinth.com/x/sources.jar"},
                      {"primary": true, "filename": "ViaVersion-5.13.1.jar", "url": "https://cdn.modrinth.com/x/ViaVersion-5.13.1.jar"}
                    ]
                  }
                ]
                """;
        String[] file = ViaProvisioner.parseLatestFile(json);
        assertEquals("ViaVersion-5.13.1.jar", file[0]);
        assertEquals("https://cdn.modrinth.com/x/ViaVersion-5.13.1.jar", file[1]);
    }

    @Test
    void fallsBackToFirstFileWhenNoPrimary() {
        String json = """
                [ { "files": [ {"filename": "a.jar", "url": "https://cdn.modrinth.com/a.jar"} ] } ]
                """;
        String[] file = ViaProvisioner.parseLatestFile(json);
        assertEquals("a.jar", file[0]);
    }

    @Test
    void emptyOrNoFilesIsNull() {
        assertNull(ViaProvisioner.parseLatestFile("[]"));
        assertNull(ViaProvisioner.parseLatestFile("[ { \"files\": [] } ]"));
    }
}
