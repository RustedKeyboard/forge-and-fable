//! Zero-relay direct P2P QUIC transport and layered NAT/firewall traversal for Forge & Fable.

pub mod demux_socket;
pub mod error;
pub mod identity;
pub mod nat;
pub mod punch;
pub mod transport;

pub use demux_socket::{classify_datagram, DatagramKind, DemuxHandle, DemuxUdpSocket};
pub use error::{NatFailureReport, NetError};
pub use identity::{
    extract_ed25519_public_key, PeerAllowList, PeerId, PeerIdentity, PinnedEd25519ClientVerifier,
    PinnedEd25519ServerVerifier,
};
pub use nat::{
    build_stun_binding_request, build_stun_binding_response, classify_nat,
    discover_local_candidates, discover_nat_and_candidates, parse_stun_binding_response,
    probe_stun_server, CandidateBundle, CandidateKind, NatDiagnosticReport, NatDiscoveryConfig,
    NatType, NetworkCandidate, PortMappingKind, PortMappingLease, DEFAULT_STUN_SERVERS,
};
pub use punch::{
    build_nat_failure_recommendation, punch_to_peer, HolePunchConfig, PunchPacket, PunchPacketKind,
    PunchSuccess, PUNCH_PACKET_LEN,
};
pub use transport::{
    QuicGuestEndpoint, QuicHostEndpoint, VerifiedPeerConnection, FORGE_P2P_ALPN, MAX_IDLE_TIMEOUT,
    NAT_KEEPALIVE_INTERVAL,
};
