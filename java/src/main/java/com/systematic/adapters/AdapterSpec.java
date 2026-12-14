// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.adapters;

import java.util.ArrayList;
import java.util.List;

/**
 * Describes one game core (adapter). Mirrors the Rust {@code AdapterSpec}, including its defaults:
 * {@code program="java"}, {@code gc="none"}, {@code forwarding="none"}, {@code stopTimeoutSeconds=30},
 * and everything else empty/false/null.
 *
 * <p>A mutable class (rather than a record) so partial YAML can be mapped field by field and so tests
 * can build a spec by setting only the fields they care about.
 */
public final class AdapterSpec {
    private String name = "";
    private String family = "";
    private String program = "java";
    private List<String> jvmArgs = new ArrayList<>();
    private String gc = "none";
    private String jar = null;
    private List<String> programArgs = new ArrayList<>();
    private String readyMarker = null;
    private String stopCommand = null;
    private long stopTimeoutSeconds = 30;
    private boolean onlineMode = false;
    private String forwarding = "none";
    private List<ConfigFileSpec> configFiles = new ArrayList<>();
    private String accepts = null;
    private boolean vanillaCompatible = false;

    public AdapterSpec() {
    }

    public String getName() {
        return name;
    }

    public void setName(String name) {
        this.name = name;
    }

    public String getFamily() {
        return family;
    }

    public void setFamily(String family) {
        this.family = family;
    }

    public String getProgram() {
        return program;
    }

    public void setProgram(String program) {
        this.program = program;
    }

    public List<String> getJvmArgs() {
        return jvmArgs;
    }

    public void setJvmArgs(List<String> jvmArgs) {
        this.jvmArgs = jvmArgs;
    }

    public String getGc() {
        return gc;
    }

    public void setGc(String gc) {
        this.gc = gc;
    }

    public String getJar() {
        return jar;
    }

    public void setJar(String jar) {
        this.jar = jar;
    }

    public List<String> getProgramArgs() {
        return programArgs;
    }

    public void setProgramArgs(List<String> programArgs) {
        this.programArgs = programArgs;
    }

    public String getReadyMarker() {
        return readyMarker;
    }

    public void setReadyMarker(String readyMarker) {
        this.readyMarker = readyMarker;
    }

    public String getStopCommand() {
        return stopCommand;
    }

    public void setStopCommand(String stopCommand) {
        this.stopCommand = stopCommand;
    }

    public long getStopTimeoutSeconds() {
        return stopTimeoutSeconds;
    }

    public void setStopTimeoutSeconds(long stopTimeoutSeconds) {
        this.stopTimeoutSeconds = stopTimeoutSeconds;
    }

    public boolean isOnlineMode() {
        return onlineMode;
    }

    public void setOnlineMode(boolean onlineMode) {
        this.onlineMode = onlineMode;
    }

    public String getForwarding() {
        return forwarding;
    }

    public void setForwarding(String forwarding) {
        this.forwarding = forwarding;
    }

    public List<ConfigFileSpec> getConfigFiles() {
        return configFiles;
    }

    public void setConfigFiles(List<ConfigFileSpec> configFiles) {
        this.configFiles = configFiles;
    }

    public String getAccepts() {
        return accepts;
    }

    public void setAccepts(String accepts) {
        this.accepts = accepts;
    }

    public boolean isVanillaCompatible() {
        return vanillaCompatible;
    }

    public void setVanillaCompatible(boolean vanillaCompatible) {
        this.vanillaCompatible = vanillaCompatible;
    }
}
