use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::str::FromStr;
use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rpg_core::{
    active_timeline, apply_event, apply_level_up, apply_long_rest, apply_short_rest,
    replay_campaign_events, CampaignState, CampaignStore, CharacterSheet, CombatantKind, CoreError,
    DiceExpr, DiceRoller, GameEvent, GameEventPayload, GameMode, LevelUpSpec, RestKind, RollMode,
    RollOutcome,
};
use rpg_llm::{format_party_intents, LlmProvider, PartyIntentEntry};
use rpg_net::{
    accept_uni_stream, build_iroh_diagnostic_report, decode_offline_answer, decode_offline_offer,
    encode_offline_answer, encode_offline_offer, endpoint_id_from_public_key, nostr_join_room,
    plan_reconnect_sync, recv_scene_art_stream, send_scene_art_stream, CandidateBundle,
    CandidateKind, ClientControl, ControlChannel, ControlReceiver, EndpointAddr,
    EndpointBindOptions, EventFrame, EventStreamSender, GuestAnswer, HostMetadata, HostOffer,
    IncomingUniStream, LanDiscoveredHost, LanGameAdvertisement, MdnsAdvertiser, MdnsBrowser,
    MdnsConfig, NarrativeFrame, NarrativeStreamSender, NatDiagnosticReport, NatType,
    NetworkCandidate, NostrHostRoom, NostrSignalingConfig, PeerId, PeerIdentity, PeerPresence,
    PendingPartyIntent, QuicConnection as Connection, QuicGuestEndpoint, QuicHostEndpoint,
    ReconnectPlan, RejectCode, RelayUrl, RoomCode, SceneArtHeader, ServerControl, SyncKind,
    TransportAddr, TurnInputMode, WIRE_PROTOCOL_VERSION,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc, oneshot, Mutex as AsyncMutex};
use tokio::task::JoinHandle;

use crate::commands::{
    run_turn_with_provider, CommittedTurnResponse, SubmitTurnRequest, TurnStreamEvent,
};
use crate::error::AppError;
use crate::mobile_bridge::MobileBridgeHandle;
use crate::paths::AppPaths;
use crate::scene_art::{CachedSceneArt, SceneArtCache, SceneArtResponse};
use crate::secret_store::SecretStore;
use crate::settings::AppSettings;
use crate::state::{generate_id, now_epoch_s, AppState};

const PEER_IDENTITY_SECRET_SLOT: &str = "multiplayer_peer_identity_v1";
const MAX_CHAT_HISTORY: usize = 200;
const MAX_CHAT_LEN: usize = 2000;
const MAX_INTENT_LEN: usize = 4000;
const EVENT_BROADCAST_CAPACITY: usize = 256;

