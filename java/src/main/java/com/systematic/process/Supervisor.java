// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.process;

import com.systematic.api.ServerId;
import com.systematic.api.ServerState;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.TimeUnit;

/**
 * The supervisor actor for one child process. Owns the OS process; callers interact only through the
 * {@link ProcessHandle}'s command queue. Runs on a virtual thread: launch → stream output into the handle's
 * ring (flipping Starting→Running on the readiness marker) → forward console lines → graceful stop (console
 * command then forced kill) → on unexpected exit, restart with capped exponential backoff up to the limit.
 */
final class Supervisor {
    private final ServerId id;
    private final LaunchSpec spec;
    private final RestartPolicy policy;
    private final ProcessHandle handle;

    private Supervisor(ServerId id, LaunchSpec spec, RestartPolicy policy, ProcessHandle handle) {
        this.id = id;
        this.spec = spec;
        this.policy = policy;
        this.handle = handle;
    }

    /** Spawns a supervised process and returns its handle. The child starts immediately. */
    static ProcessHandle spawn(ServerId id, LaunchSpec spec, RestartPolicy policy) {
        ProcessHandle handle = new ProcessHandle(spec.logHistoryValue(), spec.readyMarkerOrNull());
        Supervisor sup = new Supervisor(id, spec, policy, handle);
        Thread.ofVirtual().name("systematic-sup-" + id).start(sup::run);
        return handle;
    }

    private void run() {
        int attempt = 0;
        while (true) {
            handle.setState(ServerState.STARTING);
            Process process;
            try {
                process = launch();
            } catch (IOException e) {
                handle.setState(ServerState.FAILED);
                return;
            }
            handle.setPid(process.pid());

            attachReader(process);
            if (spec.readyMarkerOrNull() == null) {
                handle.setState(ServerState.RUNNING);
            }

            long started = System.nanoTime();
            OutputStream stdin = process.getOutputStream();

            // Running loop: react to commands, detect exit.
            boolean unexpectedExit = false;
            while (true) {
                ProcessHandle.Cmd cmd = handle.pollCommand(100);
                if (cmd != null) {
                    if (cmd.stop()) {
                        handle.setState(ServerState.STOPPING);
                        gracefulStop(process, stdin);
                        handle.setPid(null);
                        handle.setState(ServerState.STOPPED);
                        cmd.ack().countDown();
                        return;
                    } else {
                        writeLine(stdin, cmd.line());
                    }
                }
                if (!process.isAlive()) {
                    unexpectedExit = true;
                    break;
                }
            }

            handle.setPid(null);
            if (!unexpectedExit) {
                return;
            }

            // Unexpected exit: crash handling + restart policy.
            long elapsedMs = (System.nanoTime() - started) / 1_000_000L;
            if (elapsedMs >= policy.stableAfter().toMillis()) {
                attempt = 0; // ran long enough to count as stable
            }
            if (!policy.enabled() || attempt >= policy.maxRetries()) {
                handle.setState(policy.enabled() ? ServerState.FAILED : ServerState.CRASHED);
                return;
            }

            handle.setState(ServerState.STARTING); // restarting, not a terminal crash
            long backoffMs = backoffMillis(attempt);
            attempt++;

            // Wait the backoff, but let a Stop during the wait cancel the restart.
            long end = System.currentTimeMillis() + backoffMs;
            boolean cancelled = false;
            while (true) {
                long left = end - System.currentTimeMillis();
                if (left <= 0) {
                    break;
                }
                ProcessHandle.Cmd cmd = handle.pollCommand(left);
                if (cmd != null && cmd.stop()) {
                    handle.setState(ServerState.STOPPED);
                    cmd.ack().countDown();
                    cancelled = true;
                    break;
                }
                // ignore console input while waiting to restart
            }
            if (cancelled) {
                return;
            }
        }
    }

    private Process launch() throws IOException {
        java.util.List<String> command = new java.util.ArrayList<>();
        command.add(spec.program());
        command.addAll(spec.argsList());
        ProcessBuilder pb = new ProcessBuilder(command)
                .directory(spec.workDir().toFile())
                .redirectErrorStream(true); // merge stderr into stdout for one reader
        pb.environment().putAll(spec.envMap());
        return pb.start();
    }

    private void attachReader(Process process) {
        Thread.ofVirtual().name("systematic-out-" + id).start(() -> {
            try (BufferedReader r = new BufferedReader(
                    new InputStreamReader(process.getInputStream(), StandardCharsets.UTF_8))) {
                String line;
                while ((line = r.readLine()) != null) {
                    handle.recordLine(line);
                }
            } catch (IOException ignored) {
                // stream closed on process exit
            }
        });
    }

    private void writeLine(OutputStream stdin, String line) {
        try {
            stdin.write(line.getBytes(StandardCharsets.UTF_8));
            stdin.write('\n');
            stdin.flush();
        } catch (IOException ignored) {
            // child stdin closed (likely exiting) — drop the line
        }
    }

    private void gracefulStop(Process process, OutputStream stdin) {
        String stopCommand = spec.stopCommandOrNull();
        if (stopCommand != null) {
            writeLine(stdin, stopCommand);
            try {
                if (process.waitFor(spec.stopTimeoutValue().toMillis(), TimeUnit.MILLISECONDS)) {
                    return;
                }
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
        }
        process.destroyForcibly();
        try {
            process.waitFor();
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }

    private long backoffMillis(int attempt) {
        int shift = Math.min(attempt, 30);
        long factor = 1L << shift;
        long initial = policy.backoffInitial().toMillis();
        long d = (factor != 0 && initial > Long.MAX_VALUE / factor) ? Long.MAX_VALUE : initial * factor;
        return Math.min(d, policy.backoffMax().toMillis());
    }
}
