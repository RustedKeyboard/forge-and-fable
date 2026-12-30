use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::str::FromStr;

use iroh::{EndpointAddr, RelayUrl, TransportAddr};
use serde::{Deserialize, Serialize};

use crate::error::NetError;
use crate::identity::{endpoint_id_from_public_key, PeerId, PeerIdentity};

/// Reachability / NAT behavior classification exposed to the Multiplayer UI diagnostics badge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NatType {
    /// Public IP directly on host interface (or open mapped address).
    OpenOrPortMapped,
    /// Reflexive public UDP address discovered via QUIC Address Discovery (QAD); direct P2P ready.
    EndpointIndependentCone,
    /// Symmetric NAT with predictable sequential port allocation.
    SymmetricSequential { delta: i32 },
    /// Strict Symmetric NAT / CGNAT (connected via self-hosted relay; P2P upgrades when reachable).
    SymmetricRandom,
    /// Relay and public UDP unreachable (offline / LAN-only mode).
    UdpBlockedOrOffline,
}

impl NatType {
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

/// Signed/encrypted peer addressing metadata exchanged during signaling (Room Code / Offline QR).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateBundle {
    pub peer_id: PeerId,
    pub public_key: [u8; 32],
    pub nat_type: NatType,
    pub has_global_ipv6: bool,
    pub candidates: Vec<NetworkCandidate>,
    /// Self-hosted `iroh-relay` home URL (e.g., `https://ffrelay.rustedkeyboard.com/`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
}

impl CandidateBundle {
    /// Builds a signaling [`CandidateBundle`] from an active `iroh::EndpointAddr` and report.
    pub fn from_endpoint_addr(
        identity: &PeerIdentity,
        endpoint_addr: &EndpointAddr,
        report: &NatDiagnosticReport,
    ) -> Self {
        let relay_url = endpoint_addr
            .relay_urls()
            .next()
            .map(|u| u.to_string())
            .or_else(|| report.relay_url.clone());

        Self {
            peer_id: identity.peer_id().clone(),
            public_key: identity.public_key_bytes(),
            nat_type: report.nat_type.clone(),
            has_global_ipv6: report.has_global_ipv6,
            candidates: report.candidates.clone(),
            relay_url,
        }
    }

    /// Converts this signaling bundle into an `iroh::EndpointAddr` usable with `presets::Minimal`
    /// (carrying the peer's Ed25519 `EndpointId`, direct IP socket candidates, and home `RelayUrl`).
    pub fn to_iroh_endpoint_addr(&self) -> Result<EndpointAddr, NetError> {
        let endpoint_id = endpoint_id_from_public_key(&self.public_key)?;
        let mut addrs = Vec::with_capacity(self.candidates.len() + 1);
        if let Some(ref raw_relay) = self.relay_url {
            let trimmed = raw_relay.trim();
            if !trimmed.is_empty() {
                let url = RelayUrl::from_str(trimmed).map_err(|e| {
                    NetError::Relay(format!(
                        "invalid relay URL '{trimmed}' in CandidateBundle: {e}"
                    ))
                })?;
                addrs.push(TransportAddr::Relay(url));
            }
        }
        for cand in &self.candidates {
            addrs.push(TransportAddr::Ip(cand.addr));
        }
        Ok(EndpointAddr::from_parts(endpoint_id, addrs))
    }
}

/// Protocol used to open an automatic router port mapping (retained for UI DTO compatibility).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortMappingKind {
    UpnpIgd,
    NatPmp,
}

/// Diagnostic summary returned by `iroh` relay + QAD reachability checks for UI badges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NatDiagnosticReport {
    pub nat_type: NatType,
    pub local_port: u16,
    pub has_global_ipv6: bool,
    pub port_mapping: Option<PortMappingKind>,
    pub external_addr: Option<SocketAddr>,
    /// Public reflexive UDP observations discovered via `iroh` QAD (`7842/udp`).
    pub stun_observations: Vec<SocketAddr>,
    pub candidates: Vec<NetworkCandidate>,
    /// Home `iroh-relay` URL currently attached to this endpoint, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
    /// True when the endpoint successfully reached its configured self-hosted `iroh-relay`.
    #[serde(default)]
    pub relay_connected: bool,
}