// ============================================================================
// Public Multiplayer DTOs & Event Stream Types
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MultiplayerRole {
    Offline,
    Host,
    Guest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyChatMessage {
    pub message_id: String,
    pub sender_peer_id: PeerId,
    pub sender_name: String,
    pub character_name: Option<String>,
    pub text: String,
    pub in_character: bool,
    pub timestamp_epoch_s: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuestCampaignSnapshot {
    pub state: CampaignState,
    pub active_events: Vec<GameEvent>,
    pub last_synced_seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiplayerStatusSnapshot {
    pub role: MultiplayerRole,
    pub local_peer_id: PeerId,
    pub local_public_key_hex: String,
    pub display_name: String,
    pub campaign_id: Option<String>,
    pub campaign_title: Option<String>,
    pub room_code: Option<String>,
    pub offline_offer_token: Option<String>,
    pub host_peer_id: Option<PeerId>,
    pub host_listen_addr: Option<String>,
    pub assigned_character_id: Option<String>,
    pub turn_input_mode: TurnInputMode,
    pub active_combatant_id: Option<String>,
    pub current_turn_index: u64,
    pub last_synced_seq: u64,
    pub max_party_size: u8,
    pub roster: Vec<PeerPresence>,
    pub pending_intents: Vec<PendingPartyIntent>,
    pub party_chat: Vec<PartyChatMessage>,
    pub nat_report: Option<NatDiagnosticReport>,
    pub relay_url: Option<String>,
    pub connected_nostr_relays: Vec<String>,
    pub lan_advertising: bool,
}

/// Confirmation returned when the Host validates an offline `FF1-ANS:...` token and adds
/// the Guest's Ed25519 key to the `iroh` allow-list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineGuestAuthorized {
    pub guest_peer_id: PeerId,
    pub guest_display_name: String,
    pub relay_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
pub enum MultiplayerEvent {
    SessionStarted {
        status: Box<MultiplayerStatusSnapshot>,
    },
    SessionClosed {
        reason: String,
    },
    NatUpdated {
        report: NatDiagnosticReport,
    },
    RosterUpdated {
        roster: Vec<PeerPresence>,
    },
    IntentQueueUpdated {
        turn_index: u64,
        mode: TurnInputMode,
        intents: Vec<PendingPartyIntent>,
        active_combatant_id: Option<String>,
    },
    PartyChatReceived {
        message: PartyChatMessage,
    },
    TurnStream(TurnStreamEvent),
    DiceRolled {
        turn_index: u64,
        actor_id: String,
        label: String,
        outcome: RollOutcome,
    },
    CampaignStateSynced {
        state: Box<CampaignState>,
        last_seq: u64,
        sync_kind: SyncKind,
    },
    EventAppended {
        event: Box<GameEvent>,
        state: Box<CampaignState>,
    },
    CampaignRewound {
        restored_to_seq: u64,
        restored_turn_index: u64,
        state: Box<CampaignState>,
    },
    SceneArtSynced {
        art: SceneArtResponse,
    },
    HostOverrideNotice {
        skipped_character_id: String,
        reason: String,
    },
    ActionRejected {
        code: String,
        reason: String,
    },
    Error {
        code: String,
        message: String,
    },
}

// ============================================================================
// IPC Request / Response DTOs
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostCampaignRequest {
    pub campaign_id: String,
    pub display_name: Option<String>,
    pub host_character_id: Option<String>,
    pub max_party_size: Option<u8>,
    pub enable_nostr: Option<bool>,
    pub enable_lan_mdns: Option<bool>,
    pub enable_nat_discovery: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinRoomCodeRequest {
    pub room_code: String,
    pub display_name: Option<String>,
    pub character: Option<CharacterSheet>,
    pub existing_character_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineJoinInitRequest {
    pub offer_token: String,
    pub display_name: Option<String>,
    pub enable_nat_discovery: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineJoinPendingResponse {
    pub answer_token: String,
    pub campaign_title: String,
    pub host_display_name: String,
    pub host_peer_id: PeerId,
    pub nat_report: NatDiagnosticReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompleteOfflineJoinRequest {
    pub character: Option<CharacterSheet>,
    pub existing_character_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectJoinRequest {
    pub host_addr: String,
    pub host_public_key_hex: String,
    pub display_name: Option<String>,
    pub character: Option<CharacterSheet>,
    pub existing_character_id: Option<String>,
    pub reconnect_last_seq: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmitPartyIntentRequest {
    pub intent_text: String,
    pub character_id: Option<String>,
    pub ready: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerPartyTurnRequest {
    #[serde(default)]
    pub force_unready: bool,
    pub continuity_chronicle_id: Option<String>,
    pub dynamic_tone_cue: Option<String>,
    pub fallback_host_intent: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostOverrideCombatRequest {
    #[serde(default)]
    pub skip_turn: bool,
    pub override_intent: Option<String>,
    pub reason: Option<String>,
    pub continuity_chronicle_id: Option<String>,
    pub dynamic_tone_cue: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostOverrideCombatResponse {
    pub skipped_character_id: String,
    pub campaign_state: CampaignState,
    pub committed_turn: Option<CommittedTurnResponse>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendPartyChatRequest {
    pub text: String,
    #[serde(default)]
    pub in_character: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuestManualRollRequest {
    pub character_id: Option<String>,
    pub label: String,
    pub dice_expr: String,
    pub mode: Option<RollMode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuestRestRequest {
    pub character_id: Option<String>,
    pub kind: RestKind,
    #[serde(default)]
    pub hit_dice_to_spend: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuestLevelUpRequest {
    pub character_id: Option<String>,
    pub spec: LevelUpSpec,
}

// ============================================================================
// Persistent Ed25519 Peer Identity
// ============================================================================

/// Loads or creates the device's persistent Ed25519 `PeerIdentity`, storing the 32-byte seed
/// in `SecretStore` (with filesystem fallback at `<app_data_dir>/peer_identity.key` if the
/// platform secret store is temporarily unavailable).
pub fn load_or_create_peer_identity(
    secrets: &dyn SecretStore,
    paths: &AppPaths,
) -> Result<PeerIdentity, AppError> {
    match secrets.get_secret(PEER_IDENTITY_SECRET_SLOT) {
        Ok(Some(hex)) => {
            if let Ok(seed) = decode_hex_32(&hex) {
                return Ok(PeerIdentity::from_secret_bytes(seed));
            }
        }
        Ok(None) => {}
        Err(AppError::SecretStoreUnavailable(_)) => {
            if let Ok(raw) = std::fs::read_to_string(&paths.peer_identity_path) {
                if let Ok(seed) = decode_hex_32(&raw) {
                    return Ok(PeerIdentity::from_secret_bytes(seed));
                }
            }
        }
        Err(_) => {}
    }

    let generated = PeerIdentity::generate();
    let encoded = encode_hex(&generated.secret_bytes());
    match secrets.set_secret(PEER_IDENTITY_SECRET_SLOT, &encoded) {
        Ok(()) => {}
        Err(AppError::SecretStoreUnavailable(_)) | Err(_) => {
            let _ = std::fs::write(&paths.peer_identity_path, &encoded);
        }
    }
    Ok(generated)
}

// ============================================================================
// Internal Session Runtime State
// ============================================================================

#[derive(Clone)]
struct ConnectedGuestSink {
    connection: Connection,
    control_tx: mpsc::UnboundedSender<ServerControl>,
    event_tx: mpsc::UnboundedSender<EventFrame>,
    narrative_tx: mpsc::UnboundedSender<NarrativeFrame>,
}

struct HostRuntime {
    campaign_id: String,
    campaign_title: String,
    display_name: String,
    host_character_id: Option<String>,
    max_party_size: u8,
    room_code: RoomCode,
    offline_offer: HostOffer,
    offline_offer_token: String,
    endpoint: Arc<QuicHostEndpoint>,
    nat_report: NatDiagnosticReport,
    connected_nostr_relays: Vec<String>,
    lan_advertising: bool,
    turn_input_mode: TurnInputMode,
    active_combatant_id: Option<String>,
    current_turn_index: u64,
    last_synced_seq: u64,
    roster: Vec<PeerPresence>,
    pending_intents: Vec<PendingPartyIntent>,
    party_chat: Vec<PartyChatMessage>,
    guests: HashMap<PeerId, ConnectedGuestSink>,
    nostr_shutdown_tx: Option<oneshot::Sender<()>>,
    mdns_advertiser: Option<MdnsAdvertiser>,
    tasks: Vec<JoinHandle<()>>,
}

#[derive(Clone)]
struct GuestReconnectTarget {
    host_endpoint_addr: EndpointAddr,
    room_code: Option<RoomCode>,
    display_name: String,
    assigned_character_id: Option<String>,
    last_synced_seq: u64,
}

struct GuestRuntime {
    display_name: String,
    campaign_id: String,
    campaign_title: String,
    host_peer_id: PeerId,
    assigned_character_id: String,
    endpoint: Arc<QuicGuestEndpoint>,
    connection: Connection,
    control_tx: mpsc::UnboundedSender<ClientControl>,
    nat_report: Option<NatDiagnosticReport>,
    turn_input_mode: TurnInputMode,
    active_combatant_id: Option<String>,
    current_turn_index: u64,
    last_synced_seq: u64,
    roster: Vec<PeerPresence>,
    pending_intents: Vec<PendingPartyIntent>,
    party_chat: Vec<PartyChatMessage>,
    shadow: Option<GuestCampaignSnapshot>,
    reconnect_target: GuestReconnectTarget,
    tasks: Vec<JoinHandle<()>>,
}

enum SessionCore {
    Offline {
        last_reconnect: Option<GuestReconnectTarget>,
        last_nat_report: Option<NatDiagnosticReport>,
    },
    Host(HostRuntime),
    Guest(GuestRuntime),
}

struct PendingOfflineJoin {
    endpoint: Arc<QuicGuestEndpoint>,
    offer: HostOffer,
    nat_report: NatDiagnosticReport,
    display_name: String,
}

#[derive(Clone)]
pub struct MultiplayerDeps {
    pub store: Arc<StdMutex<CampaignStore>>,
    pub art_cache: Arc<StdMutex<SceneArtCache>>,
    pub mobile_bridge: MobileBridgeHandle,
    pub settings: Arc<StdRwLock<AppSettings>>,
    pub peer_identity: PeerIdentity,
}

/// Host-authoritative P2P multiplayer session engine managing:
/// - Direct QUIC Host & Guest endpoints (zero relay servers)
/// - Nostr ephemeral room signaling, LAN mDNS discovery, and offline QR/copy-paste tokens
/// - Exploration Party Intent Gathering (`format_party_intents`)
/// - Combat strict initiative turn gating + Host override / skip
/// - Guest read-only shadow mirror + `ReconnectFromSeq` delta/snapshot catch-up
/// - Live narrative streaming, synced 3D dice rolls, party chat, and isolated `SceneArt` streams.
pub struct MultiplayerManager {
    deps: MultiplayerDeps,
    core: Arc<StdRwLock<SessionCore>>,
    pending_offline_join: Arc<AsyncMutex<Option<PendingOfflineJoin>>>,
    events_tx: broadcast::Sender<MultiplayerEvent>,
}

impl MultiplayerManager {
    pub fn new(deps: MultiplayerDeps) -> Arc<Self> {
        let (events_tx, _) = broadcast::channel(EVENT_BROADCAST_CAPACITY);
        Arc::new(Self {
            deps,
            core: Arc::new(StdRwLock::new(SessionCore::Offline {
                last_reconnect: None,
                last_nat_report: None,
            })),
            pending_offline_join: Arc::new(AsyncMutex::new(None)),
            events_tx,
        })
    }

    pub fn local_peer_id(&self) -> PeerId {
        self.deps.peer_identity.peer_id().clone()
    }

    pub fn local_public_key_bytes(&self) -> [u8; 32] {
        self.deps.peer_identity.public_key_bytes()
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<MultiplayerEvent> {
        self.events_tx.subscribe()
    }

    fn emit(&self, event: MultiplayerEvent) {
        let _ = self.events_tx.send(event);
    }

    pub fn role(&self) -> MultiplayerRole {
        self.core
            .read()
            .map(|c| match &*c {
                SessionCore::Offline { .. } => MultiplayerRole::Offline,
                SessionCore::Host(_) => MultiplayerRole::Host,
                SessionCore::Guest(_) => MultiplayerRole::Guest,
            })
            .unwrap_or(MultiplayerRole::Offline)
    }

    /// Returns `Err(AppError::HostOnly)` when currently connected as a Guest.
    pub fn ensure_not_guest(&self, action: &str) -> Result<(), AppError> {
        if self.role() == MultiplayerRole::Guest {
            return Err(AppError::HostOnly(format!(
                "only the session Host can {action}"
            )));
        }
        Ok(())
    }

    /// Authorizes a Guest Ed25519 public key directly on the active Host endpoint.
    /// Useful for LAN/direct flows and integration tests.
    pub fn authorize_guest_public_key(&self, public_key: [u8; 32]) -> Result<PeerId, AppError> {
        let core = self
            .core
            .read()
            .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
        match &*core {
            SessionCore::Host(host) => Ok(host.endpoint.authorize_guest(public_key)),
            _ => Err(AppError::HostOnly(
                "authorize a guest on an active Host session".into(),
            )),
        }
    }

    pub fn status_snapshot(&self) -> Result<MultiplayerStatusSnapshot, AppError> {
        let settings = self
            .deps
            .settings
            .read()
            .map_err(|_| AppError::LockPoisoned("settings".into()))?
            .clone();
        let core = self
            .core
            .read()
            .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
        Ok(self.build_status_locked(&core, &settings))
    }

    fn build_status_locked(
        &self,
        core: &SessionCore,
        settings: &AppSettings,
    ) -> MultiplayerStatusSnapshot {
        let local_peer_id = self.deps.peer_identity.peer_id().clone();
        let local_public_key_hex = encode_hex(&self.deps.peer_identity.public_key_bytes());

        match core {
            SessionCore::Offline {
                last_nat_report, ..
            } => MultiplayerStatusSnapshot {
                role: MultiplayerRole::Offline,
                local_peer_id,
                local_public_key_hex,
                display_name: settings.multiplayer.display_name.clone(),
                campaign_id: None,
                campaign_title: None,
                room_code: None,
                offline_offer_token: None,
                host_peer_id: None,
                host_listen_addr: None,
                assigned_character_id: None,
                turn_input_mode: TurnInputMode::ExplorationGather,
                active_combatant_id: None,
                current_turn_index: 0,
                last_synced_seq: 0,
                max_party_size: settings.multiplayer.max_party_size,
                roster: Vec::new(),
                pending_intents: Vec::new(),
                party_chat: Vec::new(),
                nat_report: last_nat_report.clone(),
                relay_url: last_nat_report
                    .as_ref()
                    .and_then(|r| r.relay_url.clone())
                    .or_else(|| settings.multiplayer.effective_relay_settings().relay_url),
                connected_nostr_relays: Vec::new(),
                lan_advertising: false,
            },
            SessionCore::Host(host) => MultiplayerStatusSnapshot {
                role: MultiplayerRole::Host,
                local_peer_id: local_peer_id.clone(),
                local_public_key_hex,
                display_name: host.display_name.clone(),
                campaign_id: Some(host.campaign_id.clone()),
                campaign_title: Some(host.campaign_title.clone()),
                room_code: Some(host.room_code.as_str().to_string()),
                offline_offer_token: Some(host.offline_offer_token.clone()),
                host_peer_id: Some(local_peer_id),
                host_listen_addr: Some(format_direct_listen_addr(
                    host.endpoint.local_addr(),
                    &host.nat_report,
                )),
                assigned_character_id: host.host_character_id.clone(),
                turn_input_mode: host.turn_input_mode,
                active_combatant_id: host.active_combatant_id.clone(),
                current_turn_index: host.current_turn_index,
                last_synced_seq: host.last_synced_seq,
                max_party_size: host.max_party_size,
                roster: host.roster.clone(),
                pending_intents: host.pending_intents.clone(),
                party_chat: host.party_chat.clone(),
                nat_report: Some(host.nat_report.clone()),
                relay_url: host
                    .endpoint
                    .active_relay_urls()
                    .into_iter()
                    .next()
                    .or_else(|| host.nat_report.relay_url.clone()),
                connected_nostr_relays: host.connected_nostr_relays.clone(),
                lan_advertising: host.lan_advertising,
            },
            SessionCore::Guest(guest) => MultiplayerStatusSnapshot {
                role: MultiplayerRole::Guest,
                local_peer_id,
                local_public_key_hex,
                display_name: guest.display_name.clone(),
                campaign_id: Some(guest.campaign_id.clone()),
                campaign_title: Some(guest.campaign_title.clone()),
                room_code: guest
                    .reconnect_target
                    .room_code
                    .as_ref()
                    .map(|c| c.as_str().to_string()),
                offline_offer_token: None,
                host_peer_id: Some(guest.host_peer_id.clone()),
                host_listen_addr: None,
                assigned_character_id: Some(guest.assigned_character_id.clone()),
                turn_input_mode: guest.turn_input_mode,
                active_combatant_id: guest.active_combatant_id.clone(),
                current_turn_index: guest.current_turn_index,
                last_synced_seq: guest.last_synced_seq,
                max_party_size: guest.roster.len().max(4) as u8,
                roster: guest.roster.clone(),
                pending_intents: guest.pending_intents.clone(),
                party_chat: guest.party_chat.clone(),
                nat_report: guest.nat_report.clone(),
                relay_url: guest
                    .endpoint
                    .active_relay_urls()
                    .into_iter()
                    .next()
                    .or_else(|| guest.nat_report.as_ref().and_then(|r| r.relay_url.clone())),
                connected_nostr_relays: Vec::new(),
                lan_advertising: false,
            },
        }
    }

    pub fn guest_campaign_snapshot(&self) -> Result<Option<GuestCampaignSnapshot>, AppError> {
        let core = self
            .core
            .read()
            .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
        match &*core {
            SessionCore::Guest(guest) => Ok(guest.shadow.clone()),
            _ => Ok(None),
        }
    }

    // ========================================================================
    // Diagnostics & LAN Discovery
    // ========================================================================

    /// Runs live `iroh` relay + QUIC Address Discovery (QAD on `7842/udp`) reachability diagnostics.
    pub async fn run_nat_diagnostics(&self) -> Result<NatDiagnosticReport, AppError> {
        let settings = self.snapshot_settings()?;
        let bind_opts =
            EndpointBindOptions::with_relay(settings.multiplayer.effective_relay_settings());
        let endpoint = QuicGuestEndpoint::bind(self.deps.peer_identity.clone(), bind_opts).await?;
        let report =
            build_iroh_diagnostic_report(&endpoint.endpoint_addr(), endpoint.local_addr().port());
        endpoint.close().await;

        {
            let mut core = self
                .core
                .write()
                .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
            if let SessionCore::Offline {
                last_nat_report, ..
            } = &mut *core
            {
                *last_nat_report = Some(report.clone());
            }
        }
        self.emit(MultiplayerEvent::NatUpdated {
            report: report.clone(),
        });
        Ok(report)
    }

    /// Scans the local Wi-Fi/Ethernet LAN for nearby `_forgefable._udp.local.` tables,
    /// automatically acquiring/releasing the Android Wi-Fi multicast lock during the scan.
    pub async fn discover_lan_hosts(
        &self,
        scan_ms: Option<u64>,
    ) -> Result<Vec<LanDiscoveredHost>, AppError> {
        let duration = Duration::from_millis(scan_ms.unwrap_or(1800).clamp(300, 10_000));
        self.deps.mobile_bridge.set_multicast_lock(true);
        let result = MdnsBrowser::browse_once(duration, MdnsConfig::default()).await;
        // Release multicast lock unless we are actively hosting with LAN advertising.
        let keep_lock = self
            .core
            .read()
            .ok()
            .is_some_and(|c| matches!(&*c, SessionCore::Host(h) if h.lan_advertising));
        if !keep_lock {
            self.deps.mobile_bridge.set_multicast_lock(false);
        }
        Ok(result?)
    }

    // ========================================================================
    // Host Lifecycle
    // ========================================================================

    pub async fn host_campaign(
        self: &Arc<Self>,
        req: HostCampaignRequest,
    ) -> Result<MultiplayerStatusSnapshot, AppError> {
        if self.role() != MultiplayerRole::Offline {
            return Err(AppError::Multiplayer(
                "already in a multiplayer session; leave the current session first".into(),
            ));
        }

        let settings = self.snapshot_settings()?;
        let display_name = req
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&settings.multiplayer.display_name)
            .to_string();
        let max_party_size = req
            .max_party_size
            .unwrap_or(settings.multiplayer.max_party_size)
            .clamp(2, 6);

        // Load authoritative campaign state from SQLite.
        let (campaign_state, last_seq) = {
            let store = self
                .deps
                .store
                .lock()
                .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
            let state = store.load_campaign_state(&req.campaign_id)?;
            let events = store.list_events(&req.campaign_id)?;
            let last_seq = events.last().map(|e| e.seq).unwrap_or(state.last_active_seq);
            (state, last_seq)
        };

        let host_char = if let Some(ref cid) = req.host_character_id {
            campaign_state
                .find_character(cid)
                .ok_or_else(|| AppError::Core(CoreError::CombatantNotFound(cid.clone())))?
                .clone()
        } else {
            campaign_state
                .party
                .first()
                .cloned()
                .ok_or(AppError::Core(CoreError::EmptyParty))?
        };

        let (turn_input_mode, active_combatant_id) = compute_turn_input_mode(&campaign_state);
        let enable_nat = req.enable_nat_discovery.unwrap_or(true);
        let enable_nostr = req
            .enable_nostr
            .unwrap_or(settings.multiplayer.enable_nostr_signaling);
        let enable_mdns = req
            .enable_lan_mdns
            .unwrap_or(settings.multiplayer.enable_lan_mdns);

        let bind_opts = if enable_nat {
            EndpointBindOptions::with_relay(settings.multiplayer.effective_relay_settings())
        } else {
            EndpointBindOptions::offline_local()
        };
        let endpoint =
            Arc::new(QuicHostEndpoint::bind(self.deps.peer_identity.clone(), bind_opts).await?);
        let local_port = endpoint.local_addr().port();

        let nat_report = if enable_nat {
            build_iroh_diagnostic_report(&endpoint.endpoint_addr(), local_port)
        } else {
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), local_port);
            NatDiagnosticReport {
                nat_type: NatType::OpenOrPortMapped,
                local_port,
                has_global_ipv6: false,
                port_mapping: None,
                external_addr: Some(loopback),
                stun_observations: Vec::new(),
                candidates: vec![NetworkCandidate {
                    addr: loopback,
                    kind: CandidateKind::LanV4,
                }],
                relay_url: None,
                relay_connected: false,
            }
        };

        let host_bundle = CandidateBundle::from_endpoint_addr(
            &self.deps.peer_identity,
            &endpoint.endpoint_addr(),
            &nat_report,
        );

        let metadata = HostMetadata {
            campaign_title: campaign_state.title.clone(),
            host_display_name: display_name.clone(),
            difficulty: campaign_state.difficulty,
            party_count: campaign_state.party.len().min(u8::MAX as usize) as u8,
            max_party_size,
        };

        let room_code = RoomCode::generate();
        let room_offer = HostOffer::new_for_room_code(host_bundle.clone(), metadata.clone());
        let offline_offer = HostOffer::new_for_offline(host_bundle.clone(), metadata.clone());
        let offline_offer_token = encode_offline_offer(&offline_offer)?;

        // Optional ephemeral Nostr signaling (degrades gracefully if offline).
        let mut connected_nostr_relays = Vec::new();
        let mut nostr_shutdown_tx = None;
        let mut tasks = Vec::new();

        if enable_nostr && !settings.multiplayer.nostr_relays.is_empty() {
            let nostr_cfg = NostrSignalingConfig {
                relays: settings.multiplayer.nostr_relays.clone(),
                ..NostrSignalingConfig::default()
            };
            if let Ok(mut nostr_room) =
                NostrHostRoom::open(room_code.clone(), room_offer.clone(), nostr_cfg).await
            {
                connected_nostr_relays = nostr_room.connected_relays().to_vec();
                let (shut_tx, mut shut_rx) = oneshot::channel::<()>();
                nostr_shutdown_tx = Some(shut_tx);

                let ep_for_nostr = Arc::clone(&endpoint);

                let handle = tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            _ = &mut shut_rx => {
                                nostr_room.close().await;
                                break;
                            }
                            maybe_ans = nostr_room.recv_guest_answer() => {
                                let Some(ans) = maybe_ans else {
                                    break;
                                };
                                // Authorize the Guest's Ed25519 EndpointId immediately;
                                // iroh handles relay routing and automatic direct P2P upgrade.
                                ep_for_nostr.authorize_guest(ans.guest_bundle.public_key);
                            }
                        }
                    }
                });
                tasks.push(handle);
            }
        }

        // Optional LAN mDNS advertisement (`_forgefable._udp.local.`).
        let mut mdns_advertiser = None;
        let mut lan_advertising = false;
        if enable_mdns {
            let lan_addrs: Vec<IpAddr> = nat_report
                .candidates
                .iter()
                .filter(|c| matches!(c.kind, CandidateKind::LanV4 | CandidateKind::GlobalV6))
                .map(|c| c.addr.ip())
                .collect();
            if !lan_addrs.is_empty() {
                self.deps.mobile_bridge.set_multicast_lock(true);
                let ad = LanGameAdvertisement {
                    host_peer_id: self.deps.peer_identity.peer_id().clone(),
                    host_public_key: self.deps.peer_identity.public_key_bytes(),
                    campaign_title: campaign_state.title.clone(),
                    host_display_name: display_name.clone(),
                    difficulty: campaign_state.difficulty,
                    party_count: 1,
                    max_party_size,
                    port: local_port,
                    addrs: lan_addrs,
                    room_code_required: true,
                    relay_url: nat_report.relay_url.clone(),
                };
                match MdnsAdvertiser::start(ad, MdnsConfig::default()).await {
                    Ok(advertiser) => {
                        mdns_advertiser = Some(advertiser);
                        lan_advertising = true;
                    }
                    Err(_) => {
                        self.deps.mobile_bridge.set_multicast_lock(false);
                    }
                }
            }
        }

        // Spawn QUIC Host accept loop.
        let mgr_accept = Arc::clone(self);
        let ep_accept = Arc::clone(&endpoint);
        let accept_task = tokio::spawn(async move {
            loop {
                match ep_accept.accept().await {
                    Ok(Some(verified)) => {
                        let mgr_conn = Arc::clone(&mgr_accept);
                        tokio::spawn(async move {
                            mgr_conn
                                .handle_incoming_guest_connection(
                                    verified.peer_id,
                                    verified.connection,
                                )
                                .await;
                        });
                    }
                    Ok(None) => break,
                    Err(_) => {
                        // Individual handshake failure or endpoint closing; keep serving live peers
                        // unless the session left Host mode.
                        if mgr_accept.role() != MultiplayerRole::Host {
                            break;
                        }
                    }
                }
            }
        });
        tasks.push(accept_task);

        let host_presence = PeerPresence {
            peer_id: self.deps.peer_identity.peer_id().clone(),
            display_name: display_name.clone(),
            character_id: Some(host_char.id.clone()),
            character_name: Some(host_char.name.clone()),
            is_host: true,
            connected: true,
            ready: false,
            ping_ms: Some(0),
        };

        let host_runtime = HostRuntime {
            campaign_id: campaign_state.campaign_id.clone(),
            campaign_title: campaign_state.title.clone(),
            display_name,
            host_character_id: Some(host_char.id),
            max_party_size,
            room_code,
            offline_offer,
            offline_offer_token,
            endpoint,
            nat_report: nat_report.clone(),
            connected_nostr_relays,
            lan_advertising,
            turn_input_mode,
            active_combatant_id,
            current_turn_index: campaign_state.turn_index,
            last_synced_seq: last_seq,
            roster: vec![host_presence],
            pending_intents: Vec::new(),
            party_chat: Vec::new(),
            guests: HashMap::new(),
            nostr_shutdown_tx,
            mdns_advertiser,
            tasks,
        };

        let snapshot = {
            let mut core = self
                .core
                .write()
                .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
            *core = SessionCore::Host(host_runtime);
            self.build_status_locked(&core, &settings)
        };

        self.emit(MultiplayerEvent::NatUpdated { report: nat_report });
        self.emit(MultiplayerEvent::SessionStarted {
            status: Box::new(snapshot.clone()),
        });
        Ok(snapshot)
    }

    /// Host accepts a Guest's offline `FF1-ANS:...` token and adds their Ed25519 key to the
    /// `iroh` allow-list so they can connect immediately via self-hosted relay or direct P2P.
    pub async fn accept_offline_guest_answer(
        &self,
        answer_token: &str,
    ) -> Result<OfflineGuestAuthorized, AppError> {
        let answer = decode_offline_answer(answer_token)?;

        let core = self
            .core
            .read()
            .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
        let SessionCore::Host(host) = &*core else {
            return Err(AppError::HostOnly("accept offline guest answers".into()));
        };
        if answer.offer_id != host.offline_offer.offer_id {
            return Err(AppError::Multiplayer(
                "Guest answer token does not match this Host's current offline offer".into(),
            ));
        }
        let guest_peer_id = host.endpoint.authorize_guest(answer.guest_bundle.public_key);
        let relay_url = host
            .endpoint
            .active_relay_urls()
            .into_iter()
            .next()
            .or_else(|| host.nat_report.relay_url.clone());

        Ok(OfflineGuestAuthorized {
            guest_peer_id,
            guest_display_name: answer.guest_display_name,
            relay_url,
        })
    }

    /// Host kicks a Guest peer, revoking their Ed25519 allow-list entry and closing their QUIC connection.
    pub fn kick_peer(
        &self,
        peer_id_str: &str,
        reason: Option<String>,
    ) -> Result<MultiplayerStatusSnapshot, AppError> {
        let kick_reason = reason.unwrap_or_else(|| "Removed from table by Host".to_string());
        let (roster, intents_payload) = {
            let mut core = self
                .core
                .write()
                .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
            let SessionCore::Host(host) = &mut *core else {
                return Err(AppError::HostOnly("kick party members".into()));
            };

            let target_peer = host
                .roster
                .iter()
                .find(|p| !p.is_host && p.peer_id.as_str() == peer_id_str)
                .map(|p| p.peer_id.clone())
                .ok_or_else(|| {
                    AppError::InvalidInput(format!("guest peer '{peer_id_str}' not found"))
                })?;

            host.endpoint.allow_list().revoke(&target_peer);
            if let Some(sink) = host.guests.remove(&target_peer) {
                let _ = sink.control_tx.send(ServerControl::SessionClosed {
                    reason: kick_reason.clone(),
                });
                sink.connection.close(1u32.into(), kick_reason.as_bytes());
            }
            host.roster.retain(|p| p.peer_id != target_peer);
            host.pending_intents.retain(|i| i.peer_id != target_peer);

            let roster = host.roster.clone();
            let intents_msg = ServerControl::IntentQueueUpdated {
                turn_index: host.current_turn_index,
                mode: host.turn_input_mode,
                intents: host.pending_intents.clone(),
                active_combatant_id: host.active_combatant_id.clone(),
            };
            broadcast_control_to_guests(&host.guests, &ServerControl::RosterUpdated {
                roster: roster.clone(),
            });
            broadcast_control_to_guests(&host.guests, &intents_msg);
            (roster, intents_msg)
        };

        self.emit(MultiplayerEvent::RosterUpdated { roster });
        if let ServerControl::IntentQueueUpdated {
            turn_index,
            mode,
            intents,
            active_combatant_id,
        } = intents_payload
        {
            self.emit(MultiplayerEvent::IntentQueueUpdated {
                turn_index,
                mode,
                intents,
                active_combatant_id,
            });
        }
        self.status_snapshot()
    }

    // ========================================================================
    // Host Per-Guest Connection Handler
    // ========================================================================

    async fn handle_incoming_guest_connection(
        self: &Arc<Self>,
        peer_id: PeerId,
        connection: Connection,
    ) {
        let Ok(mut control) = ControlChannel::accept_host(&connection).await else {
            return;
        };

        let first_msg = match tokio::time::timeout(Duration::from_secs(10), control.recv_client())
            .await
        {
            Ok(Ok(Some(msg))) => msg,
            _ => {
                connection.close(1u32.into(), b"handshake_timeout");
                return;
            }
        };

        let (display_name, requested_char, requested_existing_id, last_seen_seq, is_reconnect) =
            match first_msg {
                ClientControl::JoinTable {
                    protocol_version,
                    display_name,
                    character,
                    existing_character_id,
                } => {
                    if protocol_version != WIRE_PROTOCOL_VERSION {
                        let _ = control
                            .send_server(&ServerControl::JoinRejected {
                                code: RejectCode::VersionMismatch,
                                reason: format!(
                                    "protocol version {protocol_version} != {WIRE_PROTOCOL_VERSION}"
                                ),
                            })
                            .await;
                        return;
                    }
                    (display_name, character, existing_character_id, 0u64, false)
                }
                ClientControl::ReconnectFromSeq {
                    protocol_version,
                    display_name,
                    character_id,
                    last_seen_seq,
                } => {
                    if protocol_version != WIRE_PROTOCOL_VERSION {
                        let _ = control
                            .send_server(&ServerControl::JoinRejected {
                                code: RejectCode::VersionMismatch,
                                reason: format!(
                                    "protocol version {protocol_version} != {WIRE_PROTOCOL_VERSION}"
                                ),
                            })
                            .await;
                        return;
                    }
                    (display_name, None, character_id, last_seen_seq, true)
                }
                _ => {
                    let _ = control
                        .send_server(&ServerControl::JoinRejected {
                            code: RejectCode::Unauthorized,
                            reason: "first control frame must be join_table or reconnect_from_seq"
                                .into(),
                        })
                        .await;
                    return;
                }
            };

        let clean_name = display_name.trim().to_string();
        if clean_name.is_empty() {
            let _ = control
                .send_server(&ServerControl::JoinRejected {
                    code: RejectCode::InvalidCharacter,
                    reason: "display_name cannot be empty".into(),
                })
                .await;
            return;
        }

        // Extract campaign ID, capacity, and existing roster mapping from Host state.
        let host_check = {
            let Ok(core) = self.core.read() else { return };
            let SessionCore::Host(host) = &*core else {
                return;
            };
            let existing_roster_char = host
                .roster
                .iter()
                .find(|p| p.peer_id == peer_id)
                .and_then(|p| p.character_id.clone());
            let taken_char_ids: Vec<String> = host
                .roster
                .iter()
                .filter(|p| p.peer_id != peer_id && p.connected)
                .filter_map(|p| p.character_id.clone())
                .collect();
            let active_count = host.roster.len();
            let already_in_roster = host.roster.iter().any(|p| p.peer_id == peer_id);
            (
                host.campaign_id.clone(),
                host.campaign_title.clone(),
                host.max_party_size,
                active_count,
                already_in_roster,
                existing_roster_char,
                taken_char_ids,
            )
        };

        let (
            campaign_id,
            campaign_title,
            max_party_size,
            active_count,
            already_in_roster,
            existing_roster_char,
            taken_char_ids,
        ) = host_check;

        if !already_in_roster && active_count >= max_party_size as usize {
            let _ = control
                .send_server(&ServerControl::JoinRejected {
                    code: RejectCode::TableFull,
                    reason: format!("table is full ({active_count}/{max_party_size})"),
                })
                .await;
            return;
        }

        // Validate / resolve character assignment and persist `PartyMemberJoined` if new.
        let join_db_result: Result<
            (
                String,
                String,
                Option<(GameEvent, CampaignState)>,
                CampaignState,
                Vec<GameEvent>,
            ),
            (RejectCode, String),
        > = (|| {
            let mut store = self.deps.store.lock().map_err(|_| {
                (
                    RejectCode::CampaignNotLoaded,
                    "campaign store unavailable".to_string(),
                )
            })?;
            let state = store.load_campaign_state(&campaign_id).map_err(|e| {
                (
                    RejectCode::CampaignNotLoaded,
                    format!("campaign unavailable: {e}"),
                )
            })?;

            // Reconnects reuse prior character assignment when available.
            let desired_existing = requested_existing_id.or(existing_roster_char);
            let mut appended_join_event = None;

            let (assigned_id, assigned_name) = if let Some(cid) = desired_existing {
                if taken_char_ids.iter().any(|t| t == &cid) {
                    return Err((
                        RejectCode::InvalidCharacter,
                        format!("character '{cid}' is already controlled by another player"),
                    ));
                }
                let found = state.find_character(&cid).ok_or_else(|| {
                    (
                        RejectCode::InvalidCharacter,
                        format!("character '{cid}' does not exist in this campaign"),
                    )
                })?;
                (found.id.clone(), found.name.clone())
            } else if let Some(mut sheet) = requested_char {
                validate_guest_character(&sheet).map_err(|r| (RejectCode::InvalidCharacter, r))?;
                if sheet.id.trim().is_empty() || state.find_character(&sheet.id).is_some() {
                    sheet.id = generate_id("pc_guest");
                }
                let cid = sheet.id.clone();
                let cname = sheet.name.clone();
                let ev = store
                    .append_event(
                        &campaign_id,
                        state.turn_index,
                        now_epoch_s(),
                        GameEventPayload::PartyMemberJoined {
                            character: Box::new(sheet),
                        },
                        None,
                    )
                    .map_err(|e| {
                        (
                            RejectCode::InvalidCharacter,
                            format!("failed to add party member: {e}"),
                        )
                    })?;
                let updated = store
                    .load_campaign_state(&campaign_id)
                    .map_err(|e| (RejectCode::CampaignNotLoaded, e.to_string()))?;
                appended_join_event = Some((ev, updated));
                (cid, cname)
            } else {
                return Err((
                    RejectCode::InvalidCharacter,
                    "join request must provide either a CharacterSheet or an existing_character_id"
                        .into(),
                ));
            };

            let latest_state = store
                .load_campaign_state(&campaign_id)
                .map_err(|e| (RejectCode::CampaignNotLoaded, e.to_string()))?;
            let all_events = store
                .list_events(&campaign_id)
                .map_err(|e| (RejectCode::CampaignNotLoaded, e.to_string()))?;
            Ok((
                assigned_id,
                assigned_name,
                appended_join_event,
                latest_state,
                all_events,
            ))
        })();

        let (assigned_id, assigned_name, appended_join_event, latest_state, all_events) =
            match join_db_result {
                Ok(v) => v,
                Err((code, reason)) => {
                    let _ = control
                        .send_server(&ServerControl::JoinRejected { code, reason })
                        .await;
                    return;
                }
            };

        let current_seq = all_events
            .last()
            .map(|e| e.seq)
            .unwrap_or(latest_state.last_active_seq);
        let sync_plan = if is_reconnect {
            plan_reconnect_sync(&all_events, last_seen_seq)
        } else {
            ReconnectPlan::FullSnapshot {
                to_seq: current_seq,
            }
        };

        // Open Host -> Guest unidirectional Event & Narrative streams before finalizing JoinAccepted.
        let Ok(mut event_sender) = EventStreamSender::open_host(&connection).await else {
            return;
        };
        let Ok(mut narrative_sender) = NarrativeStreamSender::open_host(&connection).await else {
            return;
        };

        // Broadcast newly appended `PartyMemberJoined` to already-connected peers + Host UI.
        if let Some((ref join_ev, ref updated_state)) = appended_join_event {
            if let Ok(mut core) = self.core.write() {
                if let SessionCore::Host(host) = &mut *core {
                    host.last_synced_seq = join_ev.seq;
                    broadcast_event_to_guests(
                        &host.guests,
                        &EventFrame::Append {
                            event: Box::new(join_ev.clone()),
                        },
                    );
                }
            }
            self.emit(MultiplayerEvent::EventAppended {
                event: Box::new(join_ev.clone()),
                state: Box::new(updated_state.clone()),
            });
        }

        // Register per-peer non-blocking writer channels.
        let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel::<ServerControl>();
        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<EventFrame>();
        let (narr_tx, mut narr_rx) = mpsc::unbounded_channel::<NarrativeFrame>();

        let (mut ctrl_send, ctrl_recv) = control.split();
        let ctrl_writer = tokio::spawn(async move {
            while let Some(msg) = ctrl_rx.recv().await {
                if ctrl_send.send_server(&msg).await.is_err() {
                    break;
                }
            }
            let _ = ctrl_send.finish();
        });

        let ev_writer = tokio::spawn(async move {
            while let Some(frame) = ev_rx.recv().await {
                if event_sender.send(&frame).await.is_err() {
                    break;
                }
            }
            let _ = event_sender.finish();
        });

        let narr_writer = tokio::spawn(async move {
            while let Some(frame) = narr_rx.recv().await {
                if narrative_sender.send(&frame).await.is_err() {
                    break;
                }
            }
            let _ = narrative_sender.finish();
        });

        // Update Host roster and send JoinAccepted + SyncState + initial Event catch-up.
        let (roster_snapshot, intents_msg) = {
            let Ok(mut core) = self.core.write() else {
                ctrl_writer.abort();
                ev_writer.abort();
                narr_writer.abort();
                return;
            };
            let SessionCore::Host(host) = &mut *core else {
                ctrl_writer.abort();
                ev_writer.abort();
                narr_writer.abort();
                return;
            };

            host.last_synced_seq = current_seq;
            let (mode, active_comb) = compute_turn_input_mode(&latest_state);
            host.turn_input_mode = mode;
            host.active_combatant_id = active_comb;
            host.current_turn_index = latest_state.turn_index;

            if let Some(existing) = host.roster.iter_mut().find(|p| p.peer_id == peer_id) {
                existing.display_name = clean_name.clone();
                existing.character_id = Some(assigned_id.clone());
                existing.character_name = Some(assigned_name.clone());
                existing.connected = true;
                existing.ready = false;
            } else {
                host.roster.push(PeerPresence {
                    peer_id: peer_id.clone(),
                    display_name: clean_name.clone(),
                    character_id: Some(assigned_id.clone()),
                    character_name: Some(assigned_name.clone()),
                    is_host: false,
                    connected: true,
                    ready: false,
                    ping_ms: None,
                });
            }

            let sink = ConnectedGuestSink {
                connection: connection.clone(),
                control_tx: ctrl_tx.clone(),
                event_tx: ev_tx.clone(),
                narrative_tx: narr_tx.clone(),
            };
            host.guests.insert(peer_id.clone(), sink);

            let roster_snapshot = host.roster.clone();

            // 1. JoinAccepted
            let _ = ctrl_tx.send(ServerControl::JoinAccepted {
                campaign_id: campaign_id.clone(),
                campaign_title: campaign_title.clone(),
                assigned_character_id: assigned_id.clone(),
                host_peer_id: self.deps.peer_identity.peer_id().clone(),
                current_seq,
                party_roster: roster_snapshot.clone(),
            });

            // 2. SyncState + Event stream catch-up
            match sync_plan {
                ReconnectPlan::FullSnapshot { to_seq } => {
                    let active_evs: Vec<GameEvent> = active_timeline(&all_events)
                        .map(|tl| tl.into_iter().cloned().collect())
                        .unwrap_or_else(|_| all_events.clone());
                    let _ = ctrl_tx.send(ServerControl::SyncState {
                        sync_kind: SyncKind::FullSnapshot,
                        from_seq: 0,
                        to_seq,
                    });
                    let _ = ev_tx.send(EventFrame::Snapshot {
                        state: Box::new(latest_state.clone()),
                        active_events: active_evs,
                        last_seq: to_seq,
                    });
                }
                ReconnectPlan::Delta {
                    from_seq,
                    to_seq,
                    events,
                } => {
                    let _ = ctrl_tx.send(ServerControl::SyncState {
                        sync_kind: SyncKind::Delta,
                        from_seq,
                        to_seq,
                    });
                    if !events.is_empty() {
                        let _ = ev_tx.send(EventFrame::Batch { events });
                    }
                }
            }

            // 3. Broadcast updated roster & intent queue to everyone.
            let intents_msg = ServerControl::IntentQueueUpdated {
                turn_index: host.current_turn_index,
                mode: host.turn_input_mode,
                intents: host.pending_intents.clone(),
                active_combatant_id: host.active_combatant_id.clone(),
            };
            broadcast_control_to_guests(
                &host.guests,
                &ServerControl::RosterUpdated {
                    roster: roster_snapshot.clone(),
                },
            );
            broadcast_control_to_guests(&host.guests, &intents_msg);

            (roster_snapshot, intents_msg)
        };

        self.emit(MultiplayerEvent::RosterUpdated {
            roster: roster_snapshot,
        });
        if let ServerControl::IntentQueueUpdated {
            turn_index,
            mode,
            intents,
            active_combatant_id,
        } = intents_msg
        {
            self.emit(MultiplayerEvent::IntentQueueUpdated {
                turn_index,
                mode,
                intents,
                active_combatant_id,
            });
        }

        // Enter per-guest incoming ClientControl loop.
        self.run_host_guest_control_loop(peer_id.clone(), ctrl_recv)
            .await;

        // Clean up writers and mark Guest disconnected (reserving their character for reconnect!).
        ctrl_writer.abort();
        ev_writer.abort();
        narr_writer.abort();

        let maybe_roster = {
            if let Ok(mut core) = self.core.write() {
                if let SessionCore::Host(host) = &mut *core {
                    host.guests.remove(&peer_id);
                    if let Some(p) = host.roster.iter_mut().find(|p| p.peer_id == peer_id) {
                        p.connected = false;
                        p.ready = false;
                    }
                    let roster = host.roster.clone();
                    broadcast_control_to_guests(
                        &host.guests,
                        &ServerControl::RosterUpdated {
                            roster: roster.clone(),
                        },
                    );
                    Some(roster)
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(roster) = maybe_roster {
            self.emit(MultiplayerEvent::RosterUpdated { roster });
        }
    }

    async fn run_host_guest_control_loop(
        self: &Arc<Self>,
        peer_id: PeerId,
        mut ctrl_recv: ControlReceiver,
    ) {
        while let Ok(Some(msg)) = ctrl_recv.recv_client().await {
            match msg {
                ClientControl::Ping { nonce } => {
                    self.send_control_to_guest(&peer_id, ServerControl::Pong { nonce });
                }
                ClientControl::SubmitIntent {
                    turn_index: _,
                    character_id,
                    intent_text,
                } => {
                    if let Err((code, reason)) =
                        self.host_handle_peer_intent(&peer_id, &character_id, &intent_text, None)
                    {
                        self.send_control_to_guest(
                            &peer_id,
                            ServerControl::ActionRejected { code, reason },
                        );
                    }
                }
                ClientControl::SetReady {
                    turn_index: _,
                    ready,
                } => {
                    self.host_handle_peer_ready(&peer_id, ready);
                }
                ClientControl::SendPartyChat { text, in_character } => {
                    if let Err((code, reason)) =
                        self.host_handle_chat(&peer_id, &text, in_character)
                    {
                        self.send_control_to_guest(
                            &peer_id,
                            ServerControl::ActionRejected { code, reason },
                        );
                    }
                }
                ClientControl::RequestManualRoll {
                    character_id,
                    label,
                    dice_expr,
                    mode,
                } => {
                    if let Err((code, reason)) = self.host_handle_guest_manual_roll(
                        &peer_id,
                        &character_id,
                        &label,
                        &dice_expr,
                        mode,
                    ) {
                        self.send_control_to_guest(
                            &peer_id,
                            ServerControl::ActionRejected { code, reason },
                        );
                    }
                }
                ClientControl::RequestRest {
                    character_id,
                    kind,
                    hit_dice_to_spend,
                } => {
                    let effective_kind = match kind {
                        RestKind::ShortRest { .. } => RestKind::ShortRest { hit_dice_to_spend },
                        RestKind::LongRest => RestKind::LongRest,
                    };
                    if let Err((code, reason)) =
                        self.host_handle_guest_rest(&peer_id, &character_id, effective_kind)
                    {
                        self.send_control_to_guest(
                            &peer_id,
                            ServerControl::ActionRejected { code, reason },
                        );
                    }
                }
                ClientControl::RequestLevelUp { character_id, spec } => {
                    if let Err((code, reason)) =
                        self.host_handle_guest_level_up(&peer_id, &character_id, spec)
                    {
                        self.send_control_to_guest(
                            &peer_id,
                            ServerControl::ActionRejected { code, reason },
                        );
                    }
                }
                ClientControl::LeaveTable { .. } => {
                    // Remove pending intent on voluntary leave.
                    if let Ok(mut core) = self.core.write() {
                        if let SessionCore::Host(host) = &mut *core {
                            host.pending_intents.retain(|i| i.peer_id != peer_id);
                            let intents_msg = ServerControl::IntentQueueUpdated {
                                turn_index: host.current_turn_index,
                                mode: host.turn_input_mode,
                                intents: host.pending_intents.clone(),
                                active_combatant_id: host.active_combatant_id.clone(),
                            };
                            broadcast_control_to_guests(&host.guests, &intents_msg);
                        }
                    }
                    break;
                }
                ClientControl::JoinTable { .. } | ClientControl::ReconnectFromSeq { .. } => {
                    self.send_control_to_guest(
                        &peer_id,
                        ServerControl::ActionRejected {
                            code: "already_joined".into(),
                            reason: "session handshake already completed".into(),
                        },
                    );
                }
            }
        }
    }

    fn send_control_to_guest(&self, peer_id: &PeerId, msg: ServerControl) {
        if let Ok(core) = self.core.read() {
            if let SessionCore::Host(host) = &*core {
                if let Some(sink) = host.guests.get(peer_id) {
                    let _ = sink.control_tx.send(msg);
                }
            }
        }
    }

    fn host_handle_peer_intent(
        &self,
        peer_id: &PeerId,
        character_id: &str,
        raw_intent: &str,
        explicit_ready: Option<bool>,
    ) -> Result<(), (String, String)> {
        let intent_text = raw_intent.trim();
        if intent_text.is_empty() {
            return Err(("empty_intent".into(), "intent_text cannot be empty".into()));
        }
        if intent_text.len() > MAX_INTENT_LEN {
            return Err((
                "intent_too_long".into(),
                format!("intent_text exceeds maximum length ({MAX_INTENT_LEN} bytes)"),
            ));
        }

        let (roster_update, intent_event) = {
            let mut core = self
                .core
                .write()
                .map_err(|_| ("internal_error".into(), "lock poisoned".into()))?;
            let SessionCore::Host(host) = &mut *core else {
                return Err(("not_host".into(), "session is not hosting".into()));
            };

            let presence = host
                .roster
                .iter()
                .find(|p| &p.peer_id == peer_id)
                .cloned()
                .ok_or_else(|| ("unknown_peer".into(), "peer not in party roster".into()))?;

            // Ownership check: Guests may only act for their assigned character;
            // Host may act for their own character or any unassigned character.
            let is_owner = presence.character_id.as_deref() == Some(character_id);
            let host_controlling_unassigned = presence.is_host
                && !host
                    .roster
                    .iter()
                    .any(|p| !p.is_host && p.connected && p.character_id.as_deref() == Some(character_id));
            if !is_owner && !host_controlling_unassigned {
                return Err((
                    "character_not_owned".into(),
                    format!("you do not control character '{character_id}'"),
                ));
            }

            // Refresh combat mode & active combatant from authoritative SQLite store.
            let (mode, active_comb, char_name, turn_index) = {
                let store = self
                    .deps
                    .store
                    .lock()
                    .map_err(|_| ("internal_error".into(), "store lock poisoned".into()))?;
                let campaign = store
                    .load_campaign_state(&host.campaign_id)
                    .map_err(|e| ("campaign_error".into(), e.to_string()))?;
                let (m, active) = compute_turn_input_mode(&campaign);
                let cname = campaign
                    .find_character(character_id)
                    .map(|c| c.name.clone())
                    .ok_or_else(|| {
                        (
                            "character_not_found".into(),
                            format!("character '{character_id}' not found"),
                        )
                    })?;

                // Strict Combat Initiative gating!
                if let GameMode::Combat(ref combat) = campaign.mode {
                    let active_c = combat.active_combatant();
                    if active_c.kind == CombatantKind::Enemy {
                        if !presence.is_host {
                            return Err((
                                "not_your_turn".into(),
                                format!(
                                    "Waiting for the Host to resolve {}'s combat turn.",
                                    active_c.name
                                ),
                            ));
                        }
                    } else if active_c.id != character_id {
                        return Err((
                            "not_your_turn".into(),
                            format!(
                                "It is {}'s turn in combat initiative (not {}).",
                                active_c.name, cname
                            ),
                        ));
                    }
                }
                (m, active, cname, campaign.turn_index)
            };

            host.turn_input_mode = mode;
            host.active_combatant_id = active_comb.clone();
            host.current_turn_index = turn_index;

            let ready_val = explicit_ready.unwrap_or(true);
            if mode == TurnInputMode::CombatStrictInitiative {
                // In strict combat, only the active combatant's intent is queued.
                host.pending_intents.clear();
            } else {
                host.pending_intents
                    .retain(|i| i.character_id != character_id);
            }

            host.pending_intents.push(PendingPartyIntent {
                peer_id: peer_id.clone(),
                character_id: character_id.to_string(),
                character_name: char_name,
                intent_text: intent_text.to_string(),
                ready: ready_val,
                submitted_at_epoch_s: now_epoch_s(),
            });

            let mut roster_changed = None;
            if let Some(p) = host.roster.iter_mut().find(|p| &p.peer_id == peer_id) {
                p.ready = ready_val;
                roster_changed = Some(host.roster.clone());
            }

            let intents_msg = ServerControl::IntentQueueUpdated {
                turn_index: host.current_turn_index,
                mode: host.turn_input_mode,
                intents: host.pending_intents.clone(),
                active_combatant_id: host.active_combatant_id.clone(),
            };
            broadcast_control_to_guests(&host.guests, &intents_msg);
            if let Some(ref roster) = roster_changed {
                broadcast_control_to_guests(
                    &host.guests,
                    &ServerControl::RosterUpdated {
                        roster: roster.clone(),
                    },
                );
            }

            (
                roster_changed,
                MultiplayerEvent::IntentQueueUpdated {
                    turn_index: host.current_turn_index,
                    mode: host.turn_input_mode,
                    intents: host.pending_intents.clone(),
                    active_combatant_id: host.active_combatant_id.clone(),
                },
            )
        };

        if let Some(roster) = roster_update {
            self.emit(MultiplayerEvent::RosterUpdated { roster });
        }
        self.emit(intent_event);
        Ok(())
    }

    fn host_handle_peer_ready(&self, peer_id: &PeerId, ready: bool) {
        let updates = {
            let Ok(mut core) = self.core.write() else {
                return;
            };
            let SessionCore::Host(host) = &mut *core else {
                return;
            };
            if let Some(p) = host.roster.iter_mut().find(|p| &p.peer_id == peer_id) {
                p.ready = ready;
            }
            for intent in &mut host.pending_intents {
                if &intent.peer_id == peer_id {
                    intent.ready = ready;
                }
            }
            let roster = host.roster.clone();
            let intents_msg = ServerControl::IntentQueueUpdated {
                turn_index: host.current_turn_index,
                mode: host.turn_input_mode,
                intents: host.pending_intents.clone(),
                active_combatant_id: host.active_combatant_id.clone(),
            };
            broadcast_control_to_guests(
                &host.guests,
                &ServerControl::RosterUpdated {
                    roster: roster.clone(),
                },
            );
            broadcast_control_to_guests(&host.guests, &intents_msg);
            Some((
                roster,
                host.current_turn_index,
                host.turn_input_mode,
                host.pending_intents.clone(),
                host.active_combatant_id.clone(),
            ))
        };

        if let Some((roster, turn_index, mode, intents, active_combatant_id)) = updates {
            self.emit(MultiplayerEvent::RosterUpdated { roster });
            self.emit(MultiplayerEvent::IntentQueueUpdated {
                turn_index,
                mode,
                intents,
                active_combatant_id,
            });
        }
    }

    fn host_handle_chat(
        &self,
        sender_peer_id: &PeerId,
        raw_text: &str,
        in_character: bool,
    ) -> Result<PartyChatMessage, (String, String)> {
        let text = raw_text.trim();
        if text.is_empty() {
            return Err(("empty_chat".into(), "chat message cannot be empty".into()));
        }
        if text.len() > MAX_CHAT_LEN {
            return Err((
                "chat_too_long".into(),
                format!("chat message exceeds {MAX_CHAT_LEN} bytes"),
            ));
        }

        let msg = {
            let mut core = self
                .core
                .write()
                .map_err(|_| ("internal_error".into(), "lock poisoned".into()))?;
            let SessionCore::Host(host) = &mut *core else {
                return Err(("not_host".into(), "not hosting".into()));
            };
            let sender = host
                .roster
                .iter()
                .find(|p| &p.peer_id == sender_peer_id)
                .cloned()
                .ok_or_else(|| ("unknown_peer".into(), "sender not in roster".into()))?;

            let chat_msg = PartyChatMessage {
                message_id: generate_id("chat"),
                sender_peer_id: sender_peer_id.clone(),
                sender_name: sender.display_name,
                character_name: sender.character_name,
                text: text.to_string(),
                in_character,
                timestamp_epoch_s: now_epoch_s(),
            };
            host.party_chat.push(chat_msg.clone());
            if host.party_chat.len() > MAX_CHAT_HISTORY {
                let overflow = host.party_chat.len() - MAX_CHAT_HISTORY;
                host.party_chat.drain(0..overflow);
            }

            broadcast_control_to_guests(
                &host.guests,
                &ServerControl::PartyChatBroadcast {
                    message_id: chat_msg.message_id.clone(),
                    sender_peer_id: chat_msg.sender_peer_id.clone(),
                    sender_name: chat_msg.sender_name.clone(),
                    character_name: chat_msg.character_name.clone(),
                    text: chat_msg.text.clone(),
                    in_character: chat_msg.in_character,
                    timestamp_epoch_s: chat_msg.timestamp_epoch_s,
                },
            );
            chat_msg
        };

        self.emit(MultiplayerEvent::PartyChatReceived {
            message: msg.clone(),
        });
        Ok(msg)
    }

    fn host_handle_guest_manual_roll(
        &self,
        peer_id: &PeerId,
        character_id: &str,
        label: &str,
        dice_expr: &str,
        mode: RollMode,
    ) -> Result<RollOutcome, (String, String)> {
        let campaign_id = self.verify_peer_character_ownership(peer_id, character_id)?;
        let expr = DiceExpr::from_str(dice_expr)
            .map_err(|e| ("invalid_dice".into(), format!("invalid dice expression: {e}")))?;

        let (ev, updated_state, outcome) = {
            let mut store = self
                .deps
                .store
                .lock()
                .map_err(|_| ("internal_error".into(), "store lock poisoned".into()))?;
            let campaign = store
                .load_campaign_state(&campaign_id)
                .map_err(|e| ("campaign_error".into(), e.to_string()))?;
            let mut roller = DiceRoller::new_random();
            let outcome = if expr.count == 1 && expr.die == rpg_core::Die::D20 {
                roller.roll_d20(expr.modifier, mode)
            } else {
                roller.roll_expr(expr)
            };
            let ev = store
                .append_event(
                    &campaign_id,
                    campaign.turn_index,
                    now_epoch_s(),
                    GameEventPayload::DiceRolled {
                        actor_id: character_id.to_string(),
                        label: label.to_string(),
                        outcome: outcome.clone(),
                    },
                    None,
                )
                .map_err(|e| ("db_error".into(), e.to_string()))?;
            let updated = store
                .load_campaign_state(&campaign_id)
                .map_err(|e| ("db_error".into(), e.to_string()))?;
            (ev, updated, outcome)
        };

        self.broadcast_host_committed_events(&campaign_id, &[ev], &updated_state);
        Ok(outcome)
    }

    fn host_handle_guest_rest(
        &self,
        peer_id: &PeerId,
        character_id: &str,
        kind: RestKind,
    ) -> Result<(), (String, String)> {
        let campaign_id = self.verify_peer_character_ownership(peer_id, character_id)?;
        let (ev, updated_state) = {
            let mut store = self
                .deps
                .store
                .lock()
                .map_err(|_| ("internal_error".into(), "store lock poisoned".into()))?;
            let campaign = store
                .load_campaign_state(&campaign_id)
                .map_err(|e| ("campaign_error".into(), e.to_string()))?;
            if matches!(campaign.mode, GameMode::Combat(_)) {
                return Err((
                    "in_combat".into(),
                    "cannot take a rest while combat is active".into(),
                ));
            }
            let mut sheet = campaign
                .find_character(character_id)
                .cloned()
                .ok_or_else(|| ("character_not_found".into(), "character not found".into()))?;
            let mut roller = DiceRoller::from_seed(
                campaign
                    .rng_seed
                    .wrapping_add(campaign.last_active_seq.wrapping_mul(31)),
            );
            let report = match kind {
                RestKind::ShortRest { hit_dice_to_spend } => {
                    apply_short_rest(&mut sheet, hit_dice_to_spend, campaign.difficulty, &mut roller)
                        .map_err(|e| ("rest_failed".into(), e.to_string()))?
                }
                RestKind::LongRest => apply_long_rest(&mut sheet, campaign.difficulty),
            };
            let ev = store
                .append_event(
                    &campaign_id,
                    campaign.turn_index,
                    now_epoch_s(),
                    GameEventPayload::RestTaken {
                        character_id: sheet.id,
                        kind: report.kind,
                        hp_restored: report.hp_restored,
                        hit_dice_spent: report.hit_dice_spent,
                        hit_dice_recovered: report.hit_dice_recovered,
                        spell_slots_restored: report.spell_slots_restored,
                        conditions_cleared: report.conditions_cleared,
                    },
                    None,
                )
                .map_err(|e| ("db_error".into(), e.to_string()))?;
            let updated = store
                .load_campaign_state(&campaign_id)
                .map_err(|e| ("db_error".into(), e.to_string()))?;
            (ev, updated)
        };

        self.broadcast_host_committed_events(&campaign_id, &[ev], &updated_state);
        Ok(())
    }

    fn host_handle_guest_level_up(
        &self,
        peer_id: &PeerId,
        character_id: &str,
        spec: LevelUpSpec,
    ) -> Result<(), (String, String)> {
        let campaign_id = self.verify_peer_character_ownership(peer_id, character_id)?;
        let (ev, updated_state) = {
            let mut store = self
                .deps
                .store
                .lock()
                .map_err(|_| ("internal_error".into(), "store lock poisoned".into()))?;
            let campaign = store
                .load_campaign_state(&campaign_id)
                .map_err(|e| ("campaign_error".into(), e.to_string()))?;
            let mut sheet = campaign
                .find_character(character_id)
                .cloned()
                .ok_or_else(|| ("character_not_found".into(), "character not found".into()))?;
            let mut roller = DiceRoller::from_seed(
                campaign
                    .rng_seed
                    .wrapping_add((sheet.level as u64 + 1).wrapping_mul(7919))
                    ^ campaign.last_active_seq,
            );
            let report = apply_level_up(&mut sheet, spec, &mut roller)
                .map_err(|e| ("level_up_failed".into(), e.to_string()))?;
            let ev = store
                .append_event(
                    &campaign_id,
                    campaign.turn_index,
                    now_epoch_s(),
                    GameEventPayload::CharacterLeveledUp {
                        character_id: character_id.to_string(),
                        new_level: report.new_level,
                        hp_gained: report.hp_gained,
                        subclass: report.subclass_selected,
                        asi: report.asi_applied,
                    },
                    None,
                )
                .map_err(|e| ("db_error".into(), e.to_string()))?;
            let updated = store
                .load_campaign_state(&campaign_id)
                .map_err(|e| ("db_error".into(), e.to_string()))?;
            (ev, updated)
        };

        self.broadcast_host_committed_events(&campaign_id, &[ev], &updated_state);
        Ok(())
    }

    fn verify_peer_character_ownership(
        &self,
        peer_id: &PeerId,
        character_id: &str,
    ) -> Result<String, (String, String)> {
        let core = self
            .core
            .read()
            .map_err(|_| ("internal_error".into(), "lock poisoned".into()))?;
        let SessionCore::Host(host) = &*core else {
            return Err(("not_host".into(), "session is not hosting".into()));
        };
        let presence = host
            .roster
            .iter()
            .find(|p| &p.peer_id == peer_id)
            .ok_or_else(|| ("unknown_peer".into(), "peer not in roster".into()))?;
        if !presence.is_host && presence.character_id.as_deref() != Some(character_id) {
            return Err((
                "character_not_owned".into(),
                format!("you do not own character '{character_id}'"),
            ));
        }
        Ok(host.campaign_id.clone())
    }

    // ========================================================================
    // Guest Join Paths (Room Code / Offline QR / Direct) & Reconnect
    // ========================================================================

    pub async fn join_campaign_by_room_code(
        self: &Arc<Self>,
        req: JoinRoomCodeRequest,
    ) -> Result<MultiplayerStatusSnapshot, AppError> {
        if self.role() != MultiplayerRole::Offline {
            return Err(AppError::Multiplayer(
                "already in a multiplayer session; leave the current session first".into(),
            ));
        }
        let settings = self.snapshot_settings()?;
        let display_name = req
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&settings.multiplayer.display_name)
            .to_string();

        let room_code = RoomCode::parse(&req.room_code)?;
        let bind_opts =
            EndpointBindOptions::with_relay(settings.multiplayer.effective_relay_settings());
        let endpoint =
            Arc::new(QuicGuestEndpoint::bind(self.deps.peer_identity.clone(), bind_opts).await?);

        let nat_report =
            build_iroh_diagnostic_report(&endpoint.endpoint_addr(), endpoint.local_addr().port());
        let guest_bundle = CandidateBundle::from_endpoint_addr(
            &self.deps.peer_identity,
            &endpoint.endpoint_addr(),
            &nat_report,
        );

        let nostr_cfg = NostrSignalingConfig {
            relays: settings.multiplayer.nostr_relays.clone(),
            ..NostrSignalingConfig::default()
        };
        let host_offer =
            nostr_join_room(&room_code, display_name.clone(), guest_bundle, nostr_cfg).await?;

        let host_endpoint_addr = host_offer.host_bundle.to_iroh_endpoint_addr()?;

        self.connect_guest_endpoint(
            endpoint,
            host_endpoint_addr,
            Some(room_code),
            display_name,
            req.character,
            req.existing_character_id,
            None,
            Some(nat_report),
            true,
        )
        .await
    }

    /// Step 1 of offline QR/copy-paste join: decodes `FF1-OFFER:...`, binds a Guest `iroh`
    /// endpoint, inspects reachability, and returns an `FF1-ANS:...` token for the Host.
    pub async fn create_offline_join_answer(
        &self,
        req: OfflineJoinInitRequest,
    ) -> Result<OfflineJoinPendingResponse, AppError> {
        if self.role() != MultiplayerRole::Offline {
            return Err(AppError::Multiplayer(
                "already in a multiplayer session; leave the current session first".into(),
            ));
        }

        let settings = self.snapshot_settings()?;
        let display_name = req
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&settings.multiplayer.display_name)
            .to_string();

        let offer = decode_offline_offer(&req.offer_token)?;
        let now_s = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if offer.is_expired(now_s) {
            return Err(AppError::Multiplayer(
                "this offline Host Offer token has expired; ask the Host for a fresh offer".into(),
            ));
        }

        let enable_nat = req.enable_nat_discovery.unwrap_or(true);
        let bind_opts = if enable_nat {
            EndpointBindOptions::with_relay(settings.multiplayer.effective_relay_settings())
        } else {
            EndpointBindOptions::offline_local()
        };
        let endpoint =
            Arc::new(QuicGuestEndpoint::bind(self.deps.peer_identity.clone(), bind_opts).await?);

        let nat_report = if enable_nat {
            build_iroh_diagnostic_report(&endpoint.endpoint_addr(), endpoint.local_addr().port())
        } else {
            let loopback =
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), endpoint.local_addr().port());
            NatDiagnosticReport {
                nat_type: NatType::OpenOrPortMapped,
                local_port: loopback.port(),
                has_global_ipv6: false,
                port_mapping: None,
                external_addr: Some(loopback),
                stun_observations: Vec::new(),
                candidates: vec![NetworkCandidate {
                    addr: loopback,
                    kind: CandidateKind::LanV4,
                }],
                relay_url: None,
                relay_connected: false,
            }
        };

        let guest_bundle = CandidateBundle::from_endpoint_addr(
            &self.deps.peer_identity,
            &endpoint.endpoint_addr(),
            &nat_report,
        );

        let answer = GuestAnswer::new(offer.offer_id, display_name.clone(), guest_bundle);
        let answer_token = encode_offline_answer(&answer)?;

        let resp = OfflineJoinPendingResponse {
            answer_token,
            campaign_title: offer.metadata.campaign_title.clone(),
            host_display_name: offer.metadata.host_display_name.clone(),
            host_peer_id: offer.host_bundle.peer_id.clone(),
            nat_report: nat_report.clone(),
        };

        let mut pending = self.pending_offline_join.lock().await;
        if let Some(prev) = pending.take() {
            prev.endpoint.close().await;
        }
        *pending = Some(PendingOfflineJoin {
            endpoint,
            offer,
            nat_report,
            display_name,
        });

        Ok(resp)
    }

    /// Step 2 of offline QR/copy-paste join: connects to the Host via `iroh` once the Host
    /// has authorized the Guest's `FF1-ANS:...` token.
    pub async fn complete_offline_join(
        self: &Arc<Self>,
        req: CompleteOfflineJoinRequest,
    ) -> Result<MultiplayerStatusSnapshot, AppError> {
        let pending = self
            .pending_offline_join
            .lock()
            .await
            .take()
            .ok_or_else(|| {
                AppError::Multiplayer(
                    "no pending offline join; call create_offline_join_answer first".into(),
                )
            })?;

        let host_endpoint_addr = pending.offer.host_bundle.to_iroh_endpoint_addr()?;

        self.connect_guest_endpoint(
            pending.endpoint,
            host_endpoint_addr,
            None,
            pending.display_name,
            req.character,
            req.existing_character_id,
            None,
            Some(pending.nat_report),
            true,
        )
        .await
    }

    /// Direct pinned `iroh` QUIC join to an authorized Host socket address (LAN direct / tests).
    pub async fn join_campaign_direct(
        self: &Arc<Self>,
        req: DirectJoinRequest,
    ) -> Result<MultiplayerStatusSnapshot, AppError> {
        if self.role() != MultiplayerRole::Offline {
            return Err(AppError::Multiplayer(
                "already in a multiplayer session; leave the current session first".into(),
            ));
        }

        let settings = self.snapshot_settings()?;
        let display_name = req
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&settings.multiplayer.display_name)
            .to_string();

        let host_addr: SocketAddr = req.host_addr.parse().map_err(|e| {
            AppError::InvalidInput(format!("invalid host_addr '{}': {e}", req.host_addr))
        })?;
        let host_public_key = decode_hex_32(&req.host_public_key_hex)?;
        let host_id = endpoint_id_from_public_key(&host_public_key)?;

        let relay_settings = settings.multiplayer.effective_relay_settings();
        let bind_opts = if host_addr.ip().is_loopback() {
            EndpointBindOptions::offline_local()
        } else {
            EndpointBindOptions::with_relay(relay_settings.clone())
        };
        let endpoint =
            Arc::new(QuicGuestEndpoint::bind(self.deps.peer_identity.clone(), bind_opts).await?);

        let mut transport_addrs = vec![TransportAddr::Ip(host_addr)];
        if !host_addr.ip().is_loopback() {
            if let Some(ref raw_relay) = relay_settings.relay_url {
                if let Ok(url) = RelayUrl::from_str(raw_relay) {
                    transport_addrs.push(TransportAddr::Relay(url));
                }
            }
        }
        let host_endpoint_addr = EndpointAddr::from_parts(host_id, transport_addrs);

        self.connect_guest_endpoint(
            endpoint,
            host_endpoint_addr,
            None,
            display_name,
            req.character,
            req.existing_character_id,
            req.reconnect_last_seq,
            None,
            false,
        )
        .await
    }

    /// Reconnects a dropped Guest session using `ClientControl::ReconnectFromSeq` and its
    /// last confirmed authoritative event sequence number.
    pub async fn reconnect_session(self: &Arc<Self>) -> Result<MultiplayerStatusSnapshot, AppError> {
        let target = {
            let core = self
                .core
                .read()
                .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
            match &*core {
                SessionCore::Offline {
                    last_reconnect: Some(t),
                    ..
                } => t.clone(),
                SessionCore::Guest(g) => g.reconnect_target.clone(),
                _ => {
                    return Err(AppError::Multiplayer(
                        "no prior Guest session available to reconnect".into(),
                    ));
                }
            }
        };

        if self.role() == MultiplayerRole::Guest {
            let _ = self.leave_session(Some("reconnecting".into())).await;
        }

        let settings = self.snapshot_settings()?;
        let is_loopback_only = target.host_endpoint_addr.relay_urls().next().is_none()
            && target
                .host_endpoint_addr
                .ip_addrs()
                .all(|a| a.ip().is_loopback());
        let bind_opts = if is_loopback_only {
            EndpointBindOptions::offline_local()
        } else {
            EndpointBindOptions::with_relay(settings.multiplayer.effective_relay_settings())
        };
        let endpoint =
            Arc::new(QuicGuestEndpoint::bind(self.deps.peer_identity.clone(), bind_opts).await?);

        self.connect_guest_endpoint(
            endpoint,
            target.host_endpoint_addr,
            target.room_code,
            target.display_name,
            None,
            target.assigned_character_id,
            Some(target.last_synced_seq),
            None,
            false,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn connect_guest_endpoint(
        self: &Arc<Self>,
        endpoint: Arc<QuicGuestEndpoint>,
        host_endpoint_addr: EndpointAddr,
        room_code: Option<RoomCode>,
        display_name: String,
        character: Option<CharacterSheet>,
        existing_character_id: Option<String>,
        reconnect_last_seq: Option<u64>,
        nat_report: Option<NatDiagnosticReport>,
        retry_auth_race: bool,
    ) -> Result<MultiplayerStatusSnapshot, AppError> {
        let handshake = if let Some(last_seen_seq) = reconnect_last_seq {
            ClientControl::ReconnectFromSeq {
                protocol_version: WIRE_PROTOCOL_VERSION,
                display_name: display_name.clone(),
                character_id: existing_character_id.clone(),
                last_seen_seq,
            }
        } else {
            ClientControl::JoinTable {
                protocol_version: WIRE_PROTOCOL_VERSION,
                display_name: display_name.clone(),
                character,
                existing_character_id: existing_character_id.clone(),
            }
        };

        // When joining via Nostr Room Code or Offline QR, the Guest's QUIC Initial can arrive
        // briefly before the Host finishes processing the Guest's allow-list entry. Retry a
        // few times with short backoff before failing.
        let max_attempts = if retry_auth_race { 6 } else { 1 };
        let mut last_err: Option<AppError> = None;
        let mut established = None;

        for attempt in 0..max_attempts {
            let verified = match endpoint.connect_addr(host_endpoint_addr.clone()).await {
                Ok(v) => v,
                Err(e) => {
                    last_err = Some(AppError::Net(e));
                    if attempt + 1 < max_attempts {
                        tokio::time::sleep(Duration::from_millis(350)).await;
                        continue;
                    }
                    break;
                }
            };
            let connection = verified.connection;
            let mut control = match ControlChannel::open_guest(&connection).await {
                Ok(c) => c,
                Err(e) => {
                    last_err = Some(AppError::Net(e));
                    if attempt + 1 < max_attempts {
                        tokio::time::sleep(Duration::from_millis(350)).await;
                        continue;
                    }
                    break;
                }
            };
            if let Err(e) = control.send_client(&handshake).await {
                last_err = Some(AppError::Net(e));
                if attempt + 1 < max_attempts {
                    tokio::time::sleep(Duration::from_millis(350)).await;
                    continue;
                }
                break;
            }

            match tokio::time::timeout(Duration::from_secs(10), control.recv_server()).await {
                Ok(Ok(Some(ServerControl::JoinAccepted {
                    campaign_id,
                    campaign_title,
                    assigned_character_id,
                    host_peer_id,
                    current_seq,
                    party_roster,
                }))) => {
                    established = Some((
                        connection,
                        control,
                        (
                            campaign_id,
                            campaign_title,
                            assigned_character_id,
                            host_peer_id,
                            current_seq,
                            party_roster,
                        ),
                    ));
                    break;
                }
                Ok(Ok(Some(ServerControl::JoinRejected { code, reason }))) => {
                    endpoint.close().await;
                    return Err(AppError::Multiplayer(format!(
                        "Host rejected join ({code:?}): {reason}"
                    )));
                }
                Ok(Ok(None)) => {
                    // Connection closed by Host before JoinAccepted (e.g., PeerAllowList race).
                    last_err = Some(AppError::Multiplayer(
                        "Host closed connection before confirming join".into(),
                    ));
                    if attempt + 1 < max_attempts {
                        tokio::time::sleep(Duration::from_millis(350)).await;
                        continue;
                    }
                    break;
                }
                Ok(Ok(_)) => {
                    endpoint.close().await;
                    return Err(AppError::Multiplayer(
                        "unexpected response from Host during join handshake".into(),
                    ));
                }
                Ok(Err(e)) => {
                    last_err = Some(AppError::Net(e));
                    if attempt + 1 < max_attempts {
                        tokio::time::sleep(Duration::from_millis(350)).await;
                        continue;
                    }
                    break;
                }
                Err(_) => {
                    endpoint.close().await;
                    return Err(AppError::Multiplayer(
                        "timed out waiting for Host join confirmation".into(),
                    ));
                }
            }
        }

        let Some((connection, control, accepted)) = established else {
            endpoint.close().await;
            return Err(last_err.unwrap_or_else(|| {
                AppError::Multiplayer("failed to establish iroh QUIC session with Host".into())
            }));
        };

        let (
            campaign_id,
            campaign_title,
            assigned_character_id,
            host_peer_id,
            current_seq,
            party_roster,
        ) = accepted;

        let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel::<ClientControl>();
        let (mut ctrl_send, ctrl_recv) = control.split();

        let ctrl_writer = tokio::spawn(async move {
            while let Some(msg) = ctrl_rx.recv().await {
                if ctrl_send.send_client(&msg).await.is_err() {
                    break;
                }
            }
            let _ = ctrl_send.finish();
        });

        let mgr_ctrl = Arc::clone(self);
        let ctrl_reader = tokio::spawn(async move {
            mgr_ctrl.run_guest_control_reader(ctrl_recv).await;
        });

        let mgr_uni = Arc::clone(self);
        let conn_uni = connection.clone();
        let uni_acceptor = tokio::spawn(async move {
            mgr_uni.run_guest_uni_acceptor(conn_uni).await;
        });

        let reconnect_target = GuestReconnectTarget {
            host_endpoint_addr,
            room_code,
            display_name: display_name.clone(),
            assigned_character_id: Some(assigned_character_id.clone()),
            last_synced_seq: reconnect_last_seq.unwrap_or(0),
        };

        let settings = self.snapshot_settings()?;
        let guest_runtime = GuestRuntime {
            display_name,
            campaign_id,
            campaign_title,
            host_peer_id,
            assigned_character_id,
            endpoint,
            connection,
            control_tx: ctrl_tx,
            nat_report: nat_report.clone(),
            turn_input_mode: TurnInputMode::ExplorationGather,
            active_combatant_id: None,
            current_turn_index: 0,
            last_synced_seq: reconnect_last_seq.unwrap_or(0).min(current_seq),
            roster: party_roster,
            pending_intents: Vec::new(),
            party_chat: Vec::new(),
            shadow: None,
            reconnect_target,
            tasks: vec![ctrl_writer, ctrl_reader, uni_acceptor],
        };

        let snapshot = {
            let mut core = self
                .core
                .write()
                .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
            *core = SessionCore::Guest(guest_runtime);
            self.build_status_locked(&core, &settings)
        };

        if let Some(report) = nat_report {
            self.emit(MultiplayerEvent::NatUpdated { report });
        }
        self.emit(MultiplayerEvent::SessionStarted {
            status: Box::new(snapshot.clone()),
        });
        Ok(snapshot)
    }

    async fn run_guest_control_reader(self: &Arc<Self>, mut ctrl_recv: ControlReceiver) {
        let mut pending_sync_kind = SyncKind::FullSnapshot;
        while let Ok(Some(msg)) = ctrl_recv.recv_server().await {
            match msg {
                ServerControl::SyncState { sync_kind, .. } => {
                    pending_sync_kind = sync_kind;
                }
                ServerControl::RosterUpdated { roster } => {
                    if let Ok(mut core) = self.core.write() {
                        if let SessionCore::Guest(guest) = &mut *core {
                            guest.roster = roster.clone();
                        }
                    }
                    self.emit(MultiplayerEvent::RosterUpdated { roster });
                }
                ServerControl::IntentQueueUpdated {
                    turn_index,
                    mode,
                    intents,
                    active_combatant_id,
                } => {
                    if let Ok(mut core) = self.core.write() {
                        if let SessionCore::Guest(guest) = &mut *core {
                            guest.current_turn_index = turn_index;
                            guest.turn_input_mode = mode;
                            guest.pending_intents = intents.clone();
                            guest.active_combatant_id = active_combatant_id.clone();
                        }
                    }
                    self.emit(MultiplayerEvent::IntentQueueUpdated {
                        turn_index,
                        mode,
                        intents,
                        active_combatant_id,
                    });
                }
                ServerControl::PartyChatBroadcast {
                    message_id,
                    sender_peer_id,
                    sender_name,
                    character_name,
                    text,
                    in_character,
                    timestamp_epoch_s,
                } => {
                    let message = PartyChatMessage {
                        message_id,
                        sender_peer_id,
                        sender_name,
                        character_name,
                        text,
                        in_character,
                        timestamp_epoch_s,
                    };
                    if let Ok(mut core) = self.core.write() {
                        if let SessionCore::Guest(guest) = &mut *core {
                            guest.party_chat.push(message.clone());
                            if guest.party_chat.len() > MAX_CHAT_HISTORY {
                                let overflow = guest.party_chat.len() - MAX_CHAT_HISTORY;
                                guest.party_chat.drain(0..overflow);
                            }
                        }
                    }
                    self.emit(MultiplayerEvent::PartyChatReceived { message });
                }
                ServerControl::HostOverrideNotice {
                    skipped_character_id,
                    reason,
                } => {
                    self.emit(MultiplayerEvent::HostOverrideNotice {
                        skipped_character_id,
                        reason,
                    });
                }
                ServerControl::ActionRejected { code, reason } => {
                    self.emit(MultiplayerEvent::ActionRejected { code, reason });
                }
                ServerControl::SessionClosed { reason } => {
                    self.emit(MultiplayerEvent::SessionClosed {
                        reason: reason.clone(),
                    });
                    let _ = self.transition_guest_offline();
                    return;
                }
                ServerControl::Pong { .. }
                | ServerControl::JoinAccepted { .. }
                | ServerControl::JoinRejected { .. } => {
                    let _ = pending_sync_kind;
                }
            }
        }

        // Control stream closed unexpectedly (network drop / host closed).
        if self.transition_guest_offline() {
            self.emit(MultiplayerEvent::SessionClosed {
                reason: "Disconnected from Host".into(),
            });
        }
    }

    async fn run_guest_uni_acceptor(self: &Arc<Self>, connection: Connection) {
        while let Ok(Some(stream)) = accept_uni_stream(&connection).await {
            match stream {
                IncomingUniStream::Event(mut ev_rx) => {
                    let mgr = Arc::clone(self);
                    tokio::spawn(async move {
                        while let Ok(Some(frame)) = ev_rx.recv().await {
                            mgr.guest_apply_event_frame(frame);
                        }
                    });
                }
                IncomingUniStream::Narrative(mut narr_rx) => {
                    let mgr = Arc::clone(self);
                    tokio::spawn(async move {
                        while let Ok(Some(frame)) = narr_rx.recv().await {
                            mgr.guest_handle_narrative_frame(frame);
                        }
                    });
                }
                IncomingUniStream::SceneArt(mut recv) => {
                    let mgr = Arc::clone(self);
                    tokio::spawn(async move {
                        if let Ok(payload) = recv_scene_art_stream(&mut recv).await {
                            let ts = now_epoch_s();
                            let cached = CachedSceneArt {
                                prompt_hash: payload.header.prompt_hash.clone(),
                                prompt: payload.header.prompt.clone(),
                                negative_prompt: String::new(),
                                provider_kind: "host_synced".to_string(),
                                model: "host".to_string(),
                                width: payload.header.width,
                                height: payload.header.height,
                                mime_type: payload.header.mime_type.clone(),
                                png_bytes: payload.bytes,
                                created_at: ts,
                                last_accessed_at: ts,
                            };
                            if let Ok(mut cache) = mgr.deps.art_cache.lock() {
                                let _ = cache.put(&cached);
                            }
                            let resp = SceneArtResponse::from_cached(&cached, false);
                            mgr.emit(MultiplayerEvent::SceneArtSynced { art: resp });
                        }
                    });
                }
            }
        }
    }

    fn guest_apply_event_frame(&self, frame: EventFrame) {
        let emitted: Vec<MultiplayerEvent> = {
            let Ok(mut core) = self.core.write() else {
                return;
            };
            let SessionCore::Guest(guest) = &mut *core else {
                return;
            };

            let mut out = Vec::new();
            match frame {
                EventFrame::Snapshot {
                    state,
                    active_events,
                    last_seq,
                } => {
                    let (mode, active_comb) = compute_turn_input_mode(&state);
                    guest.turn_input_mode = mode;
                    guest.active_combatant_id = active_comb;
                    guest.current_turn_index = state.turn_index;
                    guest.last_synced_seq = last_seq;
                    guest.reconnect_target.last_synced_seq = last_seq;
                    guest.shadow = Some(GuestCampaignSnapshot {
                        state: (*state).clone(),
                        active_events,
                        last_synced_seq: last_seq,
                    });
                    out.push(MultiplayerEvent::CampaignStateSynced {
                        state,
                        last_seq,
                        sync_kind: SyncKind::FullSnapshot,
                    });
                }
                EventFrame::Append { event } => {
                    if let Some(ref mut shadow) = guest.shadow {
                        if event.seq > shadow.last_synced_seq {
                            if apply_event(&mut shadow.state, &event).is_ok() {
                                shadow.active_events.push((*event).clone());
                                shadow.last_synced_seq = event.seq;
                                let (mode, active_comb) = compute_turn_input_mode(&shadow.state);
                                guest.turn_input_mode = mode;
                                guest.active_combatant_id = active_comb;
                                guest.current_turn_index = shadow.state.turn_index;
                                guest.last_synced_seq = event.seq;
                                guest.reconnect_target.last_synced_seq = event.seq;
                                out.push(MultiplayerEvent::EventAppended {
                                    event,
                                    state: Box::new(shadow.state.clone()),
                                });
                            }
                        }
                    }
                }
                EventFrame::Batch { events } => {
                    if let Some(ref mut shadow) = guest.shadow {
                        let mut applied_any = false;
                        for ev in events {
                            if ev.seq <= shadow.last_synced_seq {
                                continue;
                            }
                            if matches!(ev.payload, GameEventPayload::TurnRewound { .. }) {
                                if let GameEventPayload::TurnRewound {
                                    restored_to_seq,
                                    restored_turn_index,
                                    ..
                                } = ev.payload
                                {
                                    shadow.active_events.retain(|e| e.seq <= restored_to_seq);
                                    if let Ok(replayed) =
                                        replay_campaign_events(&shadow.active_events)
                                    {
                                        shadow.state = replayed;
                                        shadow.last_synced_seq = ev.seq;
                                        guest.last_synced_seq = ev.seq;
                                        guest.reconnect_target.last_synced_seq = ev.seq;
                                        out.push(MultiplayerEvent::CampaignRewound {
                                            restored_to_seq,
                                            restored_turn_index,
                                            state: Box::new(shadow.state.clone()),
                                        });
                                        applied_any = true;
                                    }
                                }
                                continue;
                            }
                            if apply_event(&mut shadow.state, &ev).is_ok() {
                                shadow.active_events.push(ev.clone());
                                shadow.last_synced_seq = ev.seq;
                                out.push(MultiplayerEvent::EventAppended {
                                    event: Box::new(ev),
                                    state: Box::new(shadow.state.clone()),
                                });
                                applied_any = true;
                            }
                        }
                        if applied_any {
                            let (mode, active_comb) = compute_turn_input_mode(&shadow.state);
                            guest.turn_input_mode = mode;
                            guest.active_combatant_id = active_comb;
                            guest.current_turn_index = shadow.state.turn_index;
                            guest.last_synced_seq = shadow.last_synced_seq;
                            guest.reconnect_target.last_synced_seq = shadow.last_synced_seq;
                        }
                    }
                }
                EventFrame::Rewound {
                    restored_to_seq,
                    restored_turn_index,
                } => {
                    if let Some(ref mut shadow) = guest.shadow {
                        shadow.active_events.retain(|e| e.seq <= restored_to_seq);
                        if let Ok(replayed) = replay_campaign_events(&shadow.active_events) {
                            shadow.state = replayed;
                            let (mode, active_comb) = compute_turn_input_mode(&shadow.state);
                            guest.turn_input_mode = mode;
                            guest.active_combatant_id = active_comb;
                            guest.current_turn_index = restored_turn_index;
                            out.push(MultiplayerEvent::CampaignRewound {
                                restored_to_seq,
                                restored_turn_index,
                                state: Box::new(shadow.state.clone()),
                            });
                        }
                    }
                }
            }
            out
        };

        for ev in emitted {
            self.emit(ev);
        }
    }

    fn guest_handle_narrative_frame(&self, frame: NarrativeFrame) {
        match frame {
            NarrativeFrame::TurnStarted {
                campaign_id,
                turn_index,
                is_regenerate,
                ..
            } => {
                self.emit(MultiplayerEvent::TurnStream(TurnStreamEvent::Started {
                    campaign_id,
                    turn_index,
                    is_regenerate,
                }));
            }
            NarrativeFrame::Delta { text, .. } => {
                self.emit(MultiplayerEvent::TurnStream(
                    TurnStreamEvent::NarrativeDelta { text },
                ));
            }
            NarrativeFrame::Status { phase, message, .. } => {
                self.emit(MultiplayerEvent::TurnStream(TurnStreamEvent::Status {
                    phase,
                    message,
                }));
            }
            NarrativeFrame::Adjudicated {
                engine_events,
                rejected_tool_calls,
                ..
            } => {
                self.emit(MultiplayerEvent::TurnStream(TurnStreamEvent::Adjudicated {
                    engine_events,
                    rejected_tool_calls,
                }));
            }
            NarrativeFrame::DiceRolled {
                turn_index,
                actor_id,
                label,
                outcome,
            } => {
                self.emit(MultiplayerEvent::DiceRolled {
                    turn_index,
                    actor_id,
                    label,
                    outcome,
                });
            }
            NarrativeFrame::TurnCompleted { last_seq, .. } => {
                if let Ok(mut core) = self.core.write() {
                    if let SessionCore::Guest(guest) = &mut *core {
                        guest.last_synced_seq = guest.last_synced_seq.max(last_seq);
                        guest.reconnect_target.last_synced_seq = guest.last_synced_seq;
                    }
                }
            }
            NarrativeFrame::TurnCancelled {
                partial_narrative, ..
            } => {
                self.emit(MultiplayerEvent::TurnStream(TurnStreamEvent::Cancelled {
                    partial_narrative,
                    usage: rpg_llm::UsageStats::default(),
                }));
            }
            NarrativeFrame::TurnError { code, message, .. } => {
                self.emit(MultiplayerEvent::TurnStream(TurnStreamEvent::Error {
                    code,
                    message,
                }));
            }
        }
    }

    fn transition_guest_offline(&self) -> bool {
        let Ok(mut core) = self.core.write() else {
            return false;
        };
        if !matches!(&*core, SessionCore::Guest(_)) {
            return false;
        }
        let prev = std::mem::replace(
            &mut *core,
            SessionCore::Offline {
                last_reconnect: None,
                last_nat_report: None,
            },
        );
        if let SessionCore::Guest(mut guest) = prev {
            for t in guest.tasks.drain(..) {
                t.abort();
            }
            guest.endpoint.close_now();
            *core = SessionCore::Offline {
                last_reconnect: Some(guest.reconnect_target),
                last_nat_report: guest.nat_report,
            };
            true
        } else {
            false
        }
    }

    // ========================================================================
    // Shared Tabletop Actions (Intents, Ready, Chat, Guest Requests, Leave)
    // ========================================================================

    pub fn submit_party_intent(
        &self,
        req: SubmitPartyIntentRequest,
    ) -> Result<MultiplayerStatusSnapshot, AppError> {
        let intent_text = req.intent_text.trim();
        if intent_text.is_empty() {
            return Err(AppError::InvalidInput(
                "intent_text cannot be empty".into(),
            ));
        }

        let role = self.role();
        match role {
            MultiplayerRole::Offline => Err(AppError::NotInMultiplayerSession),
            MultiplayerRole::Host => {
                let char_id = {
                    let core = self
                        .core
                        .read()
                        .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
                    let SessionCore::Host(host) = &*core else {
                        return Err(AppError::NotInMultiplayerSession);
                    };
                    req.character_id
                        .or_else(|| host.host_character_id.clone())
                        .ok_or_else(|| {
                            AppError::InvalidInput("Host has no assigned character".into())
                        })?
                };
                self.host_handle_peer_intent(
                    self.deps.peer_identity.peer_id(),
                    &char_id,
                    intent_text,
                    req.ready,
                )
                .map_err(|(code, reason)| {
                    if code == "not_your_turn" {
                        AppError::TurnNotYours(reason)
                    } else {
                        AppError::Multiplayer(format!("{code}: {reason}"))
                    }
                })?;
                self.status_snapshot()
            }
            MultiplayerRole::Guest => {
                {
                    let core = self
                        .core
                        .read()
                        .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
                    let SessionCore::Guest(guest) = &*core else {
                        return Err(AppError::NotInMultiplayerSession);
                    };
                    let char_id = req
                        .character_id
                        .unwrap_or_else(|| guest.assigned_character_id.clone());
                    if char_id != guest.assigned_character_id {
                        return Err(AppError::Multiplayer(
                            "Guests can only submit intents for their assigned character".into(),
                        ));
                    }
                    if guest.turn_input_mode == TurnInputMode::CombatStrictInitiative
                        && guest.active_combatant_id.as_deref() != Some(char_id.as_str())
                    {
                        return Err(AppError::TurnNotYours(
                            "Wait for your turn in combat initiative.".into(),
                        ));
                    }
                    guest
                        .control_tx
                        .send(ClientControl::SubmitIntent {
                            turn_index: guest.current_turn_index,
                            character_id: char_id,
                            intent_text: intent_text.to_string(),
                        })
                        .map_err(|_| {
                            AppError::Multiplayer("control channel to Host is closed".into())
                        })?;
                    if let Some(ready) = req.ready {
                        let _ = guest.control_tx.send(ClientControl::SetReady {
                            turn_index: guest.current_turn_index,
                            ready,
                        });
                    }
                }
                self.status_snapshot()
            }
        }
    }

    pub fn set_party_ready(&self, ready: bool) -> Result<MultiplayerStatusSnapshot, AppError> {
        match self.role() {
            MultiplayerRole::Offline => Err(AppError::NotInMultiplayerSession),
            MultiplayerRole::Host => {
                self.host_handle_peer_ready(self.deps.peer_identity.peer_id(), ready);
                self.status_snapshot()
            }
            MultiplayerRole::Guest => {
                {
                    let core = self
                        .core
                        .read()
                        .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
                    let SessionCore::Guest(guest) = &*core else {
                        return Err(AppError::NotInMultiplayerSession);
                    };
                    guest
                        .control_tx
                        .send(ClientControl::SetReady {
                            turn_index: guest.current_turn_index,
                            ready,
                        })
                        .map_err(|_| {
                            AppError::Multiplayer("control channel to Host is closed".into())
                        })?;
                }
                self.status_snapshot()
            }
        }
    }

    pub fn send_party_chat(&self, req: SendPartyChatRequest) -> Result<PartyChatMessage, AppError> {
        match self.role() {
            MultiplayerRole::Offline => Err(AppError::NotInMultiplayerSession),
            MultiplayerRole::Host => self
                .host_handle_chat(self.deps.peer_identity.peer_id(), &req.text, req.in_character)
                .map_err(|(_, reason)| AppError::InvalidInput(reason)),
            MultiplayerRole::Guest => {
                let text = req.text.trim();
                if text.is_empty() {
                    return Err(AppError::InvalidInput(
                        "chat message cannot be empty".into(),
                    ));
                }
                let core = self
                    .core
                    .read()
                    .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
                let SessionCore::Guest(guest) = &*core else {
                    return Err(AppError::NotInMultiplayerSession);
                };
                guest
                    .control_tx
                    .send(ClientControl::SendPartyChat {
                        text: text.to_string(),
                        in_character: req.in_character,
                    })
                    .map_err(|_| {
                        AppError::Multiplayer("control channel to Host is closed".into())
                    })?;
                let char_name = guest
                    .roster
                    .iter()
                    .find(|p| p.peer_id == *self.deps.peer_identity.peer_id())
                    .and_then(|p| p.character_name.clone());
                Ok(PartyChatMessage {
                    message_id: generate_id("chat_pending"),
                    sender_peer_id: self.deps.peer_identity.peer_id().clone(),
                    sender_name: guest.display_name.clone(),
                    character_name: char_name,
                    text: text.to_string(),
                    in_character: req.in_character,
                    timestamp_epoch_s: now_epoch_s(),
                })
            }
        }
    }

    pub fn guest_request_manual_roll(&self, req: GuestManualRollRequest) -> Result<bool, AppError> {
        let core = self
            .core
            .read()
            .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
        let SessionCore::Guest(guest) = &*core else {
            return Err(AppError::Multiplayer(
                "guest_request_manual_roll requires an active Guest session".into(),
            ));
        };
        let char_id = req
            .character_id
            .unwrap_or_else(|| guest.assigned_character_id.clone());
        guest
            .control_tx
            .send(ClientControl::RequestManualRoll {
                character_id: char_id,
                label: req.label,
                dice_expr: req.dice_expr,
                mode: req.mode.unwrap_or(RollMode::Normal),
            })
            .map_err(|_| AppError::Multiplayer("control channel to Host is closed".into()))?;
        Ok(true)
    }

    pub fn guest_request_rest(&self, req: GuestRestRequest) -> Result<bool, AppError> {
        let core = self
            .core
            .read()
            .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
        let SessionCore::Guest(guest) = &*core else {
            return Err(AppError::Multiplayer(
                "guest_request_rest requires an active Guest session".into(),
            ));
        };
        let char_id = req
            .character_id
            .unwrap_or_else(|| guest.assigned_character_id.clone());
        guest
            .control_tx
            .send(ClientControl::RequestRest {
                character_id: char_id,
                kind: req.kind,
                hit_dice_to_spend: req.hit_dice_to_spend,
            })
            .map_err(|_| AppError::Multiplayer("control channel to Host is closed".into()))?;
        Ok(true)
    }

    pub fn guest_request_level_up(&self, req: GuestLevelUpRequest) -> Result<bool, AppError> {
        let core = self
            .core
            .read()
            .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
        let SessionCore::Guest(guest) = &*core else {
            return Err(AppError::Multiplayer(
                "guest_request_level_up requires an active Guest session".into(),
            ));
        };
        let char_id = req
            .character_id
            .unwrap_or_else(|| guest.assigned_character_id.clone());
        guest
            .control_tx
            .send(ClientControl::RequestLevelUp {
                character_id: char_id,
                spec: req.spec,
            })
            .map_err(|_| AppError::Multiplayer("control channel to Host is closed".into()))?;
        Ok(true)
    }

    pub async fn leave_session(
        &self,
        reason: Option<String>,
    ) -> Result<MultiplayerStatusSnapshot, AppError> {
        let close_reason = reason.unwrap_or_else(|| "Session ended".to_string());

        // Clear any pending offline join socket.
        if let Some(pending) = self.pending_offline_join.lock().await.take() {
            pending.endpoint.close().await;
        }

        let prev = {
            let mut core = self
                .core
                .write()
                .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
            let preserved_nat = match &*core {
                SessionCore::Offline {
                    last_nat_report, ..
                } => last_nat_report.clone(),
                SessionCore::Host(h) => Some(h.nat_report.clone()),
                SessionCore::Guest(g) => g.nat_report.clone(),
            };
            let preserved_reconnect = match &*core {
                SessionCore::Guest(g) => Some(g.reconnect_target.clone()),
                SessionCore::Offline { last_reconnect, .. } => last_reconnect.clone(),
                SessionCore::Host(_) => None,
            };
            std::mem::replace(
                &mut *core,
                SessionCore::Offline {
                    last_reconnect: preserved_reconnect,
                    last_nat_report: preserved_nat,
                },
            )
        };

        match prev {
            SessionCore::Offline { .. } => {}
            SessionCore::Host(mut host) => {
                broadcast_control_to_guests(
                    &host.guests,
                    &ServerControl::SessionClosed {
                        reason: close_reason.clone(),
                    },
                );
                if let Some(tx) = host.nostr_shutdown_tx.take() {
                    let _ = tx.send(());
                }
                if let Some(mdns) = host.mdns_advertiser.take() {
                    mdns.stop().await;
                }
                self.deps.mobile_bridge.set_multicast_lock(false);
                // Allow brief flush of SessionClosed control frames.
                tokio::time::sleep(Duration::from_millis(40)).await;
                for sink in host.guests.values() {
                    sink.connection.close(0u32.into(), close_reason.as_bytes());
                }
                host.endpoint.close().await;
                for task in host.tasks.drain(..) {
                    task.abort();
                }
                self.emit(MultiplayerEvent::SessionClosed {
                    reason: close_reason,
                });
            }
            SessionCore::Guest(mut guest) => {
                let _ = guest.control_tx.send(ClientControl::LeaveTable {
                    reason: Some(close_reason.clone()),
                });
                tokio::time::sleep(Duration::from_millis(40)).await;
                guest.connection.close(0u32.into(), close_reason.as_bytes());
                guest.endpoint.close().await;
                for task in guest.tasks.drain(..) {
                    task.abort();
                }
                self.emit(MultiplayerEvent::SessionClosed {
                    reason: close_reason,
                });
            }
        }

        self.status_snapshot()
    }

    // ========================================================================
    // Host Turn Execution, Combat Override & Event/Art Replication
    // ========================================================================

    /// Host triggers the DM LLM turn from the gathered Exploration intents or active Combat
    /// combatant intent, streaming live deltas & syncing committed events/dice to all Guests.
    pub async fn host_trigger_party_turn_with_provider(
        &self,
        app_state: &AppState,
        provider: &dyn LlmProvider,
        req: TriggerPartyTurnRequest,
        local_emit: Arc<dyn Fn(TurnStreamEvent) + Send + Sync>,
    ) -> Result<CommittedTurnResponse, AppError> {
        let (campaign_id, combined_input, active_char_id, prev_last_seq, next_turn_index) = {
            let mut core = self
                .core
                .write()
                .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
            let SessionCore::Host(host) = &mut *core else {
                return Err(AppError::HostOnly("trigger party turns".into()));
            };

            let (campaign, prev_seq) = {
                let store = self
                    .deps
                    .store
                    .lock()
                    .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
                let c = store.load_campaign_state(&host.campaign_id)?;
                let evs = store.list_events(&host.campaign_id)?;
                let last_seq = evs.last().map(|e| e.seq).unwrap_or(c.last_active_seq);
                (c, last_seq)
            };

            let (mode, active_comb) = compute_turn_input_mode(&campaign);
            host.turn_input_mode = mode;
            host.active_combatant_id = active_comb.clone();

            let (formatted_input, active_char_id) = match &campaign.mode {
                GameMode::Exploration => {
                    if host.pending_intents.is_empty() {
                        if let Some(ref fallback) = req
                            .fallback_host_intent
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            let char_name = host
                                .host_character_id
                                .as_deref()
                                .and_then(|cid| campaign.find_character(cid))
                                .map(|c| c.name.as_str())
                                .unwrap_or("Party");
                            let entries = vec![PartyIntentEntry::new(char_name, fallback)
                                .with_player_name(Some(&host.display_name))];
                            (
                                format_party_intents(&entries),
                                host.host_character_id.clone(),
                            )
                        } else {
                            return Err(AppError::InvalidInput(
                                "no party intents queued for this Exploration turn".into(),
                            ));
                        }
                    } else {
                        if !req.force_unready {
                            let unready_peers: Vec<&str> = host
                                .roster
                                .iter()
                                .filter(|p| p.connected && !p.ready)
                                .map(|p| p.display_name.as_str())
                                .collect();
                            if !unready_peers.is_empty() {
                                return Err(AppError::Multiplayer(format!(
                                    "waiting for party members to ready up: {} (or set force_unready=true)",
                                    unready_peers.join(", ")
                                )));
                            }
                        }

                        let entries: Vec<PartyIntentEntry<'_>> = host
                            .pending_intents
                            .iter()
                            .map(|intent| {
                                let player_name = host
                                    .roster
                                    .iter()
                                    .find(|p| p.peer_id == intent.peer_id)
                                    .map(|p| p.display_name.as_str());
                                PartyIntentEntry::new(&intent.character_name, &intent.intent_text)
                                    .with_player_name(player_name)
                            })
                            .collect();
                        let formatted = format_party_intents(&entries);
                        let primary_char = host
                            .pending_intents
                            .first()
                            .map(|i| i.character_id.clone())
                            .or_else(|| host.host_character_id.clone());
                        (formatted, primary_char)
                    }
                }
                GameMode::Combat(combat) => {
                    let active = combat.active_combatant();
                    if active.kind == CombatantKind::Enemy {
                        let prompt = req
                            .fallback_host_intent
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Resolve the active enemy's combat turn.");
                        let entries = vec![PartyIntentEntry::new(&active.name, prompt)
                            .with_player_name(Some("Enemy / DM"))];
                        (format_party_intents(&entries), None)
                    } else {
                        let active_intent = host
                            .pending_intents
                            .iter()
                            .find(|i| i.character_id == active.id)
                            .cloned();
                        if let Some(intent) = active_intent {
                            let player_name = host
                                .roster
                                .iter()
                                .find(|p| p.peer_id == intent.peer_id)
                                .map(|p| p.display_name.as_str());
                            let entries = vec![
                                PartyIntentEntry::new(&intent.character_name, &intent.intent_text)
                                    .with_player_name(player_name),
                            ];
                            (format_party_intents(&entries), Some(active.id.clone()))
                        } else if let Some(ref fallback) = req
                            .fallback_host_intent
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            // Only allow Host fallback without override if Host owns active combatant.
                            let owned_by_guest = host.roster.iter().any(|p| {
                                !p.is_host
                                    && p.connected
                                    && p.character_id.as_deref() == Some(active.id.as_str())
                            });
                            if owned_by_guest {
                                return Err(AppError::TurnNotYours(format!(
                                    "waiting for {} to submit their combat turn (use Host Override if AFK)",
                                    active.name
                                )));
                            }
                            let entries = vec![PartyIntentEntry::new(&active.name, fallback)
                                .with_player_name(Some(&host.display_name))];
                            (format_party_intents(&entries), Some(active.id.clone()))
                        } else {
                            return Err(AppError::TurnNotYours(format!(
                                "waiting for {} to submit their combat action",
                                active.name
                            )));
                        }
                    }
                }
            };

            if formatted_input.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "formatted party intents cannot be empty".into(),
                ));
            }

            // Clear queued intents & reset ready flags before streaming the turn.
            host.pending_intents.clear();
            for p in &mut host.roster {
                p.ready = false;
            }
            broadcast_control_to_guests(
                &host.guests,
                &ServerControl::RosterUpdated {
                    roster: host.roster.clone(),
                },
            );
            broadcast_control_to_guests(
                &host.guests,
                &ServerControl::IntentQueueUpdated {
                    turn_index: host.current_turn_index,
                    mode: host.turn_input_mode,
                    intents: Vec::new(),
                    active_combatant_id: host.active_combatant_id.clone(),
                },
            );

            (
                host.campaign_id.clone(),
                formatted_input,
                active_char_id,
                prev_seq,
                campaign.turn_index.saturating_add(1),
            )
        };

        // Tee TurnStreamEvent to local Host UI, broadcast MultiplayerEvent, AND all Guests' QUIC Narrative streams!
        let core_for_emit = Arc::clone(&self.core);
        let events_tx_for_emit = self.events_tx.clone();
        let speaker_for_emit = active_char_id.clone();
        let tee_emit: Arc<dyn Fn(TurnStreamEvent) + Send + Sync> = Arc::new(move |ev| {
            local_emit(ev.clone());
            let _ = events_tx_for_emit.send(MultiplayerEvent::TurnStream(ev.clone()));

            let maybe_frame = match &ev {
                TurnStreamEvent::Started {
                    campaign_id,
                    turn_index,
                    is_regenerate,
                } => Some(NarrativeFrame::TurnStarted {
                    campaign_id: campaign_id.clone(),
                    turn_index: *turn_index,
                    is_regenerate: *is_regenerate,
                    active_speaker: speaker_for_emit.clone(),
                }),
                TurnStreamEvent::NarrativeDelta { text } => Some(NarrativeFrame::Delta {
                    turn_index: next_turn_index,
                    text: text.clone(),
                }),
                TurnStreamEvent::Status { phase, message } => Some(NarrativeFrame::Status {
                    turn_index: next_turn_index,
                    phase: phase.clone(),
                    message: message.clone(),
                }),
                TurnStreamEvent::Adjudicated {
                    engine_events,
                    rejected_tool_calls,
                } => Some(NarrativeFrame::Adjudicated {
                    turn_index: next_turn_index,
                    engine_events: engine_events.clone(),
                    rejected_tool_calls: rejected_tool_calls.clone(),
                }),
                TurnStreamEvent::Cancelled {
                    partial_narrative, ..
                } => Some(NarrativeFrame::TurnCancelled {
                    turn_index: next_turn_index,
                    partial_narrative: partial_narrative.clone(),
                }),
                TurnStreamEvent::Error { code, message } => Some(NarrativeFrame::TurnError {
                    turn_index: next_turn_index,
                    code: code.clone(),
                    message: message.clone(),
                }),
                TurnStreamEvent::Completed(_) => None,
            };

            if let Some(frame) = maybe_frame {
                if let Ok(core) = core_for_emit.read() {
                    if let SessionCore::Host(host) = &*core {
                        broadcast_narrative_to_guests(&host.guests, &frame);
                    }
                }
            }
        });

        let committed = run_turn_with_provider(
            app_state,
            provider,
            SubmitTurnRequest {
                campaign_id: campaign_id.clone(),
                player_input: combined_input,
                active_character_id: active_char_id,
                continuity_chronicle_id: req.continuity_chronicle_id,
                dynamic_tone_cue: req.dynamic_tone_cue,
            },
            false,
            tee_emit,
        )
        .await?;

        // Fetch all newly committed events since `prev_last_seq` and replicate to Guests!
        let new_events = {
            let store = self
                .deps
                .store
                .lock()
                .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
            store
                .list_events(&campaign_id)?
                .into_iter()
                .filter(|e| e.seq > prev_last_seq)
                .collect::<Vec<_>>()
        };

        self.broadcast_host_committed_events(&campaign_id, &new_events, &committed.campaign_state);
        if let Ok(core) = self.core.read() {
            if let SessionCore::Host(host) = &*core {
                broadcast_narrative_to_guests(
                    &host.guests,
                    &NarrativeFrame::TurnCompleted {
                        turn_index: committed.turn_index,
                        last_seq: committed.campaign_state.last_active_seq,
                    },
                );
            }
        }

        Ok(committed)
    }

    /// Host override for Combat strict initiative when the active combatant's player is AFK
    /// or disconnected: either skips their turn (`CombatTurnAdvanced`) or resolves an override intent.
    pub async fn host_override_combat_turn_with_provider(
        &self,
        app_state: &AppState,
        provider: Option<&dyn LlmProvider>,
        req: HostOverrideCombatRequest,
        local_emit: Arc<dyn Fn(TurnStreamEvent) + Send + Sync>,
    ) -> Result<HostOverrideCombatResponse, AppError> {
        let (campaign_id, skipped_character_id, skipped_name, reason) = {
            let core = self
                .core
                .read()
                .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
            let SessionCore::Host(host) = &*core else {
                return Err(AppError::HostOnly("override combat turns".into()));
            };
            let store = self
                .deps
                .store
                .lock()
                .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
            let campaign = store.load_campaign_state(&host.campaign_id)?;
            let GameMode::Combat(ref combat) = campaign.mode else {
                return Err(AppError::Core(CoreError::NotInCombat));
            };
            let active = combat.active_combatant();
            let reason = req
                .reason
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Host stepped in for inactive combatant")
                .to_string();
            (
                host.campaign_id.clone(),
                active.id.clone(),
                active.name.clone(),
                reason,
            )
        };

        // Notify all Guests + Host UI of the override.
        if let Ok(core) = self.core.read() {
            if let SessionCore::Host(host) = &*core {
                broadcast_control_to_guests(
                    &host.guests,
                    &ServerControl::HostOverrideNotice {
                        skipped_character_id: skipped_character_id.clone(),
                        reason: reason.clone(),
                    },
                );
            }
        }
        self.emit(MultiplayerEvent::HostOverrideNotice {
            skipped_character_id: skipped_character_id.clone(),
            reason: reason.clone(),
        });

        let has_override_intent = req
            .override_intent
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());

        if req.skip_turn || !has_override_intent {
            // Cleanly skip the stalled combatant's turn in initiative order.
            let (ev, updated_state) = {
                let mut store = self
                    .deps
                    .store
                    .lock()
                    .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
                let campaign = store.load_campaign_state(&campaign_id)?;
                let ev = store.append_event(
                    &campaign_id,
                    campaign.turn_index,
                    now_epoch_s(),
                    GameEventPayload::CombatTurnAdvanced,
                    None,
                )?;
                let updated = store.load_campaign_state(&campaign_id)?;
                (ev, updated)
            };
            self.broadcast_host_committed_events(&campaign_id, &[ev], &updated_state);
            return Ok(HostOverrideCombatResponse {
                skipped_character_id,
                campaign_state: updated_state,
                committed_turn: None,
            });
        }

        // Queue the Host's override intent directly for the active combatant and execute the turn!
        let override_text = req.override_intent.unwrap_or_default().trim().to_string();
        let llm_provider = provider.ok_or_else(|| {
            AppError::Config("LLM provider is required to execute an override combat turn".into())
        })?;

        {
            let mut core = self
                .core
                .write()
                .map_err(|_| AppError::LockPoisoned("multiplayer_core".into()))?;
            if let SessionCore::Host(host) = &mut *core {
                host.pending_intents.clear();
                host.pending_intents.push(PendingPartyIntent {
                    peer_id: self.deps.peer_identity.peer_id().clone(),
                    character_id: skipped_character_id.clone(),
                    character_name: skipped_name,
                    intent_text: override_text,
                    ready: true,
                    submitted_at_epoch_s: now_epoch_s(),
                });
            }
        }

        let committed = self
            .host_trigger_party_turn_with_provider(
                app_state,
                llm_provider,
                TriggerPartyTurnRequest {
                    force_unready: true,
                    continuity_chronicle_id: req.continuity_chronicle_id,
                    dynamic_tone_cue: req.dynamic_tone_cue,
                    fallback_host_intent: None,
                },
                local_emit,
            )
            .await?;

        Ok(HostOverrideCombatResponse {
            skipped_character_id,
            campaign_state: committed.campaign_state.clone(),
            committed_turn: Some(committed),
        })
    }

    /// Replicates newly committed Host events (turns, dice rolls, rests, level-ups, combat advances)
    /// to all connected Guests if `campaign_id` matches the currently hosted session.
    pub fn broadcast_host_committed_events(
        &self,
        campaign_id: &str,
        new_events: &[GameEvent],
        updated_state: &CampaignState,
    ) {
        if new_events.is_empty() {
            return;
        }

        let (dice_events, intent_update) = {
            let Ok(mut core) = self.core.write() else {
                return;
            };
            let SessionCore::Host(host) = &mut *core else {
                return;
            };
            if host.campaign_id != campaign_id {
                return;
            }

            let last_seq = new_events
                .last()
                .map(|e| e.seq)
                .unwrap_or(updated_state.last_active_seq);
            host.last_synced_seq = host.last_synced_seq.max(last_seq);
            let (mode, active_comb) = compute_turn_input_mode(updated_state);
            host.turn_input_mode = mode;
            host.active_combatant_id = active_comb.clone();
            host.current_turn_index = updated_state.turn_index;

            if new_events.len() == 1 {
                broadcast_event_to_guests(
                    &host.guests,
                    &EventFrame::Append {
                        event: Box::new(new_events[0].clone()),
                    },
                );
            } else {
                broadcast_event_to_guests(
                    &host.guests,
                    &EventFrame::Batch {
                        events: new_events.to_vec(),
                    },
                );
            }

            // Broadcast DiceRolled frames on the Narrative stream for synced 3D Dice Tray animations!
            let mut dice_out = Vec::new();
            for ev in new_events {
                if let GameEventPayload::DiceRolled {
                    actor_id,
                    label,
                    outcome,
                } = &ev.payload
                {
                    let frame = NarrativeFrame::DiceRolled {
                        turn_index: ev.turn_index,
                        actor_id: actor_id.clone(),
                        label: label.clone(),
                        outcome: outcome.clone(),
                    };
                    broadcast_narrative_to_guests(&host.guests, &frame);
                    dice_out.push((ev.turn_index, actor_id.clone(), label.clone(), outcome.clone()));
                }
            }

            let intents_msg = ServerControl::IntentQueueUpdated {
                turn_index: host.current_turn_index,
                mode: host.turn_input_mode,
                intents: host.pending_intents.clone(),
                active_combatant_id: host.active_combatant_id.clone(),
            };
            broadcast_control_to_guests(&host.guests, &intents_msg);

            (
                dice_out,
                MultiplayerEvent::IntentQueueUpdated {
                    turn_index: host.current_turn_index,
                    mode: host.turn_input_mode,
                    intents: host.pending_intents.clone(),
                    active_combatant_id: host.active_combatant_id.clone(),
                },
            )
        };

        for (turn_index, actor_id, label, outcome) in dice_events {
            self.emit(MultiplayerEvent::DiceRolled {
                turn_index,
                actor_id,
                label,
                outcome,
            });
        }
        for ev in new_events {
            self.emit(MultiplayerEvent::EventAppended {
                event: Box::new(ev.clone()),
                state: Box::new(updated_state.clone()),
            });
        }
        self.emit(intent_update);
    }

    /// Replicates a Host `rewind_last_turn` to all connected Guests with a clean snapshot follow-up
    /// so Guest shadow mirrors never drift on reverted branches.
    pub fn broadcast_host_rewind(&self, campaign_id: &str, rewound_state: &CampaignState) {
        let Ok(mut core) = self.core.write() else {
            return;
        };
        let SessionCore::Host(host) = &mut *core else {
            return;
        };
        if host.campaign_id != campaign_id {
            return;
        }

        let (active_events, latest_seq) = {
            let Ok(store) = self.deps.store.lock() else {
                return;
            };
            let Ok(all) = store.list_events(campaign_id) else {
                return;
            };
            let latest = all.last().map(|e| e.seq).unwrap_or(rewound_state.last_active_seq);
            let active = active_timeline(&all)
                .map(|tl| tl.into_iter().cloned().collect())
                .unwrap_or_default();
            (active, latest)
        };

        host.last_synced_seq = latest_seq;
        let (mode, active_comb) = compute_turn_input_mode(rewound_state);
        host.turn_input_mode = mode;
        host.active_combatant_id = active_comb;
        host.current_turn_index = rewound_state.turn_index;
        host.pending_intents.clear();

        broadcast_event_to_guests(
            &host.guests,
            &EventFrame::Rewound {
                restored_to_seq: rewound_state.last_active_seq,
                restored_turn_index: rewound_state.turn_index,
            },
        );
        broadcast_event_to_guests(
            &host.guests,
            &EventFrame::Snapshot {
                state: Box::new(rewound_state.clone()),
                active_events,
                last_seq: latest_seq,
            },
        );
        broadcast_control_to_guests(
            &host.guests,
            &ServerControl::IntentQueueUpdated {
                turn_index: host.current_turn_index,
                mode: host.turn_input_mode,
                intents: Vec::new(),
                active_combatant_id: host.active_combatant_id.clone(),
            },
        );
    }

    /// Streams newly generated SceneArt bytes from the Host to every connected Guest over
    /// isolated unidirectional QUIC `SceneArt` streams (zero head-of-line blocking).
    pub fn broadcast_host_scene_art(&self, cached: &CachedSceneArt) {
        let auto_sync = self
            .deps
            .settings
            .read()
            .ok()
            .is_some_and(|s| s.multiplayer.auto_sync_scene_art);
        if !auto_sync {
            return;
        }
        let Ok(total_bytes) = u32::try_from(cached.png_bytes.len()) else {
            return;
        };

        let connections: Vec<Connection> = {
            let Ok(core) = self.core.read() else { return };
            let SessionCore::Host(host) = &*core else {
                return;
            };
            host.guests.values().map(|g| g.connection.clone()).collect()
        };
        if connections.is_empty() {
            return;
        }

        let header = SceneArtHeader {
            prompt_hash: cached.prompt_hash.clone(),
            prompt: cached.prompt.clone(),
            mime_type: cached.mime_type.clone(),
            width: cached.width,
            height: cached.height,
            total_bytes,
        };
        let bytes = Arc::new(cached.png_bytes.clone());

        for conn in connections {
            let hdr = header.clone();
            let payload = Arc::clone(&bytes);
            tokio::spawn(async move {
                let _ = send_scene_art_stream(&conn, &hdr, &payload).await;
            });
        }
    }

    fn snapshot_settings(&self) -> Result<AppSettings, AppError> {
        self.deps
            .settings
            .read()
            .map(|s| s.clone())
            .map_err(|_| AppError::LockPoisoned("settings".into()))
    }
}

// ============================================================================
// Helpers
// ============================================================================

pub fn compute_turn_input_mode(state: &CampaignState) -> (TurnInputMode, Option<String>) {
    match &state.mode {
        GameMode::Exploration => (TurnInputMode::ExplorationGather, None),
        GameMode::Combat(combat) => (
            TurnInputMode::CombatStrictInitiative,
            Some(combat.active_combatant().id.clone()),
        ),
    }
}

fn validate_guest_character(sheet: &CharacterSheet) -> Result<(), String> {
    if sheet.name.trim().is_empty() || sheet.name.chars().count() > 64 {
        return Err("character name must be 1..=64 characters".into());
    }
    if !(1..=rpg_core::MAX_CHARACTER_LEVEL).contains(&sheet.level) {
        return Err(format!(
            "character level {} outside supported 1..={}",
            sheet.level,
            rpg_core::MAX_CHARACTER_LEVEL
        ));
    }
    if sheet.max_hp == 0 || sheet.current_hp > sheet.max_hp {
        return Err("character HP values are invalid".into());
    }
    Ok(())
}

fn broadcast_control_to_guests(
    guests: &HashMap<PeerId, ConnectedGuestSink>,
    msg: &ServerControl,
) {
    for sink in guests.values() {
        let _ = sink.control_tx.send(msg.clone());
    }
}

fn broadcast_event_to_guests(guests: &HashMap<PeerId, ConnectedGuestSink>, frame: &EventFrame) {
    for sink in guests.values() {
        let _ = sink.event_tx.send(frame.clone());
    }
}

fn broadcast_narrative_to_guests(
    guests: &HashMap<PeerId, ConnectedGuestSink>,
    frame: &NarrativeFrame,
) {
    for sink in guests.values() {
        let _ = sink.narrative_tx.send(frame.clone());
    }
}

fn format_direct_listen_addr(bound: SocketAddr, nat_report: &NatDiagnosticReport) -> String {
    if !bound.ip().is_unspecified() {
        return bound.to_string();
    }
    if let Some(cand) = nat_report.candidates.first() {
        return cand.addr.to_string();
    }
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), bound.port()).to_string()
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex_32(hex: &str) -> Result<[u8; 32], AppError> {
    let trimmed = hex.trim();
    if trimmed.len() != 64 {
        return Err(AppError::InvalidInput(format!(
            "expected 64 hex chars for 32-byte key, got {}",
            trimmed.len()
        )));
    }
    let bytes = trimmed.as_bytes();
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8, AppError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        other => Err(AppError::InvalidInput(format!(
            "invalid hex character '{}'",
            other as char
        ))),
    }
}
