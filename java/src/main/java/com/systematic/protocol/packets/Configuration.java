// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.packets;

import com.systematic.protocol.PacketBuffer;
import com.systematic.protocol.ProtocolDecodeException;
import com.systematic.protocol.nbt.Nbt;
import com.systematic.protocol.nbt.NbtWriter;
import java.io.ByteArrayOutputStream;
import java.util.List;

/**
 * Фаза Configuration (протокол 765), введена в 1.20.2. Порт {@code packets/configuration.rs}.
 *
 * <p>Клиентбаунд: {@code Disconnect} (0x01, текстовый компонент как сетевой NBT), {@code FinishConfiguration}
 * (0x02, пустой), {@code KeepAlive} (0x03, {@code i64}), {@code RegistryData} (0x05, сетевой NBT-компаунд).
 * Сервербаунд: {@code ClientInformation} (0x00), {@code PluginMessage} (0x01),
 * {@code FinishConfigurationAck} (0x02, пустой), {@code KeepAlive} (0x03, {@code i64}).
 */
public final class Configuration {

    /** Клиентбаунд {@code Disconnect} (0x01): причина как текстовый компонент (сетевой NBT). */
    public static final int DISCONNECT_ID = 0x01;
    /** Клиентбаунд {@code FinishConfiguration} (0x02): пустое тело. */
    public static final int FINISH_CONFIGURATION_ID = 0x02;
    /** Клиентбаунд {@code KeepAlive} (0x03): {@code i64}. */
    public static final int KEEP_ALIVE_ID = 0x03;
    /** Клиентбаунд {@code RegistryData} (0x05): сетевой NBT-компаунд с кодеком реестров/измерений. */
    public static final int REGISTRY_DATA_ID = 0x05;

    private Configuration() {
    }

    // ---- клиентбаунд ----------------------------------------------------------------------------

    /** Кодирует Disconnect из уже готовых байт NBT текстового компонента. */
    public static byte[] encodeDisconnectNbt(byte[] textComponentNbt) {
        return textComponentNbt.clone();
    }

    /** Удобно: Disconnect из простого текста ({@code {text:...}}). */
    public static byte[] encodeDisconnectText(String text) {
        return NbtWriter.textComponentNetwork(text);
    }

    /** {@code FinishConfiguration}: пустое тело; сервер просит клиента войти в Play. */
    public static byte[] encodeFinishConfiguration() {
        return new byte[0];
    }

    /** {@code KeepAlive} (0x03): {@code i64}. */
    public static byte[] encodeKeepAlive(long id) {
        PacketBuffer body = new PacketBuffer();
        body.writeLong(id);
        return body.toByteArray();
    }

    /**
     * {@code RegistryData} (0x05): сетевой NBT-компаунд. Здесь только кодирование переданных полей;
     * корректность самих данных реестра проверяется живым клиентом (см. доку крейта).
     */
    public static byte[] encodeRegistryData(List<Nbt.Field> fields) {
        ByteArrayOutputStream body = new ByteArrayOutputStream();
        NbtWriter.writeNetworkCompound(body, fields);
        return body.toByteArray();
    }

    // ---- сервербаунд ----------------------------------------------------------------------------

    /** Сервербаунд {@code ClientInformation} (0x00): настройки клиента. */
    public record ClientInformation(
            String locale,
            int viewDistance,
            int chatMode,
            boolean chatColors,
            int displayedSkinParts,
            int mainHand,
            boolean enableTextFiltering,
            boolean allowServerListings) {

        public static final int ID = 0x00;

        public static ClientInformation decode(byte[] body) {
            PacketBuffer r = PacketBuffer.wrap(body);
            try {
                String locale = r.readString(PacketBuffer.MAX_STRING_BYTES);
                int viewDistance = r.readSignedByte();
                int chatMode = r.readVarInt();
                boolean chatColors = r.readBoolean();
                int displayedSkinParts = r.readByte();
                int mainHand = r.readVarInt();
                boolean enableTextFiltering = r.readBoolean();
                boolean allowServerListings = r.readBoolean();
                return new ClientInformation(locale, viewDistance, chatMode, chatColors,
                        displayedSkinParts, mainHand, enableTextFiltering, allowServerListings);
            } catch (ProtocolDecodeException e) {
                return null;
            }
        }
    }

    /** Сервербаунд {@code PluginMessage} (0x01): канал (идентификатор) + произвольные данные (остаток тела). */
    public record PluginMessage(String channel, byte[] data) {
        public static final int ID = 0x01;

        public static PluginMessage decode(byte[] body) {
            PacketBuffer r = PacketBuffer.wrap(body);
            try {
                String channel = r.readString(PacketBuffer.MAX_STRING_BYTES);
                byte[] data = r.readRemaining();
                return new PluginMessage(channel, data);
            } catch (ProtocolDecodeException e) {
                return null;
            }
        }
    }

    /** Сервербаунд {@code FinishConfigurationAck} (0x02): пустое тело; клиент подтвердил вход в Play. */
    public static final int FINISH_CONFIGURATION_ACK_ID = 0x02;

    public static boolean decodeFinishConfigurationAck(byte[] body) {
        return body.length == 0;
    }

    /** Сервербаунд {@code KeepAlive} (0x03): эхо {@code i64}. */
    public record KeepAlive(long id) {
        public static final int ID = 0x03;

        public static KeepAlive decode(byte[] body) {
            PacketBuffer r = PacketBuffer.wrap(body);
            try {
                return new KeepAlive(r.readLong());
            } catch (ProtocolDecodeException e) {
                return null;
            }
        }
    }

    /** Толерантный приём незнакомого пакета: просто сохраняем id и сырое тело, ничего не разбирая. */
    public record RawPacket(int id, byte[] body) {
        public static RawPacket tolerant(int id, byte[] body) {
            return new RawPacket(id, body.clone());
        }
    }
}
