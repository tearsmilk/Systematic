// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.process;

import java.nio.file.Path;
import java.time.Duration;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * How to launch, recognise-ready, and stop one child process. A fluent builder mirroring the Rust
 * {@code LaunchSpec}: program + args + working dir + env, an optional readiness marker, an optional stop
 * command, and a stop timeout before force-kill.
 */
public final class LaunchSpec {
    private final String program;
    private final Path workDir;
    private List<String> args = new ArrayList<>();
    private Map<String, String> env = new LinkedHashMap<>();
    private String readyMarker;                 // null => ready as soon as started
    private String stopCommand = "stop";        // null => go straight to a kill
    private Duration stopTimeout = Duration.ofSeconds(30);
    private int logHistory = 200;

    public LaunchSpec(String program, Path workDir) {
        this.program = program;
        this.workDir = workDir;
    }

    public LaunchSpec args(List<String> args) {
        this.args = new ArrayList<>(args);
        return this;
    }

    public LaunchSpec env(Map<String, String> env) {
        this.env = new LinkedHashMap<>(env);
        return this;
    }

    public LaunchSpec readyMarker(String marker) {
        this.readyMarker = marker;
        return this;
    }

    public LaunchSpec stopCommand(String command) {
        this.stopCommand = command;
        return this;
    }

    public LaunchSpec stopTimeout(Duration d) {
        this.stopTimeout = d;
        return this;
    }

    public LaunchSpec logHistory(int n) {
        this.logHistory = n;
        return this;
    }

    public String program() {
        return program;
    }

    public Path workDir() {
        return workDir;
    }

    public List<String> argsList() {
        return args;
    }

    public Map<String, String> envMap() {
        return env;
    }

    public String readyMarkerOrNull() {
        return readyMarker;
    }

    public String stopCommandOrNull() {
        return stopCommand;
    }

    public Duration stopTimeoutValue() {
        return stopTimeout;
    }

    public int logHistoryValue() {
        return Math.max(1, logHistory);
    }
}
