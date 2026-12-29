use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::sync::Arc;
use std::time::Duration;

use rpg_net::{
    build_stun_binding_request, build_stun_binding_response, classify_datagram, classify_nat,
    parse_stun_binding_response, probe_stun_server, punch_to_peer, CandidateBundle, CandidateKind,
    DatagramKind, DemuxUdpSocket, HolePunchConfig, NatType, NetError, NetworkCandidate,
    PeerIdentity, PunchPacket, PunchPacketKind, QuicGuestEndpoint, QuicHostEndpoint,
};
use tokio::net::UdpSocket;
use tokio::sync::Mutex;

/// Spawns a minimal in-process RFC 5389 STUN server on `127.0.0.1:0` that reflects each sender's
/// observed `SocketAddr` in an `XOR-MAPPED-ADDRESS` Binding Success Response.
async fn spawn_mock_stun_server() -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let mut buf = [0u8; 2048];
        loop {
            let Ok((len, from)) = sock.recv_from(&mut buf).await else {
                break;
            };
            if len >= 20 && buf[0] == 0x00 && buf[1] == 0x01 {
                let mut tx_id = [0u8; 12];
                tx_id.copy_from_slice(&buf[8..20]);
                let resp = build_stun_binding_response(tx_id, from);
                let _ = sock.send_to(&resp, from).await;
            }
        }
    });
    (addr, handle)
}

#[derive(Debug, Clone, Copy)]
enum SimNatMode {
    /// Same external port for all destinations; accepts inbound from any remote address (UPnP/Open).
    FullCone,
    /// Same external port for all destinations; drops inbound packets from any remote `(IP:port)`
    /// until the internal peer sends at least one outbound packet to that exact remote `(IP:port)`.
    PortRestrictedCone,
    /// Allocates a new external port (`base + k * step`) for each distinct destination `(IP:port)`,
    /// and enforces strict port-restricted inbound filtering per mapping.
    SymmetricSequential { step: u16 },
    /// Allocates an unpredictable OS ephemeral port for each distinct destination `(IP:port)`,
    /// and enforces strict port-restricted inbound filtering per mapping.
    SymmetricRandom,
}

/// An in-process stateful UDP NAT & firewall box.
///
/// The simulated peer sends outbound packets to `lan_gateway_addr` prefixed with a 6-byte routing
/// header? Even better: to keep the real `DemuxUdpSocket` / `quinn` stack 100% unmodified,
/// we allocate an actual `SimNatProxy` where:
/// - For `FullCone` / `PortRestrictedCone`: a single external `UdpSocket` maps bidirectionally
///   to the internal peer's `SocketAddr`, enforcing stateful inbound filtering on every packet!
/// - For `SymmetricSequential` / `SymmetricRandom`: a distinct external `UdpSocket` is allocated
///   for each remote destination, translating packets transparently!
///
/// Because `127.0.0.1` has no OS IP routing table per-namespace, the internal peer addresses
/// remote endpoints via `SimNatRouter::outbound_target(real_remote_addr)`, which returns a local
/// virtual-destination UDP port on the NAT box that forwards out of the NAT's external socket to
/// `real_remote_addr`! Return packets arrive back at the NAT's external socket, pass the stateful
/// firewall check, and are forwarded to the internal peer **from that exact virtual-destination
/// port** so `quinn` sees a completely consistent remote `SocketAddr`!
struct SimNatBox {
    mode: SimNatMode,
    internal_peer: SocketAddr,
    /// Shared external socket used by FullCone & PortRestrictedCone.
    shared_ext: Option<Arc<UdpSocket>>,
    /// Per-destination external sockets used by Symmetric NAT modes.
    sym_ext_map: Arc<Mutex<HashMap<SocketAddr, Arc<UdpSocket>>>>,
    /// Allowed remote addresses that the internal peer has transmitted to (for PortRestrictedCone).
    allowed_remotes: Arc<Mutex<HashSet<SocketAddr>>>,
    /// Virtual local ingress sockets representing remote destinations as seen by the internal peer.
    virtual_ingress: Arc<Mutex<HashMap<SocketAddr, SocketAddr>>>,
    /// Reverse lookup: real remote addr -> virtual ingress socket (to deliver replies back to internal peer).
    ingress_sockets: Arc<Mutex<HashMap<SocketAddr, Arc<UdpSocket>>>>,
    /// Sequential port cursor for `SymmetricSequential`.
    next_seq_port: Arc<Mutex<u16>>,
    tasks: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

impl SimNatBox {
    async fn new(mode: SimNatMode, internal_peer: SocketAddr) -> Arc<Self> {
        let shared_ext = match mode {
            SimNatMode::FullCone | SimNatMode::PortRestrictedCone => {
                Some(Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap()))
            }
            SimNatMode::SymmetricSequential { .. } | SimNatMode::SymmetricRandom => None,
        };

