use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, RwLock};

use ed25519_dalek::{SigningKey, VerifyingKey};
use rand::rngs::OsRng;
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, PKCS_ED25519};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, Error as TlsError, SignatureScheme};
use serde::{Deserialize, Serialize};

use crate::error::NetError;

/// RFC 8410 PKCS#8 v1 PrivateKeyInfo prefix for a 32-byte Ed25519 seed.
const ED25519_PKCS8_PREFIX: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
    0x20,
];

/// OID 1.3.101.112 (`id-Ed25519`) encoded as DER OID value bytes.
const ED25519_OID: &[u8] = &[0x2b, 0x65, 0x70];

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

/// Persistent Ed25519 cryptographic identity used for mutual QUIC TLS 1.3 authentication.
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

    /// Builds a self-signed X.509 certificate + PKCS#8 private key DER for `rustls` / `quinn`,
    /// binding the TLS handshake directly to this Ed25519 keypair.
    pub fn build_tls_cert_and_key(
        &self,
    ) -> Result<(CertificateDer<'static>, PrivateKeyDer<'static>), NetError> {
        let mut pkcs8 = Vec::with_capacity(48);
        pkcs8.extend_from_slice(&ED25519_PKCS8_PREFIX);
        pkcs8.extend_from_slice(&self.secret_bytes);

        let key_pair = KeyPair::from_pkcs8_der_and_sign_algo(
            &PrivatePkcs8KeyDer::from(pkcs8.clone()),
            &PKCS_ED25519,
        )
        .map_err(|e| NetError::Identity(format!("failed to construct Ed25519 keypair: {e}")))?;

        let mut params = CertificateParams::new(vec![format!("{}.forge.local", self.peer_id)])
            .map_err(|e| NetError::Identity(format!("failed to build cert params: {e}")))?;
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, self.peer_id.as_str());
        params.distinguished_name = dn;

        let cert = params
            .self_signed(&key_pair)
            .map_err(|e| NetError::Identity(format!("failed to self-sign Ed25519 cert: {e}")))?;

        Ok((
            cert.der().clone(),
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8)),
        ))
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

/// Extracts the raw 32-byte Ed25519 public key from a DER-encoded X.509 certificate's
/// `TBSCertificate.subjectPublicKeyInfo`, rejecting non-Ed25519 or malformed certificates.
pub fn extract_ed25519_public_key(cert: &CertificateDer<'_>) -> Result<[u8; 32], TlsError> {
    let cert_bytes = cert.as_ref();
    let (cert_seq, rest) = read_der_tlv(cert_bytes, 0x30)?;
    if !rest.is_empty() {
        return Err(TlsError::InvalidCertificate(
            rustls::CertificateError::BadEncoding,
        ));
    }

    // First child of Certificate is TBSCertificate SEQUENCE
    let (tbs_seq, _) = read_der_tlv(cert_seq, 0x30)?;
    let mut cursor = tbs_seq;

    // Optional explicit [0] version
    if cursor.first() == Some(&0xa0) {
        let (_, next) = read_der_tlv(cursor, 0xa0)?;
        cursor = next;
    }

    // serialNumber (INTEGER 0x02)
    let (_, next) = read_der_tlv(cursor, 0x02)?;
    cursor = next;
    // signature AlgorithmIdentifier (SEQUENCE 0x30)
    let (_, next) = read_der_tlv(cursor, 0x30)?;
    cursor = next;
    // issuer Name (SEQUENCE 0x30)
    let (_, next) = read_der_tlv(cursor, 0x30)?;
    cursor = next;
    // validity Validity (SEQUENCE 0x30)
    let (_, next) = read_der_tlv(cursor, 0x30)?;
    cursor = next;
    // subject Name (SEQUENCE 0x30)
    let (_, next) = read_der_tlv(cursor, 0x30)?;
    cursor = next;
    // subjectPublicKeyInfo SubjectPublicKeyInfo (SEQUENCE 0x30)
    let (spki_seq, _) = read_der_tlv(cursor, 0x30)?;

    // AlgorithmIdentifier SEQUENCE { OID 1.3.101.112 }
    let (alg_seq, spki_rest) = read_der_tlv(spki_seq, 0x30)?;
    let (oid_val, alg_rest) = read_der_tlv(alg_seq, 0x06)?;
    if oid_val != ED25519_OID || !alg_rest.is_empty() {
        return Err(TlsError::InvalidCertificate(
            rustls::CertificateError::ApplicationVerificationFailure,
        ));
    }

    // subjectPublicKey BIT STRING: first byte is unused bits (must be 0), followed by 32 bytes
    let (bit_str, bit_rest) = read_der_tlv(spki_rest, 0x03)?;
    if !bit_rest.is_empty() || bit_str.len() != 33 || bit_str[0] != 0x00 {
        return Err(TlsError::InvalidCertificate(
            rustls::CertificateError::BadEncoding,
        ));
    }

    let mut key = [0u8; 32];
    key.copy_from_slice(&bit_str[1..33]);

    // Ensure the extracted bytes represent a valid Ed25519 curve point.
    VerifyingKey::from_bytes(&key).map_err(|_| {
        TlsError::InvalidCertificate(rustls::CertificateError::BadEncoding)
    })?;

    Ok(key)
}

