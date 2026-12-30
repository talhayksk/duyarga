//! `duyarga-nm-host` library - browser native-messaging bridge for module D
//! (architecture 5.8, 13.4, D3: only depends on `duyarga-contract` for the
//! `d_ipc` wire types plus JSON).
//!
//! Modules:
//! - [`framing`]: native messaging stdio framing (4-byte little-endian length
//!   + UTF-8 JSON, extension message max 8 KiB);
//! - [`validate`]: the shared `page_submit` validation used by the host and by
//!   the core-side `app_ipc` listener (`crates/d_client/src/nm_listener.rs`);
//! - [`spool`]: `{data_dir}/extension-spool.ndjson` helpers (max 10 000 lines,
//!   max 8 KiB per line, oldest dropped);
//! - [`core_client`]: NDJSON client for the core `app_ipc` pipe / socket;
//! - [`bridge`]: extension message handling (`hello`, `page_submit`) with core
//!   forwarding and spool fallback;
//! - [`host`]: the stdio loop (stdout carries protocol frames only, diagnostics
//!   go to stderr).

#![forbid(unsafe_code)]

pub mod bridge;
pub mod core_client;
pub mod framing;
pub mod host;
pub mod spool;
pub mod validate;
