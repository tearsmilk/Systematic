// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.packets;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.systematic.protocol.PacketBuffer;
import com.systematic.protocol.nbt.Nbt;
import java.nio.charset.StandardCharsets;
import java.util.List;
import org.junit.jupiter.api.Test;

/** Порт тестов {@code packets/configuration.rs}. */
class ConfigurationTest {

    @Test
    void keepAliveRoundTrip() {
        byte[] body = Configuration.encodeKeepAlive(-5);
        assertEquals(-5, Configuration.KeepAlive.decode(body).id());
    }

    @Test
    void finishConfigurationEmpty() {
        assertEquals(0, Configuration.encodeFinishConfiguration().length);
        assertTrue(Configuration.decodeFinishConfigurationAck(new byte[] {}));
        assertFalse(Configuration.decodeFinishConfigurationAck(new byte[] {9}));
    }

    @Test
    void pluginMessageDecode() {
        PacketBuffer body = new PacketBuffer();
        body.writeString("minecraft:brand");
        body.writeBytes("\u0007vanilla".getBytes(StandardCharsets.ISO_8859_1));
        Configuration.PluginMessage pm = Configuration.PluginMessage.decode(body.toByteArray());
        assertEquals("minecraft:brand", pm.channel());
        assertArrayEquals("\u0007vanilla".getBytes(StandardCharsets.ISO_8859_1), pm.data());
    }

    @Test
    void clientInformationDecode() {
        PacketBuffer body = new PacketBuffer();
        body.writeString("ru_ru");
        body.writeByte(10); // view distance (i8)
        body.writeVarInt(0); // chat mode
        body.writeByte(1); // chat colors
        body.writeByte(0x7f); // skin parts
        body.writeVarInt(1); // main hand = right
        body.writeByte(0); // text filtering
        body.writeByte(1); // server listings
        Configuration.ClientInformation ci = Configuration.ClientInformation.decode(body.toByteArray());
        assertEquals("ru_ru", ci.locale());
        assertEquals(10, ci.viewDistance());
        assertEquals(1, ci.mainHand());
        assertTrue(ci.allowServerListings());
    }

    @Test
    void disconnectTextIsNetworkNbt() {
        byte[] body = Configuration.encodeDisconnectText("bye");
        // начинается с корневого TAG_Compound без имени
        assertEquals(0x0a, body[0]);
    }

    @Test
    void registryDataIsNetworkNbt() {
        byte[] body = Configuration.encodeRegistryData(List.of(new Nbt.Field("x", new Nbt.Int(1))));
        assertEquals(0x0a, body[0]);
    }

    @Test
    void tolerantRawKeepsBytes() {
        Configuration.RawPacket raw = Configuration.RawPacket.tolerant(0x42, new byte[] {1, 2, 3});
        assertEquals(0x42, raw.id());
        assertArrayEquals(new byte[] {1, 2, 3}, raw.body());
    }
}
