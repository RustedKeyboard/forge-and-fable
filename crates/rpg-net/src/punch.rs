use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use rand::Rng;
use serde::{Deserialize, Serialize};
use tokio::time::{interval, timeout};

use crate::demux_socket::{DemuxHandle, PUNCH_MAGIC_PREFIX};
use crate::error::{NatFailureReport, NetError};
use crate::identity::PeerId;
use crate::nat::{CandidateBundle, CandidateKind, NatType};

/// Fixed wire size of an authenticated `FFP1` hole-punch datagram:
/// 5B prefix (`0x02 "FFP1"`) + 1B kind + 8B session_nonce + 16B sender_id_utf8 + 16B blake3_mac = 46 bytes.
pub const PUNCH_PACKET_LEN: usize = 46;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PunchPacketKind {
    Probe = 0x01,
    Ack = 0x02,
    AckConfirm = 0x03,
}

impl PunchPacketKind {
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x01 => Some(Self::Probe),
            0x02 => Some(Self::Ack),
            0x03 => Some(Self::AckConfirm),
            _ => None,
        }
    }
}

/// Decoded, MAC-verified `FFP1` hole-punch packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PunchPacket {
    pub kind: PunchPacketKind,
    pub session_nonce: [u8; 8],
    pub sender_peer_id: String,
}

impl PunchPacket {
    /// Serializes and authenticates a punch packet using `blake3::keyed_hash`.
    pub fn encode(&self, mac_key: &[u8; 32]) -> Result<[u8; PUNCH_PACKET_LEN], NetError> {
        let sender_bytes = self.sender_peer_id.as_bytes();
        if sender_bytes.len() != 16 {
            return Err(NetError::Identity(format!(
                "PeerId must be 16 ASCII chars for FFP1 header, got {}",
                sender_bytes.len()
            )));
        }

        let mut buf = [0u8; PUNCH_PACKET_LEN];
        buf[0..5].copy_from_slice(&PUNCH_MAGIC_PREFIX);
        buf[5] = self.kind as u8;
        buf[6..14].copy_from_slice(&self.session_nonce);
        buf[14..30].copy_from_slice(sender_bytes);

        let mac = blake3::keyed_hash(mac_key, &buf[0..30]);
        buf[30..46].copy_from_slice(&mac.as_bytes()[..16]);
        Ok(buf)
    }

    /// Parses and cryptographically verifies an incoming `FFP1` datagram.
    pub fn decode_and_verify(data: &[u8], mac_key: &[u8; 32]) -> Option<Self> {
        if data.len() != PUNCH_PACKET_LEN {
            return None;
        }
        if data[0..5] != PUNCH_MAGIC_PREFIX {
            return None;
        }
        let kind = PunchPacketKind::from_u8(data[5])?;

        let expected_mac = blake3::keyed_hash(mac_key, &data[0..30]);
        if !constant_time_eq_16(&expected_mac.as_bytes()[..16], &data[30..46]) {
            return None;
        }

        let mut session_nonce = [0u8; 8];
        session_nonce.copy_from_slice(&data[6..14]);
        let sender_peer_id = std::str::from_utf8(&data[14..30]).ok()?.to_string();

        Some(Self {
            kind,
            session_nonce,
            sender_peer_id,
        })
    }
}

/// Tuning parameters for layered zero-relay UDP hole punching.
#[derive(Debug, Clone)]
pub struct HolePunchConfig {
    pub timeout: Duration,
    pub probe_interval: Duration,
    pub enable_birthday_fallback: bool,
    pub birthday_probe_count: usize,
}

impl Default for HolePunchConfig {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(6),
            probe_interval: Duration::from_millis(150),
            enable_birthday_fallback: true,
            birthday_probe_count: 64,
        }
    }
}

/// Successful bidirectional UDP pinhole establishment result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PunchSuccess {
    pub remote_addr: SocketAddr,
    pub path_kind: CandidateKind,
    pub elapsed_ms: u64,
    pub probes_sent: usize,
}

