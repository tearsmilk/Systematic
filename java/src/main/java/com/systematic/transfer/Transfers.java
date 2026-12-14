// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.transfer;

import java.io.InputStream;
import java.io.OutputStream;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Transfer control logic plus the data-plane byte pump. {@link #parseCommand} and {@link #decide} are pure;
 * {@link #pump} is a generic bidirectional relay. The actual seamless backend switch (connecting to the
 * backend, forwarding handshake, replaying join to the client) lives in the gateway and needs a live client
 * to validate — this class provides only command parsing, policy, and the relay.
 */
public final class Transfers {
    private Transfers() {
    }

    /**
     * Parses a chat line into a {@link TransferTarget}, or null if it is not a transfer command. A leading
     * slash is optional; the command word is case-insensitive; the server name keeps its case.
     */
    public static TransferTarget parseCommand(String line) {
        if (line == null) {
            return null;
        }
        String[] parts = line.trim().split("\\s+");
        if (parts.length == 0 || parts[0].isEmpty()) {
            return null;
        }
        String raw = parts[0];
        String cmd = (raw.startsWith("/") ? raw.substring(1) : raw).toLowerCase();
        switch (cmd) {
            case "server" -> {
                if (parts.length < 2) {
                    return null;
                }
                return new TransferTarget.Name(parts[1]);
            }
            case "vp" -> {
                if (parts.length < 2) {
                    return null;
                }
                Integer direct = parsePort(parts[1]);
                if (direct != null) {
                    return new TransferTarget.VirtualPort(direct);
                }
                if (parts[1].equalsIgnoreCase("connect") && parts.length >= 3) {
                    Integer p = parsePort(parts[2]);
                    return (p == null) ? null : new TransferTarget.VirtualPort(p);
                }
                return null;
            }
            default -> {
                return null;
            }
        }
    }

    private static Integer parsePort(String s) {
        try {
            int v = Integer.parseInt(s);
            return (v >= 0 && v <= 65535) ? v : null;
        } catch (NumberFormatException e) {
            return null;
        }
    }

    /**
     * The pure transfer-admission policy. First failing check wins: not-found → already-there →
     * incompatible-version → backend-unavailable → otherwise Proceed (or an internal-error reject if the
     * resolved name/port are somehow missing).
     */
    public static TransferDecision decide(TransferTarget target, TargetFacts facts) {
        if (!facts.exists()) {
            return TransferDecision.reject("Сервер не найден");
        }
        if (facts.alreadyThere()) {
            return TransferDecision.reject("Вы уже на этом сервере");
        }
        if (!facts.acceptsClient()) {
            return TransferDecision.reject("Ваша версия клиента не поддерживается этим сервером");
        }
        if (!facts.backendAvailable()) {
            return TransferDecision.reject("Сервер сейчас недоступен — остаётесь в лимбо");
        }
        if (facts.serverName() != null && facts.virtualPort() != null) {
            return new TransferDecision.Proceed(facts.serverName(), facts.virtualPort());
        }
        return TransferDecision.reject("Внутренняя ошибка: адрес целевого сервера неизвестен");
    }

    /**
     * Generic bidirectional data-plane relay {@code a <-> b}. Copies both directions until either side
     * closes (closing one tears down the whole relay, as a proxy should). Returns {@code [aToB, bToA]} byte
     * counts. A disconnect is a normal end, not an error.
     */
    public static long[] pump(InputStream aIn, OutputStream aOut, InputStream bIn, OutputStream bOut)
            throws InterruptedException {
        AtomicLong aToB = new AtomicLong();
        AtomicLong bToA = new AtomicLong();
        Runnable closeAll = () -> {
            closeQuietly(aIn);
            closeQuietly(aOut);
            closeQuietly(bIn);
            closeQuietly(bOut);
        };
        Thread t1 = Thread.ofVirtual().start(() -> copyHalf(aIn, bOut, aToB, closeAll));
        Thread t2 = Thread.ofVirtual().start(() -> copyHalf(bIn, aOut, bToA, closeAll));
        t1.join();
        t2.join();
        return new long[]{aToB.get(), bToA.get()};
    }

    private static void copyHalf(InputStream in, OutputStream out, AtomicLong counter, Runnable closeAll) {
        byte[] buf = new byte[8 * 1024];
        try {
            int n;
            while ((n = in.read(buf)) != -1) {
                out.write(buf, 0, n);
                out.flush();
                counter.addAndGet(n);
            }
        } catch (Exception ignored) {
            // disconnect / closed stream = normal end of this direction
        } finally {
            // Tear down the whole relay so the other direction unblocks too.
            closeAll.run();
        }
    }

    private static void closeQuietly(AutoCloseable c) {
        try {
            c.close();
        } catch (Exception ignored) {
            // best effort
        }
    }
}
