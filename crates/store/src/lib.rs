//! Duyarga store — the only crate that writes SQL (architecture §6.2).
//!
//! SQLite connection setup (WAL, foreign_keys, busy_timeout, secure_delete),
//! forward-only embedded migrations with a pre-migration backup, and one
//! repository module per table group needed by tickets #01/#02.

pub mod db;
pub mod error;
pub mod migrate;
pub mod repos;
pub mod rows;

pub use db::Database;
pub use error::{StoreError, StoreErrorKind};
pub use migrate::{Migration, LATEST_SCHEMA_VERSION, MIGRATIONS};