/// Builds a [`NatDiagnosticReport`] directly from an `iroh::Endpoint`'s live [`EndpointAddr`]
/// (combining bound LAN/IPv6 addresses, QAD-discovered public reflexive UDP addresses, and
/// home relay connectivity — with zero manual STUN or UPnP probing needed).
pub fn build_iroh_diagnostic_report(
    endpoint_addr: &EndpointAddr,
    local_port: u16,
) -> NatDiagnosticReport {
    let local_ips = collect_local_interface_ips();
    let mut candidates = Vec::new();
    let mut qad_observations = Vec::new();
    let mut has_global_ipv6 = false;
    let mut has_local_public_ip = false;
    let mut external_addr: Option<SocketAddr> = None;

    for &sock_addr in endpoint_addr.ip_addrs() {
        if sock_addr.ip().is_loopback() {
            // Preserve loopback addresses when no non-loopback addresses exist (offline tests).
            push_unique_candidate(&mut candidates, sock_addr, CandidateKind::LanV4);
            continue;
        }
        match sock_addr.ip() {
            IpAddr::V4(v4) => {
                if v4.is_unspecified() || v4.is_link_local() || v4.is_multicast() {
                    continue;
                }
                if v4.is_private() || is_cgnat_ipv4(v4) {
                    push_unique_candidate(&mut candidates, sock_addr, CandidateKind::LanV4);
                } else if local_ips.contains(&IpAddr::V4(v4)) {
                    has_local_public_ip = true;
                    external_addr.get_or_insert(sock_addr);
                    push_unique_candidate(&mut candidates, sock_addr, CandidateKind::PublicV4);
                } else {
                    // Public IPv4 not present on local interfaces => reflexively discovered via QAD!
                    if !qad_observations.contains(&sock_addr) {
                        qad_observations.push(sock_addr);
                    }
                    external_addr.get_or_insert(sock_addr);
                    push_unique_candidate(&mut candidates, sock_addr, CandidateKind::StunReflexive);
                }
            }
            IpAddr::V6(v6) => {
                if !is_global_unicast_ipv6(v6) {
                    continue;
                }
                has_global_ipv6 = true;
                if local_ips.contains(&IpAddr::V6(v6)) {
                    has_local_public_ip = true;
                    external_addr.get_or_insert(sock_addr);
                    push_unique_candidate(&mut candidates, sock_addr, CandidateKind::GlobalV6);
                } else {
                    if !qad_observations.contains(&sock_addr) {
                        qad_observations.push(sock_addr);
                    }
                    external_addr.get_or_insert(sock_addr);
                    push_unique_candidate(&mut candidates, sock_addr, CandidateKind::StunReflexive);
                }
            }
        }
    }

    // If we have any real non-loopback candidate, drop stray loopback addresses from advertised candidates.
    if candidates.iter().any(|c| !c.addr.ip().is_loopback()) {
        candidates.retain(|c| !c.addr.ip().is_loopback());
    }

    let relay_url = endpoint_addr.relay_urls().next().map(|u| u.to_string());
    let relay_connected = relay_url.is_some();

    let nat_type = if has_local_public_ip {
        NatType::OpenOrPortMapped
    } else if !qad_observations.is_empty() {
        NatType::EndpointIndependentCone
    } else if relay_connected {
        NatType::SymmetricRandom
    } else if candidates.iter().any(|c| c.addr.ip().is_loopback()) {
        NatType::OpenOrPortMapped
    } else {
        NatType::UdpBlockedOrOffline
    };

    NatDiagnosticReport {
        nat_type,
        local_port,
        has_global_ipv6,
        port_mapping: None,
        external_addr,
        stun_observations: qad_observations,
        candidates,
        relay_url,
        relay_connected,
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
                push_unique_candidate(
                    &mut out,
                    SocketAddr::V4(SocketAddrV4::new(v4, local_port)),
                    kind,
                );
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

    (out, has_global_ipv6)
}

/// Returns true if `ip` is a globally routable public address (neither loopback, private,
/// link-local, CGNAT, multicast, nor unspecified).
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !v4.is_private()
                && !v4.is_loopback()
                && !v4.is_link_local()
                && !v4.is_multicast()
                && !v4.is_unspecified()
                && !v4.is_broadcast()
                && !is_cgnat_ipv4(v4)
        }
        IpAddr::V6(v6) => is_global_unicast_ipv6(v6),
    }
}

fn collect_local_interface_ips() -> HashSet<IpAddr> {
    if_addrs::get_if_addrs()
        .map(|list| list.into_iter().map(|i| i.ip()).collect())
        .unwrap_or_default()
}

fn push_unique_candidate(out: &mut Vec<NetworkCandidate>, addr: SocketAddr, kind: CandidateKind) {
    if let Some(existing) = out.iter_mut().find(|c| c.addr == addr) {
        if kind < existing.kind {
            existing.kind = kind;
        }
        return;
    }
    out.push(NetworkCandidate { addr, kind });
}

fn is_cgnat_ipv4(v4: Ipv4Addr) -> bool {
    let octets = v4.octets();
    octets[0] == 100 && (64..=127).contains(&octets[1])
}

fn is_global_unicast_ipv6(v6: Ipv6Addr) -> bool {
    if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
        return false;
    }
    let seg0 = v6.segments()[0];
    // Exclude link-local fe80::/10 and unique-local fc00::/7
    (seg0 & 0xffc0) != 0xfe80 && (seg0 & 0xfe00) != 0xfc00
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::DEFAULT_RELAY_URL;

    #[test]
    fn candidate_bundle_roundtrips_to_iroh_endpoint_addr() {
        let id = PeerIdentity::generate();
        let pub_addr: SocketAddr = "198.51.100.42:49152".parse().unwrap();
        let lan_addr: SocketAddr = "192.168.1.25:49152".parse().unwrap();
        let relay = RelayUrl::from_str(DEFAULT_RELAY_URL).unwrap();

        let ep_addr = EndpointAddr::from_parts(
            id.to_iroh_endpoint_id(),
            [
                TransportAddr::Relay(relay.clone()),
                TransportAddr::Ip(lan_addr),
                TransportAddr::Ip(pub_addr),
            ],
        );

        let report = build_iroh_diagnostic_report(&ep_addr, 49152);
        assert!(report.relay_connected);
        assert_eq!(report.relay_url.as_deref(), Some(DEFAULT_RELAY_URL));
        assert_eq!(report.external_addr, Some(pub_addr));
        assert_eq!(report.stun_observations, vec![pub_addr]);
        assert_eq!(report.nat_type, NatType::EndpointIndependentCone);

        let bundle = CandidateBundle::from_endpoint_addr(&id, &ep_addr, &report);
        let reconstructed = bundle.to_iroh_endpoint_addr().unwrap();
        assert_eq!(reconstructed.id, id.to_iroh_endpoint_id());
        let relays: Vec<String> = reconstructed.relay_urls().map(|u| u.to_string()).collect();
        assert_eq!(relays, vec![DEFAULT_RELAY_URL.to_string()]);
        let ips: Vec<SocketAddr> = reconstructed.ip_addrs().copied().collect();
        assert!(ips.contains(&lan_addr));
        assert!(ips.contains(&pub_addr));
    }
}
