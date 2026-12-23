//! AI context manifest (#07/#08, architecture §8.3).
//!
//! Stored in `ai_calls.context_manifest_json`. The canonical document
//! (`context_document`) is hashed with the canonical JSON hash and stored as
//! `context_hash`; at approval time the document is rebuilt from the stored
//! items, re-hashed and compared before anything is sent. The provider body is
//! rendered from the manifest items only — no extra context can be added.

use crate::canonical::{canonical_json, sha256_hex};
use crate::error::{AiError, AiErrorKind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const CONTEXT_SCHEMA: &str = "duyarga.ai_context/v1";
pub const PREVIEW_CHARS: usize = 400;

/// One stored manifest item: hash + preview for consent, `content` is the exact
/// text that may be sent (stored only in `ai_calls`, deleted with the session).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredItem {
    pub key: String,
    pub label: String,
    pub kind: String,
    pub bytes: u32,
    pub sha256: String,
    pub preview: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredContext {
    pub schema: String,
    /// Wire provider string (`openai`, `cli:opencode`, `local:http://…`), see
    /// `ProviderRef`. Kept as a string so BYOK manifest hashes are unchanged.
    pub provider: String,
    pub model: String,
    pub request_kind: String,
    pub items: Vec<StoredItem>,
    pub not_sent: Vec<String>,
}

/// Item view returned to the UI (no `content`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublicItem {
    pub key: String,
    pub label: String,
    pub kind: String,
    pub bytes: u32,
    pub sha256: String,
    pub preview: String,
    pub truncated: bool,
}

fn truncate_preview(content: &str) -> (String, bool) {
    let mut out = String::new();
    let mut count = 0usize;
    let mut truncated = false;
    for ch in content.chars() {
        if count >= PREVIEW_CHARS {
            truncated = true;
            break;
        }
        out.push(ch);
        count += 1;
    }
    if truncated {
        out.push('…');
    }
    (out, truncated)
}

/// Builds a manifest item (bytes = UTF-8 length, sha256 over exact content).
pub fn build_item(key: &str, label: &str, kind: &str, content: &str) -> StoredItem {
    let (preview, _) = truncate_preview(content);
    StoredItem {
        key: key.to_string(),
        label: label.to_string(),
        kind: kind.to_string(),
        bytes: content.len() as u32,
        sha256: sha256_hex(content.as_bytes()),
        preview,
        content: content.to_string(),
    }
}

/// Canonical document that is hashed (`context_hash`).
pub fn context_document(ctx: &StoredContext) -> Value {
    let items: Vec<Value> = ctx
        .items
        .iter()
        .map(|item| {
            json!({
                "key": item.key,
                "label": item.label,
                "kind": item.kind,
                "bytes": item.bytes,
                "sha256": item.sha256,
                "content": item.content,
            })
        })
        .collect();
    json!({
        "schema": ctx.schema,
        "provider": ctx.provider.as_str(),
        "model": ctx.model,
        "request_kind": ctx.request_kind,
        "items": items,
        "not_sent": ctx.not_sent,
    })
}

/// `(sha256(canonical document), canonical document byte length)`.
pub fn compute_hash(ctx: &StoredContext) -> Result<(String, u32), AiError> {
    let doc = context_document(ctx);
    let canonical = canonical_json(&doc)
        .map_err(|e| AiError::new(AiErrorKind::BadResponse, format!("context manifest is not canonicalizable: {e}")))?;
    Ok((sha256_hex(canonical.as_bytes()), canonical.len() as u32))
}

/// Verifies the stored manifest against `expected_hash` and each item's own
/// hash/byte count. Any mismatch refuses the send.
pub fn verify_manifest(ctx: &StoredContext, expected_hash: &str) -> Result<(String, u32), AiError> {
    if ctx.schema != CONTEXT_SCHEMA {
        return Err(AiError::new(AiErrorKind::BadResponse, "context manifest schema is unknown"));
    }
    for item in &ctx.items {
        if item.bytes as usize != item.content.len() || item.sha256 != sha256_hex(item.content.as_bytes()) {
            return Err(AiError::new(
                AiErrorKind::BadResponse,
                format!("context manifest item '{}' failed its integrity check", item.key),
            ));
        }
    }
    let (hash, bytes) = compute_hash(ctx)?;
    if hash != expected_hash {
        return Err(AiError::new(
            AiErrorKind::BadResponse,
            "context manifest hash does not match the approved context_hash",
        ));
    }
    Ok((hash, bytes))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedContext {
    pub system: String,
    pub user: String,
}

/// Renders the provider prompt from manifest items only.
/// Items with `kind == "system"` form the system prompt; every other item is
/// rendered into the user message as `[label]\ncontent`.
pub fn render_context(ctx: &StoredContext) -> Result<RenderedContext, AiError> {
    let mut system_parts = Vec::new();
    let mut user_parts = Vec::new();
    for item in &ctx.items {
        if item.kind == "system" {
            system_parts.push(item.content.clone());
        } else {
            user_parts.push(format!("[{}]\n{}", item.label, item.content));
        }
    }
    let system = system_parts.join("\n\n");
    let user = user_parts.join("\n\n");
    if user.trim().is_empty() {
        return Err(AiError::new(
            AiErrorKind::BadResponse,
            "context manifest has no user content",
        ));
    }
    Ok(RenderedContext { system, user })
}

/// Renders the CLI prompt from the manifest: `<system>\n\n<user>`, or only
/// `<user>` when the manifest has no system item (architecture §12.4-C).
pub fn render_cli_prompt(rendered: &RenderedContext) -> String {
    if rendered.system.is_empty() {
        rendered.user.clone()
    } else {
        format!("{}\n\n{}", rendered.system, rendered.user)
    }
}

/// Public (UI) view of the manifest items.
pub fn public_items(ctx: &StoredContext) -> Vec<PublicItem> {
    ctx.items
        .iter()
        .map(|item| {
            let (_, truncated) = truncate_preview(&item.content);
            PublicItem {
                key: item.key.clone(),
                label: item.label.clone(),
                kind: item.kind.clone(),
                bytes: item.bytes,
                sha256: item.sha256.clone(),
                preview: item.preview.clone(),
                truncated,
            }
        })
        .collect()
}
