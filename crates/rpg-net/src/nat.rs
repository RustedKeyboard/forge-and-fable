use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::sync::Arc;
use std::time::Duration;

use igd_next::{PortMappingProtocol, SearchOptions};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use tokio::net::{lookup_host, UdpSocket};
use tokio::time::timeout;

use crate::demux_socket::{DemuxHandle, STUN_MAGIC_COOKIE};
use crate::error::NetError;
use crate::identity::PeerId;

/// Default public stateless STUN servers (echo external IP:port only; never relay game traffic).
pub const DEFAULT_STUN_SERVERS: &[&str] = &[
    "stun.l.google.com:19302",
    "stun.cloudflare.com:3478",
    "stun1.l.google.com:19302",
];

const STUN_BINDING_REQUEST: u16 = 0x0001;
const STUN_BINDING_SUCCESS_RESPONSE: u16 = 0x0101;
const STUN_ATTR_MAPPED_ADDRESS: u16 = 0x0001;
const STUN_ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;

const NAT_PMP_PORT: u16 = 5351;
const DEFAULT_PORT_MAPPING_LEASE_SECS: u32 = 1800; // 30 minutes

/// Reachability / NAT behavior classification exposed to the Multiplayer UI diagnostics badge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NatType {
    /// Public IP, or active UPnP IGD / NAT-PMP external port mapping.
    OpenOrPortMapped,
    /// Endpoint-Independent Mapping (Cone NAT): same external port across independent STUN servers.
    EndpointIndependentCone,
    /// Symmetric NAT with predictable sequential port allocation (`port2 - port1 == delta`).
    SymmetricSequential { delta: i32 },
    /// Strict Symmetric NAT / CGNAT allocating unpredictable ports per destination.
    SymmetricRandom,
    /// No STUN servers responded (offline or outbound UDP completely blocked).
    UdpBlockedOrOffline,
}

impl NatType {
    /// Returns true if this peer can accept direct connections even from a SymmetricRandom peer.
    pub fn can_accept_symmetric_peer(&self) -> bool {
        matches!(
            self,
            Self::OpenOrPortMapped | Self::EndpointIndependentCone
        )
    }

    pub fn is_symmetric(&self) -> bool {
        matches!(
            self,
            Self::SymmetricSequential { .. } | Self::SymmetricRandom
        )
    }
}

/// Transport path classification for a candidate address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateKind {
    LanV4,
    GlobalV6,
    PortMapped,
    PublicV4,
    StunReflexive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkCandidate {
    pub addr: SocketAddr,
    pub kind: CandidateKind,
}

/// Signed/encrypted candidate metadata exchanged during signaling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateBundle {
    pub peer_id: PeerId,
    pub public_key: [u8; 32],
    pub nat_type: NatType,
    pub has_global_ipv6: bool,
    pub candidates: Vec<NetworkCandidate>,
}

/// Protocol used to open an automatic router port mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortMappingKind {
    UpnpIgd,
    NatPmp,
}

/// Diagnostic summary returned by NAT discovery for UI badges and troubleshooting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NatDiagnosticReport {
    pub nat_type: NatType,
    pub local_port: u16,
    pub has_global_ipv6: bool,
    pub port_mapping: Option<PortMappingKind>,
    pub external_addr: Option<SocketAddr>,
    pub stun_observations: Vec<SocketAddr>,
    pub candidates: Vec<NetworkCandidate>,
}

/// Active router port mapping lease with best-effort cleanup on drop.
pub struct PortMappingLease {
    pub kind: PortMappingKind,
    pub external_addr: SocketAddr,
    pub local_port: u16,
    cleanup_handle: Option<tokio::task::JoinHandle<()>>,
    cancel_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl std::fmt::Debug for PortMappingLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PortMappingLease")
            .field("kind", &self.kind)
            .field("external_addr", &self.external_addr)
            .field("local_port", &self.local_port)
            .finish()
    }
}

impl Drop for PortMappingLease {
    fn drop(&mut self) {
        if let Some(tx) = self.cancel_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.cleanup_handle.take() {
            handle.abort();
        }
    }
}

