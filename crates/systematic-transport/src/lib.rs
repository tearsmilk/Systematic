// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Internal transport abstraction for Systematic's **control plane** (ICP).
//!
//! This crate is the carrier under [`systematic-ipc`](../systematic_ipc/index.html): it gives the control plane
//! a uniform byte stream regardless of whether the peer is reached over a Unix Domain Socket or a loopback TCP
//! connection. It deliberately knows nothing about the ICP framing or about Minecraft packets.
//!
//! # Две плоскости
//!
//! Systematic separates the **control plane** (Systematic ↔ adapters: register, heartbeat, metrics, console,
//! commands, transfer orchestration, lifecycle) from the **data plane** (real Minecraft packets between client,
//! gateway and backend). This transport serves the *control plane only*.
//!
//! # Выбор транспорта
//!
//! On Linux the primary transport is a **Unix Domain Socket** ([`Endpoint::Unix`]). A **local TCP** endpoint
//! ([`Endpoint::Tcp`]) is the fallback / development transport and is pinned to loopback (`127.0.0.1`): it is
//! never exposed to the internet. Any non-loopback host is rejected and replaced with `127.0.0.1`, with a
//! warning in the log.
//!
//! # Чистая логика против ввода-вывода
//!
//! [`parse_endpoint`] is pure string logic and is unit-tested. [`Listener`], [`Conn`], [`connect`] perform real
//! OS I/O (binding/connecting sockets) and are integration-tested on `127.0.0.1` and a temporary Unix path.

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll};

use systematic_api::{Error, Result};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};

/// Where a control-plane transport lives.
///
/// Either a filesystem path for a Unix Domain Socket, or a (loopback) TCP socket address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// A Unix Domain Socket at the given filesystem path (Linux primary transport).
    Unix(PathBuf),
    /// A TCP socket address; always forced to loopback (`127.0.0.1`) when bound.
    Tcp(SocketAddr),
}

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Endpoint::Unix(path) => write!(f, "unix:{}", path.display()),
            Endpoint::Tcp(addr) => write!(f, "tcp:{addr}"),
        }
    }
}

/// Parses an endpoint string into an [`Endpoint`]. **Pure** — no I/O.
///
/// Accepted forms:
/// - `"unix:/run/systematic/icp.sock"` → [`Endpoint::Unix`]
/// - `"tcp:127.0.0.1:9999"` → [`Endpoint::Tcp`]
///
/// Any other shape returns [`Error::Config`] with a Russian message. Untrusted / malformed input never panics.
pub fn parse_endpoint(s: &str) -> Result<Endpoint> {
    let s = s.trim();
    if let Some(path) = s.strip_prefix("unix:") {
        if path.is_empty() {
            return Err(Error::Config(
                "пустой путь в unix-эндпоинте (ожидается unix:/path)".into(),
            ));
        }
        Ok(Endpoint::Unix(PathBuf::from(path)))
    } else if let Some(addr) = s.strip_prefix("tcp:") {
        let parsed: SocketAddr = addr.parse().map_err(|_| {
            Error::Config(format!(
                "неверный TCP-адрес {addr:?} (ожидается tcp:127.0.0.1:9999)"
            ))
        })?;
        Ok(Endpoint::Tcp(parsed))
    } else {
        Err(Error::Config(format!(
            "неизвестный транспорт в {s:?} (ожидается unix:/path или tcp:host:port)"
        )))
    }
}

/// Forces a TCP address onto loopback, warning if it was not already.
fn force_loopback(addr: SocketAddr) -> SocketAddr {
    if addr.ip().is_loopback() {
        addr
    } else {
        let forced = SocketAddr::new(std::net::Ipv4Addr::LOCALHOST.into(), addr.port());
        tracing::warn!(
            "TCP-эндпоинт {addr} не является loopback; заменён на {forced} (наружу не открываем)"
        );
        forced
    }
}

/// A bound server socket (Unix Domain Socket or loopback TCP).
///
/// A [`Listener`] performs real OS I/O. On [`Drop`], a Unix listener removes its socket file (best-effort).
pub struct Listener {
    inner: ListenerInner,
    endpoint: Endpoint,
}

enum ListenerInner {
    #[cfg(unix)]
    Unix(UnixListener),
    Tcp(TcpListener),
}

impl Listener {
    /// Binds a server socket for the given endpoint.
    ///
    /// - **Unix**: a stale socket file at the path is removed first; after binding, the socket file is made
    ///   `0700`-ish (owner-only) on a best-effort basis.
    /// - **Tcp**: the host is forced to `127.0.0.1` (never public). Port `0` binds an ephemeral port; the real
    ///   address is then readable via [`Listener::endpoint`].
    pub async fn bind(ep: &Endpoint) -> io::Result<Listener> {
        match ep {
            Endpoint::Unix(path) => Self::bind_unix(path).await,
            Endpoint::Tcp(addr) => {
                let addr = force_loopback(*addr);
                let listener = TcpListener::bind(addr).await?;
                let local = listener.local_addr()?;
                tracing::debug!("control-plane слушает tcp:{local}");
                Ok(Listener {
                    inner: ListenerInner::Tcp(listener),
                    endpoint: Endpoint::Tcp(local),
                })
            }
        }
    }

