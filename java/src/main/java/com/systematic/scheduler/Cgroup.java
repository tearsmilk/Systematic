// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.scheduler;

import com.systematic.api.SystematicException;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.TreeSet;

/**
 * Optional cgroup v2 limits (CPU set + memory ceiling) for child processes. cgroup v2 needs a mounted,
 * delegated hierarchy and the privilege to write it; on an unprivileged container (or a locked panel slot)
 * {@link #available()} returns {@code false} and the kernel falls back to {@code taskset} with no hard
 * ceiling — a soft degradation, never a failure. Only detection and {@link #sanitizeScopeName} are pure/tested.
 */
public final class Cgroup {
    /** The cgroup v2 mount Systematic writes under. */
    static final String CGROUP_ROOT = "/sys/fs/cgroup";

    private Cgroup() {
    }

    /** Detects a usable cgroup v2 mount ({@code cgroup.controllers} at the unified root). */
    public static boolean available() {
        try {
            return Files.isRegularFile(Path.of(CGROUP_ROOT, "cgroup.controllers"));
        } catch (Exception e) {
            return false;
        }
    }

    /** Creates (or opens) a leaf cgroup named for a server, e.g. {@code systematic-lobby.scope}. */
    public static Scope createScope(String name) {
        Path dir = Path.of(CGROUP_ROOT, sanitizeScopeName(name));
        try {
            Files.createDirectories(dir);
        } catch (Exception e) {
            throw new SystematicException("не удалось создать cgroup " + dir + ": " + e.getMessage(), e);
        }
        return new Scope(dir);
    }

    /**
     * Turns a server id into a safe cgroup leaf name: {@code systematic-<id>.scope}, any char outside
     * {@code [A-Za-z0-9_-]} replaced by {@code _}. PURE.
     */
    public static String sanitizeScopeName(String name) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < name.length(); i++) {
            char c = name.charAt(i);
            boolean ok = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z')
                    || (c >= '0' && c <= '9') || c == '-' || c == '_';
            sb.append(ok ? c : '_');
        }
        return "systematic-" + sb + ".scope";
    }

    /** A single leaf cgroup that limits one child process. */
    public static final class Scope {
        private final Path dir;

        Scope(Path dir) {
            this.dir = dir;
        }

        /** Restricts the cgroup to {@code cpus} by writing {@code cpuset.cpus}. */
        public void setCpus(TreeSet<Integer> cpus) {
            write("cpuset.cpus", Affinity.cpuList(cpus));
        }

        /** Sets the memory ceiling ({@code memory.max}) in bytes. */
        public void setMemoryMax(long bytes) {
            write("memory.max", Long.toString(bytes));
        }

        /** Moves a process into the cgroup by writing its PID to {@code cgroup.procs}. */
        public void addPid(long pid) {
            write("cgroup.procs", Long.toString(pid));
        }

        /** Removes the leaf cgroup directory (must be empty of processes first). */
        public void remove() {
            try {
                Files.delete(dir);
            } catch (Exception e) {
                throw new SystematicException("не удалось удалить cgroup " + dir + ": " + e.getMessage(), e);
            }
        }

        private void write(String file, String value) {
            Path path = dir.resolve(file);
            try {
                Files.writeString(path, value);
            } catch (Exception e) {
                throw new SystematicException("не удалось записать " + path + " в cgroup: " + e.getMessage(), e);
            }
        }
    }
}
