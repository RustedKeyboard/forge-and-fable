use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot, RwLock};
use tokio::time::{interval, timeout};
use tokio_tungstenite::tungstenite::Message;

use crate::error::NetError;
use crate::nat::CandidateBundle;
use crate::room_code::{decode_hex, encode_hex_lower, RoomCode, RoomKeys};
use crate::signaling::{now_epoch_secs, GuestAnswer, GuestHello, HostOffer, SignalingEnvelope};

/// Default public Nostr relays used strictly for ephemeral E2E-encrypted signaling
/// and immediately disconnected once peer candidates are exchanged.
pub const DEFAULT_NOSTR_RELAYS: &[&str] = &[
    "wss://relay.damus.io",
    "wss://nos.lol",
    "wss://relay.primal.net",
    "wss://relay.snort.social",
];

/// NIP-01 ephemeral event kind (20000..=29999): relays forward live without storing.
pub const NOSTR_SIGNALING_KIND: u16 = 25137;

/// Configuration for zero-server Nostr ephemeral relay signaling.
#[derive(Debug, Clone)]
pub struct NostrSignalingConfig {
    pub relays: Vec<String>,
    pub connect_timeout: Duration,
    pub offer_republish_interval: Duration,
    pub exchange_timeout: Duration,
}

impl Default for NostrSignalingConfig {
    fn default() -> Self {
        Self {
            relays: DEFAULT_NOSTR_RELAYS
                .iter()
                .map(|r| (*r).to_string())
                .collect(),
            connect_timeout: Duration::from_secs(5),
            offer_republish_interval: Duration::from_millis(2500),
            exchange_timeout: Duration::from_secs(15),
        }
    }
}

/// Ephemeral secp256k1 keypair used strictly to sign NIP-01 ephemeral signaling events.
/// Never reused as a peer's permanent Ed25519 identity.
#[derive(Clone)]
pub struct NostrKeypair {
    secret: [u8; 32],
    public_x: [u8; 32],
}

impl std::fmt::Debug for NostrKeypair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NostrKeypair")
            .field("pubkey", &self.public_key_hex())
            .finish_non_exhaustive()
    }
}

impl NostrKeypair {
    /// Generates a fresh random ephemeral secp256k1 keypair.
    pub fn generate() -> Self {
        loop {
            let mut secret = [0u8; 32];
            OsRng.fill_bytes(&mut secret);
            if let Ok(kp) = Self::from_secret_bytes(secret) {
                return kp;
            }
        }
    }

    /// Constructs a keypair from a 32-byte secp256k1 secret scalar (`1 <= d < n`).
    pub fn from_secret_bytes(secret: [u8; 32]) -> Result<Self, NetError> {
        let public_x = bip340::public_key_from_secret(&secret)?;
        Ok(Self { secret, public_x })
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.public_x
    }

    pub fn public_key_hex(&self) -> String {
        encode_hex_lower(&self.public_x)
    }

    /// Signs a 32-byte message hash with BIP-340 Schnorr using fresh random auxiliary entropy.
    pub fn sign_schnorr(&self, msg32: &[u8; 32]) -> Result<[u8; 64], NetError> {
        let mut aux = [0u8; 32];
        OsRng.fill_bytes(&mut aux);
        bip340::sign_with_aux(&self.secret, msg32, &aux)
    }
}

/// NIP-01 Nostr Event with BIP-340 Schnorr signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NostrEvent {
    pub id: String,
    pub pubkey: String,
    pub created_at: u64,
    pub kind: u16,
    pub tags: Vec<Vec<String>>,
    pub content: String,
    pub sig: String,
}

impl NostrEvent {
    /// Constructs and signs a NIP-01 event using `keypair`.
    pub fn new_signed(
        keypair: &NostrKeypair,
        kind: u16,
        tags: Vec<Vec<String>>,
        content: String,
        created_at: u64,
    ) -> Result<Self, NetError> {
        let pubkey = keypair.public_key_hex();
        let id_bytes = compute_nip01_event_id(&pubkey, created_at, kind, &tags, &content)?;
        let sig_bytes = keypair.sign_schnorr(&id_bytes)?;
        Ok(Self {
            id: encode_hex_lower(&id_bytes),
            pubkey,
            created_at,
            kind,
            tags,
            content,
            sig: encode_hex_lower(&sig_bytes),
        })
    }

    /// Verifies both the canonical NIP-01 SHA-256 `id` and the BIP-340 Schnorr `sig`.
    pub fn verify(&self) -> Result<(), NetError> {
        let expected_id = compute_nip01_event_id(
            &self.pubkey,
            self.created_at,
            self.kind,
            &self.tags,
            &self.content,
        )?;
        let actual_id = decode_hex(&self.id)?;
        if actual_id.len() != 32 || actual_id.as_slice() != expected_id.as_slice() {
            return Err(NetError::Nostr("Nostr event id mismatch".into()));
        }

        let pk_vec = decode_hex(&self.pubkey)?;
        let sig_vec = decode_hex(&self.sig)?;
        if pk_vec.len() != 32 || sig_vec.len() != 64 {
            return Err(NetError::Nostr(
                "invalid Nostr pubkey or signature length".into(),
            ));
        }

        let mut pk = [0u8; 32];
        pk.copy_from_slice(&pk_vec);
        let mut sig = [0u8; 64];
        sig.copy_from_slice(&sig_vec);

        if !bip340::verify(&pk, &expected_id, &sig) {
            return Err(NetError::Nostr(
                "Nostr BIP-340 Schnorr signature verification failed".into(),
            ));
        }
        Ok(())
    }
}

fn compute_nip01_event_id(
    pubkey_hex: &str,
    created_at: u64,
    kind: u16,
    tags: &[Vec<String>],
    content: &str,
) -> Result<[u8; 32], NetError> {
    let canonical = serde_json::to_string(&(0u8, pubkey_hex, created_at, kind, tags, content))
        .map_err(|e| NetError::Serialization(format!("failed to encode NIP-01 payload: {e}")))?;
    let digest = Sha256::digest(canonical.as_bytes());
    let mut id = [0u8; 32];
    id.copy_from_slice(&digest);
    Ok(id)
}

