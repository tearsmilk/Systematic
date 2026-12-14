// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! # systematic-gateway — Minecraft-шлюз и лимбо (этап 5, data plane)
//!
//! Единственная публичная точка входа по TCP. Ванильный клиент 1.20.4 (протокол 765) подключается, шлюз
//! отвечает на пинг из списка серверов (Status), логинит игрока (offline-mode) и держит его в собственном
//! **лимбо** — пустом мире, где игрок заморожен, — с приветствием. Бэкенд-маршрутизации пока нет (адаптеры
//! — этап 6, переходы — этап 7): лимбо и есть «посадочная площадка».
//!
//! Весь протокол реализован в [`systematic_mc_protocol`]; здесь — конечный автомат соединения, реестр
//! активных сессий и offline-mode UUID (version-3, MD5 от `OfflinePlayer:<name>`, см. [`offline_uuid`]).
//!
//! ## Что проверено headless, а что требует живого клиента
//!
//! Интеграционными тестами (сырой TCP к локальному слушателю) покрыты: round-trip Status, offline-Login с
//! эталонным UUID и ворота по версии протокола. Фазы Configuration/Play/лимбо реализованы ПО СПЕЦИФИКАЦИИ,
//! но факт входа реального клиента в мир headless не проверяется — это валидируется живым клиентом.
//!
//! ## Online-mode
//!
//! Полноценная онлайн-аутентификация (шифрование + Mojang sessionserver) НЕ реализована. Если
//! `online_mode = true`, шлюз один раз логирует предупреждение и продолжает в offline-mode — без подделки
//! аутентификации.

pub mod capture;
mod connection;
mod md5;
mod registry;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::net::TcpListener;

pub use capture::{CaptureCache, CapturedLogin};
pub use md5::{format_uuid, offline_uuid};

/// Конфигурация шлюза.
#[derive(Clone, Debug)]
pub struct GatewayConfig {
    /// MOTD в списке серверов.
    pub motd: String,
    /// Заявленный максимум игроков (для пинга и LoginPlay).
    pub max_players: i32,
    /// Включён ли online-mode. Полная онлайн-аутентификация НЕ реализована: при `true` шлюз
    /// предупреждает и продолжает в offline-mode.
    pub online_mode: bool,
    /// Порог сжатия пакетов: `Some(n)` — включить сжатие (SetCompression) с порогом `n` байт.
    pub compression_threshold: Option<usize>,
    /// Capture-limbo: если задан, адрес (loopback) бэкенда, у которого захватывается логин для клиентов
    /// того же протокола. `None` — только встроенное лимбо 765. См. [`capture`].
    pub capture_backend: Option<SocketAddr>,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        Self {
            motd: "Systematic".to_string(),
            max_players: 100,
            online_mode: false,
            compression_threshold: None,
            capture_backend: None,
        }
    }
}

/// Клонируемый дескриптор общего реестра сессий. Внутри `Arc<Mutex<..>>`, поэтому клоны делят состояние.
///
/// Ядро (console-команда списка игроков) читает его через [`SessionsHandle::list`].
#[derive(Clone, Default)]
pub struct SessionsHandle {
    inner: Arc<Mutex<HashMap<String, String>>>,
}

impl SessionsHandle {
    /// Новый пустой реестр.
    pub fn new() -> Self {
        Self::default()
    }

    /// Регистрирует игрока (ключ — UUID-строка, значение — имя). Повторный UUID перезаписывается.
    pub fn add(&self, name: &str, uuid: &str) {
        if let Ok(mut map) = self.inner.lock() {
            map.insert(uuid.to_string(), name.to_string());
        }
    }

    /// Снимает регистрацию игрока по UUID-строке.
    pub fn remove(&self, uuid: &str) {
        if let Ok(mut map) = self.inner.lock() {
            map.remove(uuid);
        }
    }

    /// Список активных сессий как пары `(имя, uuid)`. Порядок не гарантируется.
    pub fn list(&self) -> Vec<(String, String)> {
        match self.inner.lock() {
            Ok(map) => map
                .iter()
                .map(|(uuid, name)| (name.clone(), uuid.clone()))
                .collect(),
            // Отравленный mutex не роняет шлюз — возвращаем пустой список.
            Err(_) => Vec::new(),
        }
    }
}

