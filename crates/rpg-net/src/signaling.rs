use std::io::{Read, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use rand::rngs::OsRng;
use rand::RngCore;
use rpg_core::Difficulty;
use serde::{Deserialize, Serialize};

use crate::error::NetError;
use crate::identity::PeerId;
use crate::nat::CandidateBundle;
use crate::room_code::RoomKeys;

/// Signaling envelope protocol version.
pub const SIGNALING_PROTOCOL_VERSION: u16 = 1;

/// Prefix for offline compressed Host Offer tokens (`FF1-OFFER:<deflate+base64url>`).
pub const OFFLINE_OFFER_PREFIX: &str = "FF1-OFFER:";

/// Prefix for offline compressed Guest Answer tokens (`FF1-ANS:<deflate+base64url>`).
pub const OFFLINE_ANSWER_PREFIX: &str = "FF1-ANS:";

/// Hard upper bound on decompressed offline token payload to protect against deflate bombs.
pub const MAX_OFFLINE_TOKEN_DECOMPRESSED_BYTES: usize = 16 * 1024;

/// Default lifetime of a Host signaling offer (15 minutes).
pub const DEFAULT_OFFER_TTL_SECS: u64 = 15 * 60;

/// Public lobby metadata carried inside an encrypted Host Offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostMetadata {
    pub campaign_title: String,
    pub host_display_name: String,
    pub difficulty: Difficulty,
    pub party_count: u8,
    pub max_party_size: u8,
}

/// Host signaling offer carrying the Host's Ed25519 identity, NAT classification,
/// address candidates, and lobby metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostOffer {
    pub protocol_version: u16,
    /// Random 8-byte session correlation nonce used for authenticated `FFP1` hole punching.
    pub offer_id: [u8; 8],
    pub created_at_epoch_s: u64,
    pub expires_at_epoch_s: u64,
    pub host_bundle: CandidateBundle,
    pub metadata: HostMetadata,
    /// Populated only for offline `FF1-OFFER` tokens where no Room Code is shared out-of-band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline_punch_mac_key: Option<[u8; 32]>,
}

impl HostOffer {
    /// Builds a fresh `HostOffer` for Room Code / Nostr signaling (MAC key derived from `RoomKeys`).
    pub fn new_for_room_code(host_bundle: CandidateBundle, metadata: HostMetadata) -> Self {
        let now = now_epoch_secs();
        let mut offer_id = [0u8; 8];
        OsRng.fill_bytes(&mut offer_id);
        Self {
            protocol_version: SIGNALING_PROTOCOL_VERSION,
            offer_id,
            created_at_epoch_s: now,
            expires_at_epoch_s: now.saturating_add(DEFAULT_OFFER_TTL_SECS),
            host_bundle,
            metadata,
            offline_punch_mac_key: None,
        }
    }

    /// Builds a fresh `HostOffer` for offline copy-paste / QR exchange (`FF1-OFFER:...`),
    /// embedding a fresh random 256-bit `FFP1` hole-punch MAC key inside the token.
    pub fn new_for_offline(host_bundle: CandidateBundle, metadata: HostMetadata) -> Self {
        let mut offer = Self::new_for_room_code(host_bundle, metadata);
        let mut mac_key = [0u8; 32];
        OsRng.fill_bytes(&mut mac_key);
        offer.offline_punch_mac_key = Some(mac_key);
        offer
    }

    /// Returns true if the offer has passed its expiration timestamp.
    pub fn is_expired(&self, now_epoch_s: u64) -> bool {
        now_epoch_s > self.expires_at_epoch_s
    }

    /// Resolves the 32-byte `FFP1` hole-punch MAC key from either the embedded offline key
    /// or the Room Code's derived `RoomKeys`.
    pub fn resolve_punch_mac_key(&self, room_keys: Option<&RoomKeys>) -> Result<[u8; 32], NetError> {
        if let Some(key) = self.offline_punch_mac_key {
            return Ok(key);
        }
        if let Some(keys) = room_keys {
            return Ok(keys.punch_mac_key);
        }
        Err(NetError::Signaling(
            "HostOffer has no offline punch key and no RoomKeys were supplied".into(),
        ))
    }

