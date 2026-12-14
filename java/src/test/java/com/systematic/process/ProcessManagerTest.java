// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.process;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.systematic.api.ServerId;
import com.systematic.api.ServerState;
import com.systematic.api.SystematicException;

import java.nio.file.Path;
import java.time.Duration;
import java.util.List;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.Timeout;

/**
 * Real child-process supervision tests — these actually spawn OS processes, which is exactly the capability
 * the locked-panel "boot servers inside the slot" model depends on.
 */
class ProcessManagerTest {

    private static ServerId id(String s) {
        return ServerId.of(s);
    }

    private static Path tmp() {
        return Path.of(System.getProperty("java.io.tmpdir"));
    }

    // A shell "server": prints READY, reads stdin, exits 0 on "stop", exits 7 on "die".
    private static LaunchSpec shellServer() {
        return new LaunchSpec("sh", tmp())
                .args(List.of("-c",
                        "echo READY; while IFS= read -r l; do "
                                + "if [ \"$l\" = stop ]; then exit 0; fi; "
                                + "if [ \"$l\" = die ]; then exit 7; fi; "
                                + "done"))
                .readyMarker("READY")
                .stopCommand("stop")
                .stopTimeout(Duration.ofSeconds(3));
    }

    @Test
    @Timeout(20)
    void startsRunsAndStopsCleanly() {
        ProcessHandle h = Supervisor.spawn(id("lobby"), shellServer(), RestartPolicy.never());
        assertEquals(ServerState.RUNNING, h.waitUntil(ServerState.RUNNING, Duration.ofSeconds(5)));
        assertNotNull(h.pid());
        assertTrue(h.recentLogs().contains("READY"));
        h.stop();
        assertEquals(ServerState.STOPPED, h.status());
        assertNull(h.pid());
    }

    @Test
    @Timeout(20)
    void unexpectedExitWithoutRestartIsCrashed() {
        ProcessHandle h = Supervisor.spawn(id("x"), shellServer(), RestartPolicy.never());
        h.waitUntil(ServerState.RUNNING, Duration.ofSeconds(5));
        h.sendLine("die");
        assertEquals(ServerState.CRASHED, h.waitUntil(ServerState.CRASHED, Duration.ofSeconds(5)));
    }

    @Test
    @Timeout(20)
    void alwaysCrashingReachesFailedAfterRetries() {
        LaunchSpec spec = new LaunchSpec("sh", tmp()).args(List.of("-c", "exit 1"));
        RestartPolicy policy = new RestartPolicy(true, 2,
                Duration.ofMillis(20), Duration.ofMillis(40), Duration.ofHours(1));
        ProcessHandle h = Supervisor.spawn(id("loop"), spec, policy);
        assertEquals(ServerState.FAILED, h.waitUntil(ServerState.FAILED, Duration.ofSeconds(5)));
    }

    @Test
    @Timeout(20)
    void noMarkerMeansRunningImmediatelyAndManagerTracks() {
        LaunchSpec spec = new LaunchSpec("sh", tmp())
                .args(List.of("-c", "while IFS= read -r l; do [ \"$l\" = stop ] && exit 0; done"))
                .stopCommand("stop");
        ProcessManager mgr = new ProcessManager();
        mgr.start(id("a"), spec, RestartPolicy.never());
        ProcessHandle h = mgr.handle(id("a"));
        assertEquals(ServerState.RUNNING, h.waitUntil(ServerState.RUNNING, Duration.ofSeconds(5)));
        assertEquals(1, mgr.liveCount());
        assertThrows(SystematicException.class,
                () -> mgr.start(id("a"), new LaunchSpec("sh", tmp()), RestartPolicy.never()));
        mgr.stopAll();
        assertEquals(ServerState.STOPPED, h.status());
    }
}