        // Pick a safe ephemeral starting port for deterministic sequential NAT simulation.
        let seq_base = match mode {
            SimNatMode::SymmetricSequential { .. } => {
                let probe = UdpSocket::bind("127.0.0.1:0").await.unwrap();
                let base = probe.local_addr().unwrap().port();
                drop(probe);
                base.clamp(20_000, 55_000)
            }
            _ => 0,
        };

        let nat = Arc::new(Self {
            mode,
            internal_peer,
            shared_ext: shared_ext.clone(),
            sym_ext_map: Arc::new(Mutex::new(HashMap::new())),
            allowed_remotes: Arc::new(Mutex::new(HashSet::new())),
            virtual_ingress: Arc::new(Mutex::new(HashMap::new())),
            ingress_sockets: Arc::new(Mutex::new(HashMap::new())),
            next_seq_port: Arc::new(Mutex::new(seq_base)),
            tasks: Arc::new(Mutex::new(Vec::new())),
        });

        // If Cone NAT, spawn one reader on `shared_ext` to receive packets from the "internet".
        if let Some(ext) = shared_ext {
            let nat_clone = Arc::clone(&nat);
            let task = tokio::spawn(async move {
                let mut buf = vec![0u8; 65_535];
                loop {
                    let Ok((len, real_remote)) = ext.recv_from(&mut buf).await else {
                        break;
                    };
                    if matches!(nat_clone.mode, SimNatMode::PortRestrictedCone) {
                        let allowed = nat_clone.allowed_remotes.lock().await;
                        if !allowed.contains(&real_remote) {
                            // Stateful firewall silently drops unsolicited inbound packets!
                            continue;
                        }
                    }
                    // Ensure a virtual ingress socket exists for `real_remote` and deliver to internal peer.
                    let ingress = nat_clone.ensure_virtual_ingress(real_remote).await;
                    let _ = ingress.send_to(&buf[..len], nat_clone.internal_peer).await;
                }
            });
            nat.tasks.lock().await.push(task);
        }

        nat
    }

    /// Returns the local virtual-destination `SocketAddr` the internal peer should send to in order
    /// to reach `real_remote` *through* this NAT box.
    async fn route_to(self: &Arc<Self>, real_remote: SocketAddr) -> SocketAddr {
        let _ = self.ensure_virtual_ingress(real_remote).await;
        *self.virtual_ingress.lock().await.get(&real_remote).unwrap()
    }

    async fn ensure_virtual_ingress(self: &Arc<Self>, real_remote: SocketAddr) -> Arc<UdpSocket> {
        {
            let map = self.ingress_sockets.lock().await;
            if let Some(sock) = map.get(&real_remote) {
                return Arc::clone(sock);
            }
        }

        let ingress = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let ingress_addr = ingress.local_addr().unwrap();

        {
            let mut vmap = self.virtual_ingress.lock().await;
            let mut smap = self.ingress_sockets.lock().await;
            if let Some(existing) = smap.get(&real_remote) {
                return Arc::clone(existing);
            }
            vmap.insert(real_remote, ingress_addr);
            smap.insert(real_remote, Arc::clone(&ingress));
        }

        // Spawn outbound forwarder: internal_peer -> ingress -> external_sock -> real_remote
        let nat_clone = Arc::clone(self);
        let ingress_clone = Arc::clone(&ingress);
        let task = tokio::spawn(async move {
            let mut buf = vec![0u8; 65_535];
            loop {
                let Ok((len, from)) = ingress_clone.recv_from(&mut buf).await else {
                    break;
                };
                if from != nat_clone.internal_peer {
                    continue;
                }
                let ext = nat_clone.get_or_allocate_ext(real_remote, &ingress_clone).await;
                if matches!(nat_clone.mode, SimNatMode::PortRestrictedCone) {
                    nat_clone.allowed_remotes.lock().await.insert(real_remote);
                }
                let _ = ext.send_to(&buf[..len], real_remote).await;
            }
        });
        self.tasks.lock().await.push(task);

        ingress
    }

    async fn get_or_allocate_ext(
        self: &Arc<Self>,
        real_remote: SocketAddr,
        ingress: &Arc<UdpSocket>,
    ) -> Arc<UdpSocket> {
        if let Some(ref ext) = self.shared_ext {
            return Arc::clone(ext);
        }

        let mut map = self.sym_ext_map.lock().await;
        if let Some(existing) = map.get(&real_remote) {
            return Arc::clone(existing);
        }

        let ext = match self.mode {
            SimNatMode::SymmetricSequential { step } => {
                let mut cursor = self.next_seq_port.lock().await;
                let mut bound = None;
                for _ in 0..64 {
                    let candidate = *cursor;
                    *cursor = cursor.wrapping_add(step);
                    if let Ok(s) = UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(
                        Ipv4Addr::LOCALHOST,
                        candidate,
                    )))
                    .await
                    {
                        bound = Some(s);
                        break;
                    }
                }
                Arc::new(bound.unwrap_or_else(|| {
                    std::net::UdpSocket::bind("127.0.0.1:0")
                        .and_then(|s| {
                            s.set_nonblocking(true)?;
                            UdpSocket::from_std(s)
                        })
                        .unwrap()
                }))
            }
            SimNatMode::SymmetricRandom => {
                Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap())
            }
            _ => unreachable!(),
        };

        map.insert(real_remote, Arc::clone(&ext));

        // Spawn inbound reader for this symmetric mapping: ONLY accepts packets from `real_remote`!
        let ext_clone = Arc::clone(&ext);
        let ingress_clone = Arc::clone(ingress);
        let internal_peer = self.internal_peer;
        let task = tokio::spawn(async move {
            let mut buf = vec![0u8; 65_535];
            loop {
                let Ok((len, from)) = ext_clone.recv_from(&mut buf).await else {
                    break;
                };
                if from != real_remote {
                    // Strict Symmetric NAT drops packets from any source other than `real_remote`.
                    continue;
                }
                let _ = ingress_clone.send_to(&buf[..len], internal_peer).await;
            }
        });
        self.tasks.lock().await.push(task);

        ext
    }

    async fn shutdown(&self) {
        let mut tasks = self.tasks.lock().await;
        for t in tasks.drain(..) {
            t.abort();
        }
    }
}

