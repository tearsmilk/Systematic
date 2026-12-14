// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.adapters;

/**
 * A file prepared for writing: its path relative to the server directory and the final contents
 * after placeholder substitution. Mirrors the Rust {@code PreparedFile}.
 */
public record PreparedFile(String path, String contents) {
}
