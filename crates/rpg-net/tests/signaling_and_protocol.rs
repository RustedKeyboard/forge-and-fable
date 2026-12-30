use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rpg_core::{
    default_persona, AbilityMethod, AbilityScores, AudioCue, CampaignStore, CharacterSheet, Class,
    DiceRoller, Difficulty, GameEvent, GameEventPayload, RollMode, SceneDescriptor, Skill, Species,
};
use rpg_net::{
    accept_uni_stream, decode_offline_answer, decode_offline_offer, encode_offline_answer,
    encode_offline_offer, nostr_join_room, plan_reconnect_sync, punch_to_peer,
    recv_scene_art_stream, send_scene_art_stream, CandidateBundle, CandidateKind, ClientControl,
    ControlChannel, EventFrame, EventStreamSender, GuestAnswer, HolePunchConfig, HostMetadata,
    HostOffer, IncomingUniStream, LanGameAdvertisement, MdnsAdvertiser, MdnsBrowser, MdnsConfig,
    NarrativeFrame, NarrativeStreamSender, NatType, NetworkCandidate, NostrEvent, NostrHostRoom,
    NostrSignalingConfig, PeerIdentity, PeerPresence, PendingPartyIntent, QuicGuestEndpoint,
    QuicHostEndpoint, ReconnectPlan, RoomCode, SceneArtHeader, ServerControl, SyncKind,
    TurnInputMode, NOSTR_SIGNALING_KIND, WIRE_PROTOCOL_VERSION,
};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, Mutex};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

/// Minimal in-process NIP-01 ephemeral Nostr relay that strictly verifies BIP-340 signatures
/// on every published `EVENT`, enforces `#t` tag routing, and tracks live client count.
struct MockNostrRelay {
    url: String,
    active_connections: Arc<AtomicUsize>,
    observed_events: Arc<Mutex<Vec<NostrEvent>>>,
    task: tokio::task::JoinHandle<()>,
}

impl MockNostrRelay {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let url = format!("ws://{addr}");
        let active_connections = Arc::new(AtomicUsize::new(0));
        let observed_events = Arc::new(Mutex::new(Vec::<NostrEvent>::new()));
        let (tx, _) = broadcast::channel::<NostrEvent>(128);

        let active_clone = Arc::clone(&active_connections);
        let obs_clone = Arc::clone(&observed_events);
        let tx_clone = tx.clone();

        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let active_conn = Arc::clone(&active_clone);
                let obs_conn = Arc::clone(&obs_clone);
                let tx_conn = tx_clone.clone();
                let mut rx_conn = tx_conn.subscribe();

