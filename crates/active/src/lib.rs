//! Duyarga active — authorized active testing (#11/#12, architecture A6).
//!
//! This crate is the single owner of active-testing HTTP. Everything else
//! (core commands, store) goes through:
//!  - `scope`   — target/scope normalization, `scope_hash`, scope decisions;
//!  - `client`  — `ScopedClient`: method allowlist + scope check + DNS pin;
//!  - `budget`/`rate`/`cancel` — request budget, token-bucket rate limit, stop token;
//!  - `transport`/`tls` — injectable transport/resolver/TLS-prober boundaries plus
//!    the production `reqwest`+`rustls` implementations;
//!  - `catalog` — the closed, non-destructive check catalog (`DUY-ACT-*`);
//!  - `engine`  — the run loop enforcing scope/budget/rate/stop before every send.
//!
//! No crate other than `active` may send active-test requests (architecture §8,
//! pinned by `crates/core/tests/e2e.rs`).

#![forbid(unsafe_code)]

pub mod budget;
pub mod cancel;
pub mod catalog;
pub mod client;
pub mod engine;
pub mod error;
pub mod rate;
pub mod scope;
pub mod tls;
pub mod transport;

pub use budget::Budget;
pub use cancel::CancellationToken;
pub use client::ScopedClient;
pub use error::{ActiveError, ActiveErrorKind};
pub use scope::Target;

/// Injectable connectivity signal used by `run.prepare` / `run.approve` before
/// creating or starting a run (`OFFLINE` when false). Production combines it
/// with the app's persisted connectivity state (the KB updater's `offline`
/// state); tests inject a fake.
pub trait Connectivity: Send + Sync {
    fn is_online(&self) -> bool;
}

/// Production default: no extra local signal (the core also checks the
/// persisted KB runtime offline state).
pub struct AlwaysOnline;

impl Connectivity for AlwaysOnline {
    fn is_online(&self) -> bool {
        true
    }
}

/// Fixed `User-Agent` sent by every active-test request (A6).
pub const USER_AGENT: &str = "Duyarga-ActiveTest/1.0";

/// Response bodies are read up to 64 KiB (evidence excerpts only).
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;
/// Longest excerpt kept in evidence / finding snippets (characters).
pub const MAX_EXCERPT_CHARS: usize = 512;
/// Connect timeout of one active-test request.
pub const CONNECT_TIMEOUT_MS: u64 = 5_000;
/// Total timeout of one active-test request.
pub const REQUEST_TIMEOUT_MS: u64 = 10_000;
/// Redirects are followed manually, at most this many hops, each re-checked for scope.
pub const MAX_REDIRECTS: u32 = 3;
pub const MIN_BUDGET: u32 = 1;
pub const MAX_BUDGET: u32 = 1000;
pub const MIN_RATE: u32 = 1;
pub const MAX_RATE: u32 = 20;
pub const MAX_TARGETS: usize = 20;
pub const MAX_PROBES: usize = 50;
pub const MAX_PATH_LEN: usize = 512;
pub const MAX_PARAM_LEN: usize = 32;
/// Certificates expiring within this many days are reported by `tls_basics`.
pub const TLS_EXPIRY_WARN_DAYS: i64 = 7;
/// Version label stored on active findings (`rule_pack_version` is NULL: the
/// catalog is closed in code, not a downloadable rule pack).
pub const CATALOG_VERSION: &str = "active-catalog-v1";
