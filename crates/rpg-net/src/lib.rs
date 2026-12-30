//! Zero-relay direct P2P QUIC transport, NAT/firewall traversal, zero-server signaling,
//! and multiplexed wire protocol for Forge & Fable.

pub mod demux_socket;
pub mod error;
pub mod identity;
pub mod mdns;
pub mod nat;
pub mod nostr;
pub mod protocol;
pub mod punch;
pub mod room_code;
pub mod signaling;
pub mod transport;

pub use demux_socket::{classify_datagram, DatagramKind, DemuxHandle, DemuxUdpSocket};
pub use error::{NatFailureReport, NetError};
pub use identity::{
    extract_ed25519_public_key, PeerAllowList, PeerId, PeerIdentity, PinnedEd25519ClientVerifier,
    PinnedEd25519ServerVerifier,
};
pub use mdns::{
    decode_mdns_response, encode_mdns_query, encode_mdns_response, is_forge_service_query,
    LanDiscoveredHost, LanGameAdvertisement, MdnsAdvertiser, MdnsBrowser, MdnsConfig,
    MDNS_MULTICAST_V4, MDNS_PORT, MDNS_SERVICE_TYPE,
};
pub use nat::{
    build_stun_binding_request, build_stun_binding_response, classify_nat,
    discover_local_candidates, discover_nat_and_candidates, parse_stun_binding_response,
    probe_stun_server, CandidateBundle, CandidateKind, NatDiagnosticReport, NatDiscoveryConfig,
    NatType, NetworkCandidate, PortMappingKind, PortMappingLease, DEFAULT_STUN_SERVERS,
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
pub use punch::{
    build_nat_failure_recommendation, punch_to_peer, HolePunchConfig, PunchPacket, PunchPacketKind,
    PunchSuccess, PUNCH_PACKET_LEN,
};
pub use room_code::{RoomCode, RoomKeys, ROOM_CODE_PREFIX};
pub use signaling::{
    decode_offline_answer, decode_offline_offer, encode_offline_answer, encode_offline_offer,
    GuestAnswer, GuestHello, HostMetadata, HostOffer, SignalingEnvelope, DEFAULT_OFFER_TTL_SECS,
    MAX_OFFLINE_TOKEN_DECOMPRESSED_BYTES, OFFLINE_ANSWER_PREFIX, OFFLINE_OFFER_PREFIX,
    SIGNALING_PROTOCOL_VERSION,
};
pub use quinn::Connection as QuicConnection;
pub use transport::{
    QuicGuestEndpoint, QuicHostEndpoint, VerifiedPeerConnection, FORGE_P2P_ALPN, MAX_IDLE_TIMEOUT,
    NAT_KEEPALIVE_INTERVAL,
};
