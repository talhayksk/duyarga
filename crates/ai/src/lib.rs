//! Duyarga ai — BYOK provider adapters, OS secret store boundary, context
//! manifest + canonical hash and response parsing (#07/#08).
//!
//! This crate is the ONLY place besides `crates/knowledge` that may perform
//! HTTP, and the only crate that touches the OS keychain. It never stores or
//! logs API keys; the raw key lives only in the injected `SecretStore`.

#![forbid(unsafe_code)]

pub mod canonical;
pub mod context;
pub mod error;
pub mod provider;
pub mod secret;
pub mod transport;

pub use canonical::{canonical_json, hash_canonical, sha256_hex};
pub use context::{
    build_item, compute_hash, context_document, render_context, verify_manifest, PublicItem,
    RenderedContext, StoredContext, StoredItem, CONTEXT_SCHEMA,
};
pub use error::{AiError, AiErrorKind};
pub use provider::{catalog, ProviderSpec};
pub use secret::{mask_key, validate_api_key, MemorySecretStore, SecretStore};
pub use transport::{AiHttpRequest, AiHttpResponse, AiTransport, AiTransportError};
