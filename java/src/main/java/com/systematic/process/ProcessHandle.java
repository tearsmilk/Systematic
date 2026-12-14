// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.process;

import com.systematic.api.ServerState;

import java.time.Duration;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.List;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * A handle to one supervised process. Callers talk to the supervisor actor over a command queue, so there
 * is no shared mutable process state to race on. State transitions are observable via {@link #waitUntil}.
 */
public final class ProcessHandle {
    /** One instruction to the supervisor: a console line, or a graceful stop (with an ack latch). */
    record Cmd(boolean stop, String line, CountDownLatch ack) {
        static Cmd line(String l) {
            return new Cmd(false, l, null);
        }

        static Cmd stop(CountDownLatch ack) {
            return new Cmd(true, null, ack);
        }
    }

    private final BlockingQueue<Cmd> commands = new ArrayBlockingQueue<>(64);
    private final Deque<String> ring = new ArrayDeque<>();
    private final int logHistory;
    private final String readyMarker;
    private ServerState state = ServerState.STARTING;
    private volatile Long pid;

    ProcessHandle(int logHistory, String readyMarker) {
        this.logHistory = Math.max(1, logHistory);
        this.readyMarker = readyMarker;
    }

    // ---- public API ----

    /** The current lifecycle state. */
    public synchronized ServerState status() {
        return state;
    }

    /** The child PID if a process is currently running, else {@code null}. */
    public Long pid() {
        return pid;
    }

    /** Sends a line to the child's stdin (a console command). Best-effort; ignored if the supervisor is gone. */
    public void sendLine(String line) {
        commands.offer(Cmd.line(line));
    }

    /** Requests a graceful stop and waits (bounded) for the process to be down. */
    public void stop() {
        CountDownLatch ack = new CountDownLatch(1);
        if (!commands.offer(Cmd.stop(ack))) {
            return; // queue full/gone — treat as already stopping
        }
        try {
            ack.await(2, TimeUnit.MINUTES);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }

    /** The most recent output lines (up to the configured history). */
    public synchronized List<String> recentLogs() {
        return new ArrayList<>(ring);
    }

    /**
     * Waits until the process reaches {@code want} (or any later terminal state: a failure or Stopped),
     * bounded by {@code timeout}. Returns the state observed.
     */
    public synchronized ServerState waitUntil(ServerState want, Duration timeout) {
        long deadline = System.nanoTime() + timeout.toNanos();
        while (true) {
            if (state == want || state.isFailure() || state == ServerState.STOPPED) {
                return state;
            }
            long remaining = deadline - System.nanoTime();
            if (remaining <= 0) {
                return state;
            }
            try {
                wait(Math.max(1, remaining / 1_000_000), (int) (remaining % 1_000_000));
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                return state;
            }
        }
    }

    // ---- package-private: used by the Supervisor actor ----

    synchronized void setState(ServerState s) {
        this.state = s;
        notifyAll();
    }

    void setPid(Long pid) {
        this.pid = pid;
    }

    Cmd pollCommand(long millis) {
        try {
            return commands.poll(millis, TimeUnit.MILLISECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return null;
        }
    }

    String readyMarkerOrNull() {
        return readyMarker;
    }

    /** Records one output line into the ring and flips Starting->Running when the marker appears. */
    void recordLine(String line) {
        synchronized (this) {
            if (ring.size() == logHistory) {
                ring.pollFirst();
            }
            ring.addLast(line);
        }
        if (readyMarker != null && line.contains(readyMarker) && status() == ServerState.STARTING) {
            setState(ServerState.RUNNING);
        }
    }
}