#[tokio::test]
async fn demux_socket_separates_stun_punch_and_quic() {
    let (demux_sock, demux_handle) = DemuxUdpSocket::bind("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let target = demux_handle.local_addr();
    let sender = UdpSocket::bind("127.0.0.1:0").await.unwrap();

    // 1. Send RFC 5389 STUN response
    let tx_id = [7u8; 12];
    let stun_pkt = build_stun_binding_response(tx_id, "203.0.113.5:4242".parse().unwrap());
    assert_eq!(classify_datagram(&stun_pkt), DatagramKind::Stun);
    sender.send_to(&stun_pkt, target).await.unwrap();

    // 2. Send authenticated FFP1 punch packet
    let peer = PeerIdentity::generate();
    let mac_key = [0xABu8; 32];
    let punch_pkt = PunchPacket {
        kind: PunchPacketKind::Probe,
        session_nonce: [1, 2, 3, 4, 5, 6, 7, 8],
        sender_peer_id: peer.peer_id().as_str().to_string(),
    }
    .encode(&mac_key)
    .unwrap();
    assert_eq!(classify_datagram(&punch_pkt), DatagramKind::Punch);
    sender.send_to(&punch_pkt, target).await.unwrap();

    // 3. Verify QUIC packet classification
    let quic_like = [0xc0u8, 0x00, 0x00, 0x00, 0x01, 0x08, 0xaa, 0xbb];
    assert_eq!(classify_datagram(&quic_like), DatagramKind::Quic);

    let (_, rx_stun) = tokio::time::timeout(Duration::from_secs(2), demux_handle.recv_stun())
        .await
        .unwrap()
        .unwrap();
    let mapped = parse_stun_binding_response(&rx_stun, &tx_id).unwrap();
    assert_eq!(mapped, "203.0.113.5:4242".parse::<SocketAddr>().unwrap());

    let (_, rx_punch) = tokio::time::timeout(Duration::from_secs(2), demux_handle.recv_punch())
        .await
        .unwrap()
        .unwrap();
    let decoded = PunchPacket::decode_and_verify(&rx_punch, &mac_key).unwrap();
    assert_eq!(decoded.kind, PunchPacketKind::Probe);
    assert_eq!(decoded.sender_peer_id, peer.peer_id().as_str());

    demux_sock.shutdown();
}

#[test]
fn stun_parser_rfc5389_xor_mapped_v4_and_v6_and_nat_classifier() {
    let tx_id = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc];

    // IPv4 roundtrip
    let v4 = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(198, 51, 100, 42), 51820));
    let resp_v4 = build_stun_binding_response(tx_id, v4);
    assert_eq!(parse_stun_binding_response(&resp_v4, &tx_id).unwrap(), v4);

    // IPv6 roundtrip
    let v6 = SocketAddr::V6(SocketAddrV6::new(
        Ipv6Addr::new(0x2001, 0x0db8, 0x85a3, 0, 0, 0x8a2e, 0x0370, 0x7334),
        61234,
        0,
        0,
    ));
    let resp_v6 = build_stun_binding_response(tx_id, v6);
    assert_eq!(parse_stun_binding_response(&resp_v6, &tx_id).unwrap(), v6);

    // Reject wrong tx_id
    let wrong_tx = [0xffu8; 12];
    assert!(parse_stun_binding_response(&resp_v4, &wrong_tx).is_err());

    // Verify build_stun_binding_request header layout
    let req = build_stun_binding_request(tx_id);
    assert_eq!(req.len(), 20);
    assert_eq!(classify_datagram(&req), DatagramKind::Stun);

    // NAT classifier matrix
    assert_eq!(
        classify_nat(Some(v4), false, &[]),
        NatType::OpenOrPortMapped
    );
    assert_eq!(
        classify_nat(None, false, &[]),
        NatType::UdpBlockedOrOffline
    );
    assert_eq!(
        classify_nat(None, false, &[v4, v4]),
        NatType::EndpointIndependentCone
    );
    assert_eq!(
        classify_nat(
            None,
            false,
            &[
                "198.51.100.42:40000".parse().unwrap(),
                "198.51.100.42:40002".parse().unwrap(),
                "198.51.100.42:40004".parse().unwrap(),
            ]
        ),
        NatType::SymmetricSequential { delta: 2 }
    );
    assert_eq!(
        classify_nat(
            None,
            false,
            &[
                "198.51.100.42:40000".parse().unwrap(),
                "198.51.100.42:51777".parse().unwrap(),
                "198.51.100.42:28113".parse().unwrap(),
            ]
        ),
        NatType::SymmetricRandom
    );
}

