// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.adapters;

import java.nio.file.Path;

/**
 * Launch context for a concrete microserver, the source of placeholder substitutions. Mirrors the
 * Rust {@code LaunchContext}. {@code xms}/{@code xmx} are heap sizes in bytes (null when unset);
 * {@code icpEndpoint}/{@code icpToken} are nullable.
 */
public record LaunchContext(
        String serverName,
        Path serverDir,
        Long xms,
        Long xmx,
        int backendPort,
        String forwardingSecret,
        String icpEndpoint,
        String icpToken) {
}
