// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.gateway;

import com.systematic.protocol.PacketBuffer;
import com.systematic.protocol.PacketIo;
import com.systematic.protocol.ProtocolDecodeException;
import com.systematic.protocol.packets.Configuration;
import com.systematic.protocol.packets.Handshake;
import com.systematic.protocol.packets.Login;
import com.systematic.protocol.packets.Play;
import com.systematic.protocol.packets.Protocol;
import com.systematic.protocol.packets.Status;
import com.systematic.transfer.ServerDirectory;
import com.systematic.transfer.TransferDecision;
import com.systematic.transfer.TransferTarget;
import com.systematic.transfer.Transfers;

import java.io.IOException;
import java.net.Socket;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * One connection's protocol-765 state machine over {@link PacketIo}:
 * Handshake → (Status | Login → Configuration → Play/limbo). Every byte from the client is untrusted;
 * malformed input closes the connection cleanly (an {@link IOException} the accept loop logs), never a crash.
 */
final class Connection {
    /** Serverbound Play packet ids (protocol 765) the limbo loop reacts to. */
    private static final int CHAT_COMMAND_ID = 0x04;
    private static final int CHAT_MESSAGE_ID = 0x05;

    private static final AtomicBoolean ONLINE_MODE_WARNED = new AtomicBoolean(false);

    private Connection() {
    }

    private record Packet(int id, byte[] body) {
    }

    static void handle(Socket sock, GatewayConfig cfg, SessionsHandle sessions, ServerDirectory directory)
            throws IOException {
        try {
            sock.setTcpNoDelay(true);
        } catch (IOException ignored) {
            // nodelay is an optimization, not required
        }
        PacketIo io = new PacketIo(sock.getInputStream(), sock.getOutputStream());

        Packet hp = read(io);
        if (hp.id() != Handshake.ID) {
            throw new IOException("ожидался Handshake (0x00)");
        }
        Handshake hs = Handshake.decode(hp.body());
        if (hs == null) {
            throw new IOException("битый Handshake");
        }
        switch (hs.nextState()) {
            case 1 -> status(io, cfg, sessions);
            case 2 -> login(io, cfg, sessions, hs.protocol(), directory);
            default -> {
                // unknown next_state — just close
            }
        }
    }

    // ---- Status ----

    private static void status(PacketIo io, GatewayConfig cfg, SessionsHandle sessions) throws IOException {
        Packet req = read(io);
        if (req.id() != Status.STATUS_REQUEST_ID) {
            throw new IOException("ожидался StatusRequest");
        }
        int online = sessions.count();
        String json = Status.statusJson(Protocol.VERSION_NAME, Protocol.PROTOCOL_VERSION,
                cfg.maxPlayers(), online, cfg.motd());
        write(io, Status.STATUS_RESPONSE_ID, Status.encodeStatusResponse(json));

        Packet ping = read(io);
        if (ping.id() != Status.PING_REQUEST_ID) {
            throw new IOException("ожидался PingRequest");
        }
        Status.PingRequest pr = Status.PingRequest.decode(ping.body());
        if (pr == null) {
            throw new IOException("битый PingRequest");
        }
        write(io, Status.PONG_RESPONSE_ID, Status.encodePongResponse(pr.payload()));
    }

    // ---- Login (offline-mode) with a protocol-version gate ----

    private static void login(PacketIo io, GatewayConfig cfg, SessionsHandle sessions, int protocol,
                              ServerDirectory directory) throws IOException {
        if (protocol != Protocol.PROTOCOL_VERSION) {
            write(io, Login.DISCONNECT_ID,
                    Login.encodeDisconnect(textComponentJson("Нужен Minecraft 1.20.4 (протокол 765)")));
            return;
        }

        Packet sp = read(io);
        if (sp.id() != Login.LoginStart.ID) {
            throw new IOException("ожидался LoginStart");
        }
        Login.LoginStart start = Login.LoginStart.decode(sp.body());
        if (start == null) {
            throw new IOException("битый LoginStart");
        }

        if (cfg.onlineMode() && ONLINE_MODE_WARNED.compareAndSet(false, true)) {
            System.getLogger("systematic.gateway").log(System.Logger.Level.WARNING,
                    "online-mode включён в конфиге, но онлайн-аутентификация (шифрование + Mojang "
                            + "sessionserver) ещё НЕ реализована; продолжаем в offline-mode");
        }

        UUID uuid = Offline.offlineUuid(start.name());
        String uuidStr = uuid.toString();

        Integer threshold = cfg.compressionThreshold();
        if (threshold != null) {
            write(io, Login.SET_COMPRESSION_ID, Login.encodeSetCompression(threshold));
            io.enableCompression(threshold);
        }

        write(io, Login.LOGIN_SUCCESS_ID, Login.encodeLoginSuccess(uuid, start.name(), List.of()));

        Packet ack = read(io);
        if (ack.id() != Login.LOGIN_ACKNOWLEDGED_ID) {
            throw new IOException("ожидался LoginAcknowledged");
        }

        configure(io);
        enterLimbo(io, cfg, sessions, start.name(), uuidStr, protocol, directory);
    }

    // ---- Configuration: hand over registries, await entry into Play ----

