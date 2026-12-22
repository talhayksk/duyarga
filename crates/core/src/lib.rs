//! Duyarga core — command handlers behind the JSON envelope (architecture §6.2):
//! validates requests, enforces the privacy consent gate, runs the passive scan
//! pipeline and persists results through `store`, emits `evt.*` through an
//! `EventSink`. No networking, no file mutation in the workspace.

pub mod engine;
pub mod kb_cmd;
pub mod mapping;
pub mod scan_cmd;
pub mod settings;

pub use engine::{Engine, EngineConfig};
pub use kb_cmd::AutoTickOutcome;
