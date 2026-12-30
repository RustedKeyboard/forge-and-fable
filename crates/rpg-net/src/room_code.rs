use std::fmt;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use rand::rngs::OsRng;
use rand::RngCore;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::NetError;
use crate::identity::encode_crockford_base32;

/// Human-friendly room code prefix (`FORGE-XXXX-YYYY`).
pub const ROOM_CODE_PREFIX: &str = "FORGE";

/// Wire version byte prepended to every ChaCha20-Poly1305 signaling ciphertext.
const AEAD_WIRE_VERSION: u8 = 0x01;
const AEAD_NONCE_LEN: usize = 12;
const AEAD_TAG_LEN: usize = 16;

const KDF_AEAD_KEY_CTX: &str = "forge-and-fable v1 signaling-aead-key";
const KDF_RENDEZVOUS_TAG_CTX: &str = "forge-and-fable v1 nostr-rendezvous-tag";
const KDF_PUNCH_MAC_CTX: &str = "forge-and-fable v1 ffp1-punch-mac-key";
const KDF_SESSION_NONCE_CTX: &str = "forge-and-fable v1 session-nonce";

/// Short, human-readable Room Code (`FORGE-XXXX-YYYY`, 40 bits of Crockford Base32 entropy).
///
/// The Room Code itself is never transmitted in plaintext over public Nostr relays:
/// only a one-way `blake3` rendezvous tag is placed in the relay filter, and the signaling
/// payload is E2E-encrypted with a `ChaCha20-Poly1305` key derived via `blake3::derive_key`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RoomCode(String);

impl RoomCode {
    /// Generates a cryptographically random Room Code (`FORGE-XXXX-YYYY`) using `OsRng`.
    pub fn generate() -> Self {
        let mut entropy = [0u8; 5]; // 40 bits -> exact 8 Crockford Base32 chars
        OsRng.fill_bytes(&mut entropy);
        let encoded = encode_crockford_base32(&entropy);
        debug_assert_eq!(encoded.len(), 8);
        Self(format!(
            "{ROOM_CODE_PREFIX}-{}-{}",
            &encoded[0..4],
            &encoded[4..8]
        ))
    }

    /// Parses and normalizes a user-entered Room Code.
    ///
    /// Tolerates lowercase letters, extra whitespace/hyphens, Crockford visual aliases
    /// (`O` -> `0`, `I`/`L` -> `1`), and optional omission of the `FORGE-` prefix.
    pub fn parse(input: &str) -> Result<Self, NetError> {
        let compact: String = input
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| c.to_ascii_uppercase())
            .collect();

        let body = if compact.starts_with(ROOM_CODE_PREFIX) {
            if compact.len() != 13 {
                return Err(NetError::InvalidRoomCode(format!(
                    "expected format FORGE-XXXX-YYYY (got '{}')",
                    input.trim()
                )));
            }
            &compact[5..]
        } else if compact.len() == 8 {
            &compact[..]
        } else {
            return Err(NetError::InvalidRoomCode(format!(
                "expected format FORGE-XXXX-YYYY (got '{}')",
                input.trim()
            )));
        };

        let mut normalized = String::with_capacity(8);
        for ch in body.chars() {
            let mapped = match ch {
                '0' | 'O' => '0',
                '1' | 'I' | 'L' => '1',
                '2'..='9'
                | 'A'..='H'
                | 'J'
                | 'K'
                | 'M'
                | 'N'
                | 'P'..='T'
                | 'V'..='Z' => ch,
                _ => {
                    return Err(NetError::InvalidRoomCode(format!(
                        "invalid character '{ch}' in room code"
                    )));
                }
            };
            normalized.push(mapped);
        }

