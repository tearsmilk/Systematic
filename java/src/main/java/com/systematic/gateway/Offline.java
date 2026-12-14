// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.gateway;

import java.nio.charset.StandardCharsets;
import java.util.UUID;

/**
 * Offline-mode player UUID: the same name-based (version-3, MD5 of {@code OfflinePlayer:<name>}) UUID the
 * vanilla server uses, provided directly by the JDK ({@link UUID#nameUUIDFromBytes}). MD5 here is only for
 * deterministic name→UUID mapping in offline-mode, never for security.
 */
public final class Offline {
    private Offline() {
    }

    public static UUID offlineUuid(String name) {
        return UUID.nameUUIDFromBytes(("OfflinePlayer:" + name).getBytes(StandardCharsets.UTF_8));
    }
}
