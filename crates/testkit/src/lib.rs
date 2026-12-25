//! Duyarga testkit — running the user's existing tests and the Angular e2e
//! sidecar contract (#13/#15/#17, architecture §6.4): file-based test discovery,
//! `dotnet test` with TRX parsing, the Node sidecar client (JSON-RPC 2.0 over
//! NDJSON for Angular unit + Playwright e2e runs) and the single
//! `passed | failed | skipped` result model.
//!
//! Dependency boundary: `contract` only. Child processes are started only in
//! this crate (`dotnet.rs`, `sidecar.rs`) and in `crates/ai` (enforced by the
//! e2e boundary test). No HTTP client, no SQL, no AI.

#![forbid(unsafe_code)]

pub mod angular;
pub mod dotnet;
pub mod error;
pub mod model;
pub mod sidecar;
pub mod trx;
pub mod vitest;

pub use error::{TestkitError, TestkitErrorKind};
pub use model::{CancelToken, RunTotals, TestResultData};
