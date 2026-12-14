// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.transfer;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.DataInputStream;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.util.concurrent.atomic.AtomicReference;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.Timeout;

class TransfersTest {

    // --- parseCommand ---

    @Test
    void parseServerForms() {
        assertEquals(new TransferTarget.Name("prison"), Transfers.parseCommand("/server prison"));
        assertEquals(new TransferTarget.Name("lobby"), Transfers.parseCommand("server lobby"));
        assertEquals(new TransferTarget.Name("Prison"), Transfers.parseCommand("/SeRvEr Prison"));
        assertEquals(new TransferTarget.Name("prison"), Transfers.parseCommand("   /server    prison   extra  "));
        assertNull(Transfers.parseCommand("/server"));
        assertNull(Transfers.parseCommand("server   "));
    }

    @Test
    void parseVpForms() {
        assertEquals(new TransferTarget.VirtualPort(1001), Transfers.parseCommand("/vp connect 1001"));
        assertEquals(new TransferTarget.VirtualPort(1001), Transfers.parseCommand("/vp 1001"));
        assertEquals(new TransferTarget.VirtualPort(1001), Transfers.parseCommand("VP CONNECT 1001"));
        assertEquals(new TransferTarget.VirtualPort(1001), Transfers.parseCommand("/vp connect 1001 please"));
        assertEquals(new TransferTarget.VirtualPort(0), Transfers.parseCommand("/vp 0"));
        assertEquals(new TransferTarget.VirtualPort(65535), Transfers.parseCommand("/vp 65535"));
    }

    @Test
    void parseRejectsJunk() {
        assertNull(Transfers.parseCommand("/vp 65536"));
        assertNull(Transfers.parseCommand("/vp 999999"));
        assertNull(Transfers.parseCommand("/vp abc"));
        assertNull(Transfers.parseCommand("/vp connect abc"));
        assertNull(Transfers.parseCommand("/vp connect"));
        assertNull(Transfers.parseCommand("/vp"));
        assertNull(Transfers.parseCommand(""));
        assertNull(Transfers.parseCommand("   "));
        assertNull(Transfers.parseCommand("/menu"));
        assertNull(Transfers.parseCommand("hello world"));
        assertNull(Transfers.parseCommand("/vpconnect 1001"));
        assertNull(Transfers.parseCommand("/serverprison"));
    }

    // --- decide ---

    private static TargetFacts okFacts() {
        return new TargetFacts(true, "prison", 1001, true, true, false);
    }

    private static final TransferTarget TARGET = new TransferTarget.Name("prison");

    @Test
    void decideBranches() {
        assertEquals(new TransferDecision.Reject("Сервер не найден"),
                Transfers.decide(TARGET, new TargetFacts(false, "prison", 1001, true, true, false)));
        assertEquals(new TransferDecision.Reject("Вы уже на этом сервере"),
                Transfers.decide(TARGET, new TargetFacts(true, "prison", 1001, true, true, true)));
        assertEquals(new TransferDecision.Reject("Ваша версия клиента не поддерживается этим сервером"),
                Transfers.decide(TARGET, new TargetFacts(true, "prison", 1001, true, false, false)));
        assertEquals(new TransferDecision.Reject("Сервер сейчас недоступен — остаётесь в лимбо"),
                Transfers.decide(TARGET, new TargetFacts(true, "prison", 1001, false, true, false)));
        assertEquals(new TransferDecision.Proceed("prison", 1001), Transfers.decide(TARGET, okFacts()));
    }

    @Test
    void decideInternalErrorOnMissingResolution() {
        assertFalse(Transfers.decide(TARGET, new TargetFacts(true, "prison", null, true, true, false)).isProceed());
        assertFalse(Transfers.decide(TARGET, new TargetFacts(true, null, 1001, true, true, false)).isProceed());
    }

    @Test
    void decideNotFoundWinsOverEverything() {
        assertEquals(new TransferDecision.Reject("Сервер не найден"),
                Transfers.decide(TARGET, new TargetFacts(false, null, null, false, false, true)));
    }

    @Test
    void serverDirectoryDelegates() {
        ServerDirectory dir = (target, proto) -> {
            TargetFacts facts;
            if (target instanceof TransferTarget.Name n && n.name().equals("prison")) {
                facts = new TargetFacts(true, "prison", 1001, true, proto == 765, false);
            } else {
                facts = new TargetFacts(false, null, null, false, false, false);
            }
            return Transfers.decide(target, facts);
        };
        assertEquals(new TransferDecision.Proceed("prison", 1001),
                dir.resolve(new TransferTarget.Name("prison"), 765));
        assertEquals(new TransferDecision.Reject("Ваша версия клиента не поддерживается этим сервером"),
                dir.resolve(new TransferTarget.Name("prison"), 764));
        assertEquals(new TransferDecision.Reject("Сервер не найден"),
                dir.resolve(new TransferTarget.Name("ghost"), 765));
    }

    // --- pump ---

    private static Socket[] socketPair() throws Exception {
        try (ServerSocket server = new ServerSocket()) {
            server.bind(new InetSocketAddress("127.0.0.1", 0));
            int port = server.getLocalPort();
            Socket client = new Socket();
            client.connect(new InetSocketAddress("127.0.0.1", port));
            Socket accepted = server.accept();
            return new Socket[]{client, accepted};
        }
    }

    @Test
    @Timeout(15)
    void pumpRelaysBothDirectionsAndCountsBytes() throws Exception {
        Socket[] front = socketPair();  // front[0]=client, front[1]=gateway client-facing
        Socket[] back = socketPair();   // back[0]=gateway backend-facing, back[1]=backend
        Socket client = front[0];
        Socket gwFront = front[1];
        Socket gwBack = back[0];
        Socket backend = back[1];

        AtomicReference<long[]> counts = new AtomicReference<>();
        Thread pumpThread = Thread.ofVirtual().start(() -> {
            try {
                counts.set(Transfers.pump(gwFront.getInputStream(), gwFront.getOutputStream(),
                        gwBack.getInputStream(), gwBack.getOutputStream()));
            } catch (Exception e) {
                counts.set(new long[]{-1, -1});
            }
        });

        client.getOutputStream().write("hello".getBytes());
        client.getOutputStream().flush();
        byte[] got = new byte[5];
        new DataInputStream(backend.getInputStream()).readFully(got);
        assertArrayEquals("hello".getBytes(), got);

        backend.getOutputStream().write("hi there".getBytes());
        backend.getOutputStream().flush();
        byte[] got2 = new byte[8];
        new DataInputStream(client.getInputStream()).readFully(got2);
        assertArrayEquals("hi there".getBytes(), got2);

        client.close();
        backend.close();
        pumpThread.join(5000);
        long[] c = counts.get();
        assertTrue(c[0] >= 5, "a->b counted " + c[0]);
        assertTrue(c[1] >= 8, "b->a counted " + c[1]);
    }
}