    private static void configure(PacketIo io) throws IOException {
        write(io, Configuration.REGISTRY_DATA_ID, Configuration.encodeRegistryData(Registry.registryCodec()));
        write(io, Configuration.FINISH_CONFIGURATION_ID, Configuration.encodeFinishConfiguration());
        // The client may send ClientInformation/PluginMessage/KeepAlive before the ack — skip until the ack.
        while (true) {
            Packet p = read(io);
            if (p.id() == Configuration.FINISH_CONFIGURATION_ACK_ID) {
                return;
            }
        }
    }

    // ---- Play: limbo — empty world, frozen player, periodic KeepAlive ----

    private static void enterLimbo(PacketIo io, GatewayConfig cfg, SessionsHandle sessions, String name,
                                   String uuidStr, int protocol, ServerDirectory directory) throws IOException {
        // Spectator (game_mode 3): in an empty chunkless world a normal player would fall into the void;
        // a spectator is immune to gravity and collision, so the player is effectively frozen at spawn.
        // is_flat=true and we send NO chunks — the empty world IS the limbo.
        Play.LoginPlay loginPlay = new Play.LoginPlay(
                1, false, List.of("minecraft:overworld"),
                cfg.maxPlayers(), 10, 10, false, true, false,
                "minecraft:overworld", "minecraft:overworld", 0L,
                3, -1, false, true, 0);
        write(io, Play.LOGIN_PLAY_ID, loginPlay.encode());

        // Spawn at (0, 64, 0); flags=0 (absolute), teleport_id=1.
        write(io, Play.SYNC_PLAYER_POSITION_ID,
                Play.encodeSyncPlayerPosition(0.0, 64.0, 0.0, 0.0f, 0.0f, 0x00, 1));

        write(io, Play.SYSTEM_CHAT_ID,
                Play.encodeSystemChat("Вы в Systematic — выбор сервера появится здесь", false));

        sessions.add(name, uuidStr);
        try {
            limboHold(io, protocol, directory);
        } finally {
            sessions.remove(uuidStr);
        }
    }

    private static void limboHold(PacketIo io, int protocol, ServerDirectory directory) throws IOException {
        AtomicBoolean running = new AtomicBoolean(true);
        Object writeLock = new Object();

        // KeepAlive heartbeat on its own virtual thread (~10s); writes are serialized with the read loop.
        Thread keepAlive = Thread.ofVirtual().start(() -> {
            long nextId = 1;
            while (running.get()) {
                try {
                    Thread.sleep(10_000);
                } catch (InterruptedException e) {
                    break;
                }
                if (!running.get()) {
                    break;
                }
                try {
                    synchronized (writeLock) {
                        write(io, Play.KEEP_ALIVE_ID, Play.encodeKeepAlive(nextId));
                    }
                } catch (IOException e) {
                    break;
                }
                nextId++;
            }
        });

        try {
            while (true) {
                Packet p = read(io);
                if (p.id() == Play.ServerboundKeepAlive.ID) {
                    // validate but otherwise ignore
                    Play.ServerboundKeepAlive.decode(p.body());
                } else if (p.id() == CHAT_COMMAND_ID || p.id() == CHAT_MESSAGE_ID) {
                    String text = firstString(p.body());
                    if (text != null) {
                        synchronized (writeLock) {
                            handleTransferCommand(io, text, protocol, directory);
                        }
                    }
                }
                // movement and everything else: ignored in limbo
            }
        } finally {
            running.set(false);
            keepAlive.interrupt();
        }
    }

    /**
     * Reacts to a /server or /vp connect command typed in limbo: resolve the target and reply with the
     * decision. The actual seamless backend switch (connect + login-replay + pump) is data-plane and needs a
     * live backend/client; here we parse, decide and inform the player.
     */
    private static void handleTransferCommand(PacketIo io, String text, int protocol, ServerDirectory directory)
            throws IOException {
        TransferTarget target = Transfers.parseCommand(text);
        if (target == null) {
            return;
        }
        TransferDecision decision = directory.resolve(target, protocol);
        String msg = switch (decision) {
            case TransferDecision.Proceed p -> "Переход на " + p.server() + " (VP" + p.virtualPort()
                    + ") разрешён. Бесшовный переход включится с реальным бэкендом.";
            case TransferDecision.Reject r -> r.reason();
        };
        write(io, Play.SYSTEM_CHAT_ID, Play.encodeSystemChat(msg, false));
    }

    // ---- framing helpers ----

    private static Packet read(PacketIo io) throws IOException {
        byte[] payload = io.readPacket();
        PacketBuffer rb = PacketBuffer.wrap(payload);
        int id;
        try {
            id = rb.readVarInt();
        } catch (ProtocolDecodeException e) {
            throw new IOException("битый VarInt id пакета");
        }
        return new Packet(id, rb.readRemaining());
    }

    private static void write(PacketIo io, int id, byte[] body) throws IOException {
        PacketBuffer p = new PacketBuffer();
        p.writeVarInt(id);
        p.writeBytes(body);
        io.writePacket(p.toByteArray());
    }

    private static String firstString(byte[] body) {
        try {
            return PacketBuffer.wrap(body).readString(PacketBuffer.MAX_STRING_BYTES);
        } catch (RuntimeException e) {
            return null;
        }
    }

    /** A text component as a JSON string (the Login Disconnect reason is JSON, not network NBT). */
    private static String textComponentJson(String text) {
        StringBuilder escaped = new StringBuilder(text.length());
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            switch (c) {
                case '"' -> escaped.append("\\\"");
                case '\\' -> escaped.append("\\\\");
                default -> escaped.append(c);
            }
        }
        return "{\"text\":\"" + escaped + "\"}";
    }
}