/// Builds a signed NIP-01 ephemeral signaling event whose `content` is E2E-encrypted
/// with the room's ChaCha20-Poly1305 AEAD key.
pub fn build_encrypted_nostr_event(
    keypair: &NostrKeypair,
    keys: &RoomKeys,
    envelope: &SignalingEnvelope,
) -> Result<NostrEvent, NetError> {
    let ciphertext_b64 = keys.seal_json(envelope)?;
    let tags = vec![vec!["t".to_string(), keys.nostr_filter_tag()]];
    NostrEvent::new_signed(
        keypair,
        NOSTR_SIGNALING_KIND,
        tags,
        ciphertext_b64,
        now_epoch_secs(),
    )
}

/// Verifies a NIP-01 event signature and decrypts its E2E-encrypted `SignalingEnvelope`.
pub fn parse_encrypted_nostr_event(
    event: &NostrEvent,
    keys: &RoomKeys,
) -> Result<SignalingEnvelope, NetError> {
    if event.kind != NOSTR_SIGNALING_KIND {
        return Err(NetError::Nostr(format!(
            "unexpected Nostr event kind {}",
            event.kind
        )));
    }
    event.verify()?;
    keys.open_json(&event.content)
}

/// Active Host-side ephemeral Nostr signaling lobby.
///
/// Publishes the E2E-encrypted `HostOffer` on connected relays, responds immediately to any
/// `GuestHello`, and streams validated `GuestAnswer`s to the caller. Closing or dropping this
/// handle immediately closes every Nostr relay WebSocket connection.
pub struct NostrHostRoom {
    room_code: RoomCode,
    keys: RoomKeys,
    connected_relays: Vec<String>,
    offer: Arc<RwLock<HostOffer>>,
    answers_rx: mpsc::Receiver<GuestAnswer>,
    shutdown_txs: Vec<oneshot::Sender<()>>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl NostrHostRoom {
    /// Opens a Host signaling room across all reachable configured relays (requires >= 1).
    pub async fn open(
        room_code: RoomCode,
        initial_offer: HostOffer,
        config: NostrSignalingConfig,
    ) -> Result<Self, NetError> {
        initial_offer.validate()?;
        if config.relays.is_empty() {
            return Err(NetError::Nostr("no Nostr relays configured".into()));
        }

        let keys = room_code.derive_keys();
        let keypair = NostrKeypair::generate();
        let offer_arc = Arc::new(RwLock::new(initial_offer));
        let (answers_tx, answers_rx) = mpsc::channel::<GuestAnswer>(32);
        let seen_event_ids = Arc::new(tokio::sync::Mutex::new(HashSet::<String>::new()));

        let mut connect_futs = Vec::new();
        for url in &config.relays {
            let url_owned = url.clone();
            let timeout_dur = config.connect_timeout;
            connect_futs.push(tokio::spawn(async move {
                let res = timeout(
                    timeout_dur,
                    tokio_tungstenite::connect_async(url_owned.as_str()),
                )
                .await;
                (url_owned, res)
            }));
        }

        let mut connected_relays = Vec::new();
        let mut shutdown_txs = Vec::new();
        let mut tasks = Vec::new();

        for fut in connect_futs {
            let Ok((relay_url, Ok(Ok((ws_stream, _))))) = fut.await else {
                continue;
            };
            connected_relays.push(relay_url.clone());

            let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
            shutdown_txs.push(shutdown_tx);

            let keys_clone = keys.clone();
            let kp_clone = keypair.clone();
            let offer_clone = Arc::clone(&offer_arc);
            let answers_tx_clone = answers_tx.clone();
            let seen_clone = Arc::clone(&seen_event_ids);
            let republish_every = config.offer_republish_interval;

            let handle = tokio::spawn(async move {
                let (mut sink, mut stream) = ws_stream.split();
                let sub_id = format!("ffh_{}", &keys_clone.rendezvous_tag[..10]);
                let since = now_epoch_secs().saturating_sub(60);

                // Subscribe to room rendezvous tag.
                let req = serde_json::json!([
                    "REQ",
                    sub_id,
                    {
                        "kinds": [NOSTR_SIGNALING_KIND],
                        "#t": [keys_clone.nostr_filter_tag()],
                        "since": since
                    }
                ]);
                if sink.send(Message::Text(req.to_string().into())).await.is_err() {
                    return;
                }

                // Publish initial offer immediately.
                let _ = publish_current_offer(&mut sink, &kp_clone, &keys_clone, &offer_clone).await;

                let mut ticker = interval(republish_every);
                ticker.tick().await; // consume immediate tick

                loop {
                    tokio::select! {
                        _ = &mut shutdown_rx => {
                            let close_sub = serde_json::json!(["CLOSE", sub_id]);
                            let _ = sink.send(Message::Text(close_sub.to_string().into())).await;
                            let _ = sink.send(Message::Close(None)).await;
                            let _ = sink.close().await;
                            break;
                        }
                        _ = ticker.tick() => {
                            if publish_current_offer(&mut sink, &kp_clone, &keys_clone, &offer_clone).await.is_err() {
                                break;
                            }
                        }
                        incoming = stream.next() => {
                            match incoming {
                                Some(Ok(Message::Text(text))) => {
                                    let Some(ev) = extract_relay_event(&text) else {
                                        continue;
                                    };
                                    if ev.pubkey == kp_clone.public_key_hex() {
                                        continue;
                                    }
                                    {
                                        let mut seen = seen_clone.lock().await;
                                        if !seen.insert(ev.id.clone()) {
                                            continue;
                                        }
                                    }
                                    let Ok(env) = parse_encrypted_nostr_event(&ev, &keys_clone) else {
                                        continue;
                                    };
                                    match env {
                                        SignalingEnvelope::GuestHello(_) => {
                                            // Burst our current HostOffer immediately so Guest connects fast.
                                            let _ = publish_current_offer(&mut sink, &kp_clone, &keys_clone, &offer_clone).await;
                                        }
                                        SignalingEnvelope::GuestAnswer(ans) => {
                                            let expected_offer_id = offer_clone.read().await.offer_id;
                                            if ans.offer_id == expected_offer_id && ans.validate().is_ok() {
                                                let _ = answers_tx_clone.send(ans).await;
                                            }
                                        }
                                        SignalingEnvelope::HostOffer(_) => {}
                                    }
                                }
                                Some(Ok(Message::Ping(payload))) => {
                                    let _ = sink.send(Message::Pong(payload)).await;
                                }
                                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                                _ => {}
                            }
                        }
                    }
                }
            });
            tasks.push(handle);
        }

        if connected_relays.is_empty() {
            return Err(NetError::Nostr(
                "unable to connect to any configured Nostr signaling relay".into(),
            ));
        }

        Ok(Self {
            room_code,
            keys,
            connected_relays,
            offer: offer_arc,
            answers_rx,
            shutdown_txs,
            tasks,
        })
    }

    pub fn room_code(&self) -> &RoomCode {
        &self.room_code
    }

    pub fn keys(&self) -> &RoomKeys {
        &self.keys
    }

    pub fn connected_relays(&self) -> &[String] {
        &self.connected_relays
    }

    /// Updates the advertised `HostOffer` (e.g., updated party count) for subsequent broadcasts.
    pub async fn update_offer(&self, offer: HostOffer) -> Result<(), NetError> {
        offer.validate()?;
        *self.offer.write().await = offer;
        Ok(())
    }

    /// Receives the next validated `GuestAnswer` submitted to this room.
    pub async fn recv_guest_answer(&mut self) -> Option<GuestAnswer> {
        self.answers_rx.recv().await
    }

    /// Gracefully closes all Nostr relay WebSockets and stops signaling tasks.
    pub async fn close(mut self) {
        for tx in self.shutdown_txs.drain(..) {
            let _ = tx.send(());
        }
        for handle in self.tasks.drain(..) {
            let _ = timeout(Duration::from_millis(500), handle).await;
        }
    }
}

impl Drop for NostrHostRoom {
    fn drop(&mut self) {
        for tx in self.shutdown_txs.drain(..) {
            let _ = tx.send(());
        }
        for handle in self.tasks.drain(..) {
            handle.abort();
        }
    }
}

/// Guest-side zero-server signaling exchange over ephemeral Nostr relays.
///
/// 1. Connects to configured relays in parallel and subscribes to the room's `blake3` tag.
/// 2. Publishes an E2E-encrypted `GuestHello` wakeup signal.
/// 3. Awaits and verifies the Host's E2E-encrypted `HostOffer`.
/// 4. Publishes the Guest's E2E-encrypted `GuestAnswer` carrying `guest_bundle`.
/// 5. **Immediately closes all Nostr WebSocket connections** and returns the verified `HostOffer`.
pub async fn nostr_join_room(
    room_code: &RoomCode,
    guest_display_name: impl Into<String>,
    guest_bundle: CandidateBundle,
    config: NostrSignalingConfig,
) -> Result<HostOffer, NetError> {
    if config.relays.is_empty() {
        return Err(NetError::Nostr("no Nostr relays configured".into()));
    }
    let guest_display_name = guest_display_name.into();
    let keys = room_code.derive_keys();
    let keypair = NostrKeypair::generate();

    // Connect to all configured relays in parallel.
    let mut connect_futs = Vec::new();
    for url in &config.relays {
        let url_owned = url.clone();
        let timeout_dur = config.connect_timeout;
        connect_futs.push(tokio::spawn(async move {
            let res = timeout(
                timeout_dur,
                tokio_tungstenite::connect_async(url_owned.as_str()),
            )
            .await;
            (url_owned, res)
        }));
    }

    let mut connections = Vec::new();
    for fut in connect_futs {
        if let Ok((_url, Ok(Ok((ws_stream, _))))) = fut.await {
            connections.push(ws_stream);
        }
    }
    if connections.is_empty() {
        return Err(NetError::Nostr(
            "unable to connect to any configured Nostr signaling relay".into(),
        ));
    }

    let (offer_tx, mut offer_rx) = mpsc::channel::<HostOffer>(8);
    let mut answer_txs: Vec<oneshot::Sender<NostrEvent>> = Vec::new();
    let mut shutdown_txs: Vec<oneshot::Sender<()>> = Vec::new();
    let mut tasks = Vec::new();

    let hello_env = SignalingEnvelope::GuestHello(GuestHello::new(guest_bundle.peer_id.clone()));
    let hello_event = build_encrypted_nostr_event(&keypair, &keys, &hello_env)?;

    for ws_stream in connections {
        let (ans_tx, mut ans_rx) = oneshot::channel::<NostrEvent>();
        let (shut_tx, mut shut_rx) = oneshot::channel::<()>();
        answer_txs.push(ans_tx);
        shutdown_txs.push(shut_tx);

        let keys_clone = keys.clone();
        let kp_hex = keypair.public_key_hex();
        let offer_tx_clone = offer_tx.clone();
        let hello_ev_clone = hello_event.clone();

        let handle = tokio::spawn(async move {
            let (mut sink, mut stream) = ws_stream.split();
            let sub_id = format!("ffg_{}", &keys_clone.rendezvous_tag[..10]);
            let since = now_epoch_secs().saturating_sub(60);

            let req = serde_json::json!([
                "REQ",
                sub_id,
                {
                    "kinds": [NOSTR_SIGNALING_KIND],
                    "#t": [keys_clone.nostr_filter_tag()],
                    "since": since
                }
            ]);
            if sink.send(Message::Text(req.to_string().into())).await.is_err() {
                return;
            }
            let _ = send_nostr_event(&mut sink, &hello_ev_clone).await;

            let mut retry_hello = interval(Duration::from_millis(1500));
            retry_hello.tick().await;

            loop {
                tokio::select! {
                    _ = &mut shut_rx => {
                        let close_sub = serde_json::json!(["CLOSE", sub_id]);
                        let _ = sink.send(Message::Text(close_sub.to_string().into())).await;
                        let _ = sink.send(Message::Close(None)).await;
                        let _ = sink.close().await;
                        break;
                    }
                    Ok(answer_ev) = &mut ans_rx => {
                        let _ = send_nostr_event(&mut sink, &answer_ev).await;
                        let _ = sink.flush().await;
                        // Give relay a brief moment to accept/forward before clean WS close.
                        tokio::time::sleep(Duration::from_millis(120)).await;
                        let close_sub = serde_json::json!(["CLOSE", sub_id]);
                        let _ = sink.send(Message::Text(close_sub.to_string().into())).await;
                        let _ = sink.send(Message::Close(None)).await;
                        let _ = sink.close().await;
                        break;
                    }
                    _ = retry_hello.tick() => {
                        let _ = send_nostr_event(&mut sink, &hello_ev_clone).await;
                    }
                    incoming = stream.next() => {
                        match incoming {
                            Some(Ok(Message::Text(text))) => {
                                let Some(ev) = extract_relay_event(&text) else {
                                    continue;
                                };
                                if ev.pubkey == kp_hex {
                                    continue;
                                }
                                let Ok(env) = parse_encrypted_nostr_event(&ev, &keys_clone) else {
                                    continue;
                                };
                                if let SignalingEnvelope::HostOffer(offer) = env {
                                    if offer.validate().is_ok() && !offer.is_expired(now_epoch_secs()) {
                                        let _ = offer_tx_clone.send(offer).await;
                                    }
                                }
                            }
                            Some(Ok(Message::Ping(payload))) => {
                                let _ = sink.send(Message::Pong(payload)).await;
                            }
                            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                            _ => {}
                        }
                    }
                }
            }
        });
        tasks.push(handle);
    }

    let offer = match timeout(config.exchange_timeout, offer_rx.recv()).await {
        Ok(Some(offer)) => offer,
        Ok(None) => {
            for tx in shutdown_txs {
                let _ = tx.send(());
            }
            return Err(NetError::Nostr(
                "all Nostr signaling relay connections closed before receiving HostOffer".into(),
            ));
        }
        Err(_) => {
            for tx in shutdown_txs {
                let _ = tx.send(());
            }
            return Err(NetError::Timeout(format!(
                "timed out after {}ms waiting for Host room {}",
                config.exchange_timeout.as_millis(),
                room_code
            )));
        }
    };

    // Publish our encrypted GuestAnswer across every connected relay, then close immediately.
    let answer = GuestAnswer::new(offer.offer_id, guest_display_name, guest_bundle);
    answer.validate()?;
    let answer_ev = build_encrypted_nostr_event(
        &keypair,
        &keys,
        &SignalingEnvelope::GuestAnswer(answer),
    )?;
    for tx in answer_txs {
        let _ = tx.send(answer_ev.clone());
    }
    // Wait briefly for relay tasks to flush the answer and send Close frames.
    for handle in tasks {
        let _ = timeout(Duration::from_millis(600), handle).await;
    }

    Ok(offer)
}

async fn publish_current_offer<S>(
    sink: &mut S,
    keypair: &NostrKeypair,
    keys: &RoomKeys,
    offer: &Arc<RwLock<HostOffer>>,
) -> Result<(), NetError>
where
    S: futures_util::Sink<Message> + Unpin,
{
    let current = offer.read().await.clone();
    let event =
        build_encrypted_nostr_event(keypair, keys, &SignalingEnvelope::HostOffer(current))?;
    send_nostr_event(sink, &event).await
}

async fn send_nostr_event<S>(sink: &mut S, event: &NostrEvent) -> Result<(), NetError>
where
    S: futures_util::Sink<Message> + Unpin,
{
    let frame = serde_json::json!(["EVENT", event]);
    sink.send(Message::Text(frame.to_string().into()))
        .await
        .map_err(|_| NetError::Nostr("failed to send Nostr EVENT frame".into()))
}

fn extract_relay_event(text: &str) -> Option<NostrEvent> {
    let val: serde_json::Value = serde_json::from_str(text).ok()?;
    let arr = val.as_array()?;
    if arr.len() < 3 || arr[0].as_str()? != "EVENT" {
        return None;
    }
    serde_json::from_value(arr[2].clone()).ok()
}

// ============================================================================
// Pure-Rust secp256k1 + BIP-340 Schnorr Implementation (Zero External C/Asm Deps)
// ============================================================================

pub(crate) mod bip340 {
    use sha2::{Digest, Sha256};

