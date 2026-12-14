// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.packets;

import com.systematic.protocol.PacketBuffer;
import com.systematic.protocol.ProtocolDecodeException;
import com.systematic.protocol.nbt.NbtWriter;
import java.util.List;

/**
 * Фаза Play (протокол 765). Шлюз в лимбо ТОЛЬКО пишет клиентбаунд-пакеты (encode) и читает немного
 * сервербаунд (KeepAlive), остальное толерантно игнорирует. Порт {@code packets/play.rs}.
 *
 * <p>Внимание к версии: id пакетов Play специфичны для 765 и сверены с таблицей протокола 1.20.4.
 */
public final class Play {

    /** Клиентбаунд {@code Login (play)} (0x29 в протоколе 765). */
    public static final int LOGIN_PLAY_ID = 0x29;
    /** Клиентбаунд {@code KeepAlive} (0x24 в протоколе 765). */
    public static final int KEEP_ALIVE_ID = 0x24;
    /** Клиентбаунд {@code Disconnect (play)} (0x1B в протоколе 765): причина как текстовый компонент (NBT). */
    public static final int DISCONNECT_ID = 0x1B;
    /** Клиентбаунд {@code System Chat Message} (0x69 в протоколе 765). */
    public static final int SYSTEM_CHAT_ID = 0x69;
    /** Клиентбаунд {@code Synchronize Player Position} (0x3E в протоколе 765). */
    public static final int SYNC_PLAYER_POSITION_ID = 0x3E;

    private Play() {
    }

    /**
     * Параметры клиентбаунд {@code Login (play)} для 765.
     *
     * <p>Раскладка полей: entity_id {@code i32}, is_hardcore {@code bool}, массив имён измерений
     * (VarInt + строки), max_players VarInt, view_distance VarInt, simulation_distance VarInt,
     * reduced_debug {@code bool}, enable_respawn_screen {@code bool}, do_limited_crafting {@code bool},
     * dimension_type (String), dimension_name (String), hashed_seed {@code i64}, game_mode {@code u8},
     * previous_game_mode {@code i8}, is_debug {@code bool}, is_flat {@code bool}, has_death_location
     * {@code bool} (здесь всегда {@code false}, поля смерти не пишем), portal_cooldown VarInt.
     */
    public record LoginPlay(
            int entityId,
            boolean isHardcore,
            List<String> dimensionNames,
            int maxPlayers,
            int viewDistance,
            int simulationDistance,
            boolean reducedDebugInfo,
            boolean enableRespawnScreen,
            boolean doLimitedCrafting,
            String dimensionType,
            String dimensionName,
            long hashedSeed,
            int gameMode,
            int previousGameMode,
            boolean isDebug,
            boolean isFlat,
            int portalCooldown) {

        public static final int ID = LOGIN_PLAY_ID;

        public byte[] encode() {
            PacketBuffer body = new PacketBuffer();
            body.writeInt(entityId);
            body.writeBoolean(isHardcore);
            body.writeVarInt(dimensionNames.size());
            for (String name : dimensionNames) {
                body.writeString(name);
            }
            body.writeVarInt(maxPlayers);
            body.writeVarInt(viewDistance);
            body.writeVarInt(simulationDistance);
            body.writeBoolean(reducedDebugInfo);
            body.writeBoolean(enableRespawnScreen);
            body.writeBoolean(doLimitedCrafting);
            body.writeString(dimensionType);
            body.writeString(dimensionName);
            body.writeLong(hashedSeed);
            body.writeByte(gameMode);
            body.writeByte(previousGameMode);
            body.writeBoolean(isDebug);
            body.writeBoolean(isFlat);
            body.writeBoolean(false); // has_death_location = false -> поля смерти не пишем
            body.writeVarInt(portalCooldown);
            return body.toByteArray();
        }
    }

    /** Клиентбаунд {@code KeepAlive} (0x24): {@code i64}. */
    public static byte[] encodeKeepAlive(long id) {
        PacketBuffer body = new PacketBuffer();
        body.writeLong(id);
        return body.toByteArray();
    }

    /** Клиентбаунд {@code Disconnect (play)} (0x1B): причина как текстовый компонент (сетевой NBT). */
    public static byte[] encodeDisconnectText(String text) {
        return NbtWriter.textComponentNetwork(text);
    }

    /**
     * Клиентбаунд {@code System Chat Message} (0x69): текстовый компонент (сетевой NBT) + флаг overlay
     * (action bar).
     */
    public static byte[] encodeSystemChat(String text, boolean overlay) {
        PacketBuffer body = new PacketBuffer();
        body.writeBytes(NbtWriter.textComponentNetwork(text));
        body.writeBoolean(overlay);
        return body.toByteArray();
    }

    /** Клиентбаунд {@code Synchronize Player Position} (0x3E), минимальная форма. */
    public static byte[] encodeSyncPlayerPosition(
            double x, double y, double z, float yaw, float pitch, int flags, int teleportId) {
        PacketBuffer body = new PacketBuffer();
        body.writeDouble(x);
        body.writeDouble(y);
        body.writeDouble(z);
        body.writeFloat(yaw);
        body.writeFloat(pitch);
        body.writeByte(flags);
        body.writeVarInt(teleportId);
        return body.toByteArray();
    }

    /** Сервербаунд {@code KeepAlive} (0x15 в протоколе 765): эхо {@code i64}. */
    public record ServerboundKeepAlive(long id) {
        public static final int ID = 0x15;

        public static ServerboundKeepAlive decode(byte[] body) {
            PacketBuffer r = PacketBuffer.wrap(body);
            try {
                return new ServerboundKeepAlive(r.readLong());
            } catch (ProtocolDecodeException e) {
                return null;
            }
        }
    }

    /**
     * Толерантный приём любого сервербаунд-пакета Play, который шлюзу не нужно разбирать: сохраняет id
     * и тело.
     */
    public record RawServerbound(int id, byte[] body) {
        public static RawServerbound readAndIgnore(int id, byte[] body) {
            return new RawServerbound(id, body.clone());
        }
    }
}
