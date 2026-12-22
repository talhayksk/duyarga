//! Duyarga knowledge — bundled seed knowledge base reader (`kb.db`), rule pack
//! format validation (`duyarga.rulepack/v1`), version/range matching, and the
//! knowledge-base / rule-pack update system (one-way public feed downloads,
//! snapshot builder, Ed25519-signed rule packs, automatic-update scheduling).
//!
//! Network I/O exists ONLY in `feeds` (the injected `FeedFetcher` and its HTTP
//! implementation); the scan path consumes the read-only `Kb` reader.

pub mod error;
pub mod feeds;
pub mod kb;
pub mod kb_build;
pub mod range;
pub mod rulepack;
pub mod schedule;
pub mod seed;
pub mod signing;
pub mod update;
pub mod version;

#[cfg(any(test, feature = "test-fixtures"))]
pub mod devtools;

#[cfg(test)]
mod tests;

pub use error::{KnowledgeError, KnowledgeErrorKind};
pub use kb::{Advisory, EpssEntry, Kb, KbCounts, KbMeta, KevEntry};
