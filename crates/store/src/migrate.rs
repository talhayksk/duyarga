//! Forward-only schema migrations with a pre-migration backup (architecture §4.7).
//!
//! Each migration runs in its own `BEGIN IMMEDIATE` transaction and is recorded
//! in `schema_migrations`. Before the first pending migration is applied to a
//! non-empty database, a copy of the database is written to
//! `<db_dir>/backups/duyarga-pre-<from>-<ts>.db` (only the two newest backups
//! are kept). Rollback story: application updates are forward-only; an older
//! build refuses a newer schema with `SCHEMA_TOO_NEW`; restoring requires
//! manually copying a backup file back (documented, no automatic downgrade).

use crate::error::{StoreError, StoreErrorKind};
use rusqlite::{params, Connection, TransactionBehavior};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
    /// When true the runner sets `PRAGMA foreign_keys=OFF` before the migration
    /// transaction and runs `PRAGMA foreign_key_check` inside it before COMMIT.
    /// Needed by table rebuilds that must not trigger `ON DELETE SET NULL`
    /// cascades — only migrations 0006 (`ai_calls`/`ai_connections` rebuild) and
    /// 0007 (`approvals` rebuild) set this.
    pub foreign_keys_off: bool,
}

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "core_onboarding",
        sql: include_str!("../migrations/0001_core_onboarding.sql"),
        foreign_keys_off: false,
    },
    Migration {
        version: 2,
        name: "module_a_scan",
        sql: include_str!("../migrations/0002_module_a_scan.sql"),
        foreign_keys_off: false,
    },
    Migration {
        version: 3,
        name: "kb_update_runs",
        sql: include_str!("../migrations/0003_kb_update_runs.sql"),
        foreign_keys_off: false,
    },
    Migration {
        version: 4,
        name: "decisions_ai_fixes",
        sql: include_str!("../migrations/0004_decisions_ai_fixes.sql"),
        foreign_keys_off: false,
    },
    Migration {
        version: 5,
        name: "reports",
        sql: include_str!("../migrations/0005_reports.sql"),
        foreign_keys_off: false,
    },
    Migration {
        version: 6,
        name: "ai_local_connections",
        sql: include_str!("../migrations/0006_ai_local_connections.sql"),
        foreign_keys_off: true,
    },
    Migration {
        version: 7,
        name: "active_testing",
        sql: include_str!("../migrations/0007_active_testing.sql"),
        foreign_keys_off: true,
    },
    Migration {
        version: 8,
        name: "test_runs",
        sql: include_str!("../migrations/0008_test_runs.sql"),
        foreign_keys_off: false,
    },
    Migration {
        version: 9,
        name: "generated_tests_and_fixes",
        sql: include_str!("../migrations/0009_generated_tests_and_fixes.sql"),
        foreign_keys_off: true,
    },
    Migration {
        version: 10,
        name: "e2e_runs",
        sql: include_str!("../migrations/0010_e2e_runs.sql"),
        foreign_keys_off: true,
    },
    Migration {
        version: 11,
        name: "packages_updates",
        sql: include_str!("../migrations/0011_packages_updates.sql"),
        foreign_keys_off: true,
    },
    Migration {
        version: 12,
        name: "git_ci_autoplan",
        sql: include_str!("../migrations/0012_git_ci_autoplan.sql"),
        foreign_keys_off: true,
    },
    Migration {
        version: 13,
        name: "d_monitoring",
        sql: include_str!("../migrations/0013_d_monitoring.sql"),
        foreign_keys_off: false,
    },
    Migration {
        version: 14,
        name: "app_update",
        sql: include_str!("../migrations/0014_app_update.sql"),
        foreign_keys_off: false,
    },
];

pub const LATEST_SCHEMA_VERSION: u32 = 14;
pub const BACKUP_KEEP: usize = 2;

pub fn latest_version(migrations: &[Migration]) -> u32 {
    migrations.iter().map(|m| m.version).max().unwrap_or(0)
}

fn ensure_migrations_table(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
           version    INTEGER PRIMARY KEY,
           name       TEXT NOT NULL,
           applied_at TEXT NOT NULL
         );",
    )
    .map_err(|e| StoreError::new(StoreErrorKind::SchemaMigrationFailed, e.to_string()))
}

pub fn current_version(conn: &Connection) -> Result<u32, StoreError> {
    ensure_migrations_table(conn)?;
    let version: Option<u32> = conn
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .map_err(|e| StoreError::new(StoreErrorKind::SchemaMigrationFailed, e.to_string()))?;
    Ok(version.unwrap_or(0))
}

