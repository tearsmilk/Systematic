// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.api;

/** Lifecycle state of a single microserver, mirroring the Rust edition's {@code ServerState}. */
public enum ServerState {
    CREATED("создан"),
    INSTALLING("устанавливается"),
    STARTING("запускается"),
    RUNNING("работает"),
    STOPPING("останавливается"),
    STOPPED("остановлен"),
    CRASHED("упал"),
    FAILED("ошибка");

    private final String label;

    ServerState(String label) {
        this.label = label;
    }

    /** Human-readable Russian label for the console. */
    public String label() {
        return label;
    }

    /** True when the backend process is (or should be) alive and serving. */
    public boolean isLive() {
        return this == STARTING || this == RUNNING;
    }

    /** True for terminal failure states that need operator attention. */
    public boolean isFailure() {
        return this == CRASHED || this == FAILED;
    }
}