#[test]
fn punch_packet_mac_authenticates_and_rejects_tampering() {
    let peer = PeerIdentity::generate();
    let mac_key = [0x42u8; 32];
    let wrong_key = [0x99u8; 32];

    let pkt = PunchPacket {
        kind: PunchPacketKind::Ack,
        session_nonce: [9, 8, 7, 6, 5, 4, 3, 2],
        sender_peer_id: peer.peer_id().as_str().to_string(),
    };
    let mut encoded = pkt.encode(&mac_key).unwrap();
    assert_eq!(PunchPacket::decode_and_verify(&encoded, &mac_key), Some(pkt));
    assert_eq!(PunchPacket::decode_and_verify(&encoded, &wrong_key), None);

    // Flip 1 bit in payload -> must reject
    encoded[10] ^= 0x01;
    assert_eq!(PunchPacket::decode_and_verify(&encoded, &mac_key), None);
}

#[tokio::test]
async fn ed25519_quic_pinning_accepts_authorized_and_rejects_mitm() {
    let host_id = PeerIdentity::generate();
    let alice_id = PeerIdentity::generate();
    let mallory_id = PeerIdentity::generate();

    let host = QuicHostEndpoint::bind("127.0.0.1:0".parse().unwrap(), host_id.clone())
        .await
        .unwrap();
    let host_addr = host.local_addr();

    // Only authorize Alice on Host
    host.authorize_guest(alice_id.public_key_bytes());

    let alice = QuicGuestEndpoint::bind("127.0.0.1:0".parse().unwrap(), alice_id.clone())
        .await
        .unwrap();
    let mallory = QuicGuestEndpoint::bind("127.0.0.1:0".parse().unwrap(), mallory_id.clone())
        .await
        .unwrap();

    // Spawn Host accept loop BEFORE connection attempts so TLS 1.3 handshakes execute immediately.
    let accept_task = tokio::spawn(async move {
        let mut rejected_count = 0usize;
        loop {
            match host.accept().await {
                Ok(Some(verified)) => {
                    let (mut send, mut recv) = verified.connection.accept_bi().await.unwrap();
                    let msg = recv.read_to_end(1024).await.unwrap();
                    assert_eq!(msg, b"hello dungeon master");
                    send.write_all(b"roll for initiative").await.unwrap();
                    send.finish().unwrap();
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    host.close(b"done");
                    return (verified.peer_id, rejected_count);
                }
                Ok(None) => panic!("host endpoint closed unexpectedly"),
                Err(_) => {
                    rejected_count += 1;
                    continue;
                }
            }
        }
    });

    // 1. Mallory (unauthorized client cert) must be rejected by Host's ClientCertVerifier.
    // In TLS 1.3 / QUIC (RFC 9001), client handshake completes at 1-RTT right after sending the
    // client certificate; Host immediately rejects the cert and sends CONNECTION_CLOSE (CRYPTO_ERROR).
    match tokio::time::timeout(
        Duration::from_secs(3),
        mallory.connect_pinned(host_addr, host_id.public_key_bytes()),
    )
    .await
    {
        Ok(Err(_)) => {
            // Rejected before connect_pinned returned.
        }
        Ok(Ok(mallory_conn)) => {
            // Server must immediately close Mallory's connection with a TLS error (never accept it).
            let close_reason = tokio::time::timeout(
                Duration::from_secs(2),
                mallory_conn.connection.closed(),
            )
            .await
            .expect("host must immediately close unauthorized guest connection");
            assert!(
                matches!(close_reason, quinn::ConnectionError::ConnectionClosed(_)),
                "expected TLS CRYPTO_ERROR close from host, got {close_reason:?}"
            );
        }
        Err(_) => panic!("mallory connection attempt timed out unexpectedly"),
    }

    // 2. Alice expecting Mallory's key as the server key (MITM check) must reject Host
    let mitm_attempt = tokio::time::timeout(
        Duration::from_secs(3),
        alice.connect_pinned(host_addr, mallory_id.public_key_bytes()),
    )
    .await;
    assert!(
        matches!(mitm_attempt, Ok(Err(_))),
        "guest must reject host whose Ed25519 key does not match pinned key, got {mitm_attempt:?}"
    );

    // 3. Alice connecting with Host's true Ed25519 public key succeeds + streams work!
    let guest_conn = alice
        .connect_pinned(host_addr, host_id.public_key_bytes())
        .await
        .unwrap();
    assert_eq!(guest_conn.peer_id, *host_id.peer_id());

    let (mut send, mut recv) = guest_conn.connection.open_bi().await.unwrap();
    send.write_all(b"hello dungeon master").await.unwrap();
    send.finish().unwrap();
    let reply = recv.read_to_end(1024).await.unwrap();
    assert_eq!(reply, b"roll for initiative");

    let (accepted_peer_id, rejected_count) = accept_task.await.unwrap();
    assert_eq!(accepted_peer_id, *alice_id.peer_id());
    assert!(
        rejected_count >= 2,
        "host should have observed >=2 rejected TLS handshakes (unauthorized + MITM abort), got {rejected_count}"
    );

    alice.close(b"done");
    mallory.close(b"done");
}