                tokio::spawn(async move {
                    let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                        return;
                    };
                    active_conn.fetch_add(1, Ordering::SeqCst);
                    let (mut sink, mut stream) = ws.split();
                    // sub_id -> set of `#t` filter values
                    let mut subs: HashMap<String, Vec<String>> = HashMap::new();

                    loop {
                        tokio::select! {
                            incoming = stream.next() => {
                                match incoming {
                                    Some(Ok(Message::Text(text))) => {
                                        let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) else {
                                            continue;
                                        };
                                        let Some(arr) = val.as_array() else { continue };
                                        let Some(cmd) = arr.first().and_then(|v| v.as_str()) else { continue };

                                        match cmd {
                                            "REQ" if arr.len() >= 3 => {
                                                let Some(sub_id) = arr[1].as_str() else { continue };
                                                let tags: Vec<String> = arr[2]
                                                    .get("#t")
                                                    .and_then(|v| v.as_array())
                                                    .map(|a| {
                                                        a.iter()
                                                            .filter_map(|x| x.as_str().map(String::from))
                                                            .collect()
                                                    })
                                                    .unwrap_or_default();
                                                subs.insert(sub_id.to_string(), tags);
                                                let eose = serde_json::json!(["EOSE", sub_id]);
                                                let _ = sink.send(Message::Text(eose.to_string().into())).await;
                                            }
                                            "CLOSE" if arr.len() >= 2 => {
                                                if let Some(sub_id) = arr[1].as_str() {
                                                    subs.remove(sub_id);
                                                }
                                            }
                                            "EVENT" if arr.len() >= 2 => {
                                                let Ok(ev) = serde_json::from_value::<NostrEvent>(arr[1].clone()) else {
                                                    continue;
                                                };
                                                // Enforce strict NIP-01 SHA-256 ID + BIP-340 Schnorr signature!
                                                let ok = ev.verify().is_ok();
                                                let ok_msg = serde_json::json!(["OK", ev.id, ok, if ok { "" } else { "invalid sig" }]);
                                                let _ = sink.send(Message::Text(ok_msg.to_string().into())).await;
                                                if ok {
                                                    obs_conn.lock().await.push(ev.clone());
                                                    let _ = tx_conn.send(ev);
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                                    _ => {}
                                }
                            }
                            Ok(ev) = rx_conn.recv() => {
                                let ev_tags: Vec<&str> = ev.tags.iter()
                                    .filter(|t| t.len() >= 2 && t[0] == "t")
                                    .map(|t| t[1].as_str())
                                    .collect();
                                for (sub_id, filter_tags) in &subs {
                                    let matches = filter_tags.is_empty()
                                        || filter_tags.iter().any(|ft| ev_tags.contains(&ft.as_str()));
                                    if matches {
                                        let msg = serde_json::json!(["EVENT", sub_id, ev]);
                                        let _ = sink.send(Message::Text(msg.to_string().into())).await;
                                    }
                                }
                            }
                        }
                    }

                    active_conn.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });

        Self {
            url,
            active_connections,
            observed_events,
            task,
        }
    }
}

impl Drop for MockNostrRelay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn sample_fighter(id: &str, name: &str) -> CharacterSheet {
    let mut skills = BTreeSet::new();
    skills.insert(Skill::Athletics);
    skills.insert(Skill::Perception);
    CharacterSheet::new_level_1(
        id,
        name,
        Species::Human,
        Class::Fighter,
        "Soldier",
        AbilityMethod::StandardArray,
        AbilityScores::new(15, 14, 13, 10, 12, 8),
        skills,
    )
    .unwrap()
}

fn loopback_bundle(identity: &PeerIdentity, local_addr: SocketAddr) -> CandidateBundle {
    CandidateBundle {
        peer_id: identity.peer_id().clone(),
        public_key: identity.public_key_bytes(),
        nat_type: NatType::OpenOrPortMapped,
        has_global_ipv6: false,
        candidates: vec![NetworkCandidate {
            addr: local_addr,
            kind: CandidateKind::LanV4,
        }],
    }
}

#[tokio::test]
async fn nostr_ephemeral_signaling_encrypts_payloads_completes_quic_and_closes_relays() {
    let relay1 = MockNostrRelay::start().await;
    let relay2 = MockNostrRelay::start().await;

    let room_code = RoomCode::generate();
    let host_id = PeerIdentity::generate();
    let guest_id = PeerIdentity::generate();

    let host_ep = QuicHostEndpoint::bind("127.0.0.1:0".parse().unwrap(), host_id.clone())
        .await
        .unwrap();
    let guest_ep = QuicGuestEndpoint::bind("127.0.0.1:0".parse().unwrap(), guest_id.clone())
        .await
        .unwrap();

    let host_bundle = loopback_bundle(&host_id, host_ep.local_addr());
    let guest_bundle = loopback_bundle(&guest_id, guest_ep.local_addr());

    let offer = HostOffer::new_for_room_code(
        host_bundle.clone(),
        HostMetadata {
            campaign_title: "Emberfall Sanctum".into(),
            host_display_name: "HostDM".into(),
            difficulty: Difficulty::Adventurer,
            party_count: 1,
            max_party_size: 4,
        },
    );

    let cfg = NostrSignalingConfig {
        relays: vec![relay1.url.clone(), relay2.url.clone()],
        connect_timeout: Duration::from_secs(2),
        offer_republish_interval: Duration::from_millis(500),
        exchange_timeout: Duration::from_secs(5),
    };

    let mut host_room = NostrHostRoom::open(room_code.clone(), offer.clone(), cfg.clone())
        .await
        .unwrap();
    assert_eq!(host_room.connected_relays().len(), 2);

    // Guest with a WRONG room code must time out and fail to decrypt.
    let wrong_code = RoomCode::parse("FORGE-ZZZZ-ZZZZ").unwrap();
    if wrong_code != room_code {
        let mut short_cfg = cfg.clone();
        short_cfg.exchange_timeout = Duration::from_millis(450);
        let wrong_res =
            nostr_join_room(&wrong_code, "Intruder", guest_bundle.clone(), short_cfg).await;
        assert!(wrong_res.is_err());
    }

    // Legitimate Guest joins with the Room Code over both relays.
    let received_offer =
        nostr_join_room(&room_code, "Lyra", guest_bundle.clone(), cfg.clone())
            .await
            .unwrap();
    assert_eq!(received_offer.offer_id, offer.offer_id);
    assert_eq!(received_offer.host_bundle.peer_id, *host_id.peer_id());

    // Host receives the validated GuestAnswer (deduplicated across both relays!).
    let received_answer = timeout(Duration::from_secs(3), host_room.recv_guest_answer())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(received_answer.guest_display_name, "Lyra");
    assert_eq!(received_answer.guest_bundle.peer_id, *guest_id.peer_id());

    // Ensure duplicate copy from relay2 was deduplicated.
    assert!(
        timeout(Duration::from_millis(250), host_room.recv_guest_answer())
            .await
            .is_err(),
        "duplicate GuestAnswer from second relay should have been deduplicated"
    );

    // Verify relays NEVER saw plaintext Room Code, IPs, campaign title, or Ed25519 PeerIds!
    let r1_events = relay1.observed_events.lock().await.clone();
    assert!(!r1_events.is_empty());
    for ev in &r1_events {
        assert_eq!(ev.kind, NOSTR_SIGNALING_KIND);
        assert!(ev.verify().is_ok());
        assert!(!ev.content.contains(room_code.as_str()));
        assert!(!ev.content.contains("Emberfall"));
        assert!(!ev.content.contains("127.0.0.1"));
        assert!(!ev.content.contains(host_id.peer_id().as_str()));
        assert!(!ev.content.contains(guest_id.peer_id().as_str()));
    }

    // Host closes Nostr lobby as soon as party joins -> zero relay connections left open!
    host_room.close().await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(relay1.active_connections.load(Ordering::SeqCst), 0);
    assert_eq!(relay2.active_connections.load(Ordering::SeqCst), 0);

    // Complete direct zero-relay UDP hole punch + mutual Ed25519 QUIC handshake!
    let mac_key = received_offer
        .resolve_punch_mac_key(Some(&room_code.derive_keys()))
        .unwrap();
    host_ep.authorize_guest(received_answer.guest_bundle.public_key);

    let host_demux = host_ep.demux_handle();
    let guest_demux = guest_ep.demux_handle();
    let punch_cfg = HolePunchConfig::default();

    let (host_punch, guest_punch) = tokio::join!(
        punch_to_peer(
            &host_demux,
            host_id.peer_id(),
            &NatType::OpenOrPortMapped,
            &received_answer.guest_bundle,
            received_offer.offer_id,
            &mac_key,
            &punch_cfg,
        ),
        punch_to_peer(
            &guest_demux,
            guest_id.peer_id(),
            &NatType::OpenOrPortMapped,
            &received_offer.host_bundle,
            received_offer.offer_id,
            &mac_key,
            &punch_cfg,
        ),
    );
    let guest_ok = guest_punch.unwrap();
    host_punch.unwrap();

    let (accepted, connected) = tokio::join!(
        host_ep.accept(),
        guest_ep.connect_pinned(guest_ok.remote_addr, received_offer.host_bundle.public_key),
    );
    let host_conn = accepted.unwrap().unwrap();
    let guest_conn = connected.unwrap();
    assert_eq!(host_conn.peer_id, *guest_id.peer_id());
    assert_eq!(guest_conn.peer_id, *host_id.peer_id());

    host_ep.close(b"done");
    guest_ep.close(b"done");
}

#[tokio::test]
async fn offline_qr_tokens_drive_direct_p2p_quic_without_any_relay() {
    let host_id = PeerIdentity::generate();
    let guest_id = PeerIdentity::generate();

    let host_ep = QuicHostEndpoint::bind("127.0.0.1:0".parse().unwrap(), host_id.clone())
        .await
        .unwrap();
    let guest_ep = QuicGuestEndpoint::bind("127.0.0.1:0".parse().unwrap(), guest_id.clone())
        .await
        .unwrap();

    let offer = HostOffer::new_for_offline(
        loopback_bundle(&host_id, host_ep.local_addr()),
        HostMetadata {
            campaign_title: "Offline Table".into(),
            host_display_name: "GM".into(),
            difficulty: Difficulty::Ironman,
            party_count: 1,
            max_party_size: 4,
        },
    );
    let offer_token = encode_offline_offer(&offer).unwrap();
    let decoded_offer = decode_offline_offer(&offer_token).unwrap();

    let answer = GuestAnswer::new(
        decoded_offer.offer_id,
        "Sera",
        loopback_bundle(&guest_id, guest_ep.local_addr()),
    );
    let answer_token = encode_offline_answer(&answer).unwrap();
    let decoded_answer = decode_offline_answer(&answer_token).unwrap();

    host_ep.authorize_guest(decoded_answer.guest_bundle.public_key);
    let mac_key = decoded_offer.resolve_punch_mac_key(None).unwrap();

    let host_demux = host_ep.demux_handle();
    let guest_demux = guest_ep.demux_handle();
    let punch_cfg = HolePunchConfig::default();

    let (hp, gp) = tokio::join!(
        punch_to_peer(
            &host_demux,
            host_id.peer_id(),
            &NatType::OpenOrPortMapped,
            &decoded_answer.guest_bundle,
            decoded_offer.offer_id,
            &mac_key,
            &punch_cfg,
        ),
        punch_to_peer(
            &guest_demux,
            guest_id.peer_id(),
            &NatType::OpenOrPortMapped,
            &decoded_offer.host_bundle,
            decoded_offer.offer_id,
            &mac_key,
            &punch_cfg,
        ),
    );
    hp.unwrap();
    let gp = gp.unwrap();

    let (a, c) = tokio::join!(
        host_ep.accept(),
        guest_ep.connect_pinned(gp.remote_addr, decoded_offer.host_bundle.public_key),
    );
    assert_eq!(a.unwrap().unwrap().peer_id, *guest_id.peer_id());
    assert_eq!(c.unwrap().peer_id, *host_id.peer_id());

    host_ep.close(b"done");
    guest_ep.close(b"done");
}

#[tokio::test]
async fn lan_mdns_advertiser_and_browser_discover_host_over_loopback() {
    let host_id = PeerIdentity::generate();
    let ad = LanGameAdvertisement {
        host_peer_id: host_id.peer_id().clone(),
        host_public_key: host_id.public_key_bytes(),
        campaign_title: "Lan Tavern".into(),
        host_display_name: "Bram".into(),
        difficulty: Difficulty::Story,
        party_count: 1,
        max_party_size: 4,
        port: 49333,
        addrs: vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 77))],
        room_code_required: true,
    };

    // Unicast loopback config avoids OS port 5353 / multicast firewall flakiness in CI.
    let adv_cfg = MdnsConfig {
        multicast_addr: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
        bind_addr: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
        use_multicast: false,
        announce_interval: Duration::from_secs(60),
        record_ttl_secs: 120,
    };
    let advertiser = MdnsAdvertiser::start(ad, adv_cfg).await.unwrap();
    let adv_v4 = match advertiser.local_addr() {
        SocketAddr::V4(v4) => v4,
        _ => unreachable!(),
    };

    let browser_cfg = MdnsConfig {
        multicast_addr: adv_v4,
        bind_addr: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
        use_multicast: false,
        announce_interval: Duration::from_secs(60),
        record_ttl_secs: 120,
    };
    let discovered = MdnsBrowser::browse_once(Duration::from_millis(250), browser_cfg)
        .await
        .unwrap();

    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].host_peer_id, *host_id.peer_id());
    assert_eq!(discovered[0].campaign_title, "Lan Tavern");
    assert_eq!(discovered[0].port, 49333);
    assert_eq!(discovered[0].to_candidates().len(), 1);

    advertiser.stop().await;
}

