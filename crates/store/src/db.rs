use crate::error::StoreError;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::migrate::{self, Migration, MIGRATIONS};

/// Owns one SQLite connection to `duyarga.db` (single writer in the main process).
pub struct Database {
    path: PathBuf,
    conn: Mutex<Connection>,
    schema_version: u32,
}

impl Database {
    /// Opens (creating if needed) the database at `path`, applies the PRAGMAs
    /// and runs pending migrations. `now` is the UTC ISO-8601 ms timestamp used
    /// for `schema_migrations.applied_at` and the backup file name.
    pub fn open(path: &Path, now: &str) -> Result<Database, StoreError> {
        Self::open_with_migrations(path, MIGRATIONS, now)
    }

    pub fn open_with_migrations(
        path: &Path,
        migrations: &[Migration],
        now: &str,
    ) -> Result<Database, StoreError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(StoreError::db)?;
            }
        }
        let mut conn = Connection::open(path).map_err(|e| {
            StoreError::new(crate::error::StoreErrorKind::Db, format!("open {}: {e}", path.display()))
        })?;
        configure(&conn)?;
        let schema_version = migrate::run_migrations(&mut conn, path, migrations, now)?;
        Ok(Database {
            path: path.to_path_buf(),
            conn: Mutex::new(conn),
            schema_version,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// Locks the connection. Panics only if a previous holder panicked while
    /// holding the lock (poisoned mutex).
    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Runs `f` inside a `BEGIN IMMEDIATE` transaction: commits when `f` returns
/// `Ok`, rolls back when `f` returns `Err`.
pub fn immediate_transaction<T>(
    conn: &mut Connection,
    f: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(StoreError::db)?;
    let value = f(&tx)?;
    tx.commit().map_err(StoreError::db)?;
    Ok(value)
}

/// Applies the connection-level PRAGMAs required by architecture §2 S5.
pub fn configure(conn: &Connection) -> Result<(), StoreError> {
    conn.busy_timeout(std::time::Duration::from_millis(5000))
        .map_err(StoreError::db)?;
    conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON; PRAGMA synchronous=NORMAL;")
        .map_err(StoreError::db)?;
    // journal_mode returns a row; it must not run inside a transaction.
    let _mode: String = conn
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .map_err(StoreError::db)?;
    Ok(())
}