/// Configuration for NAT discovery and port-mapping probes.
#[derive(Debug, Clone)]
pub struct NatDiscoveryConfig {
    pub enable_port_mapping: bool,
    pub stun_servers: Vec<String>,
    pub stun_timeout: Duration,
    pub port_mapping_timeout: Duration,
}

impl Default for NatDiscoveryConfig {
    fn default() -> Self {
        Self {
            enable_port_mapping: true,
            stun_servers: DEFAULT_STUN_SERVERS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            stun_timeout: Duration::from_millis(1200),
            port_mapping_timeout: Duration::from_millis(2500),
        }
    }
}

/// Discovers local LAN IPv4, public IPv4, and global unicast IPv6 candidates for `local_port`.
pub fn discover_local_candidates(local_port: u16) -> (Vec<NetworkCandidate>, bool) {
    let mut out = Vec::new();
    let mut has_global_ipv6 = false;

    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        return (out, false);
    };

    for iface in ifaces {
        if iface.is_loopback() {
            continue;
        }
        match iface.ip() {
            IpAddr::V4(v4) => {
                if v4.is_unspecified() || v4.is_link_local() || v4.is_multicast() {
                    continue;
                }
                let kind = if v4.is_private() || is_cgnat_ipv4(v4) {
                    CandidateKind::LanV4
                } else {
                    CandidateKind::PublicV4
                };
                push_unique_candidate(&mut out, SocketAddr::V4(SocketAddrV4::new(v4, local_port)), kind);
            }
            IpAddr::V6(v6) => {
                if is_global_unicast_ipv6(v6) {
                    has_global_ipv6 = true;
                    push_unique_candidate(
                        &mut out,
                        SocketAddr::V6(SocketAddrV6::new(v6, local_port, 0, 0)),
                        CandidateKind::GlobalV6,
                    );
                }
            }
        }
    }

    out.sort_by_key(|c| c.kind);
    (out, has_global_ipv6)
}

/// Runs the full zero-relay NAT discovery pipeline over `demux`:
/// 1. Local interface enumeration (LAN IPv4, Public IPv4, Global IPv6)
/// 2. Optional automatic router port mapping (UPnP IGD + NAT-PMP)
/// 3. Parallel RFC 5389 STUN queries to independent servers + NAT type classification
pub async fn discover_nat_and_candidates(
    demux: &DemuxHandle,
    config: &NatDiscoveryConfig,
) -> (NatDiagnosticReport, Option<PortMappingLease>) {
    let local_port = demux.local_addr().port();
    let (mut candidates, has_global_ipv6) = discover_local_candidates(local_port);

    // Pick a primary LAN IPv4 address for UPnP / NAT-PMP registration.
    let primary_lan_v4 = candidates.iter().find_map(|c| match c.addr {
        SocketAddr::V4(v4) if c.kind == CandidateKind::LanV4 => Some(*v4.ip()),
        _ => None,
    });

    // Attempt router port mapping (UPnP IGD first, NAT-PMP fallback) if enabled.
    let lease = if config.enable_port_mapping {
        if let Some(lan_ip) = primary_lan_v4 {
            try_automatic_port_mapping(lan_ip, local_port, config.port_mapping_timeout).await
        } else {
            None
        }
    } else {
        None
    };

    if let Some(ref active_lease) = lease {
        push_unique_candidate(&mut candidates, active_lease.external_addr, CandidateKind::PortMapped);
    }

    // Resolve and query STUN servers sequentially over the shared DemuxHandle so each observation
    // gets a distinct transaction ID and clean NAT classification.
    let mut stun_observations = Vec::new();
    for server in &config.stun_servers {
        if let Ok(resolved) = lookup_host(server.as_str()).await {
            let v4_target = resolved.into_iter().find(|a| a.is_ipv4());
            if let Some(target) = v4_target {
                if let Ok(mapped) = probe_stun_server(demux, target, config.stun_timeout).await {
                    stun_observations.push(mapped);
                    push_unique_candidate(&mut candidates, mapped, CandidateKind::StunReflexive);
                }
            }
        }
    }

    let local_public_v4 = candidates.iter().any(|c| c.kind == CandidateKind::PublicV4);
    let nat_type = classify_nat(
        lease.as_ref().map(|l| l.external_addr),
        local_public_v4,
        &stun_observations,
    );

    let external_addr = lease
        .as_ref()
        .map(|l| l.external_addr)
        .or_else(|| stun_observations.first().copied());

    candidates.sort_by_key(|c| c.kind);

    let report = NatDiagnosticReport {
        nat_type,
        local_port,
        has_global_ipv6,
        port_mapping: lease.as_ref().map(|l| l.kind),
        external_addr,
        stun_observations,
        candidates,
    };

    (report, lease)
}