        Ok(Self(format!(
            "{ROOM_CODE_PREFIX}-{}-{}",
            &normalized[0..4],
            &normalized[4..8]
        )))
    }

    /// Canonical string form `FORGE-XXXX-YYYY`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Derives all room-scoped cryptographic keys and the public Nostr rendezvous tag.
    pub fn derive_keys(&self) -> RoomKeys {
        let input = self.0.as_bytes();
        let aead_key = blake3::derive_key(KDF_AEAD_KEY_CTX, input);
        let tag_raw = blake3::derive_key(KDF_RENDEZVOUS_TAG_CTX, input);
        let punch_mac_key = blake3::derive_key(KDF_PUNCH_MAC_CTX, input);
        let nonce_raw = blake3::derive_key(KDF_SESSION_NONCE_CTX, input);

        let mut default_session_nonce = [0u8; 8];
        default_session_nonce.copy_from_slice(&nonce_raw[..8]);

        RoomKeys {
            aead_key,
            rendezvous_tag: encode_hex_lower(&tag_raw[..16]),
            punch_mac_key,
            default_session_nonce,
        }
    }
}

impl fmt::Debug for RoomCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RoomCode({})", self.0)
    }
}

impl fmt::Display for RoomCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Cryptographic keys derived deterministically from a `RoomCode` via `blake3::derive_key`.
#[derive(Clone, PartialEq, Eq)]
pub struct RoomKeys {
    /// 256-bit ChaCha20-Poly1305 AEAD key for E2E-encrypting signaling envelopes.
    pub aead_key: [u8; 32],
    /// 128-bit lowercase hex rendezvous tag (safe to expose as a Nostr `#t` filter).
    pub rendezvous_tag: String,
    /// 256-bit keyed-hash key used by `FFP1` UDP hole-punching (`punch_to_peer`).
    pub punch_mac_key: [u8; 32],
    /// Deterministic 8-byte fallback session nonce.
    pub default_session_nonce: [u8; 8],
}

impl fmt::Debug for RoomKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RoomKeys")
            .field("rendezvous_tag", &self.rendezvous_tag)
            .finish_non_exhaustive()
    }
}

impl RoomKeys {
    /// Returns the namespaced Nostr `#t` tag value (`"ff1:<rendezvous_tag>"`).
    pub fn nostr_filter_tag(&self) -> String {
        format!("ff1:{}", self.rendezvous_tag)
    }

    /// Encrypts `plaintext` with RFC 8439 ChaCha20-Poly1305 using a fresh random 96-bit nonce
    /// and binds the ciphertext to `self.rendezvous_tag` via AAD.
    pub fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, NetError> {
        let mut nonce_bytes = [0u8; AEAD_NONCE_LEN];
        OsRng.fill_bytes(&mut nonce_bytes);

        let unbound = UnboundKey::new(&CHACHA20_POLY1305, &self.aead_key)
            .map_err(|_| NetError::Crypto("failed to initialize ChaCha20-Poly1305 key".into()))?;
        let key = LessSafeKey::new(unbound);
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);
        let aad = Aad::from(self.rendezvous_tag.as_bytes());

        let mut in_out = plaintext.to_vec();
        key.seal_in_place_append_tag(nonce, aad, &mut in_out)
            .map_err(|_| NetError::Crypto("ChaCha20-Poly1305 encryption failed".into()))?;

