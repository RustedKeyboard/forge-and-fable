use std::net::SocketAddr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum NetError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("cryptographic identity error: {0}")]
    Identity(String),

    #[error("TLS / authentication error: {0}")]
    Tls(String),

    #[error("QUIC / iroh transport error: {0}")]
    Quic(String),

    #[error("iroh relay configuration error: {0}")]
    Relay(String),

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