/// Pure NAT classification function from port-mapping state and ≥0 STUN observations.
pub fn classify_nat(
    port_mapped_addr: Option<SocketAddr>,
    has_direct_public_v4: bool,
    stun_observations: &[SocketAddr],
) -> NatType {
    if port_mapped_addr.is_some() || has_direct_public_v4 {
        return NatType::OpenOrPortMapped;
    }

    match stun_observations {
        [] => NatType::UdpBlockedOrOffline,
        [_single] => NatType::EndpointIndependentCone,
        [first, second, rest @ ..] => {
            let all_same_port = stun_observations
                .iter()
                .all(|obs| obs.port() == first.port());
            if all_same_port {
                return NatType::EndpointIndependentCone;
            }

            let d1 = second.port() as i32 - first.port() as i32;
            if let Some(third) = rest.first() {
                let d2 = third.port() as i32 - second.port() as i32;
                if d1 != 0 && d1 == d2 && d1.abs() <= 64 {
                    return NatType::SymmetricSequential { delta: d1 };
                }
                if d1 != 0 && d2 != 0 && (d1 - d2).abs() <= 2 && d1.abs() <= 32 {
                    return NatType::SymmetricSequential { delta: d1 };
                }
                return NatType::SymmetricRandom;
            }

            if d1 != 0 && d1.abs() <= 32 {
                NatType::SymmetricSequential { delta: d1 }
            } else {
                NatType::SymmetricRandom
            }
        }
    }
}

/// Builds a 20-byte RFC 5389 STUN Binding Request with a random 12-byte transaction ID.
pub fn build_stun_binding_request(tx_id: [u8; 12]) -> [u8; 20] {
    let mut pkt = [0u8; 20];
    pkt[0..2].copy_from_slice(&STUN_BINDING_REQUEST.to_be_bytes());
    pkt[2..4].copy_from_slice(&0u16.to_be_bytes());
    pkt[4..8].copy_from_slice(&STUN_MAGIC_COOKIE);
    pkt[8..20].copy_from_slice(&tx_id);
    pkt
}

/// Parses an RFC 5389 STUN Binding Success Response (`XOR-MAPPED-ADDRESS` preferred,
/// falling back to `MAPPED-ADDRESS`) and validates the transaction ID.
pub fn parse_stun_binding_response(
    data: &[u8],
    expected_tx_id: &[u8; 12],
) -> Result<SocketAddr, NetError> {
    if data.len() < 20 {
        return Err(NetError::Stun("STUN response shorter than 20 bytes".into()));
    }
    let msg_type = u16::from_be_bytes([data[0], data[1]]);
    if msg_type != STUN_BINDING_SUCCESS_RESPONSE {
        return Err(NetError::Stun(format!(
            "unexpected STUN message type: 0x{msg_type:04x}"
        )));
    }
    if data[4..8] != STUN_MAGIC_COOKIE {
        return Err(NetError::Stun("invalid STUN magic cookie".into()));
    }
    if &data[8..20] != expected_tx_id {
        return Err(NetError::Stun("STUN transaction ID mismatch".into()));
    }

    let msg_len = u16::from_be_bytes([data[2], data[3]]) as usize;
    if data.len() < 20 + msg_len {
        return Err(NetError::Stun("truncated STUN attribute body".into()));
    }

    let attrs = &data[20..20 + msg_len];
    let mut offset = 0usize;
    let mut fallback_mapped: Option<SocketAddr> = None;

    while offset + 4 <= attrs.len() {
        let attr_type = u16::from_be_bytes([attrs[offset], attrs[offset + 1]]);
        let attr_len = u16::from_be_bytes([attrs[offset + 2], attrs[offset + 3]]) as usize;
        offset += 4;
        if offset + attr_len > attrs.len() {
            break;
        }
        let val = &attrs[offset..offset + attr_len];

        if attr_type == STUN_ATTR_XOR_MAPPED_ADDRESS {
            if let Some(addr) = decode_stun_address(val, true, expected_tx_id) {
                return Ok(addr);
            }
        } else if attr_type == STUN_ATTR_MAPPED_ADDRESS && fallback_mapped.is_none() {
            fallback_mapped = decode_stun_address(val, false, expected_tx_id);
        }

        // STUN attributes are padded to 4-byte boundaries.
        let padded = (attr_len + 3) & !3;
        offset = offset.saturating_add(padded);
    }

    fallback_mapped.ok_or_else(|| {
        NetError::Stun("STUN response contained neither XOR-MAPPED-ADDRESS nor MAPPED-ADDRESS".into())
    })
}