pub fn backup_dir(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .map(|p| p.join("backups"))
        .unwrap_or_else(|| PathBuf::from("backups"))
}

/// `2026-12-21T15:00:00.123Z` -> `20261221T150000123Z`
fn compact_ts(ts: &str) -> String {
    ts.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
}

pub fn backup_database(conn: &Connection, dest: &Path) -> Result<(), StoreError> {
    let mut dest_conn = Connection::open(dest).map_err(StoreError::db)?;
    let backup = rusqlite::backup::Backup::new(conn, &mut dest_conn).map_err(StoreError::db)?;
    backup
        .run_to_completion(64, Duration::from_millis(0), None)
        .map_err(StoreError::db)?;
    Ok(())
}

pub fn prune_backups(dir: &Path, keep: usize) -> Result<(), StoreError> {
    let mut names: Vec<(String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(dir).map_err(StoreError::db)? {
        let entry = entry.map_err(StoreError::db)?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("duyarga-pre-") && name.ends_with(".db") {
            names.push((name, entry.path()));
        }
    }
    names.sort();
    while names.len() > keep {
        let (_, path) = names.remove(0);
        let _ = fs::remove_file(path);
    }
    Ok(())
}

/// Applies every pending migration. Returns the resulting schema version.
pub fn run_migrations(
    conn: &mut Connection,
    db_path: &Path,
    migrations: &[Migration],
    now: &str,
) -> Result<u32, StoreError> {
    let latest = latest_version(migrations);
    let current = current_version(conn)?;
    if current > latest {
        return Err(StoreError::schema_too_new(current, latest));
    }
    let pending: Vec<&Migration> = migrations
        .iter()
        .filter(|m| m.version > current)
        .collect();
    if pending.is_empty() {
        return Ok(current);
    }

    if current > 0 {
        let backups = backup_dir(db_path);
        fs::create_dir_all(&backups).map_err(StoreError::db)?;
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(StoreError::db)?;
        let dest = backups.join(format!(
            "duyarga-pre-{}-{}.db",
            current,
            compact_ts(now)
        ));
        backup_database(conn, &dest)?;
        prune_backups(&backups, BACKUP_KEEP)?;
    }

    for migration in pending {
        if migration.foreign_keys_off {
            conn.execute_batch("PRAGMA foreign_keys=OFF;")
                .map_err(|e| StoreError::migration(e.to_string()))?;
        }
        let result = apply_migration(conn, migration, now);
        if migration.foreign_keys_off {
            let restore = conn.execute_batch("PRAGMA foreign_keys=ON;");
            if result.is_ok() {
                restore.map_err(|e| StoreError::migration(e.to_string()))?;
            }
        }
        result?;
    }
    Ok(latest)
}

fn apply_migration(conn: &mut Connection, migration: &Migration, now: &str) -> Result<(), StoreError> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| StoreError::migration(e.to_string()))?;
    tx.execute_batch(migration.sql).map_err(|e| {
        StoreError::migration(format!(
            "migration {} ({}) failed: {}",
            migration.version, migration.name, e
        ))
    })?;
    if migration.foreign_keys_off {
        // Foreign-key integrity must hold before COMMIT (architecture §12.3-3).
        {
            let mut stmt = tx
                .prepare("PRAGMA foreign_key_check")
                .map_err(|e| StoreError::migration(e.to_string()))?;
            let mut rows = stmt.query([]).map_err(|e| StoreError::migration(e.to_string()))?;
            if let Some(row) = rows.next().map_err(|e| StoreError::migration(e.to_string()))? {
                let table: String = row.get(0).map_err(|e| StoreError::migration(e.to_string()))?;
                let rowid: Option<i64> = row.get(1).map_err(|e| StoreError::migration(e.to_string()))?;
                let parent: String = row.get(2).map_err(|e| StoreError::migration(e.to_string()))?;
                return Err(StoreError::migration(format!(
                    "migration {} ({}) foreign_key_check failed: table {table} row {rowid:?} references {parent}",
                    migration.version, migration.name
                )));
            }
        }
    }
    tx.execute(
        "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
        params![migration.version, migration.name, now],
    )
    .map_err(|e| StoreError::migration(e.to_string()))?;
    tx.commit()
        .map_err(|e| StoreError::migration(e.to_string()))?;
    Ok(())
}
