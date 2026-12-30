//! Live integration tests verifying Forge & Fable's self-hosted `iroh-relay` server
//! (`https://ffrelay.rustedkeyboard.com/`, `iroh-relay` v1.7.0, 443/tcp HTTPS + 7842/udp QAD).
//!
//! Marked `#[ignore]` so offline unit test runs remain deterministic.
//! Run explicitly with:
//! `cargo test -p rpg-net --test iroh_live_relay -- --ignored --nocapture`

use std::net::SocketAddr;
use std::str::FromStr;
use std::time::{Duration, Instant};

use rpg_net::{
    build_iroh_diagnostic_report, inspect_connection_path, is_public_ip, ClientControl,
    ControlChannel, EndpointAddr, EndpointBindOptions, IrohRelaySettings, PeerIdentity,
    QuicGuestEndpoint, QuicHostEndpoint, RelayUrl, ServerControl, TransportAddr,
    DEFAULT_RELAY_URL,
};
use tokio::time::timeout;

#[tokio::test]
#[ignore = "requires live network access to https://ffrelay.rustedkeyboard.com/"]
async fn live_relay_online_uses_only_self_hosted_relay_and_discovers_public_udp_via_qad() {
    let identity = PeerIdentity::generate();
    let relay_cfg = IrohRelaySettings::resolve(Some(DEFAULT_RELAY_URL), None);
    let expected_relay = relay_cfg
        .relay_url
        .clone()
        .expect("resolved relay URL should be present");

    let host = QuicHostEndpoint::bind(
        identity,
        EndpointBindOptions {
            relay: relay_cfg,
            wait_online_timeout: None,
        },
    )
    .await
    .expect("failed to bind iroh Host endpoint");

    // Explicitly wait for endpoint.online().await as required.
    timeout(Duration::from_secs(15), host.endpoint().online())
        .await
        .expect("endpoint.online() timed out connecting to self-hosted relay");

    // Allow a brief window for QAD (7842/udp) to populate reflexive public UDP address in endpoint.addr().
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut addr = host.endpoint_addr();
    while Instant::now() < deadline && !addr.ip_addrs().any(|a| is_public_ip(a.ip())) {
        tokio::time::sleep(Duration::from_millis(200)).await;
        addr = host.endpoint_addr();
    }

    let relay_urls: Vec<String> = addr.relay_urls().map(|u| u.to_string()).collect();
    let ip_addrs: Vec<SocketAddr> = addr.ip_addrs().copied().collect();
    let public_udp_addrs: Vec<SocketAddr> = ip_addrs
        .iter()
        .copied()
        .filter(|a| is_public_ip(a.ip()))
        .collect();

    println!("Live EndpointId: {}", host.endpoint_id());
    println!("Live relay_urls(): {relay_urls:?}");
    println!("Live ip_addrs(): {ip_addrs:?}");
    println!("Discovered public UDP addrs (QAD 7842/udp): {public_udp_addrs:?}");

    // Verification 1: relay_urls() contains ONLY https://ffrelay.rustedkeyboard.com/
    assert_eq!(
        relay_urls,
        vec![expected_relay.clone()],
        "endpoint.addr().relay_urls() must contain ONLY our self-hosted relay"
    );

    // Verification 2: ip_addrs() includes a reflexively discovered public UDP address (QAD on 7842/udp).
    assert!(
        !public_udp_addrs.is_empty(),
        "endpoint.addr().ip_addrs() should include a QAD-discovered public UDP address (got {ip_addrs:?})"
    );

    let report = build_iroh_diagnostic_report(&addr, host.local_addr().port());
    println!("Diagnostic report: {report:?}");
    assert!(report.relay_connected);
    assert_eq!(report.relay_url.as_deref(), Some(expected_relay.as_str()));
    assert!(report.external_addr.is_some());

    host.close().await;
}

