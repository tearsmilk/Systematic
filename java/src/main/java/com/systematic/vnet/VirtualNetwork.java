// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.vnet;

import com.systematic.api.SystematicException;
import com.systematic.api.VirtualPort;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

/**
 * The virtual-network registry (control plane): virtual ports, microserver adapters, their
 * heartbeat/metrics, player sessions, and internal authorization. Pure synchronous state — no I/O, no
 * clock of its own ({@code nowMs} always comes from the caller, so heartbeat freshness is deterministic).
 *
 * <p>Not internally synchronized (mirrors the Rust edition's sync core); the kernel guards it with a lock.
 *
 * <p><b>Security note:</b> tokens from {@link #registerStatic}/{@link #allocateDynamic} are opaque
 * pseudo-random strings, NOT cryptographic secrets. The real protection of the control-plane channel is that
 * it listens only on loopback/UDS and is never exposed to the internet; the token only rejects a wrong name.
 */
public final class VirtualNetwork {

    /** Result of a dynamic allocation: the assigned port and its auth token. */
    public record Allocation(VirtualPort port, String token) {
    }

    private static final class Adapter {
        VirtualPort virtualPort;
        String token;
        String coreKind = "";
        String mcVersion;      // nullable
        boolean connected;
        Integer pid;           // nullable
        Long lastHeartbeatMs;  // nullable
        long bytesIn;
        long bytesOut;
    }

    private final int rangeLo;
    private final int rangeHi;
    private final Map<String, Adapter> adapters = new HashMap<>();
    private final TreeMap<Integer, String> byVp = new TreeMap<>();
    private final Map<String, String> sessions = new HashMap<>();
    private final Map<String, Integer> sessionCounts = new HashMap<>();
    private long tokenCounter;

    /** Creates an empty registry with an inclusive dynamic virtual-port range (e.g. 1000..65000). */
    public VirtualNetwork(int dynamicRangeLo, int dynamicRangeHi) {
        this.rangeLo = dynamicRangeLo;
        this.rangeHi = dynamicRangeHi;
    }

    /** Reserves a fixed virtual port for a server and returns its generated auth token. */
    public String registerStatic(String server, int vp) {
        ensureNameFree(server);
        ensureVpFree(vp);
        String token = mintToken(server);
        insertAdapter(server, new VirtualPort(vp), token);
        return token;
    }

    /** Allocates a free virtual port from the dynamic range and returns {port, token}. */
    public Allocation allocateDynamic(String server) {
        ensureNameFree(server);
        int vp = -1;
        for (int c = rangeLo; c <= rangeHi; c++) {
            if (!byVp.containsKey(c)) {
                vp = c;
                break;
            }
        }
        if (vp < 0) {
            throw new SystematicException(
                    "нет свободных виртуальных портов в диапазоне " + rangeLo + ".." + rangeHi);
        }
        String token = mintToken(server);
        insertAdapter(server, new VirtualPort(vp), token);
        return new Allocation(new VirtualPort(vp), token);
    }

    /** Frees a server's port and token. Player sessions are untouched. Unknown name is a safe no-op. */
    public void release(String server) {
        Adapter a = adapters.remove(server);
        if (a != null) {
            byVp.remove(a.virtualPort.value());
        }
    }

    /** Checks that {@code server} presents its own token (near-constant-time compare, anti-spoofing). */
    public boolean authenticate(String server, String token) {
        Adapter a = adapters.get(server);
        byte[] tok = token.getBytes(StandardCharsets.UTF_8);
        if (a == null) {
            ctEq(tok, tok); // keep timing independent of whether the name exists
            return false;
        }
        return ctEq(a.token.getBytes(StandardCharsets.UTF_8), tok);
    }

    /** Marks an adapter connected (registered and live). Unknown name is a no-op. */
    public void onConnected(String server, Integer pid, long nowMs) {
        Adapter a = adapters.get(server);
        if (a != null) {
            a.connected = true;
            a.pid = pid;
            a.lastHeartbeatMs = nowMs;
        }
    }

    /** Marks an adapter disconnected (port and token kept). */
    public void onDisconnected(String server) {
        Adapter a = adapters.get(server);
        if (a != null) {
            a.connected = false;
        }
    }

    /** Records a heartbeat at {@code nowMs}. */
    public void onHeartbeat(String server, long nowMs) {
        Adapter a = adapters.get(server);
        if (a != null) {
            a.lastHeartbeatMs = nowMs;
        }
    }

    /** Available = connected AND heartbeat not older than {@code staleAfterMs} relative to {@code nowMs}. */
    public boolean isAvailable(String server, long nowMs, long staleAfterMs) {
        Adapter a = adapters.get(server);
        if (a == null || !a.connected || a.lastHeartbeatMs == null) {
            return false;
        }
        return Math.max(0, nowMs - a.lastHeartbeatMs) <= staleAfterMs;
    }

