//! Duyarga knowledge — bundled seed knowledge base reader (`kb.db`), rule pack
//! format validation (`duyarga.rulepack/v1`), and the tested version/range
//! matcher used for dependency advisories. No network clients live here.

pub mod error;
pub mod kb;
pub mod range;
pub mod rulepack;
pub mod seed;
pub mod version;

pub use error::{KnowledgeError, KnowledgeErrorKind};
pub use kb::{Advisory, EpssEntry, Kb, KbCounts, KbMeta, KevEntry};
