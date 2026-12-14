// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.packets;

import com.systematic.protocol.PacketBuffer;
import com.systematic.protocol.ProtocolDecodeException;

/**
 * Фаза Status (протокол 765): пинг из списка серверов. Порт {@code packets/status.rs}.
 *
 * <p>Сервербаунд: {@code StatusRequest} (0x00, пустой), {@code PingRequest} (0x01, {@code i64}).
 * Клиентбаунд: {@code StatusResponse} (0x00, JSON-строка), {@code PongResponse} (0x01, {@code i64}).
 */
public final class Status {

    /** Сервербаунд {@code StatusRequest} (0x00). */
    public static final int STATUS_REQUEST_ID = 0x00;
    /** Сервербаунд {@code PingRequest} (0x01). */
    public static final int PING_REQUEST_ID = 0x01;
    /** Клиентбаунд {@code StatusResponse} (0x00): JSON-строка статуса. */
    public static final int STATUS_RESPONSE_ID = 0x00;
    /** Клиентбаунд {@code PongResponse} (0x01): эхо {@code i64}. */
    public static final int PONG_RESPONSE_ID = 0x01;

    private Status() {
    }

    /** Сервербаунд {@code StatusRequest} (0x00) — пустое тело; {@code true}, если тело пустое. */
    public static boolean decodeStatusRequest(byte[] body) {
        return body.length == 0;
    }

    /** Сервербаунд {@code PingRequest} (0x01): произвольное {@code i64}, которое надо вернуть в Pong. */
    public record PingRequest(long payload) {
        public static final int ID = PING_REQUEST_ID;

        public static PingRequest decode(byte[] body) {
            PacketBuffer r = PacketBuffer.wrap(body);
            try {
                return new PingRequest(r.readLong());
            } catch (ProtocolDecodeException e) {
                return null;
            }
        }
    }

    /** Кодирует {@code StatusResponse}: одна строка (JSON). */
    public static byte[] encodeStatusResponse(String json) {
        PacketBuffer body = new PacketBuffer();
        body.writeString(json);
        return body.toByteArray();
    }

    /** Кодирует {@code PongResponse}: эхо {@code i64} из {@code PingRequest}. */
    public static byte[] encodePongResponse(long payload) {
        PacketBuffer body = new PacketBuffer();
        body.writeLong(payload);
        return body.toByteArray();
    }

    /**
     * Собирает стандартный JSON статуса вручную (без JSON-библиотеки):
     * {@code {"version":{...},"players":{...,"sample":[]},"description":{"text":...}}}.
     */
    public static String statusJson(String versionName, int protocol, int max, int online, String motd) {
        return "{\"version\":{\"name\":\"" + jsonEscape(versionName) + "\",\"protocol\":" + protocol + "},"
                + "\"players\":{\"max\":" + max + ",\"online\":" + online + ",\"sample\":[]},"
                + "\"description\":{\"text\":\"" + jsonEscape(motd) + "\"}}";
    }

    /** Экранирует строку для вставки в JSON (минимально достаточно для имён версий и MOTD). */
    static String jsonEscape(String s) {
        StringBuilder out = new StringBuilder(s.length() + 2);
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '"' -> out.append("\\\"");
                case '\\' -> out.append("\\\\");
                case '\n' -> out.append("\\n");
                case '\r' -> out.append("\\r");
                case '\t' -> out.append("\\t");
                case '\b' -> out.append("\\b");
                case '\f' -> out.append("\\f");
                default -> {
                    if (c < 0x20) {
                        out.append(String.format("\\u%04x", (int) c));
                    } else {
                        out.append(c);
                    }
                }
            }
        }
        return out.toString();
    }
}