/// Владеющий реестр сессий. Раздаёт клонируемые [`SessionsHandle`].
#[derive(Default)]
pub struct Sessions {
    handle: SessionsHandle,
}

impl Sessions {
    /// Новый пустой реестр сессий.
    pub fn new() -> Self {
        Self::default()
    }

    /// Клонируемый дескриптор на тот же общий реестр.
    pub fn handle(&self) -> SessionsHandle {
        self.handle.clone()
    }
}

/// Minecraft-шлюз: accept-луп + общий реестр сессий.
/// A directory that always refuses transfers (default when the kernel wires none).
pub struct NoDirectory;
impl systematic_transfer::ServerDirectory for NoDirectory {
    fn resolve(
        &self,
        _t: &systematic_transfer::TransferTarget,
        _p: i32,
    ) -> systematic_transfer::TransferDecision {
        systematic_transfer::TransferDecision::Reject {
            reason: "переходы между серверами сейчас недоступны".to_string(),
        }
    }
}

pub struct Gateway {
    cfg: GatewayConfig,
    sessions: Sessions,
    directory: std::sync::Arc<dyn systematic_transfer::ServerDirectory>,
    /// Общий кэш захваченного логина (один захват на процесс).
    capture: CaptureCache,
}

impl Gateway {
    /// Создаёт шлюз с заданной конфигурацией.
    pub fn new(cfg: GatewayConfig) -> Self {
        Self {
            cfg,
            sessions: Sessions::new(),
            directory: std::sync::Arc::new(NoDirectory),
            capture: CaptureCache::new(),
        }
    }

    /// Creates a gateway whose /server transfer commands are resolved by `directory` (the kernel's view of the
    /// virtual network and per-server accepted client versions).
    pub fn with_directory(
        cfg: GatewayConfig,
        directory: std::sync::Arc<dyn systematic_transfer::ServerDirectory>,
    ) -> Self {
        Self {
            cfg,
            sessions: Sessions::new(),
            directory,
            capture: CaptureCache::new(),
        }
    }

    /// Дескриптор общего реестра сессий (для ядра/консоли).
    pub fn sessions(&self) -> SessionsHandle {
        self.sessions.handle()
    }

    /// Accept-луп: по задаче на соединение, пока слушатель не вернёт ошибку.
    pub async fn serve(self, listener: TcpListener) {
        let cfg = Arc::new(self.cfg);
        let sessions = self.sessions.handle();
        let directory = self.directory;
        let capture = self.capture;
        loop {
            match listener.accept().await {
                Ok((stream, peer)) => {
                    tracing::debug!(%peer, "новое подключение");
                    let cfg = Arc::clone(&cfg);
                    let sessions = sessions.clone();
                    let directory = Arc::clone(&directory);
                    let capture = capture.clone();
                    tokio::spawn(async move {
                        if let Err(err) =
                            connection::handle_connection(stream, cfg, sessions, directory, capture)
                                .await
                        {
                            tracing::debug!(error = %err, "соединение завершилось с ошибкой");
                        }
                    });
                }
                Err(err) => {
                    tracing::error!(error = %err, "accept вернул ошибку; останавливаем accept-луп");
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_default_is_sensible() {
        let c = GatewayConfig::default();
        assert_eq!(c.motd, "Systematic");
        assert!(!c.online_mode);
        assert_eq!(c.compression_threshold, None);
        assert!(c.max_players > 0);
    }

    #[test]
    fn sessions_add_remove_list() {
        let s = Sessions::new();
        let h = s.handle();
        let h2 = h.clone();
        assert!(h.list().is_empty());

        h.add("Notch", "b50ad385-829d-3141-a216-7e7d7539ba7f");
        // Клон делит то же состояние.
        let listed = h2.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(
            listed[0],
            (
                "Notch".to_string(),
                "b50ad385-829d-3141-a216-7e7d7539ba7f".to_string()
            )
        );

        h2.remove("b50ad385-829d-3141-a216-7e7d7539ba7f");
        assert!(h.list().is_empty());
    }
}
