// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.gateway;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.systematic.protocol.PacketBuffer;
import com.systematic.protocol.PacketIo;
import com.systematic.transfer.TargetFacts;
import com.systematic.transfer.TransferDecision;
import com.systematic.transfer.TransferTarget;
import com.systematic.transfer.Transfers;

import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.UUID;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.Timeout;

/**
 * Raw protocol-765 integration tests against a live gateway listener: Status round-trip, offline Login with
 * the reference Notch UUID, the version gate, and a transfer command in limbo producing a decision. The
 * Configuration/Play/limbo phases are implemented to spec; a real client entering the world is validated
 * separately by a live client.
 */
class GatewayIntegrationTest {

    private record Pkt(int id, byte[] body) {
    }

    private static ServerSocket startGateway(Gateway gw) throws Exception {
        ServerSocket ss = new ServerSocket();
        ss.bind(new InetSocketAddress("127.0.0.1", 0));
        Thread.ofVirtual().start(() -> gw.serve(ss));
        return ss;
    }

    private static void writePkt(PacketIo io, int id, byte[] body) throws Exception {
        PacketBuffer p = new PacketBuffer();
        p.writeVarInt(id);
        p.writeBytes(body);
        io.writePacket(p.toByteArray());
    }

    private static Pkt readPkt(PacketIo io) throws Exception {
        byte[] payload = io.readPacket();
        PacketBuffer rb = PacketBuffer.wrap(payload);
        int id = rb.readVarInt();
        return new Pkt(id, rb.readRemaining());
    }

    private static byte[] handshakeBody(int protocol, int port, int nextState) {
        PacketBuffer b = new PacketBuffer();
        b.writeVarInt(protocol);
        b.writeString("127.0.0.1");
        b.writeUnsignedShort(port);
        b.writeVarInt(nextState);
        return b.toByteArray();
    }

    private static byte[] loginStartBody(String name) {
        PacketBuffer b = new PacketBuffer();
        b.writeString(name);
        b.writeUuid(UUID.randomUUID()); // server ignores it and computes the offline UUID
        return b.toByteArray();
    }

    @Test
    @Timeout(20)
    void statusRoundTrip() throws Exception {
        try (ServerSocket ss = startGateway(new Gateway(GatewayConfig.defaults()))) {
            int port = ss.getLocalPort();
            try (Socket c = new Socket("127.0.0.1", port)) {
                PacketIo io = new PacketIo(c.getInputStream(), c.getOutputStream());
                writePkt(io, 0x00, handshakeBody(765, port, 1));
                writePkt(io, 0x00, new byte[0]); // StatusRequest

                Pkt resp = readPkt(io);
                assertEquals(0x00, resp.id());
                String json = PacketBuffer.wrap(resp.body()).readString(PacketBuffer.MAX_STRING_BYTES);
                assertTrue(json.contains("\"protocol\":765"), json);
                assertTrue(json.contains("1.20.4"), json);

                PacketBuffer ping = new PacketBuffer();
                ping.writeLong(123456789L);
                writePkt(io, 0x01, ping.toByteArray());
                Pkt pong = readPkt(io);
                assertEquals(0x01, pong.id());
                assertEquals(123456789L, PacketBuffer.wrap(pong.body()).readLong());
            }
        }
    }

    @Test
    @Timeout(20)
    void offlineLoginUsesReferenceUuid() throws Exception {
        try (ServerSocket ss = startGateway(new Gateway(GatewayConfig.defaults()))) {
            int port = ss.getLocalPort();
            try (Socket c = new Socket("127.0.0.1", port)) {
                PacketIo io = new PacketIo(c.getInputStream(), c.getOutputStream());
                writePkt(io, 0x00, handshakeBody(765, port, 2));
                writePkt(io, 0x00, loginStartBody("Notch"));

                Pkt success = readPkt(io);
                assertEquals(0x02, success.id()); // LoginSuccess
                PacketBuffer rb = PacketBuffer.wrap(success.body());
                UUID uuid = rb.readUuid();
                String name = rb.readString(PacketBuffer.MAX_STRING_BYTES);
                assertEquals("b50ad385-829d-3141-a216-7e7d7539ba7f", uuid.toString());
                assertEquals("Notch", name);
            }
        }
    }

