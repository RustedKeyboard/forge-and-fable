use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, RwLock};

use ed25519_dalek::{SigningKey, VerifyingKey};
use iroh::{EndpointId, SecretKey};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};

use crate::error::NetError;

/// Crockford Base32 alphabet (unambiguous uppercase characters, no I/L/O/U).
const CROCKFORD_B32: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Deterministic human-friendly peer identifier derived from a 32-byte Ed25519 public key.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PeerId(String);

impl PeerId {
    /// Computes the canonical 16-char Base32 PeerId from an Ed25519 public key.
    pub fn from_public_key(public_key: &[u8; 32]) -> Self {
        let digest = blake3::hash(public_key);
        let bytes = &digest.as_bytes()[..10]; // 80 bits -> 16 Base32 chars
        Self(encode_crockford_base32(bytes))
    }

    /// Computes the canonical PeerId from an `iroh::EndpointId`.
    pub fn from_endpoint_id(endpoint_id: &EndpointId) -> Self {
        Self::from_public_key(endpoint_id.as_bytes())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PeerId({})", self.0)
    }
}

impl fmt::Display for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Converts a raw 32-byte Ed25519 public key into a validated `iroh::EndpointId`.
pub fn endpoint_id_from_public_key(public_key: &[u8; 32]) -> Result<EndpointId, NetError> {
    EndpointId::from_bytes(public_key)
        .map_err(|e| NetError::Identity(format!("invalid Ed25519 public key for EndpointId: {e}")))
}

/// Persistent Ed25519 cryptographic identity used for mutual `iroh` QUIC TLS 1.3 authentication.
#[derive(Clone)]
pub struct PeerIdentity {
    secret_bytes: [u8; 32],
    public_bytes: [u8; 32],
    peer_id: PeerId,
}

impl fmt::Debug for PeerIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PeerIdentity")
            .field("peer_id", &self.peer_id)
            .finish_non_exhaustive()
    }
}

impl PeerIdentity {
    /// Generates a fresh random Ed25519 peer identity using `OsRng`.
    pub fn generate() -> Self {
        let signing = SigningKey::generate(&mut OsRng);
        Self::from_secret_bytes(signing.to_bytes())
    }

    /// Reconstructs a `PeerIdentity` from a persisted 32-byte Ed25519 secret seed.
    pub fn from_secret_bytes(secret_bytes: [u8; 32]) -> Self {
        let signing = SigningKey::from_bytes(&secret_bytes);
        let verifying: VerifyingKey = signing.verifying_key();
        let public_bytes = verifying.to_bytes();
        let peer_id = PeerId::from_public_key(&public_bytes);
        Self {
            secret_bytes,
            public_bytes,
            peer_id,
        }
    }

    pub fn secret_bytes(&self) -> [u8; 32] {
        self.secret_bytes
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.public_bytes
    }

    pub fn peer_id(&self) -> &PeerId {
        &self.peer_id
    }

    /// Converts this identity's 32-byte Ed25519 seed into an `iroh::SecretKey`.
    pub fn to_iroh_secret_key(&self) -> SecretKey {
        SecretKey::from_bytes(&self.secret_bytes)
    }

    /// Returns the corresponding `iroh::EndpointId` (identical Ed25519 public key).
    pub fn to_iroh_endpoint_id(&self) -> EndpointId {
        self.to_iroh_secret_key().public()
    }
}

/// Dynamic thread-safe allow-list of authorized peer Ed25519 public keys on the Host.
#[derive(Debug, Clone, Default)]
pub struct PeerAllowList {
    inner: Arc<RwLock<HashMap<PeerId, [u8; 32]>>>,
}

impl PeerAllowList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allow(&self, public_key: [u8; 32]) -> PeerId {
        let peer_id = PeerId::from_public_key(&public_key);
        if let Ok(mut guard) = self.inner.write() {
            guard.insert(peer_id.clone(), public_key);
        }
        peer_id
    }

    pub fn revoke(&self, peer_id: &PeerId) -> bool {
        self.inner
            .write()
            .ok()
            .and_then(|mut guard| guard.remove(peer_id))
            .is_some()
    }

    pub fn contains_key(&self, public_key: &[u8; 32]) -> Option<PeerId> {
        let candidate_id = PeerId::from_public_key(public_key);
        let guard = self.inner.read().ok()?;
        match guard.get(&candidate_id) {
            Some(stored) if stored == public_key => Some(candidate_id),
            _ => None,
        }
    }

    pub fn len(&self) -> usize {
        self.inner.read().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub(crate) fn encode_crockford_base32(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let mut buffer: u32 = 0;
    let mut bits_left: u8 = 0;

    for &b in bytes {
        buffer = (buffer << 8) | (b as u32);
        bits_left += 8;
        while bits_left >= 5 {
            bits_left -= 5;
            let idx = ((buffer >> bits_left) & 0x1f) as usize;
            out.push(CROCKFORD_B32[idx] as char);
        }
    }
    if bits_left > 0 {
        let idx = ((buffer << (5 - bits_left)) & 0x1f) as usize;
        out.push(CROCKFORD_B32[idx] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_identity_matches_iroh_secret_key_and_endpoint_id() {
        let id = PeerIdentity::generate();
        let iroh_sk = id.to_iroh_secret_key();
        let iroh_id = id.to_iroh_endpoint_id();

        assert_eq!(iroh_sk.to_bytes(), id.secret_bytes());
        assert_eq!(iroh_id.as_bytes(), &id.public_key_bytes());
        assert_eq!(PeerId::from_endpoint_id(&iroh_id), *id.peer_id());
        assert_eq!(
            endpoint_id_from_public_key(&id.public_key_bytes()).unwrap(),
            iroh_id
        );
    }

    #[test]
    fn allow_list_add_check_and_revoke() {
        let id = PeerIdentity::generate();
        let list = PeerAllowList::new();
        assert!(list.is_empty());
        assert!(list.contains_key(&id.public_key_bytes()).is_none());

        let pid = list.allow(id.public_key_bytes());
        assert_eq!(pid, *id.peer_id());
        assert_eq!(list.len(), 1);
        assert_eq!(list.contains_key(&id.public_key_bytes()), Some(pid.clone()));

        assert!(list.revoke(&pid));
        assert!(list.is_empty());
        assert!(list.contains_key(&id.public_key_bytes()).is_none());
    }
}
