use std::net::SocketAddr;
use std::str::FromStr;
use std::time::Duration;

use iroh::endpoint::{presets, Connection, QuicTransportConfig};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayUrl, TransportAddr};
use serde::{Deserialize, Serialize};

use crate::error::NetError;
use crate::identity::{endpoint_id_from_public_key, PeerAllowList, PeerId, PeerIdentity};
use crate::relay::{build_relay_mode, IrohRelaySettings};

/// Application-Layer Protocol Negotiation identifier for Forge & Fable P2P QUIC sessions.
pub const FORGE_P2P_ALPN: &[u8] = b"forge-fable-p2p/1";

/// 12-second QUIC PING keepalive keeps consumer NAT UDP conntrack tables alive during slow RP turns.
pub const NAT_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(12);

/// Idle connection timeout when a peer silently drops off the network.
pub const MAX_IDLE_TIMEOUT: Duration = Duration::from_secs(45);

/// Default bounded wait for `endpoint.online()` when connecting to the self-hosted relay.
pub const DEFAULT_ONLINE_TIMEOUT: Duration = Duration::from_secs(6);

/// Options controlling how a Host or Guest `iroh::Endpoint` binds and connects to the relay.
#[derive(Debug, Clone)]
pub struct EndpointBindOptions {
    /// Custom self-hosted relay configuration (`RelayMode::Custom` or `RelayMode::Disabled`).
    pub relay: IrohRelaySettings,
    /// Optional timeout to wait for `endpoint.online().await` (relay + QAD discovery) after bind.
    /// Ignored when `relay` is disabled.
    pub wait_online_timeout: Option<Duration>,
}

impl Default for EndpointBindOptions {
    fn default() -> Self {
        Self {
            relay: IrohRelaySettings::default(),
            wait_online_timeout: Some(DEFAULT_ONLINE_TIMEOUT),
        }
    }
}

impl EndpointBindOptions {
    /// Offline / loopback-only endpoint configuration (`RelayMode::Disabled`, zero network calls).
    pub fn offline_local() -> Self {
        Self {
            relay: IrohRelaySettings::disabled(),
            wait_online_timeout: None,
        }
    }

    /// Custom relay configuration with the default `endpoint.online()` wait timeout.
    pub fn with_relay(relay: IrohRelaySettings) -> Self {
        let wait = if relay.relay_url.is_some() {
            Some(DEFAULT_ONLINE_TIMEOUT)
        } else {
            None
        };
        Self {
            relay,
            wait_online_timeout: wait,
        }
    }
}

/// Snapshot of the currently active path(s) on an established `iroh` QUIC connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionPathSummary {
    pub selected_is_direct: bool,
    pub selected_is_relay: bool,
    pub selected_addr: Option<String>,
    pub has_direct_path: bool,
    pub has_relay_path: bool,
    pub rtt_ms: Option<u32>,
}

/// Inspects an established `iroh::endpoint::Connection` to see whether it is currently
/// routed directly over P2P UDP or through the self-hosted `iroh-relay`.
pub fn inspect_connection_path(connection: &Connection) -> ConnectionPathSummary {
    let paths = connection.paths();
    let mut selected_is_direct = false;
    let mut selected_is_relay = false;
    let mut selected_addr = None;
    let mut has_direct_path = false;
    let mut has_relay_path = false;
    let mut rtt_ms = None;

    for path in paths.iter() {
        if path.is_ip() {
            has_direct_path = true;
        }
        if path.is_relay() {
            has_relay_path = true;
        }
        if path.is_selected() {
            selected_is_direct = path.is_ip();
            selected_is_relay = path.is_relay();
            selected_addr = Some(path.remote_addr().to_string());
            rtt_ms = Some(path.rtt().as_millis().min(u32::MAX as u128) as u32);
        }
    }

    ConnectionPathSummary {
        selected_is_direct,
        selected_is_relay,
        selected_addr,
        has_direct_path,
        has_relay_path,
        rtt_ms,
    }
}

