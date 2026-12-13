//! Integration test: a mock adapter connects to the kernel's ICP server, registers with its token and
//! heartbeats; the kernel's virtual network then reports it connected.

use systematic_config::Config;
use systematic_ipc::{read_message, write_message, IcpMessage, MAX_MESSAGE_SIZE};
use systematic_kernel::Kernel;
use systematic_transport::connect;

#[tokio::test]
async fn mock_adapter_registers_and_heartbeats() {
    let cfg = Config::from_yaml(
        "network: { port: 25565 }\ntransport: { preferred: tcp }\nservers:\n  lobby: { core: paper, virtual-port: 1000 }\n",
    )
    .unwrap();
    let mut kernel = Kernel::new(cfg).unwrap();
    let ep = kernel.start_icp().await.expect("icp bind");
    let token = kernel.server_token("lobby").expect("token");

    let mut conn = connect(&ep).await.expect("connect");
    write_message(
        &mut conn,
        &IcpMessage::Register {
            server: "lobby".into(),
            token,
            core_kind: "paper".into(),
            mc_version: Some("1.21.4".into()),
            pid: Some(4242),
        },
    )
    .await
    .unwrap();

    let ack = read_message(&mut conn, MAX_MESSAGE_SIZE).await.unwrap();
    match ack {
        IcpMessage::RegisterAck { virtual_port, .. } => assert_eq!(virtual_port, 1000),
        other => panic!("ожидался RegisterAck, получено {other:?}"),
    }

    write_message(&mut conn, &IcpMessage::Heartbeat { seq: 7 })
        .await
        .unwrap();
    let hb = read_message(&mut conn, MAX_MESSAGE_SIZE).await.unwrap();
    assert!(matches!(hb, IcpMessage::HeartbeatAck { seq: 7 }));

    // The virtual network now shows lobby connected.
    let adapters = kernel.vnet_list();
    let lobby = adapters
        .iter()
        .find(|a| a.server == "lobby")
        .expect("lobby listed");
    assert!(lobby.connected, "адаптер должен быть подключён");
    assert_eq!(lobby.virtual_port.get(), 1000);
}

#[tokio::test]
async fn wrong_token_is_rejected() {
    let cfg = Config::from_yaml(
        "network: { port: 25565 }\ntransport: { preferred: tcp }\nservers:\n  lobby: { core: paper, virtual-port: 1000 }\n",
    )
    .unwrap();
    let mut kernel = Kernel::new(cfg).unwrap();
    let ep = kernel.start_icp().await.expect("icp bind");

    let mut conn = connect(&ep).await.expect("connect");
    write_message(
        &mut conn,
        &IcpMessage::Register {
            server: "lobby".into(),
            token: "wrong-token".into(),
            core_kind: "paper".into(),
            mc_version: None,
            pid: None,
        },
    )
    .await
    .unwrap();
    let resp = read_message(&mut conn, MAX_MESSAGE_SIZE).await.unwrap();
    assert!(
        matches!(resp, IcpMessage::RegisterNack { .. }),
        "ожидался RegisterNack"
    );
}
