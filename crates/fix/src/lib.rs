//! Duyarga fix — structured patch model, guard decision and rescan
//! verification rules (architecture §6.1/§6.3 A3). No SQL, no network.

#![forbid(unsafe_code)]

pub mod error;
pub mod proposal;
pub mod verify;

pub use error::{FixError, FixErrorKind};
pub use proposal::{
    parse_proposal, parse_test_fix_proposal, prepare_patch, PreparedFile, PreparedPatch,
    StructuredEdit, StructuredProposal, TestFixProposal,
};
pub use verify::{evaluate_rescan, RescanOutcome};