    /// Validates protocol version and cryptographic consistency between `peer_id` and `public_key`.
    pub fn validate(&self) -> Result<(), NetError> {
        if self.protocol_version != SIGNALING_PROTOCOL_VERSION {
            return Err(NetError::Signaling(format!(
                "unsupported HostOffer protocol version {} (expected {})",
                self.protocol_version, SIGNALING_PROTOCOL_VERSION
            )));
        }
        let derived = PeerId::from_public_key(&self.host_bundle.public_key);
        if derived != self.host_bundle.peer_id {
            return Err(NetError::Signaling(
                "HostOffer peer_id does not match host public_key".into(),
            ));
        }
        if self.metadata.campaign_title.trim().is_empty() {
            return Err(NetError::Signaling(
                "HostOffer campaign_title cannot be empty".into(),
            ));
        }
        if self.metadata.max_party_size == 0 {
            return Err(NetError::Signaling(
                "HostOffer max_party_size must be at least 1".into(),
            ));
        }
        Ok(())
    }
}

/// Lightweight encrypted wakeup signal sent by a Guest joining a Nostr room so an already-open
/// Host immediately re-broadcasts its `HostOffer` on ephemeral relays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestHello {
    pub protocol_version: u16,
    pub guest_peer_id: PeerId,
    pub created_at_epoch_s: u64,
}

impl GuestHello {
    pub fn new(guest_peer_id: PeerId) -> Self {
        Self {
            protocol_version: SIGNALING_PROTOCOL_VERSION,
            guest_peer_id,
            created_at_epoch_s: now_epoch_secs(),
        }
    }
}

/// Guest signaling answer carrying the Guest's Ed25519 identity and address candidates
/// so the Host can allow-list the Guest and execute simultaneous UDP hole punching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestAnswer {
    pub protocol_version: u16,
    pub offer_id: [u8; 8],
    pub created_at_epoch_s: u64,
    pub guest_display_name: String,
    pub guest_bundle: CandidateBundle,
}

impl GuestAnswer {
    pub fn new(
        offer_id: [u8; 8],
        guest_display_name: impl Into<String>,
        guest_bundle: CandidateBundle,
    ) -> Self {
        Self {
            protocol_version: SIGNALING_PROTOCOL_VERSION,
            offer_id,
            created_at_epoch_s: now_epoch_secs(),
            guest_display_name: guest_display_name.into(),
            guest_bundle,
        }
    }

    pub fn validate(&self) -> Result<(), NetError> {
        if self.protocol_version != SIGNALING_PROTOCOL_VERSION {
            return Err(NetError::Signaling(format!(
                "unsupported GuestAnswer protocol version {} (expected {})",
                self.protocol_version, SIGNALING_PROTOCOL_VERSION
            )));
        }
        let derived = PeerId::from_public_key(&self.guest_bundle.public_key);
        if derived != self.guest_bundle.peer_id {
            return Err(NetError::Signaling(
                "GuestAnswer peer_id does not match guest public_key".into(),
            ));
        }
        if self.guest_display_name.trim().is_empty() {
            return Err(NetError::Signaling(
                "GuestAnswer guest_display_name cannot be empty".into(),
            ));
        }
        Ok(())
    }
}

/// Union of signaling messages encrypted inside Nostr ephemeral event contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SignalingEnvelope {
    HostOffer(HostOffer),
    GuestHello(GuestHello),
    GuestAnswer(GuestAnswer),
}

/// Encodes a `HostOffer` into a compact, QR/copy-paste-friendly `FF1-OFFER:...` token.
pub fn encode_offline_offer(offer: &HostOffer) -> Result<String, NetError> {
    offer.validate()?;
    encode_deflate_token(OFFLINE_OFFER_PREFIX, offer)
}

/// Decodes and validates an offline `FF1-OFFER:...` token.
pub fn decode_offline_offer(token: &str) -> Result<HostOffer, NetError> {
    let offer: HostOffer = decode_deflate_token(OFFLINE_OFFER_PREFIX, token)?;
    offer.validate()?;
    Ok(offer)
}

/// Encodes a `GuestAnswer` into a compact, QR/copy-paste-friendly `FF1-ANS:...` token.
pub fn encode_offline_answer(answer: &GuestAnswer) -> Result<String, NetError> {
    answer.validate()?;
    encode_deflate_token(OFFLINE_ANSWER_PREFIX, answer)
}

/// Decodes and validates an offline `FF1-ANS:...` token.
pub fn decode_offline_answer(token: &str) -> Result<GuestAnswer, NetError> {
    let answer: GuestAnswer = decode_deflate_token(OFFLINE_ANSWER_PREFIX, token)?;
    answer.validate()?;
    Ok(answer)
}

