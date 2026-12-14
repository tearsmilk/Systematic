// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.transport;

import java.io.Closeable;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.StandardProtocolFamily;
import java.net.UnixDomainSocketAddress;
import java.nio.channels.Channels;
import java.nio.channels.ServerSocketChannel;
import java.nio.channels.SocketChannel;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.attribute.PosixFilePermissions;

/**
 * A bound control-plane server socket (Unix Domain Socket or loopback TCP). On {@link #close()} a Unix
 * listener removes its socket file (best-effort). Port {@code 0} binds an ephemeral TCP port, readable back
 * via {@link #endpoint()}.
 */
public final class Listener implements Closeable {
    private final ServerSocket tcp;            // non-null for TCP
    private final ServerSocketChannel unix;    // non-null for UDS
    private final Endpoint endpoint;

    private Listener(ServerSocket tcp, ServerSocketChannel unix, Endpoint endpoint) {
        this.tcp = tcp;
        this.unix = unix;
        this.endpoint = endpoint;
    }

    public static Listener bind(Endpoint ep) throws IOException {
        if (ep instanceof Endpoint.Tcp tcpEp) {
            InetSocketAddress addr = Endpoint.forceLoopback(tcpEp.addr());
            ServerSocket ss = new ServerSocket();
            ss.setReuseAddress(true);
            ss.bind(addr);
            InetSocketAddress local = (InetSocketAddress) ss.getLocalSocketAddress();
            return new Listener(ss, null, new Endpoint.Tcp(local));
        }
        Endpoint.Unix unixEp = (Endpoint.Unix) ep;
        Path path = unixEp.path();
        // Remove a stale socket file so re-bind after an unclean exit succeeds.
        try {
            Files.deleteIfExists(path);
        } catch (IOException ignored) {
            // best effort
        }
        ServerSocketChannel ch = ServerSocketChannel.open(StandardProtocolFamily.UNIX);
        ch.bind(UnixDomainSocketAddress.of(path));
        // Best-effort: restrict the socket to the owner (0700).
        try {
            Files.setPosixFilePermissions(path, PosixFilePermissions.fromString("rwx------"));
        } catch (Exception ignored) {
            // not fatal
        }
        return new Listener(null, ch, new Endpoint.Unix(path));
    }

    /** Accepts the next incoming connection. */
    public Conn accept() throws IOException {
        if (tcp != null) {
            Socket s = tcp.accept();
            return new Conn(s.getInputStream(), s.getOutputStream(), s);
        }
        SocketChannel sc = unix.accept();
        return new Conn(Channels.newInputStream(sc), Channels.newOutputStream(sc), sc);
    }

    /** The endpoint actually bound (for TCP, the resolved loopback address and real port). */
    public Endpoint endpoint() {
        return endpoint;
    }

    @Override
    public void close() throws IOException {
        if (tcp != null) {
            tcp.close();
        }
        if (unix != null) {
            unix.close();
            if (endpoint instanceof Endpoint.Unix u) {
                try {
                    Files.deleteIfExists(u.path());
                } catch (IOException ignored) {
                    // best effort
                }
            }
        }
    }
}
