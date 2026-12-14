// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.gateway;

/**
 * Gateway configuration. {@code compressionThreshold} null means compression disabled. Full online-mode
 * authentication (encryption + Mojang sessionserver) is NOT implemented: when {@code onlineMode} is true the
 * gateway warns once and continues in offline-mode rather than faking authentication.
 */
public record GatewayConfig(String motd, int maxPlayers, boolean onlineMode, Integer compressionThreshold) {

    public static GatewayConfig defaults() {
        return new GatewayConfig("Systematic", 100, false, null);
    }
}