fn read_der_tlv(input: &[u8], expected_tag: u8) -> Result<(&[u8], &[u8]), TlsError> {
    let bad = || TlsError::InvalidCertificate(rustls::CertificateError::BadEncoding);
    if input.len() < 2 || input[0] != expected_tag {
        return Err(bad());
    }
    let first_len = input[1];
    let (len, header_len) = if first_len & 0x80 == 0 {
        (first_len as usize, 2usize)
    } else {
        let num_bytes = (first_len & 0x7f) as usize;
        if num_bytes == 0 || num_bytes > 4 || input.len() < 2 + num_bytes {
            return Err(bad());
        }
        let mut val = 0usize;
        for &b in &input[2..2 + num_bytes] {
            val = (val << 8) | (b as usize);
        }
        (val, 2 + num_bytes)
    };

    let end = header_len.checked_add(len).ok_or_else(bad)?;
    if input.len() < end {
        return Err(bad());
    }
    Ok((&input[header_len..end], &input[end..]))
}

/// Returns the `ring` crypto provider used across Desktop, Android, and iOS builds.
#[allow(deprecated)]
pub(crate) fn ring_crypto_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Guest-side TLS 1.3 verifier that pins the Host certificate to an exact expected Ed25519 public key.
#[derive(Debug)]
pub struct PinnedEd25519ServerVerifier {
    expected_host_key: [u8; 32],
    supported: WebPkiSupportedAlgorithms,
}

impl PinnedEd25519ServerVerifier {
    pub fn new(expected_host_key: [u8; 32]) -> Self {
        let supported = ring_crypto_provider().signature_verification_algorithms;
        Self {
            expected_host_key,
            supported,
        }
    }
}

impl ServerCertVerifier for PinnedEd25519ServerVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let key = extract_ed25519_public_key(end_entity)?;
        if key != self.expected_host_key {
            return Err(TlsError::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(message, cert, dss, &self.supported)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(message, cert, dss, &self.supported)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

/// Host-side TLS 1.3 client verifier that requires every connecting Guest to present a certificate
/// whose Ed25519 public key has been registered in `PeerAllowList` via the signaling handshake.
#[derive(Debug)]
pub struct PinnedEd25519ClientVerifier {
    allow_list: PeerAllowList,
    supported: WebPkiSupportedAlgorithms,
}

impl PinnedEd25519ClientVerifier {
    pub fn new(allow_list: PeerAllowList) -> Self {
        let supported = ring_crypto_provider().signature_verification_algorithms;
        Self {
            allow_list,
            supported,
        }
    }
}

impl ClientCertVerifier for PinnedEd25519ClientVerifier {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, TlsError> {
        let key = extract_ed25519_public_key(end_entity)?;
        if self.allow_list.contains_key(&key).is_none() {
            return Err(TlsError::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ));
        }
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(message, cert, dss, &self.supported)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(message, cert, dss, &self.supported)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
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