    use crate::error::NetError;

    /// 256-bit unsigned integer in little-endian 64-bit limbs.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    struct U256([u64; 4]);

    /// secp256k1 field prime p = 2^256 - 2^32 - 977
    const P: U256 = U256([
        0xFFFF_FFFE_FFFF_FC2F,
        0xFFFF_FFFF_FFFF_FFFF,
        0xFFFF_FFFF_FFFF_FFFF,
        0xFFFF_FFFF_FFFF_FFFF,
    ]);

    /// 2^256 - p = 2^32 + 977
    const PC: u64 = 0x1_0000_03D1;

    /// secp256k1 group order n
    const N: U256 = U256([
        0xBFD2_5E8C_D036_4141,
        0xBAAE_DCE6_AF48_A03B,
        0xFFFF_FFFF_FFFF_FFFE,
        0xFFFF_FFFF_FFFF_FFFF,
    ]);

    /// 2^256 - n (129-bit constant)
    const NC: [u64; 3] = [0x402D_A173_2FC9_BEBF, 0x4551_2319_50B7_5FC4, 1];

    /// Generator G = (GX, GY)
    const GX: U256 = U256([
        0x59F2_815B_16F8_1798,
        0x029B_FCDB_2DCE_28D9,
        0x55A0_6295_CE87_0B07,
        0x79BE_667E_F9DC_BBAC,
    ]);
    const GY: U256 = U256([
        0x9C47_D08F_FB10_D4B8,
        0xFD17_B448_A685_5419,
        0x5DA4_FBFC_0E11_08A8,
        0x483A_DA77_26A3_C465,
    ]);

