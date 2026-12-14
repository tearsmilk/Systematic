// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.protocol;

/**
 * Фаза соединения в протоколе Minecraft Java. ID пакетов интерпретируются относительно неё.
 *
 * <p>Клиент начинает в {@link #HANDSHAKE}, затем переходит в {@link #STATUS} (пинг из списка серверов)
 * или {@link #LOGIN}. С 1.20.2 (протокол 764+) после логина добавлена фаза {@link #CONFIGURATION}
 * перед {@link #PLAY}. Один и тот же id пакета означает разные пакеты в разных состояниях, поэтому
 * декодер обязан знать текущее состояние.
 *
 * <p>Порт Rust-энума {@code State} из {@code state.rs}.
 */
public enum ProtocolState {
    /** Первичное рукопожатие: клиент сообщает версию протокола и куда хочет перейти. */
    HANDSHAKE("handshake"),
    /** Пинг из списка серверов (MOTD, число игроков). */
    STATUS("status"),
    /** Аутентификация и, при необходимости, включение сжатия. */
    LOGIN("login"),
    /** 1.20.2+: обмен конфигурацией (реестры, ресурспак) перед входом в мир. */
    CONFIGURATION("configuration"),
    /** Игровой процесс. */
    PLAY("play");

    private final String label;

    ProtocolState(String label) {
        this.label = label;
    }

    /** Короткая метка для логов. */
    public String label() {
        return label;
    }
}
