use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use quinn::{
    AsyncUdpSocket, ClientConfig, Connection, Endpoint, EndpointConfig, ServerConfig,
    TransportConfig,
};
use rustls::pki_types::CertificateDer;

use crate::demux_socket::{DemuxHandle, DemuxUdpSocket};
use crate::error::NetError;
use crate::identity::{
    extract_ed25519_public_key, ring_crypto_provider, PeerAllowList, PeerId, PeerIdentity,
    PinnedEd25519ClientVerifier, PinnedEd25519ServerVerifier,
};

/// Application-Layer Protocol Negotiation identifier for Forge & Fable P2P QUIC sessions.
pub const FORGE_P2P_ALPN: &[u8] = b"forge-fable-p2p/1";

/// 12-second QUIC PING keepalive keeps consumer NAT UDP conntrack tables alive during slow RP turns.
pub const NAT_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(12);

/// Idle connection timeout when a peer silently drops off the network.
pub const MAX_IDLE_TIMEOUT: Duration = Duration::from_secs(45);

/// Verified incoming QUIC connection on the Host, carrying the Guest's cryptographically authenticated `PeerId`.
#[derive(Debug)]
pub struct VerifiedPeerConnection {
    pub peer_id: PeerId,
    pub public_key: [u8; 32],
    pub connection: Connection,
}

/// Host-side direct QUIC server running over a single `DemuxUdpSocket` so STUN probes,
/// hole-punching for newly joining Guests, and active QUIC sessions share one NAT-mapped UDP port.
pub struct QuicHostEndpoint {
    identity: PeerIdentity,
    endpoint: Endpoint,
    demux_socket: Arc<DemuxUdpSocket>,
    demux_handle: DemuxHandle,
    allow_list: PeerAllowList,
}