/// Encodes a minimal RFC 5389 STUN Binding Success Response containing `XOR-MAPPED-ADDRESS`
/// (used both for protocol verification and the in-process NAT simulator test harness).
pub fn build_stun_binding_response(tx_id: [u8; 12], mapped: SocketAddr) -> Vec<u8> {
    let mut attr_val = Vec::new();
    attr_val.push(0x00);
    let xport = mapped.port() ^ 0x2112;
    match mapped {
        SocketAddr::V4(v4) => {
            attr_val.push(0x01); // IPv4
            attr_val.extend_from_slice(&xport.to_be_bytes());
            let octets = v4.ip().octets();
            for i in 0..4 {
                attr_val.push(octets[i] ^ STUN_MAGIC_COOKIE[i]);
            }
        }
        SocketAddr::V6(v6) => {
            attr_val.push(0x02); // IPv6
            attr_val.extend_from_slice(&xport.to_be_bytes());
            let octets = v6.ip().octets();
            let mut mask = [0u8; 16];
            mask[..4].copy_from_slice(&STUN_MAGIC_COOKIE);
            mask[4..16].copy_from_slice(&tx_id);
            for i in 0..16 {
                attr_val.push(octets[i] ^ mask[i]);
            }
        }
    }

    let attr_total_len = 4 + attr_val.len();
    let mut pkt = Vec::with_capacity(20 + attr_total_len);
    pkt.extend_from_slice(&STUN_BINDING_SUCCESS_RESPONSE.to_be_bytes());
    pkt.extend_from_slice(&(attr_total_len as u16).to_be_bytes());
    pkt.extend_from_slice(&STUN_MAGIC_COOKIE);
    pkt.extend_from_slice(&tx_id);
    pkt.extend_from_slice(&STUN_ATTR_XOR_MAPPED_ADDRESS.to_be_bytes());
    pkt.extend_from_slice(&(attr_val.len() as u16).to_be_bytes());
    pkt.extend_from_slice(&attr_val);
    pkt
}

/// Queries a single STUN server over `demux` with 2 retries within `total_timeout`.
pub async fn probe_stun_server(
    demux: &DemuxHandle,
    server_addr: SocketAddr,
    total_timeout: Duration,
) -> Result<SocketAddr, NetError> {
    let mut tx_id = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut tx_id);
    let request = build_stun_binding_request(tx_id);

    demux.drain_stun().await;
    let deadline = tokio::time::Instant::now() + total_timeout;
    let per_try = (total_timeout / 3).max(Duration::from_millis(150));

    for attempt in 0..3 {
        if attempt > 0 && tokio::time::Instant::now() >= deadline {
            break;
        }
        demux.send_raw(&request, server_addr).await?;

        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let wait = remaining.min(per_try);
        let wait_until = tokio::time::Instant::now() + wait;

        while tokio::time::Instant::now() < wait_until {
            let step = wait_until.saturating_duration_since(tokio::time::Instant::now());
            match timeout(step, demux.recv_stun()).await {
                Ok(Some((_from, pkt))) => {
                    if let Ok(mapped) = parse_stun_binding_response(&pkt, &tx_id) {
                        return Ok(mapped);
                    }
                }
                Ok(None) => return Err(NetError::ChannelClosed("stun_rx closed".into())),
                Err(_) => break,
            }
        }
    }

    Err(NetError::Timeout(format!(
        "STUN server {server_addr} did not respond within {}ms",
        total_timeout.as_millis()
    )))
}

