//! Repository modules. Every SQL statement in the product lives under
//! `crates/store`; the core and the scanner call these functions.

pub mod active;
pub mod ai;
pub mod approvals;
pub mod auto_plan;
pub mod consents;
pub mod d;
pub mod decisions;
pub mod findings;
pub mod fixes;
pub mod generated;
pub mod git;
pub mod kb;
pub mod packages;
pub mod reports;
pub mod scans;
pub mod sessions;
pub mod settings;
pub mod snapshots;
pub mod tests;
pub mod update;
pub mod workspaces;

/// URL-safe base64 without padding (opaque pagination cursors).
pub fn encode_cursor(raw: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw.as_bytes())
}

pub fn decode_cursor(cursor: &str) -> Result<String, crate::StoreError> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(cursor.as_bytes())
        .map_err(|e| crate::StoreError::invalid(format!("invalid cursor: {e}")))?;
    String::from_utf8(bytes).map_err(|e| crate::StoreError::invalid(format!("invalid cursor: {e}")))
}
