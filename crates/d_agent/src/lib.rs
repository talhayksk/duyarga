//! Module D agent - platform-independent core of the D service (architecture
//! §6.6, §13.5): bounded event queue, destination/self-process filter, DNS
//! `(pid, ip)` TTL map, flow aggregation, the single batched `d_events` writer,
//! the IPC token file and the local IPC server (named pipe / Unix socket).
//!
//! `deny(unsafe_code)` keeps the crate safe Rust except the Windows named-pipe
//! transport (`src/ipc/transport_windows.rs`) and the Windows ACL/path helper
//! (`src/win_acl.rs`, S3-01), which opt in locally with `// SAFETY:` comments
//! for the Win32 APIs.

#![deny(unsafe_code)]

pub mod aggregate;
pub mod capture;
pub mod dns;
pub mod filter;
pub mod fs_guard;
pub mod ipc;
pub mod queue;
pub mod token;
#[cfg(windows)]
pub mod win_acl;
pub mod writer;

pub use capture::{CaptureBackend, CaptureError, RawEvent};
