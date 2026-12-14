// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.process;

import com.systematic.api.ServerId;
import com.systematic.api.ServerState;
import com.systematic.api.SystematicException;

import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Keeps one supervised process per microserver. The public face of the process manager (stage 2 of the Rust
 * edition): start/stop, send console lines, query state and recent logs, and stop everything on shutdown.
 */
public final class ProcessManager {
    private final Map<ServerId, ProcessHandle> handles = new ConcurrentHashMap<>();

    public ProcessManager() {
    }

    /** Starts {@code id} from {@code spec}/{@code policy}. Throws if it is already live. */
    public void start(ServerId id, LaunchSpec spec, RestartPolicy policy) {
        ProcessHandle existing = handles.get(id);
        if (existing != null && existing.status().isLive()) {
            throw new SystematicException(id + " уже запущен");
        }
        handles.put(id, Supervisor.spawn(id, spec, policy));
    }

    public ProcessHandle handle(ServerId id) {
        return handles.get(id);
    }

    /** Live state of {@code id}, or {@code STOPPED} when unknown. */
    public ServerState state(ServerId id) {
        ProcessHandle h = handles.get(id);
        return (h == null) ? ServerState.STOPPED : h.status();
    }

    /** Live state of {@code id} only if the manager has ever started it, else {@code null}. */
    public ServerState stateIfKnown(ServerId id) {
        ProcessHandle h = handles.get(id);
        return (h == null) ? null : h.status();
    }

    /** Recent output lines of {@code id}, or {@code null} if unknown. */
    public List<String> recentLogs(ServerId id) {
        ProcessHandle h = handles.get(id);
        return (h == null) ? null : h.recentLogs();
    }

    public void stop(ServerId id) {
        ProcessHandle h = handles.get(id);
        if (h != null) {
            h.stop();
        }
    }

    public void sendLine(ServerId id, String line) {
        ProcessHandle h = handles.get(id);
        if (h == null) {
            throw new SystematicException("неизвестный сервер: " + id);
        }
        h.sendLine(line);
    }

    /** Stops every live process (used on Systematic shutdown). */
    public void stopAll() {
        for (ProcessHandle h : handles.values()) {
            if (h.status().isLive()) {
                h.stop();
            }
        }
    }

    public int liveCount() {
        int n = 0;
        for (ProcessHandle h : handles.values()) {
            if (h.status().isLive()) {
                n++;
            }
        }
        return n;
    }
}
