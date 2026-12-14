// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.config;

import com.systematic.api.SystematicException;

/** CPU scheduling strategy for a microserver (or the global default). */
public enum SchedulerMode {
    STATIC,
    DYNAMIC,
    EXCLUSIVE,
    SHARED,
    AUTO;

    public static SchedulerMode parse(String raw) {
        if (raw == null) {
            return AUTO;
        }
        return switch (raw.trim().toLowerCase()) {
            case "static" -> STATIC;
            case "dynamic" -> DYNAMIC;
            case "exclusive" -> EXCLUSIVE;
            case "shared" -> SHARED;
            case "auto", "" -> AUTO;
            default -> throw new SystematicException("неизвестный режим планировщика: '" + raw + "'");
        };
    }
}
