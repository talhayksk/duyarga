//! Duyarga contract — the single owner of wire types (architecture §6.1).
//!
//! Everything shared between the UI (through the Tauri IPC envelope), the core
//! command handlers, the scanner and the store lives here: the request/response
//! envelope, error codes, fixed vocabularies, command DTOs, event payloads and
//! the finding draft model. No logic, no I/O.

pub mod commands;
pub mod d_cmd;
pub mod d_event;
pub mod d_ipc;
pub mod envelope;
pub mod error;
pub mod event;
pub mod finding;
pub mod vocab;

pub use envelope::{Request, Response};
pub use error::{ApiError, ErrorCode};
pub use event::{Event, EventSink};

/// Version of the UI ↔ core command contract (`app.info.contract_version`).
pub const CONTRACT_VERSION: u32 = 1;

/// Privacy statement identity the onboarding consent refers to (E-01 / E-06).
/// The statement text itself lives in the UI; these identifiers let the core
/// record which version of it the user accepted.
pub const PRIVACY_TEXT_ID: &str = "privacy.v1";
pub const PRIVACY_TEXT_VERSION: &str = "1.0";

/// Minimum supported runtime versions (architecture gate decision Q3, §11.1-3).
pub const DOTNET_SUPPORTED_TFMS: &[&str] = &["net10.0", "net11.0"];
pub const DOTNET_EOL_TFMS: &[(&str, &str)] = &[
    ("net8.0", "10.11.2026"),
    ("net9.0", "10.11.2026"),
];
pub const ANGULAR_SUPPORTED_MAJORS: &[u32] = &[21, 22];

/// Version of the active-test written-authorization statement / terms the
/// backend accepts (`authorization.save` must echo it; `authorization.get`
/// returns it so the UI sends the same value).
pub const ACTIVE_STATEMENT_VERSION: &str = "duyarga-active-terms-v1";
