use std::net::SocketAddr;
use thiserror::Error;

use crate::nat::NatType;

/// Actionable diagnostic report returned when direct zero-relay NAT hole punching fails.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NatFailureReport {
    pub local_nat: NatType,
    pub remote_nat: NatType,
    pub candidates_tried: usize,
    pub probes_sent: usize,
    pub elapsed_ms: u64,
    pub recommendation: String,
}

#[derive(Debug, Error)]
pub enum NetError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("cryptographic identity error: {0}")]
    Identity(String),

    #[error("TLS / certificate error: {0}")]
    Tls(String),

    #[error("QUIC transport error: {0}")]
    Quic(String),

    #[error("STUN error: {0}")]
    Stun(String),

    #[error("port mapping error: {0}")]
    PortMapping(String),

    #[error("NAT hole punching failed ({report:?})")]
    HolePunchFailed { report: Box<NatFailureReport> },

    #[error("peer {peer_id} is not authorized in allow-list")]
    PeerUnauthorized { peer_id: String },

    #[error("invalid packet from {from}: {reason}")]
    InvalidPacket { from: SocketAddr, reason: String },

    #[error("operation timed out: {0}")]
    Timeout(String),

    #[error("channel closed: {0}")]
    ChannelClosed(String),

    #[error("invalid room code: {0}")]
    InvalidRoomCode(String),

    #[error("signaling encryption/decryption error: {0}")]
    Crypto(String),

    #[error("signaling error: {0}")]
    Signaling(String),

    #[error("Nostr relay error: {0}")]
    Nostr(String),

    #[error("LAN mDNS error: {0}")]
    Mdns(String),

    #[error("wire protocol error: {0}")]
    Protocol(String),

    #[error("wire frame size {actual} exceeds limit {limit}")]
    FrameTooLarge { actual: usize, limit: usize },

    #[error("serialization error: {0}")]
    Serialization(String),
}
