//! Integration tests: real socket bind/connect/echo over loopback TCP and (on Unix) a temp Unix path.

use systematic_transport::{connect, parse_endpoint, Endpoint, Listener};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Binds a listener, connects a client, echoes a payload back, and checks it survives the round trip.
async fn echo_once(ep: &Endpoint) {
    let listener = Listener::bind(ep).await.expect("bind");
    // For TCP port 0 the bound endpoint carries the real address.
    let bound = listener.endpoint().clone();

    let server = tokio::spawn(async move {
        let mut conn = listener.accept().await.expect("accept");
        let mut buf = [0u8; 5];
        conn.read_exact(&mut buf).await.expect("server read");
        conn.write_all(&buf).await.expect("server echo");
        conn.flush().await.expect("server flush");
    });

    let mut client = connect(&bound).await.expect("connect");
    client.write_all(b"hello").await.expect("client write");
    client.flush().await.expect("client flush");
    let mut back = [0u8; 5];
    client.read_exact(&mut back).await.expect("client read");
    assert_eq!(&back, b"hello");

    server.await.expect("server task");
}

#[tokio::test]
async fn tcp_bind_connect_echo_reads_real_addr() {
    // Port 0 → ephemeral; endpoint() must report the real bound loopback address.
    let ep = parse_endpoint("tcp:127.0.0.1:0").expect("parse");
    let listener = Listener::bind(&ep).await.expect("bind");
    match listener.endpoint() {
        Endpoint::Tcp(addr) => {
            assert!(addr.ip().is_loopback());
            assert_ne!(addr.port(), 0, "ephemeral port must be resolved");
        }
        other => panic!("expected tcp endpoint, got {other:?}"),
    }
    drop(listener);

    echo_once(&ep).await;
}

#[cfg(unix)]
#[tokio::test]
async fn unix_bind_connect_echo() {
    // A unique temp path under the system temp dir; cleaned up by Listener's Drop.
    let dir = std::env::temp_dir();
    let path = dir.join(format!(
        "systematic-transport-test-{}.sock",
        std::process::id()
    ));
    let ep = Endpoint::Unix(path.clone());

    echo_once(&ep).await;

    // Drop removed the socket file.
    assert!(!path.exists(), "socket file should be cleaned up on drop");
}

#[cfg(unix)]
#[tokio::test]
async fn unix_bind_removes_stale_socket_file() {
    let dir = std::env::temp_dir();
    let path = dir.join(format!("systematic-stale-{}.sock", std::process::id()));
    // Create a stale regular file at the path.
    std::fs::write(&path, b"stale").expect("write stale");

    let listener = Listener::bind(&Endpoint::Unix(path.clone()))
        .await
        .expect("bind over stale file");
    drop(listener);
    assert!(!path.exists());
}
