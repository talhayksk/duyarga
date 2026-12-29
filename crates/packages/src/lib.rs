//! Duyarga packages (#18/#19/#20): read-only package inventory extraction
//! (.NET TFM/SDK + NuGet, Angular npm), advisory matching helpers, registry
//! latest-version lookup, version proposals, deterministic dependency-file
//! edits and the injectable process/dotnet-probe boundary used by the approved
//! update run.
//!
//! Boundaries: no SQL (the core persists through `store`), no AI, no workspace
//! writes inside inventory extraction. Process spawning through the standard
//! `Command` type lives only in `runner.rs`; the HTTP client lives only in
//! `registry.rs` and only ever calls the two allowlisted registry hosts.

#![forbid(unsafe_code)]

pub mod advisory;
pub mod edit;
pub mod inventory;
pub mod proposal;
pub mod registry;
pub mod runner;
pub mod version;
