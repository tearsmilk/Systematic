// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.console;

import java.util.List;

/** The result of running one command line: the lines to print plus an optional follow-up {@link Action}. */
public record Response(List<String> lines, Action action) {

    static Response lines(List<String> lines) {
        return new Response(lines, Action.none());
    }

    static Response line(String s) {
        return new Response(List.of(s), Action.none());
    }

    Response with(Action action) {
        return new Response(lines, action);
    }
}