/// Verified QUIC connection carrying the remote peer's cryptographically authenticated Ed25519 identity.
#[derive(Debug)]
pub struct VerifiedPeerConnection {
    pub peer_id: PeerId,
    pub public_key: [u8; 32],
    pub endpoint_id: EndpointId,
    pub connection: Connection,
}

/// Host-side `iroh` P2P QUIC endpoint configured with `presets::Minimal` and
/// `RelayMode::Custom` (self-hosted `ffrelay.rustedkeyboard.com`) plus dynamic `PeerAllowList`.
pub struct QuicHostEndpoint {
    identity: PeerIdentity,
    endpoint: Endpoint,
    allow_list: PeerAllowList,
}

impl QuicHostEndpoint {
    /// Binds a new Host `iroh::Endpoint` using `presets::Minimal` + custom self-hosted relay.
    pub async fn bind(
        identity: PeerIdentity,
        options: EndpointBindOptions,
    ) -> Result<Self, NetError> {
        let endpoint = bind_iroh_endpoint(&identity, &options, true).await?;
        Ok(Self {
            identity,
            endpoint,
            allow_list: PeerAllowList::new(),
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn endpoint_id(&self) -> EndpointId {
        self.endpoint.id()
    }

    /// Returns the Host's current `EndpointAddr` (EndpointId + local/QAD IP addrs + home relay URL).
    pub fn endpoint_addr(&self) -> EndpointAddr {
        self.endpoint.addr()
    }

    /// Returns the primary bound local UDP socket address (preferring IPv4 for LAN/direct UI display).
    pub fn local_addr(&self) -> SocketAddr {
        pick_primary_bound_socket(&self.endpoint)
    }

    /// Returns all relay URLs currently attached to this endpoint's address.
    pub fn active_relay_urls(&self) -> Vec<String> {
        self.endpoint
            .addr()
            .relay_urls()
            .map(|u| u.to_string())
            .collect()
    }

    pub fn identity(&self) -> &PeerIdentity {
        &self.identity
    }

    pub fn allow_list(&self) -> &PeerAllowList {
        &self.allow_list
    }

    /// Authorizes a Guest's Ed25519 public key (learned via Room Code, Offline QR, or LAN)
    /// so their incoming `iroh` QUIC connection will be accepted.
    pub fn authorize_guest(&self, guest_public_key: [u8; 32]) -> PeerId {
        self.allow_list.allow(guest_public_key)
    }

    /// Accepts the next incoming `iroh` QUIC connection, verifies the Guest's Ed25519 key
    /// against `PeerAllowList`, and rejects unauthorized peers immediately.
    pub async fn accept(&self) -> Result<Option<VerifiedPeerConnection>, NetError> {
        let Some(incoming) = self.endpoint.accept().await else {
            return Ok(None);
        };
        let connection = incoming
            .await
            .map_err(|e| NetError::Quic(format!("incoming iroh QUIC handshake failed: {e}")))?;

        let endpoint_id = connection.remote_id();
        let public_key = *endpoint_id.as_bytes();
        let Some(peer_id) = self.allow_list.contains_key(&public_key) else {
            let unauthorized_id = PeerId::from_public_key(&public_key);
            connection.close(403u32.into(), b"peer_unauthorized");
            return Err(NetError::PeerUnauthorized {
                peer_id: unauthorized_id.to_string(),
            });
        };

        Ok(Some(VerifiedPeerConnection {
            peer_id,
            public_key,
            endpoint_id,
            connection,
        }))
    }

    /// Gracefully closes the Host `iroh::Endpoint` and all active connections.
    pub async fn close(&self) {
        self.endpoint.close().await;
    }

    /// Triggers endpoint shutdown in the background when called from synchronous contexts.
    pub fn close_now(&self) {
        let ep = self.endpoint.clone();
        tokio::spawn(async move {
            ep.close().await;
        });
    }
}

/// Guest-side `iroh` P2P QUIC endpoint configured with `presets::Minimal` and
/// `RelayMode::Custom` (self-hosted `ffrelay.rustedkeyboard.com`).
pub struct QuicGuestEndpoint {
    identity: PeerIdentity,
    endpoint: Endpoint,
}

impl QuicGuestEndpoint {
    /// Binds a new Guest `iroh::Endpoint` using `presets::Minimal` + custom self-hosted relay.
    pub async fn bind(
        identity: PeerIdentity,
        options: EndpointBindOptions,
    ) -> Result<Self, NetError> {
        let endpoint = bind_iroh_endpoint(&identity, &options, false).await?;
        Ok(Self { identity, endpoint })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn endpoint_id(&self) -> EndpointId {
        self.endpoint.id()
    }

    pub fn endpoint_addr(&self) -> EndpointAddr {
        self.endpoint.addr()
    }

    pub fn local_addr(&self) -> SocketAddr {
        pick_primary_bound_socket(&self.endpoint)
    }

    pub fn active_relay_urls(&self) -> Vec<String> {
        self.endpoint
            .addr()
            .relay_urls()
            .map(|u| u.to_string())
            .collect()
    }

    pub fn identity(&self) -> &PeerIdentity {
        &self.identity
    }

    /// Connects to a Host using its full `iroh::EndpointAddr` (Ed25519 `EndpointId` +
    /// direct IP candidates + self-hosted `RelayUrl`). `iroh` verifies the Host's Ed25519
    /// identity during TLS 1.3 handshake, relays immediately if direct UDP is blocked,
    /// and automatically upgrades to a direct P2P UDP path when reachable.
    pub async fn connect_addr(
        &self,
        host_addr: EndpointAddr,
    ) -> Result<VerifiedPeerConnection, NetError> {
        let expected_id = host_addr.id;
        let connection = self
            .endpoint
            .connect(host_addr, FORGE_P2P_ALPN)
            .await
            .map_err(|e| NetError::Quic(format!("iroh QUIC connect failed: {e}")))?;

        let remote_id = connection.remote_id();
        if remote_id != expected_id {
            connection.close(401u32.into(), b"host_identity_mismatch");
            return Err(NetError::Tls(
                "connected Host EndpointId did not match expected Ed25519 public key".into(),
            ));
        }

        let public_key = *remote_id.as_bytes();
        Ok(VerifiedPeerConnection {
            peer_id: PeerId::from_public_key(&public_key),
            public_key,
            endpoint_id: remote_id,
            connection,
        })
    }

    /// Connects directly to a Host identified by socket address, 32-byte Ed25519 public key,
    /// and optional self-hosted relay URL fallback.
    pub async fn connect_pinned(
        &self,
        host_socket: SocketAddr,
        expected_host_public_key: [u8; 32],
        relay_url: Option<&str>,
    ) -> Result<VerifiedPeerConnection, NetError> {
        let host_id = endpoint_id_from_public_key(&expected_host_public_key)?;
        let mut addrs = vec![TransportAddr::Ip(host_socket)];
        if let Some(raw_relay) = relay_url.map(str::trim).filter(|s| !s.is_empty()) {
            let url = RelayUrl::from_str(raw_relay)
                .map_err(|e| NetError::Relay(format!("invalid relay URL '{raw_relay}': {e}")))?;
            addrs.push(TransportAddr::Relay(url));
        }
        let endpoint_addr = EndpointAddr::from_parts(host_id, addrs);
        self.connect_addr(endpoint_addr).await
    }

    /// Gracefully closes the Guest `iroh::Endpoint`.
    pub async fn close(&self) {
        self.endpoint.close().await;
    }

    /// Triggers endpoint shutdown in the background when called from synchronous contexts.
    pub fn close_now(&self) {
        let ep = self.endpoint.clone();
        tokio::spawn(async move {
            ep.close().await;
        });
    }
}

fn build_quic_transport_config() -> Result<QuicTransportConfig, NetError> {
    let idle = MAX_IDLE_TIMEOUT
        .try_into()
        .map_err(|e| NetError::Quic(format!("invalid idle timeout: {e}")))?;
    Ok(QuicTransportConfig::builder()
        .keep_alive_interval(NAT_KEEPALIVE_INTERVAL)
        .max_idle_timeout(Some(idle))
        .max_concurrent_bidi_streams(8u32.into())
        .max_concurrent_uni_streams(16u32.into())
        .build())
}

async fn bind_iroh_endpoint(
    identity: &PeerIdentity,
    options: &EndpointBindOptions,
    accept_incoming: bool,
) -> Result<Endpoint, NetError> {
    let relay_mode = build_relay_mode(&options.relay)?;
    let transport_config = build_quic_transport_config()?;

    // Use presets::Minimal so Forge & Fable NEVER contacts n0's public relays or n0 DNS/Pkarr.
    // All relay and QAD traffic flows strictly through our configured self-hosted RelayMap.
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(identity.to_iroh_secret_key())
        .relay_mode(relay_mode)
        .transport_config(transport_config);

    if accept_incoming {
        builder = builder.alpns(vec![FORGE_P2P_ALPN.to_vec()]);
    }

    let endpoint = builder
        .bind()
        .await
        .map_err(|e| NetError::Quic(format!("failed to bind iroh endpoint: {e}")))?;

    if options.relay.relay_url.is_some() {
        if let Some(online_timeout) = options.wait_online_timeout {
            // Bounded wait so offline/LAN play degrades gracefully if relay is unreachable.
            let _ = tokio::time::timeout(online_timeout, endpoint.online()).await;
        }
    }

    Ok(endpoint)
}

fn pick_primary_bound_socket(endpoint: &Endpoint) -> SocketAddr {
    let sockets = endpoint.bound_sockets();
    if let Some(v4) = sockets.iter().copied().find(|s| s.is_ipv4()) {
        return v4;
    }
    sockets
        .into_iter()
        .next()
        .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn host_accepts_authorized_guest_and_rejects_unauthorized_peer_over_iroh() {
        let host_id = PeerIdentity::generate();
        let guest_id = PeerIdentity::generate();
        let intruder_id = PeerIdentity::generate();

        let host_ep = QuicHostEndpoint::bind(host_id.clone(), EndpointBindOptions::offline_local())
            .await
            .unwrap();
        let guest_ep =
            QuicGuestEndpoint::bind(guest_id.clone(), EndpointBindOptions::offline_local())
                .await
                .unwrap();
        let intruder_ep =
            QuicGuestEndpoint::bind(intruder_id.clone(), EndpointBindOptions::offline_local())
                .await
                .unwrap();

        let host_addr = EndpointAddr::from_parts(
            host_ep.endpoint_id(),
            [TransportAddr::Ip(SocketAddr::from((
                [127, 0, 0, 1],
                host_ep.local_addr().port(),
            )))],
        );

        // 1. Intruder is NOT in allow-list -> Host rejects immediately!
        let (accept_intruder, connect_intruder) =
            tokio::join!(host_ep.accept(), intruder_ep.connect_addr(host_addr.clone()));
        assert!(matches!(
            accept_intruder,
            Err(NetError::PeerUnauthorized { .. })
        ));
        let _ = connect_intruder;

        // 2. Authorized Guest connects cleanly with verified Ed25519 PeerId!
        host_ep.authorize_guest(guest_id.public_key_bytes());
        let (accept_guest, connect_guest) =
            tokio::join!(host_ep.accept(), guest_ep.connect_addr(host_addr));
        let host_conn = accept_guest.unwrap().unwrap();
        let guest_conn = connect_guest.unwrap();
        assert_eq!(host_conn.peer_id, *guest_id.peer_id());
        assert_eq!(guest_conn.peer_id, *host_id.peer_id());

        let summary = inspect_connection_path(&guest_conn.connection);
        assert!(summary.has_direct_path);

        guest_ep.close().await;
        intruder_ep.close().await;
        host_ep.close().await;
    }
}