    /// p - 2 (for Fermat field inversion)
    const P_MINUS_2: U256 = U256([
        0xFFFF_FFFE_FFFF_FC2D,
        0xFFFF_FFFF_FFFF_FFFF,
        0xFFFF_FFFF_FFFF_FFFF,
        0xFFFF_FFFF_FFFF_FFFF,
    ]);

    /// (p + 1) / 4 (for square root mod p, since p ≡ 3 mod 4)
    const P_PLUS_1_DIV_4: U256 = U256([
        0xFFFF_FFFF_BFFF_FF0C,
        0xFFFF_FFFF_FFFF_FFFF,
        0xFFFF_FFFF_FFFF_FFFF,
        0x3FFF_FFFF_FFFF_FFFF,
    ]);

    const ZERO: U256 = U256([0, 0, 0, 0]);
    const ONE: U256 = U256([1, 0, 0, 0]);

    impl U256 {
        fn from_be_bytes(bytes: &[u8; 32]) -> Self {
            let l3 = u64::from_be_bytes(bytes[0..8].try_into().unwrap());
            let l2 = u64::from_be_bytes(bytes[8..16].try_into().unwrap());
            let l1 = u64::from_be_bytes(bytes[16..24].try_into().unwrap());
            let l0 = u64::from_be_bytes(bytes[24..32].try_into().unwrap());
            Self([l0, l1, l2, l3])
        }

