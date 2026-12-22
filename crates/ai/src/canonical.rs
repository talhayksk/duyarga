//! Canonical JSON + SHA-256 — the deterministic hashing used for both the AI
//! context manifest (`ai_calls.context_hash`) and approval payloads
//! (`approvals.payload_hash`, architecture §5.3).
//!
//! Canonical form (RFC 8785 / JCS subset):
//!  - object keys sorted by UTF-16 code-unit order (ASCII keys: byte order);
//!  - no insignificant whitespace; `,` and `:` separators only;
//!  - strings serialized by `serde_json` (minimal escaping, raw UTF-8);
//!  - booleans/null as literals; numbers must be integers (payloads and
//!    manifests never carry floats — a float is a hard error, not a silent
//!    rounding).
//!
//! The canonical string's UTF-8 bytes are hashed with SHA-256 (lowercase hex).

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalError(pub String);

impl fmt::Display for CanonicalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CanonicalError {}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn write_canonical(value: &Value, out: &mut String) -> Result<(), CanonicalError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else {
                return Err(CanonicalError(format!(
                    "non-integer number is not supported in canonical JSON: {n}"
                )));
            }
        }
        Value::String(s) => {
            let escaped = serde_json::to_string(s)
                .map_err(|e| CanonicalError(format!("string serialization failed: {e}")))?;
            out.push_str(&escaped);
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let escaped = serde_json::to_string(key.as_str())
                    .map_err(|e| CanonicalError(format!("key serialization failed: {e}")))?;
                out.push_str(&escaped);
                out.push(':');
                write_canonical(&map[key.as_str()], out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// Canonical JSON string of `value`.
pub fn canonical_json(value: &Value) -> Result<String, CanonicalError> {
    let mut out = String::new();
    write_canonical(value, &mut out)?;
    Ok(out)
}

/// `sha256(canonical_json(value))` as lowercase hex.
pub fn hash_canonical(value: &Value) -> Result<String, CanonicalError> {
    let canonical = canonical_json(value)?;
    Ok(sha256_hex(canonical.as_bytes()))
}
