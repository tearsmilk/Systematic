// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.gateway;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * A cloneable view of the shared active-session registry (uuid -> name). Clones share the same backing map,
 * so the kernel's "list players" console command reads the gateway's live sessions through {@link #list}.
 */
public final class SessionsHandle {
    private final Map<String, String> byUuid;

    public SessionsHandle() {
        this(new ConcurrentHashMap<>());
    }

    private SessionsHandle(Map<String, String> shared) {
        this.byUuid = shared;
    }

    /** A handle onto the same shared registry. */
    public SessionsHandle view() {
        return new SessionsHandle(byUuid);
    }

    /** Registers a player (key = uuid string, value = name). A repeated uuid is overwritten. */
    public void add(String name, String uuid) {
        byUuid.put(uuid, name);
    }

    /** Unregisters a player by uuid string. */
    public void remove(String uuid) {
        byUuid.remove(uuid);
    }

    /** Active sessions as {@code (name, uuid)} pairs (order not guaranteed). */
    public List<String[]> list() {
        List<String[]> out = new ArrayList<>();
        for (Map.Entry<String, String> e : byUuid.entrySet()) {
            out.add(new String[]{e.getValue(), e.getKey()});
        }
        return out;
    }

    /** Number of active sessions. */
    public int count() {
        return byUuid.size();
    }
}