        fn to_be_bytes(self) -> [u8; 32] {
            let mut out = [0u8; 32];
            out[0..8].copy_from_slice(&self.0[3].to_be_bytes());
            out[8..16].copy_from_slice(&self.0[2].to_be_bytes());
            out[16..24].copy_from_slice(&self.0[1].to_be_bytes());
            out[24..32].copy_from_slice(&self.0[0].to_be_bytes());
            out
        }

        fn is_zero(self) -> bool {
            (self.0[0] | self.0[1] | self.0[2] | self.0[3]) == 0
        }

        fn is_odd(self) -> bool {
            (self.0[0] & 1) == 1
        }

        fn bit(self, idx: usize) -> bool {
            let limb = idx / 64;
            let bit = idx % 64;
            ((self.0[limb] >> bit) & 1) == 1
        }

        fn cmp_u256(self, rhs: Self) -> std::cmp::Ordering {
            for i in (0..4).rev() {
                if self.0[i] != rhs.0[i] {
                    return self.0[i].cmp(&rhs.0[i]);
                }
            }
            std::cmp::Ordering::Equal
        }

        fn gte(self, rhs: Self) -> bool {
            self.cmp_u256(rhs) != std::cmp::Ordering::Less
        }

        fn lt(self, rhs: Self) -> bool {
            self.cmp_u256(rhs) == std::cmp::Ordering::Less
        }

        fn add_carry(self, rhs: Self) -> (Self, bool) {
            let mut out = [0u64; 4];
            let mut carry = 0u128;
            for i in 0..4 {
                let s = (self.0[i] as u128) + (rhs.0[i] as u128) + carry;
                out[i] = s as u64;
                carry = s >> 64;
            }
            (Self(out), carry != 0)
        }

        fn sub_borrow(self, rhs: Self) -> (Self, bool) {
            let mut out = [0u64; 4];
            let mut borrow = 0u128;
            for i in 0..4 {
                let a = self.0[i] as u128;
                let b = (rhs.0[i] as u128) + borrow;
                if a >= b {
                    out[i] = (a - b) as u64;
                    borrow = 0;
                } else {
                    out[i] = ((1u128 << 64) + a - b) as u64;
                    borrow = 1;
                }
            }
            (Self(out), borrow != 0)
        }

        fn mul_wide(self, rhs: Self) -> [u64; 8] {
            let mut acc = [0u64; 8];
            for i in 0..4 {
                let mut carry = 0u128;
                for j in 0..4 {
                    let prod = (self.0[i] as u128) * (rhs.0[j] as u128)
                        + (acc[i + j] as u128)
                        + carry;
                    acc[i + j] = prod as u64;
                    carry = prod >> 64;
                }
                acc[i + 4] = carry as u64;
            }
            acc
        }
    }

    // ---- Field Arithmetic (mod P) ----

    fn fe_add(a: U256, b: U256) -> U256 {
        let (sum, carry) = a.add_carry(b);
        if carry || sum.gte(P) {
            sum.sub_borrow(P).0
        } else {
            sum
        }
    }

    fn fe_sub(a: U256, b: U256) -> U256 {
        let (diff, borrow) = a.sub_borrow(b);
        if borrow {
            diff.add_carry(P).0
        } else {
            diff
        }
    }

    fn fe_neg(a: U256) -> U256 {
        if a.is_zero() {
            ZERO
        } else {
            P.sub_borrow(a).0
        }
    }

    fn fe_mul(a: U256, b: U256) -> U256 {
        let wide = a.mul_wide(b);
        // Reduce wide = lo + hi * 2^256 ≡ lo + hi * PC (mod P)
        let mut r = [0u64; 5];
        let mut carry = 0u128;
        for i in 0..4 {
            let v = (wide[i] as u128) + (wide[i + 4] as u128) * (PC as u128) + carry;
            r[i] = v as u64;
            carry = v >> 64;
        }
        r[4] = carry as u64;

        // Fold r[4] * 2^256 ≡ r[4] * PC (mod P)
        let fold = (r[4] as u128) * (PC as u128);
        let mut out = [0u64; 4];
        let v0 = (r[0] as u128) + (fold as u64 as u128);
        out[0] = v0 as u64;
        let v1 = (r[1] as u128) + ((fold >> 64) as u64 as u128) + (v0 >> 64);
        out[1] = v1 as u64;
        let v2 = (r[2] as u128) + (v1 >> 64);
        out[2] = v2 as u64;
        let v3 = (r[3] as u128) + (v2 >> 64);
        out[3] = v3 as u64;
        let extra = (v3 >> 64) as u64;

        let mut res = U256(out);
        if extra > 0 {
            let (folded, _) = res.add_carry(U256([extra * PC, 0, 0, 0]));
            res = folded;
        }
        while res.gte(P) {
            res = res.sub_borrow(P).0;
        }
        res
    }

