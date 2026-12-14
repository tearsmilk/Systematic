// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.transport;

import com.systematic.api.SystematicException;

import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.UnknownHostException;
import java.nio.file.Path;

/**
 * Where a control-plane transport lives: a Unix Domain Socket path (Linux primary), or a loopback TCP
 * address (fallback/dev transport, always forced to {@code 127.0.0.1}). {@link #parse} is pure string logic.
 */
public sealed interface Endpoint {

    /** A Unix Domain Socket at the given filesystem path. */
    record Unix(Path path) implements Endpoint {
        @Override
        public String toString() {
            return "unix:" + path;
        }
    }

    /** A TCP socket address; forced to loopback ({@code 127.0.0.1}) when bound. */
    record Tcp(InetSocketAddress addr) implements Endpoint {
        @Override
        public String toString() {
            return "tcp:" + addr.getAddress().getHostAddress() + ":" + addr.getPort();
        }
    }

    /**
     * Parses an endpoint string. Accepts {@code unix:/path} and {@code tcp:host:port}; anything else throws
     * {@link SystematicException} (Russian message). Never panics on malformed input.
     */
    static Endpoint parse(String raw) {
        if (raw == null) {
            throw new SystematicException("пустой эндпоинт");
        }
        String s = raw.trim();
        if (s.startsWith("unix:")) {
            String path = s.substring("unix:".length());
            if (path.isEmpty()) {
                throw new SystematicException("пустой путь в unix-эндпоинте (ожидается unix:/path)");
            }
            return new Unix(Path.of(path));
        }
        if (s.startsWith("tcp:")) {
            String addr = s.substring("tcp:".length());
            int lastColon = addr.lastIndexOf(':');
            if (lastColon <= 0 || lastColon == addr.length() - 1) {
                throw new SystematicException(
                        "неверный TCP-адрес \"" + addr + "\" (ожидается tcp:127.0.0.1:9999)");
            }
            String host = addr.substring(0, lastColon);
            String portStr = addr.substring(lastColon + 1);
            try {
                int port = Integer.parseInt(portStr);
                if (port < 0 || port > 65535) {
                    throw new NumberFormatException();
                }
                InetAddress ip = InetAddress.getByName(host); // literal IPs resolve without DNS
                return new Tcp(new InetSocketAddress(ip, port));
            } catch (NumberFormatException | UnknownHostException e) {
                throw new SystematicException(
                        "неверный TCP-адрес \"" + addr + "\" (ожидается tcp:127.0.0.1:9999)");
            }
        }
        throw new SystematicException(
                "неизвестный транспорт в \"" + s + "\" (ожидается unix:/path или tcp:host:port)");
    }

    /** Forces a TCP address onto loopback (never exposed to the internet). */
    static InetSocketAddress forceLoopback(InetSocketAddress addr) {
        if (addr.getAddress() != null && addr.getAddress().isLoopbackAddress()) {
            return addr;
        }
        return new InetSocketAddress(InetAddress.getLoopbackAddress(), addr.getPort());
    }
}
