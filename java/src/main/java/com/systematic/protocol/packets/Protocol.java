// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol.packets;

/**
 * Версия протокола этого модуля. Порт констант из {@code packets/mod.rs}.
 *
 * <p>Реализована единственная версия — 765 (Minecraft 1.20.4). Константы id пакетов и раскладка полей
 * специфичны для неё и разложены по фазам ({@link Handshake}, {@link Status}, {@link Login},
 * {@link Configuration}, {@link Play}).
 */
public final class Protocol {

    /** Целевая версия протокола (765 = Minecraft 1.20.4). */
    public static final int PROTOCOL_VERSION = 765;
    /** Человекочитаемое имя версии. */
    public static final String VERSION_NAME = "1.20.4";

    private Protocol() {
    }
}