#[tokio::test]
async fn sim_nat_cone_to_cone_hole_punch_and_quic() {
    let (stun_a, stun_a_task) = spawn_mock_stun_server().await;
    let (stun_b, stun_b_task) = spawn_mock_stun_server().await;

    let host_id = PeerIdentity::generate();
    let guest_id = PeerIdentity::generate();

    let host = QuicHostEndpoint::bind("127.0.0.1:0".parse().unwrap(), host_id.clone())
        .await
        .unwrap();
    let guest = QuicGuestEndpoint::bind("127.0.0.1:0".parse().unwrap(), guest_id.clone())
        .await
        .unwrap();
    host.authorize_guest(guest_id.public_key_bytes());

    // Put BOTH Host and Guest behind strict Port-Restricted Cone NAT firewalls!
    let host_nat = SimNatBox::new(SimNatMode::PortRestrictedCone, host.local_addr()).await;
    let guest_nat = SimNatBox::new(SimNatMode::PortRestrictedCone, guest.local_addr()).await;

    // STUN discovery through each NAT
    let host_stun_1 = probe_stun_server(&host.demux_handle(), host_nat.route_to(stun_a).await, Duration::from_secs(2))
        .await
        .unwrap();
    let host_stun_2 = probe_stun_server(&host.demux_handle(), host_nat.route_to(stun_b).await, Duration::from_secs(2))
        .await
        .unwrap();
    let host_nat_type = classify_nat(None, false, &[host_stun_1, host_stun_2]);
    assert_eq!(host_nat_type, NatType::EndpointIndependentCone);

    let guest_stun_1 = probe_stun_server(&guest.demux_handle(), guest_nat.route_to(stun_a).await, Duration::from_secs(2))
        .await
        .unwrap();
    let guest_stun_2 = probe_stun_server(&guest.demux_handle(), guest_nat.route_to(stun_b).await, Duration::from_secs(2))
        .await
        .unwrap();
    let guest_nat_type = classify_nat(None, false, &[guest_stun_1, guest_stun_2]);
    assert_eq!(guest_nat_type, NatType::EndpointIndependentCone);

    // Exchange candidate bundles (routed through each peer's NAT gateway)
    let guest_routed_host_addr = guest_nat.route_to(host_stun_1).await;
    let host_routed_guest_addr = host_nat.route_to(guest_stun_1).await;

    let host_bundle = CandidateBundle {
        peer_id: host_id.peer_id().clone(),
        public_key: host_id.public_key_bytes(),
        nat_type: host_nat_type.clone(),
        has_global_ipv6: false,
        candidates: vec![NetworkCandidate {
            addr: guest_routed_host_addr,
            kind: CandidateKind::StunReflexive,
        }],
    };
    let guest_bundle = CandidateBundle {
        peer_id: guest_id.peer_id().clone(),
        public_key: guest_id.public_key_bytes(),
        nat_type: guest_nat_type.clone(),
        has_global_ipv6: false,
        candidates: vec![NetworkCandidate {
            addr: host_routed_guest_addr,
            kind: CandidateKind::StunReflexive,
        }],
    };

    let nonce = [0x55u8; 8];
    let mac_key = [0xAAu8; 32];
    let punch_cfg = HolePunchConfig {
        timeout: Duration::from_secs(4),
        probe_interval: Duration::from_millis(80),
        ..Default::default()
    };

    let host_demux = host.demux_handle();
    let guest_demux = guest.demux_handle();
    let (host_punch, guest_punch) = tokio::join!(
        punch_to_peer(
            &host_demux,
            host_id.peer_id(),
            &host_nat_type,
            &guest_bundle,
            nonce,
            &mac_key,
            &punch_cfg,
        ),
        punch_to_peer(
            &guest_demux,
            guest_id.peer_id(),
            &guest_nat_type,
            &host_bundle,
            nonce,
            &mac_key,
            &punch_cfg,
        ),
    );
    let host_punch = host_punch.expect("Host Cone<->Cone punch should succeed");
    let guest_punch = guest_punch.expect("Guest Cone<->Cone punch should succeed");
    assert_eq!(guest_punch.remote_addr, guest_routed_host_addr);
    assert_eq!(host_punch.remote_addr, host_routed_guest_addr);

    // Establish real QUIC TLS 1.3 connection directly through the punched NAT pinholes!
    let host_accept = tokio::spawn(async move {
        let verified = host.accept().await.unwrap().unwrap();
        let (mut send, mut recv) = verified.connection.accept_bi().await.unwrap();
        let data = recv.read_to_end(1024).await.unwrap();
        assert_eq!(data, b"cone-to-cone-action");
        send.write_all(b"adjudicated-ok").await.unwrap();
        send.finish().unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        host.close(b"done");
        verified.peer_id
    });

    let conn = guest
        .connect_pinned(guest_punch.remote_addr, host_id.public_key_bytes())
        .await
        .expect("QUIC connect over Cone<->Cone punched pinhole should succeed");
    let (mut send, mut recv) = conn.connection.open_bi().await.unwrap();
    send.write_all(b"cone-to-cone-action").await.unwrap();
    send.finish().unwrap();
    let resp = recv.read_to_end(1024).await.unwrap();
    assert_eq!(resp, b"adjudicated-ok");

    assert_eq!(host_accept.await.unwrap(), *guest_id.peer_id());

    guest.close(b"done");
    host_nat.shutdown().await;
    guest_nat.shutdown().await;
    stun_a_task.abort();
    stun_b_task.abort();
}