    fn fe_sq(a: U256) -> U256 {
        fe_mul(a, a)
    }

    fn fe_pow(base: U256, exp: U256) -> U256 {
        let mut result = ONE;
        let mut cur = base;
        for i in 0..256 {
            if exp.bit(i) {
                result = fe_mul(result, cur);
            }
            cur = fe_sq(cur);
        }
        result
    }

    fn fe_inv(a: U256) -> U256 {
        fe_pow(a, P_MINUS_2)
    }

    fn fe_sqrt(a: U256) -> Option<U256> {
        let r = fe_pow(a, P_PLUS_1_DIV_4);
        if fe_sq(r) == a {
            Some(r)
        } else {
            None
        }
    }

    // ---- Scalar Arithmetic (mod N) ----

    fn sc_reduce(mut a: U256) -> U256 {
        while a.gte(N) {
            a = a.sub_borrow(N).0;
        }
        a
    }

    fn sc_add(a: U256, b: U256) -> U256 {
        let (sum, carry) = a.add_carry(b);
        if carry || sum.gte(N) {
            sum.sub_borrow(N).0
        } else {
            sum
        }
    }

    fn sc_neg(a: U256) -> U256 {
        if a.is_zero() {
            ZERO
        } else {
            N.sub_borrow(a).0
        }
    }

    fn sc_mul(a: U256, b: U256) -> U256 {
        let wide = a.mul_wide(b);
        // Step 1: lo + hi * NC (hi is 4 limbs, NC is 3 limbs -> up to 7 limbs)
        let mut t = [0u64; 7];
        t[0..4].copy_from_slice(&wide[0..4]);
        for i in 0..4 {
            let hi = wide[i + 4] as u128;
            let mut carry = 0u128;
            for j in 0..3 {
                let s = (t[i + j] as u128) + hi * (NC[j] as u128) + carry;
                t[i + j] = s as u64;
                carry = s >> 64;
            }
            let mut k = i + 3;
            while carry > 0 && k < 7 {
                let s = (t[k] as u128) + carry;
                t[k] = s as u64;
                carry = s >> 64;
                k += 1;
            }
        }

        // Step 2: fold upper 3 limbs t[4..7] * NC -> up to 6 limbs
        let mut u = [0u64; 6];
        u[0..4].copy_from_slice(&t[0..4]);
        for i in 0..3 {
            let hi = t[i + 4] as u128;
            let mut carry = 0u128;
            for j in 0..3 {
                let s = (u[i + j] as u128) + hi * (NC[j] as u128) + carry;
                u[i + j] = s as u64;
                carry = s >> 64;
            }
            let mut k = i + 3;
            while carry > 0 && k < 6 {
                let s = (u[k] as u128) + carry;
                u[k] = s as u64;
                carry = s >> 64;
                k += 1;
            }
        }

        // Step 3: fold remaining u[4..6] * NC
        let mut v = [0u64; 5];
        v[0..4].copy_from_slice(&u[0..4]);
        for i in 0..2 {
            let hi = u[i + 4] as u128;
            let mut carry = 0u128;
            for j in 0..3 {
                if i + j < 5 {
                    let s = (v[i + j] as u128) + hi * (NC[j] as u128) + carry;
                    v[i + j] = s as u64;
                    carry = s >> 64;
                }
            }
            let mut k = i + 3;
            while carry > 0 && k < 5 {
                let s = (v[k] as u128) + carry;
                v[k] = s as u64;
                carry = s >> 64;
                k += 1;
            }
        }

        let mut res = U256([v[0], v[1], v[2], v[3]]);
        let mut extra = v[4];
        while extra > 0 {
            // Subtract N * extra by adding NC * extra while decrementing extra
            let mut carry = 0u128;
            let mut out = res.0;
            for j in 0..3 {
                let s = (out[j] as u128) + (extra as u128) * (NC[j] as u128) + carry;
                out[j] = s as u64;
                carry = s >> 64;
            }
            let s3 = (out[3] as u128) + carry;
            out[3] = s3 as u64;
            res = U256(out);
            extra = (s3 >> 64) as u64;
        }

        sc_reduce(res)
    }

    // ---- Jacobian Projective Curve Points on y^2 = x^3 + 7 ----

    #[derive(Clone, Copy, Debug)]
    struct JacPoint {
        x: U256,
        y: U256,
        z: U256,
    }

    impl JacPoint {
        const INFINITY: Self = Self {
            x: ZERO,
            y: ONE,
            z: ZERO,
        };

        fn from_affine(x: U256, y: U256) -> Self {
            Self { x, y, z: ONE }
        }

        fn is_infinity(self) -> bool {
            self.z.is_zero()
        }

        fn to_affine(self) -> Option<(U256, U256)> {
            if self.is_infinity() {
                return None;
            }
            let z_inv = fe_inv(self.z);
            let z_inv2 = fe_sq(z_inv);
            let z_inv3 = fe_mul(z_inv2, z_inv);
            Some((fe_mul(self.x, z_inv2), fe_mul(self.y, z_inv3)))
        }
    }