#[tokio::test]
async fn multiplexed_quic_wire_protocol_streams_all_channels_and_reconnects_from_seq() {
    let host_id = PeerIdentity::generate();
    let guest_id = PeerIdentity::generate();

    let host_ep = QuicHostEndpoint::bind("127.0.0.1:0".parse().unwrap(), host_id.clone())
        .await
        .unwrap();
    let guest_ep = QuicGuestEndpoint::bind("127.0.0.1:0".parse().unwrap(), guest_id.clone())
        .await
        .unwrap();
    host_ep.authorize_guest(guest_id.public_key_bytes());

    // Build an authoritative campaign store with initial state + turn 1 events.
    let mut store = CampaignStore::open_in_memory().unwrap();
    let host_pc = sample_fighter("pc_host", "Alden");
    let guest_pc = sample_fighter("pc_guest", "Lyra");
    let initial_state = store
        .create_campaign(
            "camp_mp",
            "Shattered Crown",
            Difficulty::Adventurer,
            default_persona(),
            4242,
            vec![host_pc],
            SceneDescriptor::default(),
            1_700_000_000,
        )
        .unwrap();

    // First connection: JoinTable + Snapshot + Narrative + 200 KiB SceneArt concurrently!
    let (h_conn_res, g_conn_res) = tokio::join!(
        host_ep.accept(),
        guest_ep.connect_pinned(host_ep.local_addr(), host_id.public_key_bytes()),
    );
    let host_conn = h_conn_res.unwrap().unwrap().connection;
    let guest_conn = g_conn_res.unwrap().connection;

    let art_bytes: Vec<u8> = (0..(200 * 1024)).map(|i| (i % 251) as u8).collect();
    let art_header = SceneArtHeader {
        prompt_hash: "abc123deadbeef".into(),
        prompt: "A torchlit stone crypt".into(),
        mime_type: "image/png".into(),
        width: 512,
        height: 512,
        total_bytes: art_bytes.len() as u32,
    };

    let mut roller = DiceRoller::from_seed(99);
    let roll = roller.roll_d20(4, RollMode::Normal);

    let initial_events = store.list_events("camp_mp").unwrap();
    let host_peer_id_copy = host_id.peer_id().clone();
    let guest_peer_id_copy = guest_id.peer_id().clone();
    let art_bytes_host = art_bytes.clone();
    let art_header_host = art_header.clone();
    let roll_host = roll.clone();
    let state_host = initial_state.clone();

    let host_conn_task = host_conn.clone();
    let host_task = tokio::spawn(async move {
        let mut ctrl = ControlChannel::accept_host(&host_conn_task).await.unwrap();
        let req = ctrl.recv_client().await.unwrap().unwrap();
        assert!(matches!(req, ClientControl::JoinTable { .. }));

        ctrl.send_server(&ServerControl::JoinAccepted {
            campaign_id: "camp_mp".into(),
            campaign_title: "Shattered Crown".into(),
            assigned_character_id: "pc_guest".into(),
            host_peer_id: host_peer_id_copy.clone(),
            current_seq: 1,
            party_roster: vec![PeerPresence {
                peer_id: guest_peer_id_copy.clone(),
                display_name: "Lyra".into(),
                character_id: Some("pc_guest".into()),
                character_name: Some("Lyra".into()),
                is_host: false,
                connected: true,
                ready: false,
                ping_ms: Some(12),
            }],
        })
        .await
        .unwrap();

        ctrl.send_server(&ServerControl::SyncState {
            sync_kind: SyncKind::FullSnapshot,
            from_seq: 0,
            to_seq: 1,
        })
        .await
        .unwrap();

        // Open Event, Narrative, and SceneArt streams concurrently!
        let mut ev_tx = EventStreamSender::open_host(&host_conn_task).await.unwrap();
        ev_tx
            .send(&EventFrame::Snapshot {
                state: Box::new(state_host),
                active_events: initial_events,
                last_seq: 1,
            })
            .await
            .unwrap();
        ev_tx.finish().unwrap();

        let mut nar_tx = NarrativeStreamSender::open_host(&host_conn_task).await.unwrap();
        nar_tx
            .send(&NarrativeFrame::TurnStarted {
                campaign_id: "camp_mp".into(),
                turn_index: 1,
                is_regenerate: false,
                active_speaker: Some("Lyra".into()),
            })
            .await
            .unwrap();
        nar_tx
            .send(&NarrativeFrame::Delta {
                turn_index: 1,
                text: "Torches flicker along the damp masonry.".into(),
            })
            .await
            .unwrap();
        nar_tx
            .send(&NarrativeFrame::DiceRolled {
                turn_index: 1,
                actor_id: "pc_guest".into(),
                label: "Perception Check".into(),
                outcome: roll_host,
            })
            .await
            .unwrap();
        nar_tx
            .send(&NarrativeFrame::TurnCompleted {
                turn_index: 1,
                last_seq: 1,
            })
            .await
            .unwrap();
        nar_tx.finish().unwrap();

        send_scene_art_stream(&host_conn_task, &art_header_host, &art_bytes_host)
            .await
            .unwrap();

        // Handle intent + ping on Control stream
        let intent_msg = ctrl.recv_client().await.unwrap().unwrap();
        assert!(matches!(intent_msg, ClientControl::SubmitIntent { .. }));
        ctrl.send_server(&ServerControl::IntentQueueUpdated {
            turn_index: 1,
            mode: TurnInputMode::ExplorationGather,
            intents: vec![PendingPartyIntent {
                peer_id: guest_peer_id_copy,
                character_id: "pc_guest".into(),
                character_name: "Lyra".into(),
                intent_text: "Inspect the runes".into(),
                ready: true,
                submitted_at_epoch_s: 1_700_000_010,
            }],
            active_combatant_id: None,
        })
        .await
        .unwrap();

        let ping = ctrl.recv_client().await.unwrap().unwrap();
        if let ClientControl::Ping { nonce } = ping {
            ctrl.send_server(&ServerControl::Pong { nonce })
                .await
                .unwrap();
        } else {
            panic!("expected Ping");
        }
    });

    // Guest side receives Control + all 3 unidirectional stream types concurrently!
    let mut g_ctrl = ControlChannel::open_guest(&guest_conn).await.unwrap();
    g_ctrl
        .send_client(&ClientControl::JoinTable {
            protocol_version: WIRE_PROTOCOL_VERSION,
            display_name: "Lyra".into(),
            character: Some(guest_pc),
            existing_character_id: None,
        })
        .await
        .unwrap();

    let joined = g_ctrl.recv_server().await.unwrap().unwrap();
    assert!(matches!(joined, ServerControl::JoinAccepted { current_seq: 1, .. }));
    let sync = g_ctrl.recv_server().await.unwrap().unwrap();
    assert!(matches!(
        sync,
        ServerControl::SyncState {
            sync_kind: SyncKind::FullSnapshot,
            ..
        }
    ));

    let mut got_snapshot = false;
    let mut got_narrative_delta = String::new();
    let mut got_roll = None;
    let mut got_art = None;

    for _ in 0..3 {
        match accept_uni_stream(&guest_conn).await.unwrap().unwrap() {
            IncomingUniStream::Event(mut rx) => {
                if let Some(EventFrame::Snapshot { last_seq, .. }) = rx.recv().await.unwrap() {
                    assert_eq!(last_seq, 1);
                    got_snapshot = true;
                }
            }
            IncomingUniStream::Narrative(mut rx) => {
                while let Some(frame) = rx.recv().await.unwrap() {
                    match frame {
                        NarrativeFrame::Delta { text, .. } => got_narrative_delta.push_str(&text),
                        NarrativeFrame::DiceRolled { outcome, .. } => got_roll = Some(outcome),
                        _ => {}
                    }
                }
            }
            IncomingUniStream::SceneArt(mut rx) => {
                got_art = Some(recv_scene_art_stream(&mut rx).await.unwrap());
            }
        }
    }

    assert!(got_snapshot);
    assert_eq!(got_narrative_delta, "Torches flicker along the damp masonry.");
    assert_eq!(got_roll, Some(roll));
    let art_payload = got_art.expect("expected SceneArt payload");
    assert_eq!(art_payload.header, art_header);
    assert_eq!(art_payload.bytes, art_bytes);

    g_ctrl
        .send_client(&ClientControl::SubmitIntent {
            turn_index: 1,
            character_id: "pc_guest".into(),
            intent_text: "Inspect the runes".into(),
        })
        .await
        .unwrap();
    let queue_upd = g_ctrl.recv_server().await.unwrap().unwrap();
    assert!(matches!(queue_upd, ServerControl::IntentQueueUpdated { .. }));

    g_ctrl
        .send_client(&ClientControl::Ping { nonce: 777 })
        .await
        .unwrap();
    assert_eq!(
        g_ctrl.recv_server().await.unwrap().unwrap(),
        ServerControl::Pong { nonce: 777 }
    );

    host_task.await.unwrap();
    guest_conn.close(0u32.into(), b"simulate wifi drop");

    // ---- Simulate ReconnectFromSeq after Host commits 2 new events ----
    store
        .append_event(
            "camp_mp",
            1,
            1_700_000_050,
            GameEventPayload::TurnNarrative {
                player_intent: "Inspect the runes".into(),
                narrative: "Ancient dwarvish markings glow softly.".into(),
                scene: SceneDescriptor::default(),
                audio_cue: AudioCue::DoorCreak,
                quick_actions: vec!["Read aloud".into()],
            },
            Some("Ancient dwarvish markings glow softly.".into()),
        )
        .unwrap();
    store
        .append_event(
            "camp_mp",
            1,
            1_700_000_051,
            GameEventPayload::GoldChanged {
                character_id: "pc_host".into(),
                delta: 15,
            },
            None,
        )
        .unwrap();
    let all_events: Vec<GameEvent> = store.list_events("camp_mp").unwrap();
    assert_eq!(all_events.len(), 3);

    let (h2_res, g2_res) = tokio::join!(
        host_ep.accept(),
        guest_ep.connect_pinned(host_ep.local_addr(), host_id.public_key_bytes()),
    );
    let host_conn2 = h2_res.unwrap().unwrap().connection;
    let guest_conn2 = g2_res.unwrap().connection;

    let host_conn2_task = host_conn2.clone();
    let host_reconn_task = tokio::spawn(async move {
        let mut ctrl = ControlChannel::accept_host(&host_conn2_task).await.unwrap();
        let req = ctrl.recv_client().await.unwrap().unwrap();
        let ClientControl::ReconnectFromSeq { last_seen_seq, .. } = req else {
            panic!("expected ReconnectFromSeq");
        };
        assert_eq!(last_seen_seq, 1);

        let ReconnectPlan::Delta {
            from_seq,
            to_seq,
            events,
        } = plan_reconnect_sync(&all_events, last_seen_seq)
        else {
            panic!("expected Delta reconnect plan");
        };
        assert_eq!(from_seq, 1);
        assert_eq!(to_seq, 3);
        assert_eq!(events.len(), 2);

        ctrl.send_server(&ServerControl::SyncState {
            sync_kind: SyncKind::Delta,
            from_seq,
            to_seq,
        })
        .await
        .unwrap();

        let mut ev_tx = EventStreamSender::open_host(&host_conn2_task).await.unwrap();
        ev_tx.send(&EventFrame::Batch { events }).await.unwrap();
        ev_tx.finish().unwrap();
    });

    let mut g_ctrl2 = ControlChannel::open_guest(&guest_conn2).await.unwrap();
    g_ctrl2
        .send_client(&ClientControl::ReconnectFromSeq {
            protocol_version: WIRE_PROTOCOL_VERSION,
            display_name: "Lyra".into(),
            character_id: Some("pc_guest".into()),
            last_seen_seq: 1,
        })
        .await
        .unwrap();

    let sync2 = g_ctrl2.recv_server().await.unwrap().unwrap();
    assert_eq!(
        sync2,
        ServerControl::SyncState {
            sync_kind: SyncKind::Delta,
            from_seq: 1,
            to_seq: 3,
        }
    );
    let IncomingUniStream::Event(mut ev_rx2) =
        accept_uni_stream(&guest_conn2).await.unwrap().unwrap()
    else {
        panic!("expected Event uni stream on reconnect");
    };
    let Some(EventFrame::Batch {
        events: delta_events,
    }) = ev_rx2.recv().await.unwrap()
    else {
        panic!("expected EventFrame::Batch");
    };
    assert_eq!(delta_events.len(), 2);
    assert_eq!(delta_events[0].seq, 2);
    assert_eq!(delta_events[1].seq, 3);

    host_reconn_task.await.unwrap();
    host_ep.close(b"done");
    guest_ep.close(b"done");
}
