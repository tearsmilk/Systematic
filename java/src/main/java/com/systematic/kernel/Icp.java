// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.kernel;

import com.systematic.api.VirtualPort;
import com.systematic.ipc.IcpCodec;
import com.systematic.ipc.IcpMessage;
import com.systematic.transport.Conn;
import com.systematic.transport.Listener;
import com.systematic.vnet.VirtualNetwork;

import java.io.IOException;

/**
 * The ICP server: Systematic's side of the Internal Core Protocol. Accepts adapter connections on the
 * internal transport (Unix socket or loopback TCP), authenticates each by its per-server token, and keeps the
 * {@link VirtualNetwork} registry live (connected, heartbeat, console). Control plane only — game packets and
 * transfer/session messages are accepted and plumbed, acted on in later stages.
 *
 * <p>The {@code vnet} is not thread-safe; every access here synchronizes on the shared {@code vnet} monitor,
 * the same one the kernel uses.
 */
public final class Icp {
    private Icp() {
    }

    /** Accept loop: one virtual thread per connection. Runs until the listener is closed. */
    public static void serve(Listener listener, VirtualNetwork vnet, long startNanos) {
        while (true) {
            Conn conn;
            try {
                conn = listener.accept();
            } catch (IOException e) {
                break; // listener closed — Systematic shutdown
            }
            Thread.ofVirtual().name("systematic-icp").start(() -> handle(conn, vnet, startNanos));
        }
    }

    private static long nowMs(long startNanos) {
        return (System.nanoTime() - startNanos) / 1_000_000L;
    }

    private static void handle(Conn conn, VirtualNetwork vnet, long startNanos) {
        String serverName = null;
        try (conn) {
            while (true) {
                IcpMessage msg;
                try {
                    msg = IcpCodec.readMessage(conn.in(), IcpCodec.MAX_MESSAGE_SIZE);
                } catch (IOException e) {
                    break;
                }
                if (msg instanceof IcpMessage.Hello hello) {
                    write(conn, new IcpMessage.Hello(IcpCodec.PROTOCOL_VERSION));
                    if (hello.protocol() != IcpCodec.PROTOCOL_VERSION) {
                        write(conn, new IcpMessage.Error(1, "несовместимая версия ICP: " + hello.protocol()
                                + " (ожидается " + IcpCodec.PROTOCOL_VERSION + ")"));
                        break;
                    }
                } else if (msg instanceof IcpMessage.Register reg) {
                    boolean authed;
                    synchronized (vnet) {
                        authed = vnet.authenticate(reg.server(), reg.token());
                    }
                    if (!authed) {
                        write(conn, new IcpMessage.RegisterNack("неверный токен или имя сервера"));
                        break;
                    }
                    Integer vp;
                    synchronized (vnet) {
                        vnet.onConnected(reg.server(), reg.pid(), nowMs(startNanos));
                        vnet.onHeartbeat(reg.server(), nowMs(startNanos));
                        if (reg.coreKind() != null || reg.mcVersion() != null) {
                            vnet.setCoreInfo(reg.server(), reg.coreKind(), reg.mcVersion());
                        }
                        VirtualPort p = vnet.virtualPortOf(reg.server());
                        vp = (p == null) ? null : p.value();
                    }
                    if (vp != null) {
                        serverName = reg.server();
                        write(conn, new IcpMessage.RegisterAck(vp, reg.token()));
                    } else {
                        write(conn, new IcpMessage.RegisterNack("виртуальный порт не назначен"));
                        break;
                    }
                } else if (msg instanceof IcpMessage.Heartbeat hb) {
                    if (serverName != null) {
                        synchronized (vnet) {
                            vnet.onHeartbeat(serverName, nowMs(startNanos));
                        }
                    }
                    write(conn, new IcpMessage.HeartbeatAck(hb.seq()));
                } else if (msg instanceof IcpMessage.ConsoleOutput co) {
                    if (serverName != null) {
                        System.getLogger("systematic.icp").log(System.Logger.Level.INFO,
                                serverName + ": " + co.line());
                    }
                } else if (msg instanceof IcpMessage.Shutdown) {
                    break;
                }
                // Metrics, Command/CommandAck, PlayerSession*, TransferRequest, GamePacket: plumbed, no-op here.
            }
        } catch (IOException ignored) {
            // conn.close() failed on teardown — ignore
        } finally {
            if (serverName != null) {
                synchronized (vnet) {
                    vnet.onDisconnected(serverName);
                }
            }
        }
    }

    private static void write(Conn conn, IcpMessage msg) {
        try {
            IcpCodec.writeMessage(conn.out(), msg);
        } catch (IOException ignored) {
            // peer gone — the read side will end the loop
        }
    }
}