    fn point_double(p: JacPoint) -> JacPoint {
        if p.is_infinity() || p.y.is_zero() {
            return JacPoint::INFINITY;
        }
        // Standard a=0 Jacobian doubling:
        // S = 4 * X * Y^2
        // M = 3 * X^2
        // X' = M^2 - 2 * S
        // Y' = M * (S - X') - 8 * Y^4
        // Z' = 2 * Y * Z
        let y2 = fe_sq(p.y);
        let y4 = fe_sq(y2);
        let xy2 = fe_mul(p.x, y2);
        let s2 = fe_add(xy2, xy2);
        let s = fe_add(s2, s2); // 4 * X * Y^2

        let x2 = fe_sq(p.x);
        let m = fe_add(fe_add(x2, x2), x2); // 3 * X^2

        let m2 = fe_sq(m);
        let x_out = fe_sub(m2, fe_add(s, s));

        let y4_2 = fe_add(y4, y4);
        let y4_4 = fe_add(y4_2, y4_2);
        let y4_8 = fe_add(y4_4, y4_4);
        let y_out = fe_sub(fe_mul(m, fe_sub(s, x_out)), y4_8);

        let yz = fe_mul(p.y, p.z);
        let z_out = fe_add(yz, yz);

        JacPoint {
            x: x_out,
            y: y_out,
            z: z_out,
        }
    }

    fn point_add(p: JacPoint, q: JacPoint) -> JacPoint {
        if p.is_infinity() {
            return q;
        }
        if q.is_infinity() {
            return p;
        }

        let z1z1 = fe_sq(p.z);
        let z2z2 = fe_sq(q.z);
        let u1 = fe_mul(p.x, z2z2);
        let u2 = fe_mul(q.x, z1z1);
        let s1 = fe_mul(p.y, fe_mul(q.z, z2z2));
        let s2 = fe_mul(q.y, fe_mul(p.z, z1z1));

        if u1 == u2 {
            if s1 == s2 {
                return point_double(p);
            } else {
                return JacPoint::INFINITY;
            }
        }

        let h = fe_sub(u2, u1);
        let r = fe_sub(s2, s1);
        let h2 = fe_sq(h);
        let h3 = fe_mul(h, h2);
        let u1h2 = fe_mul(u1, h2);

        let x3 = fe_sub(fe_sub(fe_sq(r), h3), fe_add(u1h2, u1h2));
        let y3 = fe_sub(fe_mul(r, fe_sub(u1h2, x3)), fe_mul(s1, h3));
        let z3 = fe_mul(fe_mul(h, p.z), q.z);

        JacPoint {
            x: x3,
            y: y3,
            z: z3,
        }
    }

    fn scalar_mul(k: U256, base: JacPoint) -> JacPoint {
        let mut acc = JacPoint::INFINITY;
        let mut cur = base;
        for i in 0..256 {
            if k.bit(i) {
                acc = point_add(acc, cur);
            }
            cur = point_double(cur);
        }
        acc
    }

    fn generator() -> JacPoint {
        JacPoint::from_affine(GX, GY)
    }

    fn lift_x(x_bytes: &[u8; 32]) -> Option<JacPoint> {
        let x = U256::from_be_bytes(x_bytes);
        if x.gte(P) {
            return None;
        }
        let x3 = fe_mul(fe_sq(x), x);
        let c = fe_add(x3, U256([7, 0, 0, 0]));
        let y = fe_sqrt(c)?;
        let even_y = if y.is_odd() { fe_neg(y) } else { y };
        Some(JacPoint::from_affine(x, even_y))
    }

    fn tagged_hash(tag: &str, data: &[&[u8]]) -> [u8; 32] {
        let tag_hash = Sha256::digest(tag.as_bytes());
        let mut hasher = Sha256::new();
        hasher.update(tag_hash);
        hasher.update(tag_hash);
        for chunk in data {
            hasher.update(chunk);
        }
        let digest = hasher.finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(&digest);
        out
    }

    pub fn public_key_from_secret(secret: &[u8; 32]) -> Result<[u8; 32], NetError> {
        let d = U256::from_be_bytes(secret);
        if d.is_zero() || !d.lt(N) {
            return Err(NetError::Crypto(
                "secp256k1 secret key out of valid range [1, n-1]".into(),
            ));
        }
        let (px, _py) = scalar_mul(d, generator())
            .to_affine()
            .ok_or_else(|| NetError::Crypto("invalid secp256k1 public key".into()))?;
        Ok(px.to_be_bytes())
    }

    pub fn sign_with_aux(
        secret: &[u8; 32],
        msg: &[u8; 32],
        aux_rand: &[u8; 32],
    ) -> Result<[u8; 64], NetError> {
        let d_prime = U256::from_be_bytes(secret);
        if d_prime.is_zero() || !d_prime.lt(N) {
            return Err(NetError::Crypto(
                "secp256k1 secret key out of valid range [1, n-1]".into(),
            ));
        }
        let (px, py) = scalar_mul(d_prime, generator())
            .to_affine()
            .ok_or_else(|| NetError::Crypto("point at infinity".into()))?;

        let d = if py.is_odd() { sc_neg(d_prime) } else { d_prime };
        let d_bytes = d.to_be_bytes();
        let px_bytes = px.to_be_bytes();

        let aux_hash = tagged_hash("BIP0340/aux", &[aux_rand]);
        let mut t = [0u8; 32];
        for i in 0..32 {
            t[i] = d_bytes[i] ^ aux_hash[i];
        }

        let rand_hash = tagged_hash("BIP0340/nonce", &[&t, &px_bytes, msg]);
        let k_prime = sc_reduce(U256::from_be_bytes(&rand_hash));
        if k_prime.is_zero() {
            return Err(NetError::Crypto("BIP-340 nonce reduced to zero".into()));
        }

        let (rx, ry) = scalar_mul(k_prime, generator())
            .to_affine()
            .ok_or_else(|| NetError::Crypto("nonce point at infinity".into()))?;
        let k = if ry.is_odd() { sc_neg(k_prime) } else { k_prime };
        let rx_bytes = rx.to_be_bytes();

        let e_hash = tagged_hash("BIP0340/challenge", &[&rx_bytes, &px_bytes, msg]);
        let e = sc_reduce(U256::from_be_bytes(&e_hash));
        let s = sc_add(k, sc_mul(e, d));

        let mut sig = [0u8; 64];
        sig[0..32].copy_from_slice(&rx_bytes);
        sig[32..64].copy_from_slice(&s.to_be_bytes());
        Ok(sig)
    }

