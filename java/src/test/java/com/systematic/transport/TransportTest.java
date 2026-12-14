// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.transport;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.systematic.api.SystematicException;

import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.nio.file.Files;
import java.nio.file.Path;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.Timeout;

class TransportTest {

    @Test
    void parseTcpEndpoint() {
        Endpoint ep = Endpoint.parse("tcp:127.0.0.1:9999");
        assertTrue(ep instanceof Endpoint.Tcp);
        assertEquals("tcp:127.0.0.1:9999", ep.toString());
    }

    @Test
    void parseUnixEndpoint() {
        Endpoint ep = Endpoint.parse("unix:/run/systematic/icp.sock");
        assertTrue(ep instanceof Endpoint.Unix);
        assertEquals("unix:/run/systematic/icp.sock", ep.toString());
    }

    @Test
    void parseRoundTrips() {
        for (String raw : new String[]{"tcp:127.0.0.1:9999", "unix:/tmp/systematic.sock"}) {
            Endpoint ep = Endpoint.parse(raw);
            assertEquals(ep, Endpoint.parse(ep.toString()));
            assertEquals(raw, ep.toString());
        }
    }

    @Test
    void parseRejectsGarbage() {
        assertThrows(SystematicException.class, () -> Endpoint.parse(""));
        assertThrows(SystematicException.class, () -> Endpoint.parse("unix:"));
        assertThrows(SystematicException.class, () -> Endpoint.parse("tcp:not-an-addr"));
        assertThrows(SystematicException.class, () -> Endpoint.parse("http://x"));
        assertThrows(SystematicException.class, () -> Endpoint.parse("127.0.0.1:25"));
    }

    @Test
    void forceLoopbackReplacesPublicHost() throws Exception {
        InetSocketAddress pub = new InetSocketAddress(java.net.InetAddress.getByName("8.8.8.8"), 1234);
        InetSocketAddress forced = Endpoint.forceLoopback(pub);
        assertTrue(forced.getAddress().isLoopbackAddress());
        assertEquals(1234, forced.getPort());
    }

    @Test
    @Timeout(15)
    void tcpRoundTrip() throws Exception {
        try (Listener l = Listener.bind(Endpoint.parse("tcp:127.0.0.1:0"))) {
            echoServer(l);
            Endpoint.Tcp bound = (Endpoint.Tcp) l.endpoint();
            try (Conn c = Conn.connect(new Endpoint.Tcp(
                    new InetSocketAddress("127.0.0.1", bound.addr().getPort())))) {
                assertArrayEquals(new byte[]{1, 2, 3, 4, 5}, roundtrip(c, new byte[]{1, 2, 3, 4, 5}));
            }
        }
    }

    @Test
    @Timeout(15)
    void unixRoundTrip() throws Exception {
        Path sock = Files.createTempDirectory("systematic-test").resolve("icp.sock");
        try (Listener l = Listener.bind(new Endpoint.Unix(sock))) {
            echoServer(l);
            try (Conn c = Conn.connect(new Endpoint.Unix(sock))) {
                assertArrayEquals(new byte[]{9, 8, 7}, roundtrip(c, new byte[]{9, 8, 7}));
            }
        }
    }

    private static void echoServer(Listener l) {
        Thread.ofVirtual().start(() -> {
            try (Conn s = l.accept()) {
                InputStream in = s.in();
                OutputStream out = s.out();
                int b;
                int count = 0;
                while (count < 32 && (b = in.read()) != -1) {
                    out.write(b);
                    out.flush();
                    count++;
                }
            } catch (Exception ignored) {
                // test teardown
            }
        });
    }

    private static byte[] roundtrip(Conn c, byte[] payload) throws Exception {
        c.out().write(payload);
        c.out().flush();
        byte[] got = new byte[payload.length];
        int off = 0;
        while (off < got.length) {
            int n = c.in().read(got, off, got.length - off);
            if (n < 0) {
                break;
            }
            off += n;
        }
        return got;
    }
}