        let mut wire = Vec::with_capacity(1 + AEAD_NONCE_LEN + in_out.len());
        wire.push(AEAD_WIRE_VERSION);
        wire.extend_from_slice(&nonce_bytes);
        wire.extend_from_slice(&in_out);
        Ok(wire)
    }

    /// Decrypts and authenticates a blob produced by [`Self::seal`].
    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, NetError> {
        let min_len = 1 + AEAD_NONCE_LEN + AEAD_TAG_LEN;
        if sealed.len() < min_len {
            return Err(NetError::Crypto("encrypted signaling payload truncated".into()));
        }
        if sealed[0] != AEAD_WIRE_VERSION {
            return Err(NetError::Crypto(format!(
                "unsupported signaling cipher version: {}",
                sealed[0]
            )));
        }

        let mut nonce_bytes = [0u8; AEAD_NONCE_LEN];
        nonce_bytes.copy_from_slice(&sealed[1..1 + AEAD_NONCE_LEN]);

        let unbound = UnboundKey::new(&CHACHA20_POLY1305, &self.aead_key)
            .map_err(|_| NetError::Crypto("failed to initialize ChaCha20-Poly1305 key".into()))?;
        let key = LessSafeKey::new(unbound);
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);
        let aad = Aad::from(self.rendezvous_tag.as_bytes());

        let mut ciphertext = sealed[1 + AEAD_NONCE_LEN..].to_vec();
        let plaintext = key
            .open_in_place(nonce, aad, &mut ciphertext)
            .map_err(|_| {
                NetError::Crypto(
                    "failed to decrypt signaling payload (wrong room code or tampered data)".into(),
                )
            })?;
        Ok(plaintext.to_vec())
    }

    /// Encrypts `plaintext` and encodes the wire blob as URL-safe unpadded Base64.
    pub fn seal_to_base64(&self, plaintext: &[u8]) -> Result<String, NetError> {
        let sealed = self.seal(plaintext)?;
        Ok(URL_SAFE_NO_PAD.encode(sealed))
    }

    /// Decodes URL-safe unpadded Base64 and decrypts via [`Self::open`].
    pub fn open_from_base64(&self, encoded: &str) -> Result<Vec<u8>, NetError> {
        let raw = URL_SAFE_NO_PAD
            .decode(encoded.trim())
            .map_err(|e| NetError::Crypto(format!("invalid base64 signaling payload: {e}")))?;
        self.open(&raw)
    }

    /// Serializes `value` as compact JSON and seals it to Base64.
    pub fn seal_json<T: Serialize>(&self, value: &T) -> Result<String, NetError> {
        let json = serde_json::to_vec(value)
            .map_err(|e| NetError::Serialization(format!("failed to serialize envelope: {e}")))?;
        self.seal_to_base64(&json)
    }

    /// Decrypts a Base64 blob and deserializes the JSON value.
    pub fn open_json<T: DeserializeOwned>(&self, encoded: &str) -> Result<T, NetError> {
        let bytes = self.open_from_base64(encoded)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| NetError::Serialization(format!("failed to deserialize envelope: {e}")))
    }
}

pub(crate) fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub(crate) fn decode_hex(input: &str) -> Result<Vec<u8>, NetError> {
    let bytes = input.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err(NetError::Crypto("hex string must have even length".into()));
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8, NetError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(NetError::Crypto(format!(
            "invalid hex character: '{}'",
            b as char
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_code_generation_normalization_and_aead_roundtrip() {
        let code = RoomCode::generate();
        assert!(code.as_str().starts_with("FORGE-"));
        assert_eq!(code.as_str().len(), 15);

        // Normalization tolerates lowercase, spaces, omitted prefix, and Crockford aliases (O/I/L).
        let parsed = RoomCode::parse("  forge-o1li-2xqp  ").expect("valid aliased code");
        assert_eq!(parsed.as_str(), "FORGE-0111-2XQP");

        let bare = RoomCode::parse("a7k9 2xqp").expect("valid bare 8-char code");
        assert_eq!(bare.as_str(), "FORGE-A7K9-2XQP");

        assert!(RoomCode::parse("FORGE-UUUU-1234").is_err());
        assert!(RoomCode::parse("OTHER-A7K9-2XQP").is_err());
        assert!(RoomCode::parse("FORGE-123").is_err());

        // KDF + ChaCha20-Poly1305 AEAD roundtrip.
        let keys = code.derive_keys();
        assert_eq!(keys.rendezvous_tag.len(), 32);
        let msg = b"host candidate bundle secret";
        let sealed_a = keys.seal_to_base64(msg).unwrap();
        let sealed_b = keys.seal_to_base64(msg).unwrap();
        assert_ne!(sealed_a, sealed_b, "random nonces must produce distinct ciphertexts");

        let opened = keys.open_from_base64(&sealed_a).unwrap();
        assert_eq!(opened, msg);

        // Wrong room code must fail authentication.
        let wrong_keys = RoomCode::parse("FORGE-0000-0001").unwrap().derive_keys();
        if wrong_keys.aead_key != keys.aead_key {
            assert!(wrong_keys.open_from_base64(&sealed_a).is_err());
        }

        // Tampered ciphertext must fail authentication.
        let mut raw = URL_SAFE_NO_PAD.decode(&sealed_a).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0x01;
        assert!(keys.open(&raw).is_err());
    }
}
