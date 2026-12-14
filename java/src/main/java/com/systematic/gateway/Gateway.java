// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.gateway;

import com.systematic.transfer.ServerDirectory;

import java.io.IOException;
import java.net.ServerSocket;
import java.net.Socket;

/**
 * The Minecraft gateway: the single public TCP entry point. A vanilla 1.20.4 client (protocol 765)
 * connects; the gateway answers the server-list ping (Status), logs the player in (offline-mode) and holds
 * them in its own limbo (an empty world where the player is frozen) with a welcome. Transfer commands are
 * resolved by an injected {@link ServerDirectory} (the kernel's view of the virtual network).
 */
public final class Gateway {
    private final GatewayConfig cfg;
    private final SessionsHandle sessions = new SessionsHandle();
    private final ServerDirectory directory;

    public Gateway(GatewayConfig cfg) {
        this(cfg, new NoDirectory());
    }

    public Gateway(GatewayConfig cfg, ServerDirectory directory) {
        this.cfg = cfg;
        this.directory = directory;
    }

    /** Creates a gateway whose transfer commands are resolved by {@code directory}. */
    public static Gateway withDirectory(GatewayConfig cfg, ServerDirectory directory) {
        return new Gateway(cfg, directory);
    }

    /** A cloneable handle onto the shared session registry (for the kernel/console). */
    public SessionsHandle sessions() {
        return sessions.view();
    }

    /**
     * Accept loop: one virtual thread per connection, until the listener is closed. Blocking — the caller
     * (kernel) runs it on its own thread.
     */
    public void serve(ServerSocket listener) {
        while (true) {
            Socket sock;
            try {
                sock = listener.accept();
            } catch (IOException e) {
                break; // listener closed — stop accepting
            }
            SessionsHandle view = sessions.view();
            Thread.ofVirtual().name("systematic-conn").start(() -> {
                try (Socket s = sock) {
                    Connection.handle(s, cfg, view, directory);
                } catch (Exception ignored) {
                    // connection ended (disconnect / malformed input) — already isolated per connection
                }
            });
        }
    }
}
