// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! # systematic-transfer — управление переходами игроков (этап 7)
//!
//! Шлюз (этап 5) принимает ванильного клиента и сажает его в **лимбо**. Когда игрок вводит
//! `/server <имя>` или `/vp connect <порт>`, ядро должно решить, переключать ли его на этот бэкенд.
//! Этот крейт — **чистая, тестируемая control-логика** такого решения плюс переиспользуемый
//! байтовый насос для data plane.
//!
//! Крейт сознательно **развязан** с ядром и шлюзом: он не зависит ни от `systematic-gateway`, ни от
//! `systematic-kernel`, не открывает сокетов и (кроме [`pump`]) не делает ввода-вывода. Ядро реализует
//! сид [`ServerDirectory`] поверх своей виртуальной сети и per-server списков принимаемых версий, а
//! шлюз дёргает его, когда игрок выполняет команду перехода.
//!
//! ## Что здесь есть
//!
//! - [`parse_command`] — разбор команды перехода из строки чата (чистая функция).
//! - [`decide`] — политика допуска: по [`TargetFacts`] выдаёт [`TransferDecision`] с причиной
//!   отказа **на русском** (чистая функция).
//! - [`ServerDirectory`] — объектно-безопасный сид (`Arc<dyn ServerDirectory>`), который связывает
//!   абстрактную цель перехода с конкретным состоянием ядра.
//! - [`pump`] — обобщённый двунаправленный релей `клиент ↔ бэкенд` для data plane.
//!
//! ## Что проверено headless, а что требует живого клиента
//!
//! Юнит/интеграционными тестами полностью покрыты: разбор команд ([`parse_command`]), политика
//! решения по всем веткам ([`decide`]) и байтовый насос ([`pump`], на парах [`tokio::io::duplex`]).
//!
//! **НЕ** в этом крейте и headless **не проверяемо**: собственно бесшовное переключение бэкенда —
//! подключение к loopback-порту бэкенда, login/forwarding-хендшейк, переигрывание
//! `JoinGame`/`Respawn` клиенту и последующий прокачка трафика через [`pump`]. Это живёт в сетевой
//! части шлюза и валидируется только живым клиентом (см. `ARCHITECTURE.md`, этап 7, и `RISKS.md`).
//! Данный крейт даёт лишь (a) разбор команды, (b) политику решения, (c) сид [`ServerDirectory`] и
//! (d) обобщённый насос — всё детерминированно и под тестами.

#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicU64, Ordering};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Куда игрок просит его перевести.
///
/// Цель абстрактна: это либо имя сервера (`/server prison`), либо виртуальный порт
/// (`/vp connect 1001`). Разрешение цели в конкретный бэкенд — задача [`ServerDirectory`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferTarget {
    /// Переход по имени сервера, как оно задано в конфиге (например `"prison"`).
    Name(String),
    /// Переход по виртуальному порту (логический адрес внутри Systematic, НЕ TCP-порт ОС).
    VirtualPort(u16),
}

