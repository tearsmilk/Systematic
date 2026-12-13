//! Состояние соединения в протоколе Minecraft Java.
//!
//! Клиент начинает в [`State::Handshake`], затем переходит в [`State::Status`] (пинг из списка серверов)
//! или [`State::Login`]. С 1.20.2 (протокол 764+) после логина добавлена фаза [`State::Configuration`]
//! перед [`State::Play`]. Один и тот же id пакета означает разные пакеты в разных состояниях, поэтому
//! декодер обязан знать текущее состояние.

/// Фаза соединения. ID пакетов интерпретируются относительно неё.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum State {
    /// Первичное рукопожатие: клиент сообщает версию протокола и куда хочет перейти.
    Handshake,
    /// Пинг из списка серверов (MOTD, число игроков).
    Status,
    /// Аутентификация и, при необходимости, включение сжатия.
    Login,
    /// 1.20.2+: обмен конфигурацией (реестры, ресурспак) перед входом в мир.
    Configuration,
    /// Игровой процесс.
    Play,
}

impl State {
    /// Короткая метка для логов.
    pub fn label(self) -> &'static str {
        match self {
            State::Handshake => "handshake",
            State::Status => "status",
            State::Login => "login",
            State::Configuration => "configuration",
            State::Play => "play",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(State::Handshake.label(), "handshake");
        assert_eq!(State::Play.label(), "play");
        assert_ne!(State::Status, State::Login);
    }
}