#[tokio::test]
#[ignore = "requires live network access to https://ffrelay.rustedkeyboard.com/"]
async fn live_two_instances_exchange_data_via_self_hosted_relay_and_upgrade_to_direct_p2p() {
    let host_id = PeerIdentity::generate();
    let guest_id = PeerIdentity::generate();
    let relay_cfg = IrohRelaySettings::resolve(Some(DEFAULT_RELAY_URL), None);
    let expected_relay = relay_cfg
        .relay_url
        .clone()
        .expect("resolved relay URL should be present");

    let host = QuicHostEndpoint::bind(
        host_id.clone(),
        EndpointBindOptions::with_relay(relay_cfg.clone()),
    )
    .await
    .expect("host bind failed");
    let guest = QuicGuestEndpoint::bind(
        guest_id.clone(),
        EndpointBindOptions::with_relay(relay_cfg),
    )
    .await
    .expect("guest bind failed");

    timeout(Duration::from_secs(15), host.endpoint().online())
        .await
        .expect("host online() timed out");
    timeout(Duration::from_secs(15), guest.endpoint().online())
        .await
        .expect("guest online() timed out");

    // Verify both endpoints exclusively use the self-hosted relay.
    assert_eq!(host.active_relay_urls(), vec![expected_relay.clone()]);
    assert_eq!(guest.active_relay_urls(), vec![expected_relay.clone()]);

    // Authorize Guest's Ed25519 key on Host.
    host.authorize_guest(guest_id.public_key_bytes());

    // Build a RELAY-ONLY EndpointAddr (zero IP hints) to guarantee initial handshake & data
    // pass through https://ffrelay.rustedkeyboard.com/ before hole-punching upgrades to direct UDP!
    let relay_only_host_addr = EndpointAddr::from_parts(
        host.endpoint_id(),
        [TransportAddr::Relay(
            RelayUrl::from_str(&expected_relay).unwrap(),
        )],
    );

    let (accepted, connected) = timeout(Duration::from_secs(15), async {
        tokio::join!(host.accept(), guest.connect_addr(relay_only_host_addr))
    })
    .await
    .expect("relay connection timed out");

    let host_verified = accepted.expect("host accept error").expect("host closed");
    let guest_verified = connected.expect("guest connect error");
    assert_eq!(host_verified.peer_id, *guest_id.peer_id());
    assert_eq!(guest_verified.peer_id, *host_id.peer_id());

    let initial_guest_path = inspect_connection_path(&guest_verified.connection);
    println!("Initial Guest connection path (relay-only dial): {initial_guest_path:?}");
    assert!(
        initial_guest_path.has_relay_path,
        "connection should establish via self-hosted relay"
    );

    // Exchange real Forge & Fable ControlChannel frames over the relayed connection!
    let host_conn = host_verified.connection.clone();
    let host_task = tokio::spawn(async move {
        let mut ctrl = ControlChannel::accept_host(&host_conn).await.unwrap();
        let msg = ctrl.recv_client().await.unwrap().unwrap();
        match msg {
            ClientControl::Ping { nonce } => {
                ctrl.send_server(&ServerControl::Pong { nonce })
                    .await
                    .unwrap();
            }
            other => panic!("expected Ping, got {other:?}"),
        }
        // Keep reading a second Ping after direct P2P upgrade.
        if let Some(ClientControl::Ping { nonce }) = ctrl.recv_client().await.unwrap() {
            ctrl.send_server(&ServerControl::Pong { nonce })
                .await
                .unwrap();
        }
    });

    let mut guest_ctrl = ControlChannel::open_guest(&guest_verified.connection)
        .await
        .unwrap();
    guest_ctrl
        .send_client(&ClientControl::Ping { nonce: 1001 })
        .await
        .unwrap();
    let pong1 = timeout(Duration::from_secs(10), guest_ctrl.recv_server())
        .await
        .expect("timed out waiting for first Pong via relay")
        .unwrap()
        .unwrap();
    assert_eq!(pong1, ServerControl::Pong { nonce: 1001 });

    // Wait up to 8s for iroh hole-punching / path discovery to upgrade to a direct P2P UDP path.
    let upgrade_deadline = Instant::now() + Duration::from_secs(8);
    let mut final_guest_path = inspect_connection_path(&guest_verified.connection);
    while Instant::now() < upgrade_deadline && !final_guest_path.selected_is_direct {
        tokio::time::sleep(Duration::from_millis(200)).await;
        final_guest_path = inspect_connection_path(&guest_verified.connection);
    }
    println!("Post-upgrade Guest connection path: {final_guest_path:?}");
    println!(
        "Post-upgrade Host connection path: {:?}",
        inspect_connection_path(&host_verified.connection)
    );

    // Exchange a second Ping/Pong after path upgrade!
    guest_ctrl
        .send_client(&ClientControl::Ping { nonce: 2002 })
        .await
        .unwrap();
    let pong2 = timeout(Duration::from_secs(10), guest_ctrl.recv_server())
        .await
        .expect("timed out waiting for second Pong")
        .unwrap()
        .unwrap();
    assert_eq!(pong2, ServerControl::Pong { nonce: 2002 });

    assert!(
        final_guest_path.selected_is_direct || final_guest_path.has_direct_path,
        "two local instances on the same host should upgrade to a direct P2P UDP path (observed: {final_guest_path:?})"
    );

    host_task.await.unwrap();
    guest.close().await;
    host.close().await;
}
