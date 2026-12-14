// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import com.systematic.api.SystematicException;

import java.util.ArrayList;
import java.util.List;
import java.util.StringJoiner;
import java.util.TreeSet;

/**
 * Applies a CPU set to a process via {@code taskset(1)} (the JVM has no portable affinity API). The
 * list-formatting helpers are pure; {@link #tasksetAvailable} and {@link #applyToPid} are thin probes that
 * degrade softly — {@code applyToPid} throws {@link SystematicException} the caller logs and continues.
 *
 * <p>On a locked panel slot taskset/cpuset are usually unavailable (no privilege); that is expected and the
 * kernel treats a failure here as non-fatal, leaving the Linux scheduler to balance.
 */
public final class Affinity {
    private Affinity() {
    }

    /** Whether {@code taskset} is runnable here. Soft-fails to {@code false}. */
    public static boolean tasksetAvailable() {
        try {
            Process p = new ProcessBuilder("taskset", "--version")
                    .redirectErrorStream(true).start();
            boolean done = p.waitFor(5, java.util.concurrent.TimeUnit.SECONDS);
            if (!done) {
                p.destroyForcibly();
                return false;
            }
            return p.exitValue() == 0;
        } catch (Exception e) {
            return false;
        }
    }

    /** Formats a CPU set as a taskset/cpuset list, e.g. {@code "2,3,4"}. Empty set -> {@code ""}. PURE. */
    public static String cpuList(TreeSet<Integer> cpus) {
        StringJoiner j = new StringJoiner(",");
        for (int c : cpus) {
            j.add(Integer.toString(c));
        }
        return j.toString();
    }

    /** Launch prefix pinning a program to {@code cpus}, e.g. {@code [taskset, -c, 2,3]}; empty -> empty. PURE. */
    public static List<String> launchPrefix(TreeSet<Integer> cpus) {
        if (cpus.isEmpty()) {
            return new ArrayList<>();
        }
        List<String> out = new ArrayList<>();
        out.add("taskset");
        out.add("-c");
        out.add(cpuList(cpus));
        return out;
    }

    /**
     * Repins a running process and its threads ({@code -a}) to {@code cpus}. Empty set is a no-op. On any
     * failure throws {@link SystematicException} (Russian message) so the caller degrades rather than aborts.
     * util-linux form: {@code taskset -a -c -p <list> <pid>}.
     */
    public static void applyToPid(long pid, TreeSet<Integer> cpus) {
        if (cpus.isEmpty()) {
            return;
        }
        String list = cpuList(cpus);
        try {
            Process p = new ProcessBuilder("taskset", "-a", "-c", "-p", list, Long.toString(pid))
                    .redirectErrorStream(true).start();
            boolean done = p.waitFor(5, java.util.concurrent.TimeUnit.SECONDS);
            if (!done) {
                p.destroyForcibly();
                throw new SystematicException("taskset завис при закреплении PID " + pid);
            }
            if (p.exitValue() != 0) {
                String out = new String(p.getInputStream().readAllBytes()).trim();
                throw new SystematicException(
                        "taskset не смог закрепить PID " + pid + " за CPU [" + list + "]: " + out);
            }
        } catch (SystematicException e) {
            throw e;
        } catch (Exception e) {
            throw new SystematicException("не удалось запустить taskset для PID " + pid + ": " + e.getMessage(), e);
        }
    }
}
