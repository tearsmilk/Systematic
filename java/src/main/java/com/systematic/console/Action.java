// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.console;

/**
 * A follow-up the caller (bootstrap) performs after printing a command's response. {@code a}/{@code b}
 * carry arguments (server id, console line) for the relevant kinds.
 */
public record Action(Kind kind, String a, String b) {

    public enum Kind {
        NONE, STOP, RELOAD, START_SERVER, STOP_SERVER, RESTART_SERVER, SEND_CONSOLE, SHOW_CONSOLE
    }

    public static Action none() {
        return new Action(Kind.NONE, null, null);
    }

    public static Action stop() {
        return new Action(Kind.STOP, null, null);
    }

    public static Action reload() {
        return new Action(Kind.RELOAD, null, null);
    }

    public static Action startServer(String id) {
        return new Action(Kind.START_SERVER, id, null);
    }

    public static Action stopServer(String id) {
        return new Action(Kind.STOP_SERVER, id, null);
    }

    public static Action restartServer(String id) {
        return new Action(Kind.RESTART_SERVER, id, null);
    }

    public static Action sendConsole(String id, String line) {
        return new Action(Kind.SEND_CONSOLE, id, line);
    }

    public static Action showConsole(String id) {
        return new Action(Kind.SHOW_CONSOLE, id, null);
    }
}