    pub fn verify(pubkey_x: &[u8; 32], msg: &[u8; 32], sig: &[u8; 64]) -> bool {
        let Some(p_point) = lift_x(pubkey_x) else {
            return false;
        };

        let mut r_bytes = [0u8; 32];
        r_bytes.copy_from_slice(&sig[0..32]);
        let r = U256::from_be_bytes(&r_bytes);
        if !r.lt(P) {
            return false;
        }

        let mut s_bytes = [0u8; 32];
        s_bytes.copy_from_slice(&sig[32..64]);
        let s = U256::from_be_bytes(&s_bytes);
        if !s.lt(N) {
            return false;
        }

        let e_hash = tagged_hash("BIP0340/challenge", &[&r_bytes, pubkey_x, msg]);
        let e = sc_reduce(U256::from_be_bytes(&e_hash));

        // R = s*G - e*P = s*G + (n - e)*P
        let sg = scalar_mul(s, generator());
        let neg_ep = scalar_mul(sc_neg(e), p_point);
        let r_point = point_add(sg, neg_ep);

        let Some((rx, ry)) = r_point.to_affine() else {
            return false;
        };
        !ry.is_odd() && rx == r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex32(s: &str) -> [u8; 32] {
        let v = decode_hex(s).unwrap();
        let mut out = [0u8; 32];
        out.copy_from_slice(&v);
        out
    }

    fn hex64(s: &str) -> [u8; 64] {
        let v = decode_hex(s).unwrap();
        let mut out = [0u8; 64];
        out.copy_from_slice(&v);
        out
    }

    #[test]
    fn bip340_official_test_vectors() {
        // Official BIP-340 test vectors 0, 1, 2, 3 from
        // https://github.com/bitcoin/bips/blob/master/bip-0340/test-vectors.csv
        let vectors = [
            (
                "0000000000000000000000000000000000000000000000000000000000000003",
                "F9308A019258C31049344F85F89D5229B531C845836F99B08601F113BCE036F9",
                "0000000000000000000000000000000000000000000000000000000000000000",
                "0000000000000000000000000000000000000000000000000000000000000000",
                "E907831F80848D1069A5371B402410364BDF1C5F8307B0084C55F1CE2DCA821525F66A4A85EA8B71E482A74F382D2CE5EBEEE8FDB2172F477DF4900D310536C0",
            ),
            (
                "B7E151628AED2A6ABF7158809CF4F3C762E7160F38B4DA56A784D9045190CFEF",
                "DFF1D77F2A671C5F36183726DB2341BE58FEAE1DA2DECED843240F7B502BA659",
                "0000000000000000000000000000000000000000000000000000000000000001",
                "243F6A8885A308D313198A2E03707344A4093822299F31D0082EFA98EC4E6C89",
                "6896BD60EEAE296DB48A229FF71DFE071BDE413E6D43F917DC8DCF8C78DE33418906D11AC976ABCCB20B091292BFF4EA897EFCB639EA871CFA95F6DE339E4B0A",
            ),
            (
                "C90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B14E5C9",
                "DD308AFEC5777E13121FA72B9CC1B7CC0139715309B086C960E18FD969774EB8",
                "C87AA53824B4D7AE2EB035A2B5BBBCCC080E76CDC6D1692C4B0B62D798E6D906",
                "7E2D58D8B3BCDF1ABADEC7829054F90DDA9805AAB56C77333024B9D0A508B75C",
                "5831AAEED7B44BB74E5EAB94BA9D4294C49BCF2A60728D8B4C200F50DD313C1BAB745879A5AD954A72C45A91C3A51D3C7ADEA98D82F8481E0E1E03674A6F3FB7",
            ),
            (
                "0B432B2677937381AEF05BB02A66ECD012773062CF3FA2549E44F58ED2401710",
                "25D1DFF95105F5253C4022F628A996AD3A0D95FBF21D468A1B33F8C160D8F517",
                "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF",
                "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF",
                "7EB0509757E246F19449885651611CB965ECC1A187DD51B64FDA1EDC9637D5EC97582B9CB13DB3933705B32BA982AF5AF25FD78881EBB32771FC5922EFC66EA3",
            ),
        ];

        for (i, (sk_hex, pk_hex, aux_hex, msg_hex, sig_hex)) in vectors.iter().enumerate() {
            let sk = hex32(sk_hex);
            let expected_pk = hex32(pk_hex);
            let aux = hex32(aux_hex);
            let msg = hex32(msg_hex);
            let expected_sig = hex64(sig_hex);

            let derived_pk = bip340::public_key_from_secret(&sk).unwrap();
            assert_eq!(derived_pk, expected_pk, "vector {i} pubkey mismatch");

            let sig = bip340::sign_with_aux(&sk, &msg, &aux).unwrap();
            assert_eq!(sig, expected_sig, "vector {i} signature mismatch");

            assert!(bip340::verify(&expected_pk, &msg, &sig), "vector {i} verify failed");

            let mut tampered = sig;
            tampered[63] ^= 0x01;
            assert!(!bip340::verify(&expected_pk, &msg, &tampered), "vector {i} accepted tampered sig");
        }
    }

    #[test]
    fn nostr_event_sign_and_verify_roundtrip() {
        let kp = NostrKeypair::generate();
        let ev = NostrEvent::new_signed(
            &kp,
            NOSTR_SIGNALING_KIND,
            vec![vec!["t".into(), "ff1:deadbeef".into()]],
            "encrypted-payload".into(),
            1_750_000_000,
        )
        .unwrap();
        assert!(ev.verify().is_ok());

        let mut bad = ev.clone();
        bad.content.push('x');
        assert!(bad.verify().is_err());
    }
}