/// Разбирает строку чата в [`TransferTarget`], если это команда перехода.
///
/// Чистая функция, без ввода-вывода. Правила:
/// - ведущий слэш необязателен: `"/server x"` и `"server x"` эквивалентны;
/// - слово команды регистронезависимо (`"/SERVER x"` == `"/server x"`);
/// - строка предварительно обрезается, лишние пробелы между токенами игнорируются;
/// - `"/server <имя>"` → [`TransferTarget::Name`]; `"/server"` без аргумента → `None`;
/// - `"/vp connect <порт>"` и `"/vp <порт>"` → [`TransferTarget::VirtualPort`];
/// - всё остальное (другая команда, мусор, непарсящийся порт) → `None`.
///
/// Имя сервера сохраняется как есть (регистр не меняется); его валидность проверяет ядро.
pub fn parse_command(line: &str) -> Option<TransferTarget> {
    // `split_whitespace` уже отбрасывает ведущие/хвостовые пробелы, так что отдельный `trim` не нужен.
    let mut parts = line.split_whitespace();

    let raw_cmd = parts.next()?;
    let cmd = raw_cmd.strip_prefix('/').unwrap_or(raw_cmd);
    let cmd = cmd.to_ascii_lowercase();

    match cmd.as_str() {
        "server" => {
            // Берём первый аргумент как имя; хвост (если есть) игнорируем.
            let name = parts.next()?;
            Some(TransferTarget::Name(name.to_string()))
        }
        "vp" => {
            let first = parts.next()?;
            if let Ok(port) = first.parse::<u16>() {
                // Форма "/vp 1001".
                Some(TransferTarget::VirtualPort(port))
            } else if first.eq_ignore_ascii_case("connect") {
                // Форма "/vp connect 1001".
                let port = parts.next()?;
                port.parse::<u16>().ok().map(TransferTarget::VirtualPort)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Факты о цели перехода, собранные ядром из виртуальной сети и конфига сервера.
///
/// Это вход для чистой политики [`decide`]: сбор фактов (I/O, состояние реестра) делает ядро, а
/// само решение остаётся детерминированным и тестируемым.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetFacts {
    /// Существует ли вообще такой сервер (есть в реестре/конфиге).
    pub exists: bool,
    /// Канонизированное имя сервера, если цель разрешена.
    pub server_name: Option<String>,
    /// Виртуальный порт сервера, если цель разрешена.
    pub virtual_port: Option<u16>,
    /// Доступен ли бэкенд сейчас (подключён + свежий heartbeat).
    pub backend_available: bool,
    /// Принимает ли бэкенд версию протокола данного клиента (нативно или через Via на бэкенде).
    pub accepts_client: bool,
    /// Находится ли игрок уже на этом сервере.
    pub already_there: bool,
}

/// Итог политики перехода.
///
/// Причина отказа ([`TransferDecision::Reject`]) всегда **на русском** и предназначена для показа
/// игроку.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferDecision {
    /// Переход разрешён на сервер `server` (виртуальный порт `virtual_port`).
    Proceed { server: String, virtual_port: u16 },
    /// Переход отклонён; `reason` — сообщение игроку на русском.
    Reject { reason: String },
}

impl TransferDecision {
    /// Удобный конструктор отказа.
    fn reject(reason: &str) -> Self {
        TransferDecision::Reject {
            reason: reason.to_string(),
        }
    }

    /// Разрешён ли переход.
    pub fn is_proceed(&self) -> bool {
        matches!(self, TransferDecision::Proceed { .. })
    }
}

/// Чистая политика допуска перехода.
///
/// Порядок проверок (первая сработавшая выигрывает):
/// 1. сервер не существует → отказ «Сервер не найден»;
/// 2. игрок уже там → отказ «Вы уже на этом сервере»;
/// 3. бэкенд не принимает версию клиента → отказ про версию клиента;
/// 4. бэкенд сейчас недоступен → отказ «…остаётесь в лимбо»;
/// 5. иначе — [`TransferDecision::Proceed`], если известны и имя, и виртуальный порт; если чего-то
///    из них нет — это внутренняя несогласованность, отказ с внутренней ошибкой (не паника).
///
/// `target` оставлен в сигнатуре для симметрии с [`ServerDirectory::resolve`] и будущего контекста
/// в сообщениях; само решение полностью определяется [`TargetFacts`].
pub fn decide(target: &TransferTarget, facts: &TargetFacts) -> TransferDecision {
    let _ = target;

    if !facts.exists {
        return TransferDecision::reject("Сервер не найден");
    }
    if facts.already_there {
        return TransferDecision::reject("Вы уже на этом сервере");
    }
    if !facts.accepts_client {
        return TransferDecision::reject("Ваша версия клиента не поддерживается этим сервером");
    }
    if !facts.backend_available {
        return TransferDecision::reject("Сервер сейчас недоступен — остаётесь в лимбо");
    }
    match (facts.server_name.clone(), facts.virtual_port) {
        (Some(server), Some(virtual_port)) => TransferDecision::Proceed {
            server,
            virtual_port,
        },
        _ => TransferDecision::reject("Внутренняя ошибка: адрес целевого сервера неизвестен"),
    }
}

/// Сид (seam) между абстрактной целью перехода и конкретным состоянием ядра.
///
/// Ядро реализует этот трейт поверх своей виртуальной сети (доступность, виртуальные порты) и
/// per-server списков принимаемых версий; шлюз держит реализацию как `Arc<dyn ServerDirectory>` и
/// вызывает [`resolve`](ServerDirectory::resolve), когда игрок выполнил команду перехода. Типичная
/// реализация собирает [`TargetFacts`] и делегирует в [`decide`].
///
/// Трейт **объектно-безопасен** (нет дженериков в методах, нет `Self` в возврате), поэтому его можно
/// хранить за `dyn`.
pub trait ServerDirectory: Send + Sync {
    /// Разрешает цель `target` для клиента с версией протокола `client_protocol` в решение о переходе.
    fn resolve(&self, target: &TransferTarget, client_protocol: i32) -> TransferDecision;
}

/// Ожидающий перехода игрок — маленький помощник для консоль-команды ядра «перевести игрока».
///
/// Крейт его не использует сам; он предоставлен ядру, чтобы носить пару «кого переводим / куда».
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    /// UUID игрока (строкой, как в реестре сессий шлюза).
    pub uuid: String,
    /// Запрошенная цель перехода.
    pub target: TransferTarget,
}

impl Pending {
    /// Создаёт запись об ожидающем переходе.
    pub fn new(uuid: impl Into<String>, target: TransferTarget) -> Self {
        Self {
            uuid: uuid.into(),
            target,
        }
    }
}

/// Обобщённый двунаправленный байтовый насос data plane: `a ↔ b`.
///
/// Копирует байты в обе стороны (`a → b` и `b → a`) до тех пор, пока **любая** из сторон не закроется;
/// закрытие одной стороны корректно завершает весь релей (как и положено прокси: ушёл клиент —
/// рвём бэкенд, и наоборот). По достижении EOF в направлении его приёмник получает `shutdown`
/// (полузакрытие записи), чтобы передать EOF дальше.
///
/// Возвращает пару `(байт a→b, байт b→a)`. Обрыв соединения (`BrokenPipe`/`ConnectionReset`/…) —
/// это штатное завершение релея, а не ошибка; наружу всплывают только настоящие ошибки ввода-вывода.
/// Паник нет.
///
/// Это и есть релей, который включается уже **после** установки соединения с бэкендом; установку
/// соединения и хендшейк этот крейт не делает (см. доки крейта).
pub async fn pump<A, B>(a: A, b: B) -> std::io::Result<(u64, u64)>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let (a_read, a_write) = tokio::io::split(a);
    let (b_read, b_write) = tokio::io::split(b);

    let a_to_b_bytes = AtomicU64::new(0);
    let b_to_a_bytes = AtomicU64::new(0);

    let a_to_b = copy_half(a_read, b_write, &a_to_b_bytes);
    let b_to_a = copy_half(b_read, a_write, &b_to_a_bytes);
    tokio::pin!(a_to_b, b_to_a);

    // Завершаемся, как только закончится ЛЮБОЕ направление: это рвёт весь релей.
    let result = tokio::select! {
        r = &mut a_to_b => r,
        r = &mut b_to_a => r,
    };
    result?;

    Ok((
        a_to_b_bytes.load(Ordering::Relaxed),
        b_to_a_bytes.load(Ordering::Relaxed),
    ))
}

