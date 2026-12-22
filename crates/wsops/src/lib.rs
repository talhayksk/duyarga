//! Duyarga wsops — workspace file operations (architecture §6.1/§6.2).
//!
//! Every change to the user's workspace goes through this crate: path
//! confinement, text-only edits, unified diff generation, the deterministic
//! test-file guard, snapshots and atomic writes/restores. No SQL, no network.

#![forbid(unsafe_code)]

pub mod diff;
pub mod error;
pub mod guard;
pub mod path;
pub mod snapshot;

pub use diff::{changed_lines, unified_diff, LineDiff};
pub use error::{WsError, WsErrorKind};
pub use guard::{classify, GuardDecision, GuardFileDecision, GuardResult};
pub use path::{absolute_in_workspace, normalize_rel_path, read_text, resolve_in_workspace};
pub use snapshot::{
    apply_writes, file_sha256, restore_snapshot, sha256_hex, take_snapshot, verify_files,
    ManifestEntry, TakenSnapshot, VerifyPhase,
};