#[tokio::test]
async fn sim_nat_open_host_to_symmetric_random_guest_and_quic() {
    let (stun_a, stun_a_task) = spawn_mock_stun_server().await;
    let (stun_b, stun_b_task) = spawn_mock_stun_server().await;

    let host_id = PeerIdentity::generate();
    let guest_id = PeerIdentity::generate();

    let host = QuicHostEndpoint::bind("127.0.0.1:0".parse().unwrap(), host_id.clone())
        .await
        .unwrap();
    let guest = QuicGuestEndpoint::bind("127.0.0.1:0".parse().unwrap(), guest_id.clone())
        .await
        .unwrap();
    host.authorize_guest(guest_id.public_key_bytes());

    // Host has UPnP/Open (FullCone); Guest is on strict 5G cellular CGNAT (SymmetricRandom)!
    let host_nat = SimNatBox::new(SimNatMode::FullCone, host.local_addr()).await;
    let guest_nat = SimNatBox::new(SimNatMode::SymmetricRandom, guest.local_addr()).await;

    let host_ext = probe_stun_server(&host.demux_handle(), host_nat.route_to(stun_a).await, Duration::from_secs(2))
        .await
        .unwrap();
    let guest_stun_1 = probe_stun_server(&guest.demux_handle(), guest_nat.route_to(stun_a).await, Duration::from_secs(2))
        .await
        .unwrap();
    let guest_stun_2 = probe_stun_server(&guest.demux_handle(), guest_nat.route_to(stun_b).await, Duration::from_secs(2))
        .await
        .unwrap();
    assert_ne!(guest_stun_1.port(), guest_stun_2.port());

    let host_nat_type = NatType::OpenOrPortMapped;
    let guest_nat_type = NatType::SymmetricRandom;

    let guest_routed_host_addr = guest_nat.route_to(host_ext).await;
    let host_routed_stale_guest_addr = host_nat.route_to(guest_stun_1).await;

    let host_bundle = CandidateBundle {
        peer_id: host_id.peer_id().clone(),
        public_key: host_id.public_key_bytes(),
        nat_type: host_nat_type.clone(),
        has_global_ipv6: false,
        candidates: vec![NetworkCandidate {
            addr: guest_routed_host_addr,
            kind: CandidateKind::PortMapped,
        }],
    };
    let guest_bundle = CandidateBundle {
        peer_id: guest_id.peer_id().clone(),
        public_key: guest_id.public_key_bytes(),
        nat_type: guest_nat_type.clone(),
        has_global_ipv6: false,
        candidates: vec![NetworkCandidate {
            addr: host_routed_stale_guest_addr,
            kind: CandidateKind::StunReflexive,
        }],
    };

    let nonce = [0x66u8; 8];
    let mac_key = [0xBBu8; 32];
    let punch_cfg = HolePunchConfig {
        timeout: Duration::from_secs(4),
        probe_interval: Duration::from_millis(80),
        enable_birthday_fallback: false, // Not even needed: observed-source ACK handles Open <-> Symmetric!
        ..Default::default()
    };

    let host_demux = host.demux_handle();
    let guest_demux = guest.demux_handle();
    let (host_punch, guest_punch) = tokio::join!(
        punch_to_peer(
            &host_demux,
            host_id.peer_id(),
            &host_nat_type,
            &guest_bundle,
            nonce,
            &mac_key,
            &punch_cfg,
        ),
        punch_to_peer(
            &guest_demux,
            guest_id.peer_id(),
            &guest_nat_type,
            &host_bundle,
            nonce,
            &mac_key,
            &punch_cfg,
        ),
    );
    let _host_punch = host_punch.expect("Open Host should observe and ACK Symmetric Guest");
    let guest_punch = guest_punch.expect("Symmetric Guest should reach Open Host directly");

    let host_accept = tokio::spawn(async move {
        let verified = host.accept().await.unwrap().unwrap();
        let (mut send, mut recv) = verified.connection.accept_bi().await.unwrap();
        let data = recv.read_to_end(1024).await.unwrap();
        assert_eq!(data, b"5g-cgnat-guest-intent");
        send.write_all(b"dm-stream-ok").await.unwrap();
        send.finish().unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        host.close(b"done");
        verified.peer_id
    });

    let conn = guest
        .connect_pinned(guest_punch.remote_addr, host_id.public_key_bytes())
        .await
        .expect("Symmetric Guest must establish direct QUIC to Open/UPnP Host");
    let (mut send, mut recv) = conn.connection.open_bi().await.unwrap();
    send.write_all(b"5g-cgnat-guest-intent").await.unwrap();
    send.finish().unwrap();
    let resp = recv.read_to_end(1024).await.unwrap();
    assert_eq!(resp, b"dm-stream-ok");

    assert_eq!(host_accept.await.unwrap(), *guest_id.peer_id());

    guest.close(b"done");
    host_nat.shutdown().await;
    guest_nat.shutdown().await;
    stun_a_task.abort();
    stun_b_task.abort();
}

