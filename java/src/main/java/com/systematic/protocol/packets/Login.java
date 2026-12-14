// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.packets;

import com.systematic.protocol.PacketBuffer;
import com.systematic.protocol.ProtocolDecodeException;
import java.util.List;
import java.util.UUID;

/**
 * Фаза Login (протокол 765). Порт {@code packets/login.rs}.
 *
 * <p>Сервербаунд: {@code LoginStart} (0x00: имя + UUID), {@code LoginAcknowledged} (0x03, пустой).
 * Клиентбаунд: {@code Disconnect} (0x00, JSON-строка), {@code SetCompression} (0x03, VarInt-порог),
 * {@code LoginSuccess} (0x02).
 *
 * <p>Внимание к версии: в 765 {@code LoginSuccess} — это {@code uuid}, {@code name}, массив свойств
 * (VarInt-счётчик + элементы). Завершающего булева {@code strict_error_handling} в 765 НЕТ (он появился
 * в 1.20.5 / протокол 766).
 */
public final class Login {

    /** Клиентбаунд {@code Disconnect} (0x00): причина как JSON-строка (текстовый компонент). */
    public static final int DISCONNECT_ID = 0x00;
    /** Клиентбаунд {@code SetCompression} (0x03): порог сжатия (VarInt). Значение {@code < 0} отключает. */
    public static final int SET_COMPRESSION_ID = 0x03;
    /** Клиентбаунд {@code LoginSuccess} (0x02). */
    public static final int LOGIN_SUCCESS_ID = 0x02;

    private Login() {
    }

    /** Сервербаунд {@code LoginStart} (0x00): имя игрока и его UUID. */
    public record LoginStart(String name, UUID uuid) {
        public static final int ID = 0x00;

        public static LoginStart decode(byte[] body) {
            PacketBuffer r = PacketBuffer.wrap(body);
            try {
                String name = r.readString(PacketBuffer.MAX_STRING_BYTES);
                UUID uuid = r.readUuid();
                return new LoginStart(name, uuid);
            } catch (ProtocolDecodeException e) {
                return null;
            }
        }
    }

    /** Сервербаунд {@code LoginAcknowledged} (0x03): пустое тело; клиент подтверждает переход в Configuration. */
    public static final int LOGIN_ACKNOWLEDGED_ID = 0x03;

    public static boolean decodeLoginAcknowledged(byte[] body) {
        return body.length == 0;
    }

    /**
     * Одно свойство профиля (для forwarding скина/подписи), используется в {@code LoginSuccess}.
     * {@code signature == null} означает отсутствие подписи (Rust {@code Option::None}).
     */
    public record Property(String name, String value, String signature) {
    }

    /** Кодирует {@code Disconnect}: причина как JSON-строка. */
    public static byte[] encodeDisconnect(String reasonJson) {
        PacketBuffer body = new PacketBuffer();
        body.writeString(reasonJson);
        return body.toByteArray();
    }

    /** Кодирует {@code SetCompression}: порог сжатия (VarInt). */
    public static byte[] encodeSetCompression(int threshold) {
        PacketBuffer body = new PacketBuffer();
        body.writeVarInt(threshold);
        return body.toByteArray();
    }

    /**
     * Кодирует {@code LoginSuccess} для 765: {@code uuid}, {@code name}, VarInt-счётчик свойств, затем
     * свойства. Хвостового булева в 765 нет.
     */
    public static byte[] encodeLoginSuccess(UUID uuid, String name, List<Property> properties) {
        PacketBuffer body = new PacketBuffer();
        body.writeUuid(uuid);
        body.writeString(name);
        body.writeVarInt(properties.size());
        for (Property p : properties) {
            body.writeString(p.name());
            body.writeString(p.value());
            if (p.signature() != null) {
                body.writeBoolean(true);
                body.writeString(p.signature());
            } else {
                body.writeBoolean(false);
            }
        }
        return body.toByteArray();
    }
}