    #[cfg(unix)]
    async fn bind_unix(path: &std::path::Path) -> io::Result<Listener> {
        // Remove a stale socket file so re-bind after an unclean exit succeeds.
        if let Err(e) = std::fs::remove_file(path) {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!(
                    "не удалось удалить устаревший сокет {}: {e}",
                    path.display()
                );
            }
        }
        let listener = UnixListener::bind(path)?;
        // Best-effort: restrict the socket to the owner (0700). Failure is not fatal.
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)) {
                tracing::warn!("не удалось выставить права 0700 на {}: {e}", path.display());
            }
        }
        tracing::debug!("control-plane слушает unix:{}", path.display());
        Ok(Listener {
            inner: ListenerInner::Unix(listener),
            endpoint: Endpoint::Unix(path.to_path_buf()),
        })
    }

    #[cfg(not(unix))]
    async fn bind_unix(path: &std::path::Path) -> io::Result<Listener> {
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Unix-сокеты доступны только на Unix; используйте tcp:127.0.0.1:порт",
        ))
    }

    /// Accepts the next incoming connection.
    pub async fn accept(&self) -> io::Result<Conn> {
        match &self.inner {
            #[cfg(unix)]
            ListenerInner::Unix(l) => {
                let (stream, _addr) = l.accept().await?;
                Ok(Conn(ConnInner::Unix(stream)))
            }
            ListenerInner::Tcp(l) => {
                let (stream, _addr) = l.accept().await?;
                Ok(Conn(ConnInner::Tcp(stream)))
            }
        }
    }

    /// The endpoint this listener is actually bound to (for TCP, the resolved loopback address and real port).
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Endpoint::Unix(path) = &self.endpoint {
            // Best-effort cleanup so the next bind is not blocked by a stale file.
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A connected control-plane byte stream (Unix Domain Socket or loopback TCP).
///
/// Opaque, but implements [`AsyncRead`] + [`AsyncWrite`] (+ `Unpin` + `Send`) so [`systematic-ipc`] can frame
/// messages over it without caring which transport it is.
pub struct Conn(ConnInner);

enum ConnInner {
    #[cfg(unix)]
    Unix(UnixStream),
    Tcp(TcpStream),
}

/// Connects to a control-plane endpoint as a client.
pub async fn connect(ep: &Endpoint) -> io::Result<Conn> {
    match ep {
        Endpoint::Unix(path) => connect_unix(path).await,
        Endpoint::Tcp(addr) => {
            let addr = force_loopback(*addr);
            let stream = TcpStream::connect(addr).await?;
            Ok(Conn(ConnInner::Tcp(stream)))
        }
    }
}

#[cfg(unix)]
async fn connect_unix(path: &std::path::Path) -> io::Result<Conn> {
    let stream = UnixStream::connect(path).await?;
    Ok(Conn(ConnInner::Unix(stream)))
}

#[cfg(not(unix))]
async fn connect_unix(path: &std::path::Path) -> io::Result<Conn> {
    let _ = path;
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Unix-сокеты доступны только на Unix; используйте tcp:127.0.0.1:порт",
    ))
}

impl AsyncRead for Conn {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match &mut self.get_mut().0 {
            #[cfg(unix)]
            ConnInner::Unix(s) => Pin::new(s).poll_read(cx, buf),
            ConnInner::Tcp(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Conn {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match &mut self.get_mut().0 {
            #[cfg(unix)]
            ConnInner::Unix(s) => Pin::new(s).poll_write(cx, buf),
            ConnInner::Tcp(s) => Pin::new(s).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut self.get_mut().0 {
            #[cfg(unix)]
            ConnInner::Unix(s) => Pin::new(s).poll_flush(cx),
            ConnInner::Tcp(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut self.get_mut().0 {
            #[cfg(unix)]
            ConnInner::Unix(s) => Pin::new(s).poll_shutdown(cx),
            ConnInner::Tcp(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tcp_endpoint() {
        let ep = parse_endpoint("tcp:127.0.0.1:9999").expect("valid tcp");
        assert_eq!(ep, Endpoint::Tcp("127.0.0.1:9999".parse().unwrap()));
    }

    #[test]
    fn parse_unix_endpoint() {
        let ep = parse_endpoint("unix:/run/systematic/icp.sock").expect("valid unix");
        assert_eq!(
            ep,
            Endpoint::Unix(PathBuf::from("/run/systematic/icp.sock"))
        );
    }

    #[test]
    fn parse_endpoint_round_trips() {
        for raw in ["tcp:127.0.0.1:9999", "unix:/tmp/systematic.sock"] {
            let ep = parse_endpoint(raw).expect("valid");
            // Display must reproduce a string that parses back to the same endpoint.
            let again = parse_endpoint(&ep.to_string()).expect("round trip");
            assert_eq!(ep, again);
            assert_eq!(ep.to_string(), raw);
        }
    }

    #[test]
    fn parse_rejects_garbage() {
        assert!(parse_endpoint("").is_err());
        assert!(parse_endpoint("unix:").is_err());
        assert!(parse_endpoint("tcp:not-an-addr").is_err());
        assert!(parse_endpoint("http://x").is_err());
        assert!(parse_endpoint("127.0.0.1:25").is_err());
    }

    #[test]
    fn force_loopback_replaces_public_host() {
        let public: SocketAddr = "8.8.8.8:1234".parse().unwrap();
        let forced = force_loopback(public);
        assert!(forced.ip().is_loopback());
        assert_eq!(forced.port(), 1234);
        let local: SocketAddr = "127.0.0.1:1234".parse().unwrap();
        assert_eq!(force_loopback(local), local);
    }
}