#[tokio::test]
async fn sim_nat_symmetric_sequential_port_prediction_and_quic() {
    let (stun_a, stun_a_task) = spawn_mock_stun_server().await;
    let (stun_b, stun_b_task) = spawn_mock_stun_server().await;

    let host_id = PeerIdentity::generate();
    let guest_id = PeerIdentity::generate();

    let host = QuicHostEndpoint::bind("127.0.0.1:0".parse().unwrap(), host_id.clone())
        .await
        .unwrap();
    let guest = QuicGuestEndpoint::bind("127.0.0.1:0".parse().unwrap(), guest_id.clone())
        .await
        .unwrap();
    host.authorize_guest(guest_id.public_key_bytes());

    // Host is behind SymmetricSequential(+2); Guest is behind PortRestrictedCone.
    // Note: in SimNatBox, sequential prediction operates on the real external IP:port of Host's NAT.
    // Here Guest connects directly to Host's NAT external address (bypassing Guest-side NAT translation
    // for the predicted port sweep) while Host's NAT strictly drops packets to unmapped ports and
    // allocates `stun2_port + 2` when Host sends its first probe to Guest!
    let host_nat = SimNatBox::new(SimNatMode::SymmetricSequential { step: 2 }, host.local_addr()).await;

    let host_stun_1 = probe_stun_server(&host.demux_handle(), host_nat.route_to(stun_a).await, Duration::from_secs(2))
        .await
        .unwrap();
    let host_stun_2 = probe_stun_server(&host.demux_handle(), host_nat.route_to(stun_b).await, Duration::from_secs(2))
        .await
        .unwrap();
    let host_nat_type = classify_nat(None, false, &[host_stun_1, host_stun_2]);
    assert!(
        matches!(host_nat_type, NatType::SymmetricSequential { delta } if delta >= 2),
        "expected SymmetricSequential, got {host_nat_type:?} (ports {}, {})",
        host_stun_1.port(),
        host_stun_2.port()
    );

    let host_routed_guest_addr = host_nat.route_to(guest.local_addr()).await;
    let guest_nat_type = NatType::EndpointIndependentCone;

    // Guest only knows `host_stun_2` + `SymmetricSequential { delta }` — NOT the new port Host's
    // NAT will allocate for Guest! Guest's Phase-3 port prediction must hit the newly allocated port.
    let host_bundle = CandidateBundle {
        peer_id: host_id.peer_id().clone(),
        public_key: host_id.public_key_bytes(),
        nat_type: host_nat_type.clone(),
        has_global_ipv6: false,
        candidates: vec![NetworkCandidate {
            addr: host_stun_2,
            kind: CandidateKind::StunReflexive,
        }],
    };
    let guest_bundle = CandidateBundle {
        peer_id: guest_id.peer_id().clone(),
        public_key: guest_id.public_key_bytes(),
        nat_type: guest_nat_type.clone(),
        has_global_ipv6: false,
        candidates: vec![NetworkCandidate {
            addr: host_routed_guest_addr,
            kind: CandidateKind::StunReflexive,
        }],
    };

    let nonce = [0x77u8; 8];
    let mac_key = [0xCCu8; 32];
    let punch_cfg = HolePunchConfig {
        timeout: Duration::from_secs(4),
        probe_interval: Duration::from_millis(80),
        ..Default::default()
    };

    let host_demux = host.demux_handle();
    let guest_demux = guest.demux_handle();
    let (host_punch, guest_punch) = tokio::join!(
        punch_to_peer(
            &host_demux,
            host_id.peer_id(),
            &host_nat_type,
            &guest_bundle,
            nonce,
            &mac_key,
            &punch_cfg,
        ),
        punch_to_peer(
            &guest_demux,
            guest_id.peer_id(),
            &guest_nat_type,
            &host_bundle,
            nonce,
            &mac_key,
            &punch_cfg,
        ),
    );
    let _host_punch = host_punch.expect("Sequential Symmetric Host punch should succeed");
    let guest_punch = guest_punch.expect("Guest port prediction should hit Host's allocated port");
    assert_ne!(guest_punch.remote_addr.port(), host_stun_2.port());

    let host_accept = tokio::spawn(async move {
        let verified = host.accept().await.unwrap().unwrap();
        let (mut send, mut recv) = verified.connection.accept_bi().await.unwrap();
        let data = recv.read_to_end(1024).await.unwrap();
        assert_eq!(data, b"predicted-port-ping");
        send.write_all(b"predicted-port-pong").await.unwrap();
        send.finish().unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        host.close(b"done");
        verified.peer_id
    });

    let conn = guest
        .connect_pinned(guest_punch.remote_addr, host_id.public_key_bytes())
        .await
        .expect("QUIC connect over predicted port should succeed");
    let (mut send, mut recv) = conn.connection.open_bi().await.unwrap();
    send.write_all(b"predicted-port-ping").await.unwrap();
    send.finish().unwrap();
    let resp = recv.read_to_end(1024).await.unwrap();
    assert_eq!(resp, b"predicted-port-pong");

    assert_eq!(host_accept.await.unwrap(), *guest_id.peer_id());

    guest.close(b"done");
    host_nat.shutdown().await;
    stun_a_task.abort();
    stun_b_task.abort();
}