/// Копирует один поток в другой, считая успешно переданные байты, и по EOF полузакрывает приёмник.
///
/// Обрыв соединения трактуется как штатный конец потока (возврат `Ok`), чтобы [`pump`] завершался
/// чисто, когда пир просто ушёл.
async fn copy_half<R, W>(mut reader: R, mut writer: W, counter: &AtomicU64) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buf = [0u8; 8 * 1024];
    loop {
        let n = match reader.read(&mut buf).await {
            Ok(0) => break, // EOF
            Ok(n) => n,
            Err(err) if is_disconnect(&err) => break,
            Err(err) => return Err(err),
        };
        match writer.write_all(&buf[..n]).await {
            Ok(()) => {}
            Err(err) if is_disconnect(&err) => break,
            Err(err) => return Err(err),
        }
        counter.fetch_add(n as u64, Ordering::Relaxed);
    }
    // Передаём EOF дальше; ошибку закрытия на уже оборванном соединении глотаем.
    let _ = writer.shutdown().await;
    tracing::trace!("направление релея завершено");
    Ok(())
}

/// Является ли ошибка ввода-вывода штатным обрывом соединения.
fn is_disconnect(err: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(
        err.kind(),
        BrokenPipe | ConnectionReset | ConnectionAborted | NotConnected | UnexpectedEof
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- parse_command ---

    #[test]
    fn parse_server_with_name() {
        assert_eq!(
            parse_command("/server prison"),
            Some(TransferTarget::Name("prison".to_string()))
        );
    }

    #[test]
    fn parse_server_without_slash() {
        assert_eq!(
            parse_command("server lobby"),
            Some(TransferTarget::Name("lobby".to_string()))
        );
    }

    #[test]
    fn parse_server_case_insensitive_command_preserves_name_case() {
        assert_eq!(
            parse_command("/SeRvEr Prison"),
            Some(TransferTarget::Name("Prison".to_string()))
        );
    }

    #[test]
    fn parse_server_trims_and_ignores_extra_whitespace() {
        assert_eq!(
            parse_command("   /server    prison   extra  "),
            Some(TransferTarget::Name("prison".to_string()))
        );
    }

    #[test]
    fn parse_server_without_argument_is_none() {
        assert_eq!(parse_command("/server"), None);
        assert_eq!(parse_command("server   "), None);
    }

    #[test]
    fn parse_vp_connect_form() {
        assert_eq!(
            parse_command("/vp connect 1001"),
            Some(TransferTarget::VirtualPort(1001))
        );
    }

    #[test]
    fn parse_vp_short_form() {
        assert_eq!(
            parse_command("/vp 1001"),
            Some(TransferTarget::VirtualPort(1001))
        );
    }

    #[test]
    fn parse_vp_without_slash_and_case() {
        assert_eq!(
            parse_command("VP CONNECT 1001"),
            Some(TransferTarget::VirtualPort(1001))
        );
        assert_eq!(
            parse_command("vp 1001"),
            Some(TransferTarget::VirtualPort(1001))
        );
    }

    #[test]
    fn parse_vp_connect_with_trailing_is_ignored() {
        assert_eq!(
            parse_command("/vp connect 1001 please"),
            Some(TransferTarget::VirtualPort(1001))
        );
    }

    #[test]
    fn parse_vp_boundary_ports() {
        assert_eq!(parse_command("/vp 0"), Some(TransferTarget::VirtualPort(0)));
        assert_eq!(
            parse_command("/vp 65535"),
            Some(TransferTarget::VirtualPort(65535))
        );
    }

    #[test]
    fn parse_vp_out_of_range_is_none() {
        assert_eq!(parse_command("/vp 65536"), None);
        assert_eq!(parse_command("/vp 999999"), None);
    }

    #[test]
    fn parse_vp_junk_argument_is_none() {
        assert_eq!(parse_command("/vp abc"), None);
        assert_eq!(parse_command("/vp connect abc"), None);
        assert_eq!(parse_command("/vp connect"), None);
        assert_eq!(parse_command("/vp"), None);
    }

    #[test]
    fn parse_non_transfer_commands_are_none() {
        assert_eq!(parse_command(""), None);
        assert_eq!(parse_command("   "), None);
        assert_eq!(parse_command("/"), None);
        assert_eq!(parse_command("/menu"), None);
        assert_eq!(parse_command("hello world"), None);
        assert_eq!(parse_command("/vpconnect 1001"), None);
        assert_eq!(parse_command("/serverprison"), None);
    }

    // --- decide ---

    /// Факты «всё хорошо, можно переходить».
    fn ok_facts() -> TargetFacts {
        TargetFacts {
            exists: true,
            server_name: Some("prison".to_string()),
            virtual_port: Some(1001),
            backend_available: true,
            accepts_client: true,
            already_there: false,
        }
    }

    fn target() -> TransferTarget {
        TransferTarget::Name("prison".to_string())
    }

    #[test]
    fn decide_not_found() {
        let facts = TargetFacts {
            exists: false,
            ..ok_facts()
        };
        assert_eq!(
            decide(&target(), &facts),
            TransferDecision::Reject {
                reason: "Сервер не найден".to_string()
            }
        );
    }

    #[test]
    fn decide_already_there() {
        let facts = TargetFacts {
            already_there: true,
            ..ok_facts()
        };
        assert_eq!(
            decide(&target(), &facts),
            TransferDecision::Reject {
                reason: "Вы уже на этом сервере".to_string()
            }
        );
    }

    #[test]
    fn decide_incompatible_version() {
        let facts = TargetFacts {
            accepts_client: false,
            ..ok_facts()
        };
        assert_eq!(
            decide(&target(), &facts),
            TransferDecision::Reject {
                reason: "Ваша версия клиента не поддерживается этим сервером".to_string()
            }
        );
    }

    #[test]
    fn decide_backend_unavailable() {
        let facts = TargetFacts {
            backend_available: false,
            ..ok_facts()
        };
        assert_eq!(
            decide(&target(), &facts),
            TransferDecision::Reject {
                reason: "Сервер сейчас недоступен — остаётесь в лимбо".to_string()
            }
        );
    }

    #[test]
    fn decide_proceed() {
        assert_eq!(
            decide(&target(), &ok_facts()),
            TransferDecision::Proceed {
                server: "prison".to_string(),
                virtual_port: 1001,
            }
        );
    }

    #[test]
    fn decide_missing_port_is_internal_error() {
        let facts = TargetFacts {
            virtual_port: None,
            ..ok_facts()
        };
        let decision = decide(&target(), &facts);
        assert!(matches!(decision, TransferDecision::Reject { .. }));
        assert!(!decision.is_proceed());
    }

    #[test]
    fn decide_missing_name_is_internal_error() {
        let facts = TargetFacts {
            server_name: None,
            ..ok_facts()
        };
        assert!(matches!(
            decide(&target(), &facts),
            TransferDecision::Reject { .. }
        ));
    }

    #[test]
    fn decide_order_not_found_wins_over_everything() {
        // Даже если прочие флаги «плохие», несуществование сервера имеет приоритет.
        let facts = TargetFacts {
            exists: false,
            server_name: None,
            virtual_port: None,
            backend_available: false,
            accepts_client: false,
            already_there: true,
        };
        assert_eq!(
            decide(&target(), &facts),
            TransferDecision::Reject {
                reason: "Сервер не найден".to_string()
            }
        );
    }

    // --- ServerDirectory (объектная безопасность + делегирование в decide) ---

    #[test]
    fn server_directory_is_object_safe_and_delegates() {
        use std::sync::Arc;

        struct FixedDirectory;
        impl ServerDirectory for FixedDirectory {
            fn resolve(&self, target: &TransferTarget, client_protocol: i32) -> TransferDecision {
                // Простейшая реализация: знаем только prison@1001, принимающий протокол 765.
                let facts = match target {
                    TransferTarget::Name(name) if name == "prison" => TargetFacts {
                        exists: true,
                        server_name: Some("prison".to_string()),
                        virtual_port: Some(1001),
                        backend_available: true,
                        accepts_client: client_protocol == 765,
                        already_there: false,
                    },
                    _ => TargetFacts {
                        exists: false,
                        server_name: None,
                        virtual_port: None,
                        backend_available: false,
                        accepts_client: false,
                        already_there: false,
                    },
                };
                decide(target, &facts)
            }
        }

        let dir: Arc<dyn ServerDirectory> = Arc::new(FixedDirectory);
        assert_eq!(
            dir.resolve(&TransferTarget::Name("prison".to_string()), 765),
            TransferDecision::Proceed {
                server: "prison".to_string(),
                virtual_port: 1001
            }
        );
        assert_eq!(
            dir.resolve(&TransferTarget::Name("prison".to_string()), 764),
            TransferDecision::Reject {
                reason: "Ваша версия клиента не поддерживается этим сервером".to_string()
            }
        );
        assert_eq!(
            dir.resolve(&TransferTarget::Name("ghost".to_string()), 765),
            TransferDecision::Reject {
                reason: "Сервер не найден".to_string()
            }
        );
    }

    #[test]
    fn pending_helper() {
        let p = Pending::new("uuid-1", TransferTarget::VirtualPort(1001));
        assert_eq!(p.uuid, "uuid-1");
        assert_eq!(p.target, TransferTarget::VirtualPort(1001));
    }

    // --- pump ---

    #[tokio::test]
    async fn pump_relays_both_directions_and_counts_bytes() {
        use std::time::Duration;

        let (mut client, a) = tokio::io::duplex(1024);
        let (mut backend, b) = tokio::io::duplex(1024);
        let handle = tokio::spawn(pump(a, b));

        // a -> b: клиент пишет, бэкенд получает.
        client.write_all(b"hello").await.unwrap();
        let mut got = [0u8; 5];
        backend.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, b"hello");

        // b -> a: бэкенд пишет, клиент получает.
        backend.write_all(b"hi there").await.unwrap();
        let mut got2 = [0u8; 8];
        client.read_exact(&mut got2).await.unwrap();
        assert_eq!(&got2, b"hi there");

        // Закрываем обе стороны — насос завершается.
        drop(client);
        drop(backend);

        let (a_to_b, b_to_a) = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("pump не должен зависать")
            .expect("задача не должна паниковать")
            .expect("pump не должен возвращать ошибку");
        assert_eq!(a_to_b, 5);
        assert_eq!(b_to_a, 8);
    }

    #[tokio::test]
    async fn pump_closing_one_side_ends_cleanly() {
        use std::time::Duration;

        let (mut client, a) = tokio::io::duplex(1024);
        let (mut backend, b) = tokio::io::duplex(1024);
        let handle = tokio::spawn(pump(a, b));

        client.write_all(b"data").await.unwrap();
        let mut got = [0u8; 4];
        backend.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, b"data");

        // Закрываем ТОЛЬКО одну сторону; бэкенд остаётся открытым.
        drop(client);

        let (a_to_b, b_to_a) = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("закрытие одной стороны должно завершить насос")
            .expect("задача не должна паниковать")
            .expect("pump не должен возвращать ошибку");
        assert_eq!(a_to_b, 4);
        assert_eq!(b_to_a, 0);

        // backend всё ещё жив как хэндл, но релей уже остановлен.
        drop(backend);
    }

    #[tokio::test]
    async fn pump_empty_streams_return_zero() {
        use std::time::Duration;

        let (client, a) = tokio::io::duplex(64);
        let (backend, b) = tokio::io::duplex(64);
        let handle = tokio::spawn(pump(a, b));

        drop(client);
        drop(backend);

        let (a_to_b, b_to_a) = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("pump не должен зависать")
            .unwrap()
            .unwrap();
        assert_eq!(a_to_b, 0);
        assert_eq!(b_to_a, 0);
    }
}
