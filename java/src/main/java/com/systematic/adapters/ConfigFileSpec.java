// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.adapters;

import java.util.Map;
import java.util.TreeMap;

/**
 * Describes one config file to prepare on launch. Mirrors the Rust {@code ConfigFileSpec}.
 *
 * <p>{@code set} is kept in a sorted map (like the Rust {@code BTreeMap}) so rendering is
 * deterministic by key. {@code template}, when present, is used instead of {@code set}.
 */
public final class ConfigFileSpec {
    private String path = "";
    private String format = "properties";
    private Map<String, String> set = new TreeMap<>();
    private String template = null;

    public ConfigFileSpec() {
    }

    public String getPath() {
        return path;
    }

    public void setPath(String path) {
        this.path = path;
    }

    public String getFormat() {
        return format;
    }

    public void setFormat(String format) {
        this.format = format;
    }

    public Map<String, String> getSet() {
        return set;
    }

    public void setSet(Map<String, String> set) {
        this.set = set;
    }

    public String getTemplate() {
        return template;
    }

    public void setTemplate(String template) {
        this.template = template;
    }
}
