//! Duyarga scan — project detection (A1), the tree-sitter rule engine with
//! secret scanning (A2), dependency mapping (A4) and the passive scan pipeline.
//! The crate never touches the network: it has no HTTP dependency and only
//! reads local files.

pub mod deps;
pub mod detect;
pub mod error;
pub mod pipeline;
pub mod rules;
pub mod walk;

pub use error::{ScanError, ScanErrorKind};
