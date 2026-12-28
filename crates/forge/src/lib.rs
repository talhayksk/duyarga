//! Duyarga forge - module C boundary: GitHub REST/device-flow client (#21/#22)
//! and the system `git` CLI wrapper (#21/#22/#23).
//!
//! * `github` holds the injectable `GitHubTransport` boundary; the production
//!   HTTP client lives in `github.rs` only and reaches only the GitHub REST
//!   API host and the two GitHub login endpoints (HTTPS, redirects off,
//!   bounded bodies). Tokens travel only in the `Authorization` header of API
//!   calls and are never logged, returned or persisted here.
//! * `gitcli` holds the injectable `GitRunner` boundary; the production
//!   `SystemGitRunner` is the only place in this crate that spawns `git`
//!   (fixed `-C`/`-c` flags, `GIT_TERMINAL_PROMPT=0`, no shell, bounded
//!   output). Destructive operations are never built here: callers pass
//!   explicit argument lists built by the helpers in this module.
//! * `ci` evaluates GitHub check-runs / legacy statuses / workflow runs into
//!   the single `pending|passed|failed` rule of architecture §6.5.
//! * `remote` parses and sanitizes git remote URLs (v1.0 accepts GitHub only).
//! * `redact` masks token-shaped text and bounds output summaries.

#![forbid(unsafe_code)]

pub mod ci;
pub mod error;
pub mod gitcli;
pub mod github;
pub mod redact;
pub mod remote;

pub use error::{ForgeError, ForgeErrorKind};
pub use github::{
    ForgeClock, GitHubHttpRequest, GitHubHttpResponse, GitHubTransport, GitHubTransportError,
    GitHubTransportErrorKind, HttpMethod, SystemClock,
};
pub use gitcli::{GitRunError, GitRunErrorKind, GitRunRequest, GitRunResult, GitRunner};

/// OS secret-store account keys for the GitHub credentials (architecture §6.5).
pub const GITHUB_TOKEN_ACCOUNT: &str = "duyarga.github.token";
pub const GITHUB_REFRESH_ACCOUNT: &str = "duyarga.github.refresh";

/// Environment variable that supplies the GitHub App client id (public in the
/// device flow; no client secret exists). Without it the device flow fails
/// typed with `GITHUB_APP_NOT_CONFIGURED`; the PAT path works regardless.
pub const GITHUB_CLIENT_ID_ENV: &str = "DUYARGA_GITHUB_CLIENT_ID";

/// Environment variable overriding the `git` executable (test hook; read by the system git runner only).
pub const GIT_PATH_ENV: &str = "DUYARGA_GIT_PATH";

/// Reads the GitHub App client id from the environment (empty values count as unset).
/// This is the only runtime environment read of the forge module.
pub fn github_client_id_from_env() -> Option<String> {
    std::env::var(GITHUB_CLIENT_ID_ENV)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}
