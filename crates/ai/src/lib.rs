//! Duyarga ai — AI transports and context integrity: BYOK provider adapters,
//! OS secret store boundary, context manifest + canonical hash, response
//! parsing (#07/#08), and the #33 local transports (allowlisted CLI agents +
//! fixed loopback OpenAI-compatible endpoints).
//!
//! This crate is the ONLY place besides `crates/knowledge` that may perform
//! HTTP, the only crate that touches the OS keychain, and the only crate that
//! starts a process (`cli.rs`). It never stores or logs API keys; the raw key
//! lives only in the injected `SecretStore`.

#![forbid(unsafe_code)]

pub mod canonical;
pub mod cli;
pub mod context;
pub mod discover;
pub mod error;
pub mod local;
pub mod provider;
pub mod secret;
pub mod transport;

pub use canonical::{canonical_json, hash_canonical, sha256_hex};
pub use cli::{CliExecutor, CliOutput, CliRequest};
pub use context::{
    build_item, compute_hash, context_document, render_cli_prompt, render_context, verify_manifest,
    PublicItem, RenderedContext, StoredContext, StoredItem, CONTEXT_SCHEMA,
};
pub use error::{AiError, AiErrorKind};
pub use local::{EndpointProbe, LocalEndpoint};
pub use provider::{catalog, ProviderSpec};
pub use secret::{mask_key, validate_api_key, MemorySecretStore, SecretStore};
pub use transport::{
    AiHttpRequest, AiHttpResponse, AiTransport, AiTransportError, TransportOutcome,
};

use duyarga_contract::vocab::{AiConnectionKind, AiProvider, CliAgentId};

/// Parsed wire value of `ai_connections.provider` / `ai_calls.provider`
/// (architecture §12.4): `byok` provider name, `cli:<agent>` or
/// `local:<fixed loopback base_url>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderRef {
    Byok(AiProvider),
    Cli(CliAgentId),
    Local(LocalEndpoint),
}

impl ProviderRef {
    pub fn parse(wire: &str) -> Result<Self, AiError> {
        if let Some(agent) = wire.strip_prefix("cli:") {
            return agent.parse::<CliAgentId>().map(ProviderRef::Cli).map_err(|_| {
                AiError::new(
                    AiErrorKind::BadResponse,
                    "stored CLI provider is not an allowlisted agent",
                )
            });
        }
        if let Some(base_url) = wire.strip_prefix("local:") {
            return local::local_endpoint_for(base_url)
                .map(ProviderRef::Local)
                .ok_or_else(|| {
                    AiError::new(
                        AiErrorKind::BadResponse,
                        "stored local provider is not one of the fixed loopback candidates",
                    )
                });
        }
        wire.parse::<AiProvider>().map(ProviderRef::Byok).map_err(|_| {
            AiError::new(
                AiErrorKind::BadResponse,
                "stored AI provider is not a known provider",
            )
        })
    }

    /// Wire string stored in `ai_connections.provider` and `ai_calls.provider`.
    pub fn wire(self) -> String {
        match self {
            ProviderRef::Byok(provider) => provider.as_str().to_string(),
            ProviderRef::Cli(agent) => format!("cli:{}", agent.as_str()),
            ProviderRef::Local(endpoint) => format!("local:{}", endpoint.base_url),
        }
    }

    pub fn kind(self) -> AiConnectionKind {
        match self {
            ProviderRef::Byok(_) => AiConnectionKind::Byok,
            ProviderRef::Cli(_) => AiConnectionKind::Cli,
            ProviderRef::Local(_) => AiConnectionKind::Local,
        }
    }

    /// `Some(provider)` only for BYOK connections (CLI/local have no provider).
    pub fn byok(self) -> Option<AiProvider> {
        match self {
            ProviderRef::Byok(provider) => Some(provider),
            ProviderRef::Cli(_) | ProviderRef::Local(_) => None,
        }
    }

    /// Connection status label (`ai.keyStatus.provider_label` / `display_name`).
    pub fn status_label(self) -> String {
        match self {
            ProviderRef::Byok(provider) => provider.display_name().to_string(),
            ProviderRef::Cli(agent) => format!("CLI: {} (kendi oturumu)", agent.as_str()),
            ProviderRef::Local(endpoint) => format!("Yerel model — {}", endpoint.display_name),
        }
    }

    /// E-13 consent target label (`fix.prepareAi.provider_label` / `display_name`).
    pub fn e13_label(self) -> String {
        match self {
            ProviderRef::Byok(provider) => provider.display_name().to_string(),
            ProviderRef::Cli(agent) => format!(
                "CLI: {} (kendi oturumu — {}'un yapılandırdığı sağlayıcı)",
                agent.as_str(),
                agent.as_str()
            ),
            ProviderRef::Local(endpoint) => {
                format!("Yerel model — {} (veri cihazdan çıkmaz)", endpoint.display_name)
            }
        }
    }
}

/// Coarse kind of a stored provider wire string (BYOK for anything that is not
/// `cli:`/`local:`; used for status mapping even if a row were corrupt).
pub fn connection_kind_of(wire: &str) -> AiConnectionKind {
    if wire.starts_with("cli:") {
        AiConnectionKind::Cli
    } else if wire.starts_with("local:") {
        AiConnectionKind::Local
    } else {
        AiConnectionKind::Byok
    }
}

/// Status label for a stored provider wire string (falls back to the wire
/// string itself only for a corrupt row).
pub fn status_label_of(wire: &str) -> String {
    match ProviderRef::parse(wire) {
        Ok(provider) => provider.status_label(),
        Err(_) => wire.to_string(),
    }
}
