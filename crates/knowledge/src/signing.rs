//! Ed25519 signature verification for the rule-pack channel (architecture
//! §6.3 A2/A5).
//!
//! Signed manifest (`duyarga.rulepack.manifest/v1`):
//! `{ key_id, pack_id, version, sha256, engine_min_version, released_at, signature }`
//! where `sha256` is the hex SHA-256 of the exact rule-pack file bytes and
//! `signature` is the Ed25519 signature (base64url, no padding) over the
//! RFC 8785 (JCS) canonical JSON of the object made of
//! `{engine_min_version, pack_id, released_at, sha256, version}` — i.e. the five
//! keys in lexicographic order, compact separators, UTF-8 strings. `key_id` and
//! `signature` are not part of the signed bytes.
//!
//! Key management:
//!  - the application embeds ONLY the public key (`DEFAULT_RULE_KEYS`, dev key
//!    `duyarga-rules-dev-2026`) — the private key is not in this repository;
//!  - tests inject their own `TrustedRuleKey`s (see `test_keypair`) through the
//!    core `EngineConfig`;
//!  - replacing the dev key for production: generate a new Ed25519 keypair with
//!    a release secret, put its public key (and new `key_id`) into
//!    `DEFAULT_RULE_KEYS`, publish signed manifests with the private key in CI.

use base64::Engine as _;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const RULE_CHANNEL_SCHEMA: &str = "duyarga.rulechannel/v1";
pub const MANIFEST_SCHEMA_NOTE: &str = "duyarga.rulepack.manifest/v1";

