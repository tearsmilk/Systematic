// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.transport;

import java.io.Closeable;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.net.StandardProtocolFamily;
import java.net.UnixDomainSocketAddress;
import java.nio.channels.Channels;
import java.nio.channels.SocketChannel;

/**
 * A connected control-plane byte stream (Unix Domain Socket or loopback TCP). Exposes blocking
 * {@link InputStream}/{@link OutputStream} so the self-written ICP codec can frame messages over it without
 * caring which transport it is.
 */
public final class Conn implements Closeable {
    private final InputStream in;
    private final OutputStream out;
    private final Closeable underlying;

    Conn(InputStream in, OutputStream out, Closeable underlying) {
        this.in = in;
        this.out = out;
        this.underlying = underlying;
    }

    public InputStream in() {
        return in;
    }

    public OutputStream out() {
        return out;
    }

    /** Connects to a control-plane endpoint as a client. */
    public static Conn connect(Endpoint ep) throws IOException {
        if (ep instanceof Endpoint.Tcp tcp) {
            InetSocketAddress addr = Endpoint.forceLoopback(tcp.addr());
            Socket s = new Socket();
            s.connect(addr);
            return new Conn(s.getInputStream(), s.getOutputStream(), s);
        }
        Endpoint.Unix unix = (Endpoint.Unix) ep;
        SocketChannel ch = SocketChannel.open(StandardProtocolFamily.UNIX);
        ch.connect(UnixDomainSocketAddress.of(unix.path()));
        return new Conn(Channels.newInputStream(ch), Channels.newOutputStream(ch), ch);
    }

    @Override
    public void close() throws IOException {
        underlying.close();
    }
}