impl QuicHostEndpoint {
    /// Binds a new Host QUIC endpoint on `bind_addr` (e.g., `0.0.0.0:0`).
    pub async fn bind(bind_addr: SocketAddr, identity: PeerIdentity) -> Result<Self, NetError> {
        let (demux_socket, demux_handle) = DemuxUdpSocket::bind(bind_addr).await?;
        let allow_list = PeerAllowList::new();
        let server_config = build_host_server_config(&identity, allow_list.clone())?;

        let abstract_socket: Arc<dyn AsyncUdpSocket> = demux_socket.clone();
        let endpoint = Endpoint::new_with_abstract_socket(
            EndpointConfig::default(),
            Some(server_config),
            abstract_socket,
            Arc::new(quinn::TokioRuntime),
        )
        .map_err(|e| NetError::Quic(format!("failed to create QUIC host endpoint: {e}")))?;

        Ok(Self {
            identity,
            endpoint,
            demux_socket,
            demux_handle,
            allow_list,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.demux_handle.local_addr()
    }

    pub fn identity(&self) -> &PeerIdentity {
        &self.identity
    }

    pub fn demux_handle(&self) -> DemuxHandle {
        self.demux_handle.clone()
    }

    pub fn allow_list(&self) -> &PeerAllowList {
        &self.allow_list
    }

    /// Authorizes a Guest's Ed25519 public key (learned from the encrypted signaling handshake)
    /// so their QUIC TLS 1.3 handshake will be accepted.
    pub fn authorize_guest(&self, guest_public_key: [u8; 32]) -> PeerId {
        self.allow_list.allow(guest_public_key)
    }

    /// Accepts the next incoming QUIC connection and extracts its verified Ed25519 `PeerId`.
    pub async fn accept(&self) -> Result<Option<VerifiedPeerConnection>, NetError> {
        let Some(incoming) = self.endpoint.accept().await else {
            return Ok(None);
        };
        let connection = incoming
            .await
            .map_err(|e| NetError::Quic(format!("incoming QUIC handshake failed: {e}")))?;

        let (peer_id, public_key) = extract_verified_peer_from_connection(&connection)?;
        Ok(Some(VerifiedPeerConnection {
            peer_id,
            public_key,
            connection,
        }))
    }

    /// Gracefully closes the QUIC endpoint and stops the underlying demux socket reader.
    pub fn close(&self, reason: &[u8]) {
        self.endpoint.close(0u32.into(), reason);
        self.demux_socket.shutdown();
    }
}

/// Guest-side direct QUIC client running over a single `DemuxUdpSocket` so STUN probes,
/// UDP hole punching, and the outgoing QUIC connection reuse the exact same NAT pinhole.
pub struct QuicGuestEndpoint {
    identity: PeerIdentity,
    endpoint: Endpoint,
    demux_socket: Arc<DemuxUdpSocket>,
    demux_handle: DemuxHandle,
}

impl QuicGuestEndpoint {
    /// Binds a new Guest QUIC endpoint on `bind_addr` (e.g., `0.0.0.0:0`).
    pub async fn bind(bind_addr: SocketAddr, identity: PeerIdentity) -> Result<Self, NetError> {
        let (demux_socket, demux_handle) = DemuxUdpSocket::bind(bind_addr).await?;

        let abstract_socket: Arc<dyn AsyncUdpSocket> = demux_socket.clone();
        let endpoint = Endpoint::new_with_abstract_socket(
            EndpointConfig::default(),
            None,
            abstract_socket,
            Arc::new(quinn::TokioRuntime),
        )
        .map_err(|e| NetError::Quic(format!("failed to create QUIC guest endpoint: {e}")))?;

        Ok(Self {
            identity,
            endpoint,
            demux_socket,
            demux_handle,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.demux_handle.local_addr()
    }

    pub fn identity(&self) -> &PeerIdentity {
        &self.identity
    }

    pub fn demux_handle(&self) -> DemuxHandle {
        self.demux_handle.clone()
    }

    /// Connects directly to `host_addr` over the freshly punched UDP pinhole, verifying that
    /// the Host proves possession of `expected_host_public_key` during TLS 1.3 handshake.
    pub async fn connect_pinned(
        &self,
        host_addr: SocketAddr,
        expected_host_public_key: [u8; 32],
    ) -> Result<VerifiedPeerConnection, NetError> {
        let client_config = build_guest_client_config(&self.identity, expected_host_public_key)?;
        let expected_host_id = PeerId::from_public_key(&expected_host_public_key);
        let sni = format!("{expected_host_id}.forge.local");

        let connecting = self
            .endpoint
            .connect_with(client_config, host_addr, &sni)
            .map_err(|e| NetError::Quic(format!("QUIC connect_with failed: {e}")))?;

        let connection = connecting
            .await
            .map_err(|e| NetError::Quic(format!("QUIC TLS 1.3 handshake failed: {e}")))?;

        let (peer_id, public_key) = extract_verified_peer_from_connection(&connection)?;
        Ok(VerifiedPeerConnection {
            peer_id,
            public_key,
            connection,
        })
    }

    pub fn close(&self, reason: &[u8]) {
        self.endpoint.close(0u32.into(), reason);
        self.demux_socket.shutdown();
    }
}

fn build_transport_config() -> Result<Arc<TransportConfig>, NetError> {
    let mut transport = TransportConfig::default();
    transport.keep_alive_interval(Some(NAT_KEEPALIVE_INTERVAL));
    let idle = MAX_IDLE_TIMEOUT
        .try_into()
        .map_err(|e| NetError::Quic(format!("invalid idle timeout: {e}")))?;
    transport.max_idle_timeout(Some(idle));
    transport.max_concurrent_bidi_streams(8u32.into());
    transport.max_concurrent_uni_streams(16u32.into());
    Ok(Arc::new(transport))
}

fn build_host_server_config(
    identity: &PeerIdentity,
    allow_list: PeerAllowList,
) -> Result<ServerConfig, NetError> {
    let (cert, key) = identity.build_tls_cert_and_key()?;
    let provider = Arc::new(ring_crypto_provider());
    let client_verifier = Arc::new(PinnedEd25519ClientVerifier::new(allow_list));

    let mut tls_config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| NetError::Tls(format!("failed to select TLS 1.3: {e}")))?
        .with_client_cert_verifier(client_verifier)
        .with_single_cert(vec![cert], key)
        .map_err(|e| NetError::Tls(format!("failed to set host TLS cert: {e}")))?;

    tls_config.alpn_protocols = vec![FORGE_P2P_ALPN.to_vec()];

    let quic_crypto = QuicServerConfig::try_from(tls_config)
        .map_err(|e| NetError::Tls(format!("failed to build QUIC server crypto: {e}")))?;

    let mut server_config = ServerConfig::with_crypto(Arc::new(quic_crypto));
    server_config.transport_config(build_transport_config()?);
    Ok(server_config)
}

fn build_guest_client_config(
    identity: &PeerIdentity,
    expected_host_public_key: [u8; 32],
) -> Result<ClientConfig, NetError> {
    let (cert, key) = identity.build_tls_cert_and_key()?;
    let provider = Arc::new(ring_crypto_provider());
    let server_verifier = Arc::new(PinnedEd25519ServerVerifier::new(expected_host_public_key));

    let mut tls_config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| NetError::Tls(format!("failed to select TLS 1.3: {e}")))?
        .dangerous()
        .with_custom_certificate_verifier(server_verifier)
        .with_client_auth_cert(vec![cert], key)
        .map_err(|e| NetError::Tls(format!("failed to set guest client auth cert: {e}")))?;

    tls_config.alpn_protocols = vec![FORGE_P2P_ALPN.to_vec()];

    let quic_crypto = QuicClientConfig::try_from(tls_config)
        .map_err(|e| NetError::Tls(format!("failed to build QUIC client crypto: {e}")))?;

    let mut client_config = ClientConfig::new(Arc::new(quic_crypto));
    client_config.transport_config(build_transport_config()?);
    Ok(client_config)
}

fn extract_verified_peer_from_connection(
    connection: &Connection,
) -> Result<(PeerId, [u8; 32]), NetError> {
    let any_id = connection.peer_identity().ok_or_else(|| {
        NetError::Tls("peer did not present a TLS client/server certificate".into())
    })?;
    let certs = any_id
        .downcast::<Vec<CertificateDer<'static>>>()
        .map_err(|_| NetError::Tls("unexpected peer_identity type from rustls".into()))?;
    let leaf = certs
        .first()
        .ok_or_else(|| NetError::Tls("peer presented empty certificate chain".into()))?;
    let pubkey = extract_ed25519_public_key(leaf)
        .map_err(|e| NetError::Tls(format!("failed to extract peer Ed25519 key: {e}")))?;
    Ok((PeerId::from_public_key(&pubkey), pubkey))
}
