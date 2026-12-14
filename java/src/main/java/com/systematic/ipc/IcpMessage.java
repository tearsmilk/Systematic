// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.ipc;

/**
 * A single ICP (Internal Core Protocol) control-plane message. ICP carries registration, authorization,
 * heartbeat, metrics, console, commands, player-session and transfer orchestration, and lifecycle between
 * Systematic and its adapters — NOT the data plane (real Minecraft packets flow directly over loopback TCP).
 * {@link GamePacket} is the lone opaque data-plane carrier, plumbed but never interpreted here.
 *
 * <p>A sealed hierarchy of plain records so the self-written {@link IcpCodec} can round-trip every variant.
 * Nullable fields ({@code mcVersion}, {@code pid}, {@code tps}) may be {@code null}.
 */
public sealed interface IcpMessage {

    /** First frame from a peer, announcing its protocol version. */
    record Hello(int protocol) implements IcpMessage {
    }

    /** An adapter asks to register a microserver with Systematic. */
    record Register(String server, String token, String coreKind, String mcVersion, Integer pid)
            implements IcpMessage {
    }

    /** Registration accepted: here is your virtual port and a session token. */
    record RegisterAck(int virtualPort, String sessionToken) implements IcpMessage {
    }

    /** Registration refused, with a human-readable reason (Russian). */
    record RegisterNack(String reason) implements IcpMessage {
    }

    /** Liveness probe. */
    record Heartbeat(long seq) implements IcpMessage {
    }

    /** Liveness probe reply echoing the sequence number. */
    record HeartbeatAck(long seq) implements IcpMessage {
    }

    /** Periodic runtime metrics from an adapter. */
    record Metrics(Double tps, int players, long usedBytes) implements IcpMessage {
    }

    /** A line captured from the microserver's console. */
    record ConsoleOutput(String line) implements IcpMessage {
    }

    /** A command to run on the microserver's console. */
    record Command(long id, String line) implements IcpMessage {
    }

    /** Acknowledgement that a {@link Command} was delivered. */
    record CommandAck(long id) implements IcpMessage {
    }

    /** A player joined a microserver's session. */
    record PlayerSessionStart(String player, String uuid) implements IcpMessage {
    }

    /** A player left a microserver's session. */
    record PlayerSessionEnd(String player, String uuid) implements IcpMessage {
    }

    /** Orchestration: move a player to another microserver by its virtual port. */
    record TransferRequest(String uuid, int targetVirtualPort) implements IcpMessage {
    }

    /** Opaque data-plane payload, plumbed only. Never parsed by ICP. */
    record GamePacket(byte[] bytes) implements IcpMessage {
    }

    /** Orderly shutdown request. */
    record Shutdown() implements IcpMessage {
    }

    /** A protocol-level error, with a numeric code and a message. */
    record Error(int code, String message) implements IcpMessage {
    }
}