fn encode_deflate_token<T: Serialize>(prefix: &str, value: &T) -> Result<String, NetError> {
    let json = serde_json::to_vec(value)
        .map_err(|e| NetError::Serialization(format!("failed to serialize token: {e}")))?;

    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(&json)
        .map_err(|e| NetError::Signaling(format!("deflate write failed: {e}")))?;
    let compressed = encoder
        .finish()
        .map_err(|e| NetError::Signaling(format!("deflate finish failed: {e}")))?;

    Ok(format!("{prefix}{}", URL_SAFE_NO_PAD.encode(compressed)))
}

fn decode_deflate_token<T: for<'de> Deserialize<'de>>(
    expected_prefix: &str,
    token: &str,
) -> Result<T, NetError> {
    // Strip embedded spaces/line-breaks introduced by chat clients or wrapped copy-paste.
    let compact: String = token.chars().filter(|c| !c.is_whitespace()).collect();
    let encoded = compact.strip_prefix(expected_prefix).ok_or_else(|| {
        NetError::Signaling(format!(
            "token missing expected prefix '{expected_prefix}'"
        ))
    })?;

    let compressed = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|e| NetError::Signaling(format!("invalid base64 in offline token: {e}")))?;

    let decoder = DeflateDecoder::new(&compressed[..]);
    let mut limited = decoder.take((MAX_OFFLINE_TOKEN_DECOMPRESSED_BYTES + 1) as u64);
    let mut json = Vec::new();
    limited
        .read_to_end(&mut json)
        .map_err(|e| NetError::Signaling(format!("failed to decompress offline token: {e}")))?;

    if json.len() > MAX_OFFLINE_TOKEN_DECOMPRESSED_BYTES {
        return Err(NetError::FrameTooLarge {
            actual: json.len(),
            limit: MAX_OFFLINE_TOKEN_DECOMPRESSED_BYTES,
        });
    }

    serde_json::from_slice(&json)
        .map_err(|e| NetError::Serialization(format!("invalid offline token JSON: {e}")))
}

pub(crate) fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::PeerIdentity;
    use crate::nat::{CandidateKind, NatType, NetworkCandidate};
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    fn sample_bundle(id: &PeerIdentity, port: u16) -> CandidateBundle {
        CandidateBundle {
            peer_id: id.peer_id().clone(),
            public_key: id.public_key_bytes(),
            nat_type: NatType::EndpointIndependentCone,
            has_global_ipv6: false,
            candidates: vec![
                NetworkCandidate {
                    addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)), port),
                    kind: CandidateKind::LanV4,
                },
                NetworkCandidate {
                    addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 42)), port),
                    kind: CandidateKind::StunReflexive,
                },
            ],
        }
    }

    #[test]
    fn offline_offer_and_answer_tokens_compress_roundtrip_and_validate() {
        let host_id = PeerIdentity::generate();
        let guest_id = PeerIdentity::generate();

        let offer = HostOffer::new_for_offline(
            sample_bundle(&host_id, 49152),
            HostMetadata {
                campaign_title: "Crypt of Embers".into(),
                host_display_name: "Alden".into(),
                difficulty: Difficulty::Adventurer,
                party_count: 1,
                max_party_size: 4,
            },
        );
        let offer_token = encode_offline_offer(&offer).unwrap();
        assert!(offer_token.starts_with(OFFLINE_OFFER_PREFIX));
        // Compact enough for a small QR code!
        assert!(offer_token.len() < 700, "offer token too large: {}", offer_token.len());

        // Resilient to pasted line breaks / whitespace.
        let wrapped = format!("  {}\n  {} ", &offer_token[..24], &offer_token[24..]);
        let decoded_offer = decode_offline_offer(&wrapped).unwrap();
        assert_eq!(decoded_offer, offer);
        assert!(decoded_offer.resolve_punch_mac_key(None).is_ok());

        // Reject wrong prefix.
        assert!(decode_offline_answer(&offer_token).is_err());

        let answer = GuestAnswer::new(
            offer.offer_id,
            "Lyra",
            sample_bundle(&guest_id, 51000),
        );
        let ans_token = encode_offline_answer(&answer).unwrap();
        assert!(ans_token.starts_with(OFFLINE_ANSWER_PREFIX));
        let decoded_ans = decode_offline_answer(&ans_token).unwrap();
        assert_eq!(decoded_ans, answer);

        // Tampered PeerId vs public_key mismatch must fail validation.
        let mut forged = answer.clone();
        forged.guest_bundle.peer_id = host_id.peer_id().clone();
        assert!(encode_offline_answer(&forged).is_err());
    }
}
