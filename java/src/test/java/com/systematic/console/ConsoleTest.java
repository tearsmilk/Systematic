// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.console;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.systematic.config.Config;
import com.systematic.kernel.Kernel;
import org.junit.jupiter.api.Test;

class ConsoleTest {

    private static Kernel kernel() {
        Config cfg = Config.parse(String.join("\n",
                "network: { port: 25565 }",
                "servers:",
                "  lobby:  { core: paper, virtual-port: 1000, auto-start: true, mc-version: \"1.21.4\" }",
                "  prison: { core: paper, virtual-port: 1001 }"));
        return new Kernel(cfg);
    }

    @Test
    void helpListsEveryCommand() {
        Response r = Console.execute(kernel(), "help");
        for (String name : new String[]{"help", "status", "stop", "reload", "server", "cpu", "memory",
                "vp", "player", "network"}) {
            assertTrue(r.lines().stream().anyMatch(l -> l.contains(name)), "help missing " + name);
        }
    }

    @Test
    void stopAndReloadSignalActions() {
        assertEquals(Action.Kind.STOP, Console.execute(kernel(), "stop").action().kind());
        assertEquals(Action.Kind.RELOAD, Console.execute(kernel(), "reload").action().kind());
    }

    @Test
    void serverInfoAndUnknown() {
        Kernel k = kernel();
        assertTrue(Console.execute(k, "server info lobby").lines().stream().anyMatch(l -> l.contains("1.21.4")));
        assertTrue(Console.execute(k, "server info ghost").lines().get(0).contains("Ошибка"));
    }

    @Test
    void vpListSortedAndLookup() {
        Kernel k = kernel();
        assertTrue(Console.execute(k, "vp list").lines().stream().anyMatch(l -> l.contains("VP1000 -> lobby")));
        assertTrue(Console.execute(k, "vp info 1001").lines().get(0).contains("prison"));
        assertTrue(Console.execute(k, "vp info 9999").lines().get(0).contains("не зарегистрирован"));
    }

    @Test
    void playerTransferResolvesDecision() {
        Kernel k = kernel();
        assertTrue(Console.execute(k, "player transfer ghost").lines().get(0).contains("отказ"));
        String known = Console.execute(k, "player transfer lobby").lines().get(0);
        assertTrue(known.contains("отказ") || known.contains("переход"), "got: " + known);
    }

    @Test
    void serverProcessCommandsReturnActions() {
        Kernel k = kernel();
        assertEquals(Action.startServer("lobby"), Console.execute(k, "server start lobby").action());
        assertEquals(Action.stopServer("lobby"), Console.execute(k, "server stop lobby").action());
        assertEquals(Action.restartServer("lobby"), Console.execute(k, "server restart lobby").action());
        assertEquals(Action.sendConsole("lobby", "say hi"), Console.execute(k, "server send lobby say hi").action());
        assertEquals(Action.showConsole("lobby"), Console.execute(k, "server console lobby").action());
        assertEquals(Action.Kind.NONE, Console.execute(k, "server start").action().kind());
    }

    @Test
    void unknownAndEmpty() {
        assertTrue(Console.execute(kernel(), "frobnicate").lines().get(0).contains("Неизвестная"));
        assertTrue(Console.execute(kernel(), "").lines().isEmpty());
    }
}