fn decode_stun_address(val: &[u8], xor: bool, tx_id: &[u8; 12]) -> Option<SocketAddr> {
    if val.len() < 8 {
        return None;
    }
    let family = val[1];
    let raw_port = u16::from_be_bytes([val[2], val[3]]);
    let port = if xor { raw_port ^ 0x2112 } else { raw_port };

    match family {
        0x01 if val.len() >= 8 => {
            let mut octets = [val[4], val[5], val[6], val[7]];
            if xor {
                for i in 0..4 {
                    octets[i] ^= STUN_MAGIC_COOKIE[i];
                }
            }
            Some(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::from(octets), port)))
        }
        0x02 if val.len() >= 20 => {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&val[4..20]);
            if xor {
                let mut mask = [0u8; 16];
                mask[..4].copy_from_slice(&STUN_MAGIC_COOKIE);
                mask[4..16].copy_from_slice(tx_id);
                for i in 0..16 {
                    octets[i] ^= mask[i];
                }
            }
            Some(SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::from(octets),
                port,
                0,
                0,
            )))
        }
        _ => None,
    }
}

async fn try_automatic_port_mapping(
    lan_ip: Ipv4Addr,
    local_port: u16,
    probe_timeout: Duration,
) -> Option<PortMappingLease> {
    // Try UPnP IGD first; if unavailable, try NAT-PMP on common default gateway (.1).
    if let Ok(lease) = try_upnp_igd_map(lan_ip, local_port, probe_timeout).await {
        return Some(lease);
    }

    let octets = lan_ip.octets();
    let guessed_gw = Ipv4Addr::new(octets[0], octets[1], octets[2], 1);
    if let Ok(lease) = try_natpmp_map(guessed_gw, local_port, probe_timeout).await {
        return Some(lease);
    }

    None
}

async fn try_upnp_igd_map(
    lan_ip: Ipv4Addr,
    local_port: u16,
    probe_timeout: Duration,
) -> Result<PortMappingLease, NetError> {
    let options = SearchOptions {
        timeout: Some(probe_timeout),
        ..Default::default()
    };

    let gateway = timeout(probe_timeout, igd_next::aio::tokio::search_gateway(options))
        .await
        .map_err(|_| NetError::Timeout("UPnP IGD search timed out".into()))?
        .map_err(|e| NetError::PortMapping(format!("UPnP IGD gateway not found: {e}")))?;

    let ext_ip = timeout(probe_timeout, gateway.get_external_ip())
        .await
        .map_err(|_| NetError::Timeout("UPnP get_external_ip timed out".into()))?
        .map_err(|e| NetError::PortMapping(format!("UPnP get_external_ip failed: {e}")))?;

    let local_sock = SocketAddr::V4(SocketAddrV4::new(lan_ip, local_port));
    let mapped_port = match gateway
        .add_port(
            PortMappingProtocol::UDP,
            local_port,
            local_sock,
            DEFAULT_PORT_MAPPING_LEASE_SECS,
            "Forge & Fable P2P",
        )
        .await
    {
        Ok(()) => local_port,
        Err(_) => gateway
            .add_any_port(
                PortMappingProtocol::UDP,
                local_sock,
                DEFAULT_PORT_MAPPING_LEASE_SECS,
                "Forge & Fable P2P",
            )
            .await
            .map_err(|e| NetError::PortMapping(format!("UPnP add_any_port failed: {e}")))?,
    };

    let external_addr = SocketAddr::new(ext_ip, mapped_port);
    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel();
    let gw = Arc::new(gateway);
    let gw_task = Arc::clone(&gw);

    let cleanup_handle = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(
            (DEFAULT_PORT_MAPPING_LEASE_SECS / 2).max(60) as u64,
        ));
        interval.tick().await; // consume immediate tick
        loop {
            tokio::select! {
                _ = &mut cancel_rx => {
                    let _ = gw_task.remove_port(PortMappingProtocol::UDP, mapped_port).await;
                    break;
                }
                _ = interval.tick() => {
                    let _ = gw_task.add_port(
                        PortMappingProtocol::UDP,
                        mapped_port,
                        local_sock,
                        DEFAULT_PORT_MAPPING_LEASE_SECS,
                        "Forge & Fable P2P",
                    ).await;
                }
            }
        }
    });

    Ok(PortMappingLease {
        kind: PortMappingKind::UpnpIgd,
        external_addr,
        local_port,
        cleanup_handle: Some(cleanup_handle),
        cancel_tx: Some(cancel_tx),
    })
}

