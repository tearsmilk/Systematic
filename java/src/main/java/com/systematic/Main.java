// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic;

/**
 * Entry point for {@code java -jar systematic.jar}. The real bootstrap (config load, ICP, gateway,
 * console loop) is wired in a later stage; this placeholder keeps the shaded jar runnable meanwhile.
 */
public final class Main {
    private Main() {
    }

    public static void main(String[] args) {
        System.out.println("Systematic (Java edition) — bootstrap not yet wired");
    }
}
