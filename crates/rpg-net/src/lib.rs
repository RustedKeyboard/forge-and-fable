//! Iroh-based P2P QUIC transport with self-hosted relay fallback, signaling,
//! and multiplexed wire protocol for Forge & Fable.

pub mod error;
pub mod identity;
pub mod mdns;
pub mod nat;
pub mod nostr;
pub mod protocol;
pub mod relay;
pub mod room_code;
pub mod signaling;
pub mod transport;

pub use error::NetError;
pub use identity::{endpoint_id_from_public_key, PeerAllowList, PeerId, PeerIdentity};
pub use iroh::endpoint::Connection as QuicConnection;
pub use iroh::{EndpointAddr, EndpointId, RelayConfig, RelayMap, RelayMode, RelayUrl, TransportAddr};
pub use mdns::{
    decode_mdns_response, encode_mdns_query, encode_mdns_response, is_forge_service_query,
    LanDiscoveredHost, LanGameAdvertisement, MdnsAdvertiser, MdnsBrowser, MdnsConfig,
    MDNS_MULTICAST_V4, MDNS_PORT, MDNS_SERVICE_TYPE,
};
pub use nat::{
    build_iroh_diagnostic_report, discover_local_candidates, is_public_ip, CandidateBundle,
    CandidateKind, NatDiagnosticReport, NatType, NetworkCandidate, PortMappingKind,
};
pub use nostr::{
    build_encrypted_nostr_event, nostr_join_room, parse_encrypted_nostr_event, NostrEvent,
    NostrHostRoom, NostrKeypair, NostrSignalingConfig, DEFAULT_NOSTR_RELAYS, NOSTR_SIGNALING_KIND,
};
pub use protocol::{
    accept_uni_stream, plan_reconnect_sync, read_json_frame, read_raw_frame, read_stream_kind,
    recv_scene_art_stream, send_scene_art_stream, write_json_frame, write_raw_frame,
    write_stream_kind, ClientControl, ControlChannel, ControlReceiver, ControlSender, EventFrame,
    EventStreamReceiver, EventStreamSender, IncomingUniStream, NarrativeFrame,
    NarrativeStreamReceiver, NarrativeStreamSender, PeerPresence, PendingPartyIntent,
    ReconnectPlan, RejectCode, SceneArtHeader, SceneArtPayload, ServerControl, StreamKind,
    SyncKind, TurnInputMode, MAX_CONTROL_FRAME_BYTES, MAX_EVENT_FRAME_BYTES,
    MAX_NARRATIVE_FRAME_BYTES, MAX_SCENE_ART_BYTES, SCENE_ART_CHUNK_BYTES, WIRE_PROTOCOL_VERSION,
};
pub use relay::{
    build_relay_config, build_relay_map, build_relay_mode, resolve_effective_relay_url,
    resolve_relay_auth_token, validate_relay_url, IrohRelaySettings, DEFAULT_RELAY_URL,
    RELAY_AUTH_TOKEN_ENV_VAR, RELAY_URL_ENV_VAR, RELAY_URL_FALLBACK_ENV_VAR,
};
pub use room_code::{RoomCode, RoomKeys, ROOM_CODE_PREFIX};
pub use signaling::{
    decode_offline_answer, decode_offline_offer, encode_offline_answer, encode_offline_offer,
    GuestAnswer, GuestHello, HostMetadata, HostOffer, SignalingEnvelope, DEFAULT_OFFER_TTL_SECS,
    MAX_OFFLINE_TOKEN_DECOMPRESSED_BYTES, OFFLINE_ANSWER_PREFIX, OFFLINE_OFFER_PREFIX,
    SIGNALING_PROTOCOL_VERSION,
};
pub use transport::{
    inspect_connection_path, ConnectionPathSummary, EndpointBindOptions, QuicGuestEndpoint,
    QuicHostEndpoint, VerifiedPeerConnection, DEFAULT_ONLINE_TIMEOUT, FORGE_P2P_ALPN,
    MAX_IDLE_TIMEOUT, NAT_KEEPALIVE_INTERVAL,
};