/// Executes layered, simultaneous authenticated UDP hole punching over `demux`:
/// - Phase 1 (immediate): LAN IPv4 -> Global IPv6 -> PortMapped (UPnP/NAT-PMP) -> PublicV4
/// - Phase 2: STUN reflexive candidates + dynamic observed-source ACK (handles Cone <-> Symmetric)
/// - Phase 3: Sequential port-prediction window (for `SymmetricSequential`) and bounded
///   birthday-paradox port probing (for asymmetric `Cone <-> SymmetricRandom`).
pub async fn punch_to_peer(
    demux: &DemuxHandle,
    local_peer_id: &PeerId,
    local_nat: &NatType,
    remote_bundle: &CandidateBundle,
    session_nonce: [u8; 8],
    mac_key: &[u8; 32],
    config: &HolePunchConfig,
) -> Result<PunchSuccess, NetError> {
    let started = Instant::now();
    demux.drain_punch().await;

    let local_is_v4 = demux.local_addr().is_ipv4();
    let mut base_targets: Vec<(SocketAddr, CandidateKind)> = remote_bundle
        .candidates
        .iter()
        .filter(|c| c.addr.is_ipv4() == local_is_v4)
        .map(|c| (c.addr, c.kind))
        .collect();
    base_targets.sort_by_key(|(_, kind)| *kind);

    // Phase 3 extra targets: sequential port prediction for SymmetricSequential peers.
    let mut predicted_targets: Vec<SocketAddr> = Vec::new();
    if let NatType::SymmetricSequential { delta } = remote_bundle.nat_type {
        for (addr, kind) in &base_targets {
            if *kind == CandidateKind::StunReflexive {
                for step in [1i32, 2, 3, 4, 5, 6, 7, 8, -1, -2, -3, -4] {
                    let cand_port = addr.port() as i32 + delta.saturating_mul(step);
                    if (1024..=65_535).contains(&cand_port) {
                        let mut predicted = *addr;
                        predicted.set_port(cand_port as u16);
                        predicted_targets.push(predicted);
                    }
                }
            }
        }
    }

    // Optional bounded birthday-paradox probes if one peer is Cone and the other is SymmetricRandom.
    let mut birthday_targets: Vec<SocketAddr> = Vec::new();
    if config.enable_birthday_fallback
        && matches!(remote_bundle.nat_type, NatType::SymmetricRandom)
        && local_nat.can_accept_symmetric_peer()
    {
        if let Some((stun_addr, _)) = base_targets
            .iter()
            .find(|(_, kind)| *kind == CandidateKind::StunReflexive)
        {
            let mut rng = rand::thread_rng();
            let mut used = HashSet::new();
            for _ in 0..config.birthday_probe_count {
                let p = rng.gen_range(10_000u16..=60_000u16);
                if used.insert(p) {
                    let mut addr = *stun_addr;
                    addr.set_port(p);
                    birthday_targets.push(addr);
                }
            }
        }
    }

    let probe_bytes = PunchPacket {
        kind: PunchPacketKind::Probe,
        session_nonce,
        sender_peer_id: local_peer_id.as_str().to_string(),
    }
    .encode(mac_key)?;

    let ack_bytes = PunchPacket {
        kind: PunchPacketKind::Ack,
        session_nonce,
        sender_peer_id: local_peer_id.as_str().to_string(),
    }
    .encode(mac_key)?;

    let confirm_bytes = PunchPacket {
        kind: PunchPacketKind::AckConfirm,
        session_nonce,
        sender_peer_id: local_peer_id.as_str().to_string(),
    }
    .encode(mac_key)?;

    let mut observed_peer_addrs: Vec<SocketAddr> = Vec::new();
    let mut probes_sent = 0usize;
    let mut tick_count = 0usize;
    let mut birthday_sent = false;
    let mut ticker = interval(config.probe_interval);

    let deadline = tokio::time::Instant::now() + config.timeout;

    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(now);

        tokio::select! {
            _ = ticker.tick() => {
                // Always probe direct base targets (LAN, IPv6, UPnP, STUN).
                for (target, _) in &base_targets {
                    if demux.send_raw(&probe_bytes, *target).await.is_ok() {
                        probes_sent += 1;
                    }
                }
                // Re-send ACKs to any dynamically observed peer source addresses.
                for observed in &observed_peer_addrs {
                    if demux.send_raw(&ack_bytes, *observed).await.is_ok() {
                        probes_sent += 1;
                    }
                }
                // Starting at tick 1 (~150ms), include sequential predicted ports.
                if tick_count >= 1 {
                    for target in &predicted_targets {
                        if demux.send_raw(&probe_bytes, *target).await.is_ok() {
                            probes_sent += 1;
                        }
                    }
                }
                // Around ~1.5s, fire the bounded birthday-paradox burst once if configured.
                if !birthday_sent && started.elapsed() >= Duration::from_millis(1200) && !birthday_targets.is_empty() {
                    birthday_sent = true;
                    for target in &birthday_targets {
                        if demux.send_raw(&probe_bytes, *target).await.is_ok() {
                            probes_sent += 1;
                        }
                    }
                }
                tick_count += 1;
            }
            recv_res = timeout(remaining, demux.recv_punch()) => {
                let Ok(Some((from, raw))) = recv_res else {
                    break;
                };
                let Some(pkt) = PunchPacket::decode_and_verify(&raw, mac_key) else {
                    continue;
                };
                if pkt.session_nonce != session_nonce || pkt.sender_peer_id != remote_bundle.peer_id.as_str() {
                    continue;
                }

                let path_kind = base_targets
                    .iter()
                    .find(|(addr, _)| *addr == from)
                    .map(|(_, kind)| *kind)
                    .unwrap_or(CandidateKind::StunReflexive);

                match pkt.kind {
                    PunchPacketKind::Probe => {
                        if !observed_peer_addrs.contains(&from) {
                            observed_peer_addrs.push(from);
                        }
                        // Immediately ACK the actual observed SocketAddr (critical when remote is Symmetric NAT).
                        let _ = demux.send_raw(&ack_bytes, from).await;
                        probes_sent += 1;
                    }
                    PunchPacketKind::Ack => {
                        // Bidirectional path verified! Send redundant AckConfirms so peer finishes too.
                        let _ = demux.send_raw(&confirm_bytes, from).await;
                        tokio::time::sleep(Duration::from_millis(15)).await;
                        let _ = demux.send_raw(&confirm_bytes, from).await;
                        probes_sent += 2;

                        return Ok(PunchSuccess {
                            remote_addr: from,
                            path_kind,
                            elapsed_ms: started.elapsed().as_millis() as u64,
                            probes_sent,
                        });
                    }
                    PunchPacketKind::AckConfirm => {
                        return Ok(PunchSuccess {
                            remote_addr: from,
                            path_kind,
                            elapsed_ms: started.elapsed().as_millis() as u64,
                            probes_sent,
                        });
                    }
                }
            }
        }
    }

    let report = NatFailureReport {
        local_nat: local_nat.clone(),
        remote_nat: remote_bundle.nat_type.clone(),
        candidates_tried: base_targets.len() + predicted_targets.len() + birthday_targets.len(),
        probes_sent,
        elapsed_ms: started.elapsed().as_millis() as u64,
        recommendation: build_nat_failure_recommendation(local_nat, &remote_bundle.nat_type),
    };

    Err(NetError::HolePunchFailed {
        report: Box::new(report),
    })
}

pub fn build_nat_failure_recommendation(local: &NatType, remote: &NatType) -> String {
    if matches!(local, NatType::UdpBlockedOrOffline) || matches!(remote, NatType::UdpBlockedOrOffline) {
        return "Outbound UDP appears blocked by a firewall or offline network. Switch to home Wi-Fi or allow UDP traffic for Forge & Fable.".into();
    }
    if local.is_symmetric() && remote.is_symmetric() {
        return "Both peers are behind strict Symmetric NAT / cellular CGNAT. Direct zero-relay UDP hole punching is blocked by both routers. Have a party member on home Wi-Fi (with UPnP or IPv6 enabled) host the table instead.".into();
    }
    "Direct UDP hole punching timed out. Ensure UPnP/NAT-PMP is enabled on the Host's router, or try connecting over IPv6 / the same Wi-Fi LAN.".into()
}

fn constant_time_eq_16(a: &[u8], b: &[u8]) -> bool {
    if a.len() != 16 || b.len() != 16 {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..16 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}