#[tokio::test]
async fn sim_nat_symmetric_random_to_symmetric_random_fails_cleanly_with_diagnostics() {
    let (stun_a, stun_a_task) = spawn_mock_stun_server().await;

    let host_id = PeerIdentity::generate();
    let guest_id = PeerIdentity::generate();

    let (host_sock, host_handle) = DemuxUdpSocket::bind("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let (guest_sock, guest_handle) = DemuxUdpSocket::bind("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();

    // BOTH Host and Guest are behind strict SymmetricRandom NATs!
    let host_nat = SimNatBox::new(SimNatMode::SymmetricRandom, host_handle.local_addr()).await;
    let guest_nat = SimNatBox::new(SimNatMode::SymmetricRandom, guest_handle.local_addr()).await;

    let host_stale_stun = probe_stun_server(&host_handle, host_nat.route_to(stun_a).await, Duration::from_secs(2))
        .await
        .unwrap();
    let guest_stale_stun = probe_stun_server(&guest_handle, guest_nat.route_to(stun_a).await, Duration::from_secs(2))
        .await
        .unwrap();

    let host_bundle = CandidateBundle {
        peer_id: host_id.peer_id().clone(),
        public_key: host_id.public_key_bytes(),
        nat_type: NatType::SymmetricRandom,
        has_global_ipv6: false,
        candidates: vec![NetworkCandidate {
            addr: guest_nat.route_to(host_stale_stun).await,
            kind: CandidateKind::StunReflexive,
        }],
    };
    let guest_bundle = CandidateBundle {
        peer_id: guest_id.peer_id().clone(),
        public_key: guest_id.public_key_bytes(),
        nat_type: NatType::SymmetricRandom,
        has_global_ipv6: false,
        candidates: vec![NetworkCandidate {
            addr: host_nat.route_to(guest_stale_stun).await,
            kind: CandidateKind::StunReflexive,
        }],
    };

    let nonce = [0x88u8; 8];
    let mac_key = [0xDDu8; 32];
    let punch_cfg = HolePunchConfig {
        timeout: Duration::from_millis(500),
        probe_interval: Duration::from_millis(100),
        enable_birthday_fallback: false,
        ..Default::default()
    };

    let (host_res, guest_res) = tokio::join!(
        punch_to_peer(
            &host_handle,
            host_id.peer_id(),
            &NatType::SymmetricRandom,
            &guest_bundle,
            nonce,
            &mac_key,
            &punch_cfg,
        ),
        punch_to_peer(
            &guest_handle,
            guest_id.peer_id(),
            &NatType::SymmetricRandom,
            &host_bundle,
            nonce,
            &mac_key,
            &punch_cfg,
        ),
    );

    match host_res {
        Err(NetError::HolePunchFailed { report }) => {
            assert_eq!(report.local_nat, NatType::SymmetricRandom);
            assert_eq!(report.remote_nat, NatType::SymmetricRandom);
            assert!(report.probes_sent > 0);
            assert!(report.recommendation.contains("Symmetric NAT"));
        }
        other => panic!("expected HolePunchFailed diagnostic report, got {other:?}"),
    }
    assert!(matches!(guest_res, Err(NetError::HolePunchFailed { .. })));

    host_sock.shutdown();
    guest_sock.shutdown();
    host_nat.shutdown().await;
    guest_nat.shutdown().await;
    stun_a_task.abort();
}