    @Test
    @Timeout(20)
    void versionGateRejectsWrongProtocol() throws Exception {
        try (ServerSocket ss = startGateway(new Gateway(GatewayConfig.defaults()))) {
            int port = ss.getLocalPort();
            try (Socket c = new Socket("127.0.0.1", port)) {
                PacketIo io = new PacketIo(c.getInputStream(), c.getOutputStream());
                writePkt(io, 0x00, handshakeBody(764, port, 2)); // wrong protocol

                Pkt disc = readPkt(io);
                assertEquals(0x00, disc.id()); // Login Disconnect
                String json = PacketBuffer.wrap(disc.body()).readString(PacketBuffer.MAX_STRING_BYTES);
                assertTrue(json.contains("1.20.4"), json);
            }
        }
    }

    @Test
    @Timeout(25)
    void transferCommandInLimboGetsDecision() throws Exception {
        // A directory that accepts /server prison for protocol 765.
        Gateway gw = Gateway.withDirectory(GatewayConfig.defaults(), (target, proto) -> {
            if (target instanceof TransferTarget.Name n && n.name().equals("prison")) {
                return Transfers.decide(target,
                        new TargetFacts(true, "prison", 1001, true, proto == 765, false));
            }
            return Transfers.decide(target, new TargetFacts(false, null, null, false, false, false));
        });
        try (ServerSocket ss = startGateway(gw)) {
            int port = ss.getLocalPort();
            try (Socket c = new Socket("127.0.0.1", port)) {
                PacketIo io = new PacketIo(c.getInputStream(), c.getOutputStream());
                writePkt(io, 0x00, handshakeBody(765, port, 2));
                writePkt(io, 0x00, loginStartBody("Steve"));

                assertEquals(0x02, readPkt(io).id());       // LoginSuccess
                writePkt(io, 0x03, new byte[0]);            // LoginAcknowledged

                // Configuration: RegistryData (0x05) then FinishConfiguration (0x02).
                assertEquals(0x05, readPkt(io).id());
                assertEquals(0x02, readPkt(io).id());
                writePkt(io, 0x02, new byte[0]);            // FinishConfigurationAck

                // Limbo entry: LoginPlay (0x29), SyncPlayerPosition (0x3E), welcome SystemChat (0x69).
                assertEquals(0x29, readPkt(io).id());
                assertEquals(0x3E, readPkt(io).id());
                assertEquals(0x69, readPkt(io).id());

                // Type "/server prison" as a chat command (0x04): first field is the command string.
                PacketBuffer cmd = new PacketBuffer();
                cmd.writeString("/server prison");
                writePkt(io, 0x04, cmd.toByteArray());

                // The reply is a SystemChat (0x69) whose NBT text embeds the decision.
                Pkt reply = readPkt(io);
                assertEquals(0x69, reply.id());
                String raw = new String(reply.body(), StandardCharsets.UTF_8);
                assertTrue(raw.contains("prison"), "ответ должен называть сервер: " + raw);
            }
        }
    }

    @Test
    void offlineUuidHelper() {
        assertEquals("b50ad385-829d-3141-a216-7e7d7539ba7f", Offline.offlineUuid("Notch").toString());
    }

    @Test
    void sessionsShareState() {
        SessionsHandle a = new SessionsHandle();
        SessionsHandle b = a.view();
        a.add("Notch", "u1");
        assertEquals(1, b.count());
        b.remove("u1");
        assertEquals(0, a.count());
    }

    @Test
    void gatewayConfigDefaults() {
        GatewayConfig c = GatewayConfig.defaults();
        assertEquals("Systematic", c.motd());
        assertTrue(c.maxPlayers() > 0);
        assertTrue(!c.onlineMode());
        assertEquals(null, c.compressionThreshold());
    }
}