    /** Accumulates control-plane traffic counters (saturating). */
    public void addTraffic(String server, long bytesIn, long bytesOut) {
        Adapter a = adapters.get(server);
        if (a != null) {
            a.bytesIn = satAdd(a.bytesIn, bytesIn);
            a.bytesOut = satAdd(a.bytesOut, bytesOut);
        }
    }

    /** Sets the core kind / native MC version once the adapter reports them (via ICP Register). */
    public void setCoreInfo(String server, String coreKind, String mcVersion) {
        Adapter a = adapters.get(server);
        if (a != null) {
            if (coreKind != null) {
                a.coreKind = coreKind;
            }
            a.mcVersion = mcVersion;
        }
    }

    /** Binds a player (uuid) to a server; re-binding an existing uuid moves it. Throws if server unknown. */
    public void startSession(String uuid, String server) {
        if (!adapters.containsKey(server)) {
            throw new SystematicException("неизвестный сервер: " + server);
        }
        String previous = sessions.put(uuid, server);
        if (previous != null) {
            if (previous.equals(server)) {
                return;
            }
            decrement(previous);
        }
        sessionCounts.merge(server, 1, Integer::sum);
    }

    /** Ends a player's session. Unknown uuid is a safe no-op. */
    public void endSession(String uuid) {
        String server = sessions.remove(uuid);
        if (server != null) {
            decrement(server);
        }
    }

    public int sessionCount(String server) {
        return sessionCounts.getOrDefault(server, 0);
    }

    public String playerServer(String uuid) {
        return sessions.get(uuid);
    }

    public String byVirtualPort(int vp) {
        return byVp.get(vp);
    }

    public VirtualPort virtualPortOf(String server) {
        Adapter a = adapters.get(server);
        return (a == null) ? null : a.virtualPort;
    }

    /** Snapshot of all adapters, ordered by virtual port. */
    public List<AdapterInfo> list(long nowMs) {
        List<AdapterInfo> out = new ArrayList<>();
        for (var e : byVp.entrySet()) {
            Adapter a = adapters.get(e.getValue());
            if (a == null) {
                continue;
            }
            Long age = (a.lastHeartbeatMs == null) ? null : Math.max(0, nowMs - a.lastHeartbeatMs);
            out.add(new AdapterInfo(e.getValue(), new VirtualPort(e.getKey()), a.coreKind, a.mcVersion,
                    a.connected, age, a.bytesIn, a.bytesOut, sessionCount(e.getValue())));
        }
        return out;
    }

    /** Whether a virtual port is still free. */
    public boolean uniquenessOk(int vp) {
        return !byVp.containsKey(vp);
    }

    // --- private helpers ---

    private void ensureNameFree(String server) {
        if (adapters.containsKey(server)) {
            throw new SystematicException("сервер \"" + server + "\" уже зарегистрирован в виртуальной сети");
        }
    }

    private void ensureVpFree(int vp) {
        String existing = byVp.get(vp);
        if (existing != null) {
            throw new SystematicException("виртуальный порт " + vp + " уже занят сервером \"" + existing + "\"");
        }
    }

    private void insertAdapter(String server, VirtualPort vp, String token) {
        byVp.put(vp.value(), server);
        Adapter a = new Adapter();
        a.virtualPort = vp;
        a.token = token;
        adapters.put(server, a);
    }

    /** Opaque, NON-cryptographic token from a monotonic counter mixed with the server name. */
    private String mintToken(String server) {
        tokenCounter++;
        long a = mix(0x9E3779B97F4A7C15L ^ server.hashCode(), tokenCounter);
        long b = mix(a, Long.rotateLeft(tokenCounter, 32) ^ server.length());
        return String.format("%016x%016x", a, b);
    }

    /** splitmix64-style 64-bit mix (deterministic, not cryptographic). */
    private static long mix(long seed, long x) {
        long z = seed + x * 0x9E3779B97F4A7C15L;
        z = (z ^ (z >>> 30)) * 0xBF58476D1CE4E5B9L;
        z = (z ^ (z >>> 27)) * 0x94D049BB133111EBL;
        return z ^ (z >>> 31);
    }

    private static boolean ctEq(byte[] a, byte[] b) {
        if (a.length != b.length) {
            return false;
        }
        int diff = 0;
        for (int i = 0; i < a.length; i++) {
            diff |= a[i] ^ b[i];
        }
        return diff == 0;
    }

    private static long satAdd(long a, long b) {
        long r = a + b;
        return (((a ^ r) & (b ^ r)) < 0) ? Long.MAX_VALUE : r;
    }

    private void decrement(String server) {
        Integer c = sessionCounts.get(server);
        if (c != null) {
            int v = Math.max(0, c - 1);
            if (v == 0) {
                sessionCounts.remove(server);
            } else {
                sessionCounts.put(server, v);
            }
        }
    }
}