/// Public key of the dev rule-signing key (base64url, no padding).
/// The matching private key is deliberately not stored in the repository.
pub const DEFAULT_RULE_KEY_ID: &str = "duyarga-rules-dev-2026";
pub const DEFAULT_RULE_PUBLIC_KEY: [u8; 32] = [
    2, 102, 179, 235, 70, 144, 79, 231, 63, 216, 118, 214, 162, 41, 109, 183, 49, 227, 14, 126,
    107, 193, 22, 171, 224, 250, 37, 142, 236, 98, 169, 201,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedRuleKey {
    pub key_id: String,
    pub public_key: [u8; 32],
}

pub fn default_trusted_keys() -> Vec<TrustedRuleKey> {
    vec![TrustedRuleKey {
        key_id: DEFAULT_RULE_KEY_ID.to_string(),
        public_key: DEFAULT_RULE_PUBLIC_KEY,
    }]
}

/// Test/dev key pair derived from a single seed byte. NEVER used by the
/// application: its key ids (`duyarga-rules-test-*`) are not in the embedded
/// trust list; tests pass them explicitly.
pub fn test_keypair(seed: u8) -> (SigningKey, TrustedRuleKey) {
    let signing = SigningKey::from_bytes(&[seed; 32]);
    let public_key = signing.verifying_key().to_bytes();
    (
        signing,
        TrustedRuleKey {
            key_id: format!("duyarga-rules-test-{seed}"),
            public_key,
        },
    )
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRulePackManifest {
    pub key_id: String,
    pub pack_id: String,
    pub version: String,
    pub sha256: String,
    pub engine_min_version: String,
    pub released_at: String,
    /// Ed25519 signature, base64url without padding.
    pub signature: String,
}

impl SignedRulePackManifest {
    /// RFC 8785 (JCS) canonical JSON of the signed fields: a flat object with
    /// string values and ASCII keys, serialized compactly with sorted keys.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut map: BTreeMap<&str, &str> = BTreeMap::new();
        map.insert("engine_min_version", &self.engine_min_version);
        map.insert("pack_id", &self.pack_id);
        map.insert("released_at", &self.released_at);
        map.insert("sha256", &self.sha256);
        map.insert("version", &self.version);
        serde_json::to_string(&map)
            .expect("string map serializes")
            .into_bytes()
    }
}

/// Signs a manifest with `signing_key` (test/dev helper and the reference for
/// the release tooling). The signer's verifying key is not checked here.
pub fn sign_manifest(
    mut manifest: SignedRulePackManifest,
    signing_key: &SigningKey,
) -> SignedRulePackManifest {
    manifest.signature.clear();
    let signature = signing_key.sign(&manifest.canonical_bytes());
    manifest.signature = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(signature.to_bytes());
    manifest
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureErrorKind {
    UnknownKey,
    BadSignatureEncoding,
    BadSignature,
    HashMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureError {
    pub kind: SignatureErrorKind,
    pub message: String,
}

impl SignatureError {
    fn new(kind: SignatureErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

fn key_for<'a>(key_id: &str, trusted: &'a [TrustedRuleKey]) -> Result<&'a TrustedRuleKey, SignatureError> {
    trusted.iter().find(|k| k.key_id == key_id).ok_or_else(|| {
        SignatureError::new(
            SignatureErrorKind::UnknownKey,
            format!("untrusted rule-pack signing key id: {key_id}"),
        )
    })
}

/// Verifies the Ed25519 signature of a manifest against the trusted keys.
pub fn verify_manifest_signature(
    manifest: &SignedRulePackManifest,
    trusted: &[TrustedRuleKey],
) -> Result<(), SignatureError> {
    let key = key_for(&manifest.key_id, trusted)?;
    let sig_bytes: [u8; 64] = {
        let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(manifest.signature.as_bytes())
            .map_err(|e| {
                SignatureError::new(
                    SignatureErrorKind::BadSignatureEncoding,
                    format!("signature is not base64url: {e}"),
                )
            })?;
        decoded.try_into().map_err(|_| {
            SignatureError::new(
                SignatureErrorKind::BadSignatureEncoding,
                "signature must be 64 bytes",
            )
        })?
    };
    let verifying_key = VerifyingKey::from_bytes(&key.public_key).map_err(|e| {
        SignatureError::new(
            SignatureErrorKind::UnknownKey,
            format!("invalid trusted public key: {e}"),
        )
    })?;
    let signature = Signature::from_bytes(&sig_bytes);
    verifying_key
        .verify_strict(&manifest.canonical_bytes(), &signature)
        .map_err(|_| {
            SignatureError::new(
                SignatureErrorKind::BadSignature,
                "rule-pack manifest signature does not verify",
            )
        })
}

/// A rule pack whose manifest signature and content hash are both verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedRulePack {
    pub key_id: String,
    pub pack_id: String,
    pub version: String,
    pub sha256: String,
}

/// Verifies `pack_bytes` against a signed manifest: the SHA-256 of the bytes
/// must equal `manifest.sha256` and the manifest signature must verify.
pub fn verify_rule_pack(
    pack_bytes: &[u8],
    manifest: &SignedRulePackManifest,
    trusted: &[TrustedRuleKey],
) -> Result<VerifiedRulePack, SignatureError> {
    let actual = sha256_hex(pack_bytes);
    if actual != manifest.sha256.to_ascii_lowercase() {
        return Err(SignatureError::new(
            SignatureErrorKind::HashMismatch,
            format!(
                "rule pack {} {} sha256 mismatch (expected {}, got {})",
                manifest.pack_id, manifest.version, manifest.sha256, actual
            ),
        ));
    }
    verify_manifest_signature(manifest, trusted)?;
    Ok(VerifiedRulePack {
        key_id: manifest.key_id.clone(),
        pack_id: manifest.pack_id.clone(),
        version: manifest.version.clone(),
        sha256: actual,
    })
}

/// Alias kept for the channel module's imports.
pub fn verify_pack_signature(
    pack_bytes: &[u8],
    manifest: &SignedRulePackManifest,
    trusted: &[TrustedRuleKey],
) -> Result<VerifiedRulePack, SignatureError> {
    verify_rule_pack(pack_bytes, manifest, trusted)
}