/// Pure-Rust RFC 6886 NAT-PMP UDP mapping request against `gateway_ip:5351`.
async fn try_natpmp_map(
    gateway_ip: Ipv4Addr,
    local_port: u16,
    probe_timeout: Duration,
) -> Result<PortMappingLease, NetError> {
    let gw_addr = SocketAddr::V4(SocketAddrV4::new(gateway_ip, NAT_PMP_PORT));
    let sock = UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))).await?;
    sock.connect(gw_addr).await?;

    // 1. Request external IPv4 address (version=0, opcode=0)
    sock.send(&[0u8, 0u8]).await?;
    let mut buf = [0u8; 32];
    let n = timeout(probe_timeout, sock.recv(&mut buf))
        .await
        .map_err(|_| NetError::Timeout("NAT-PMP external IP query timed out".into()))??;
    if n < 12 || buf[0] != 0 || buf[1] != 128 || u16::from_be_bytes([buf[2], buf[3]]) != 0 {
        return Err(NetError::PortMapping("NAT-PMP external IP rejected".into()));
    }
    let ext_ip = Ipv4Addr::new(buf[8], buf[9], buf[10], buf[11]);

    // 2. Request UDP port mapping (version=0, opcode=1)
    let mut req = [0u8; 12];
    req[0] = 0;
    req[1] = 1; // UDP
    req[4..6].copy_from_slice(&local_port.to_be_bytes());
    req[6..8].copy_from_slice(&local_port.to_be_bytes());
    req[8..12].copy_from_slice(&DEFAULT_PORT_MAPPING_LEASE_SECS.to_be_bytes());

    sock.send(&req).await?;
    let n = timeout(probe_timeout, sock.recv(&mut buf))
        .await
        .map_err(|_| NetError::Timeout("NAT-PMP UDP mapping timed out".into()))??;
    if n < 16 || buf[0] != 0 || buf[1] != 129 || u16::from_be_bytes([buf[2], buf[3]]) != 0 {
        return Err(NetError::PortMapping("NAT-PMP UDP mapping rejected".into()));
    }
    let ext_port = u16::from_be_bytes([buf[10], buf[11]]);
    let external_addr = SocketAddr::V4(SocketAddrV4::new(ext_ip, ext_port));

    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel();
    let cleanup_handle = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(
            (DEFAULT_PORT_MAPPING_LEASE_SECS / 2).max(60) as u64,
        ));
        interval.tick().await;
        loop {
            tokio::select! {
                _ = &mut cancel_rx => {
                    // RFC 6886 unmap: lifetime = 0
                    let mut unmap = req;
                    unmap[8..12].copy_from_slice(&0u32.to_be_bytes());
                    let _ = sock.send(&unmap).await;
                    break;
                }
                _ = interval.tick() => {
                    let _ = sock.send(&req).await;
                }
            }
        }
    });

    Ok(PortMappingLease {
        kind: PortMappingKind::NatPmp,
        external_addr,
        local_port,
        cleanup_handle: Some(cleanup_handle),
        cancel_tx: Some(cancel_tx),
    })
}

fn push_unique_candidate(
    list: &mut Vec<NetworkCandidate>,
    addr: SocketAddr,
    kind: CandidateKind,
) {
    if let Some(existing) = list.iter_mut().find(|c| c.addr == addr) {
        if kind < existing.kind {
            existing.kind = kind;
        }
    } else {
        list.push(NetworkCandidate { addr, kind });
    }
}

fn is_cgnat_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

fn is_global_unicast_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    let seg0 = ip.segments()[0];
    // Reject link-local (fe80::/10) and unique-local (fc00::/7)
    (seg0 & 0xffc0) != 0xfe80 && (seg0 & 0xfe00) != 0xfc00
}
