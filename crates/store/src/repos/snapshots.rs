//! `snapshots` repository: rollback points created before every workspace write (#08).

use crate::error::StoreError;
use crate::rows::{NewSnapshotRow, SnapshotRow, SNAPSHOT_COLUMNS};
use rusqlite::{params, Connection, OptionalExtension};

pub fn insert(conn: &Connection, s: &NewSnapshotRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO snapshots (id, session_id, workspace_id, purpose, ref_id, dir_path, manifest_json,
                                file_count, bytes, state, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'available', ?10)",
        params![
            s.id,
            s.session_id,
            s.workspace_id,
            s.purpose,
            s.ref_id,
            s.dir_path,
            s.manifest_json,
            s.file_count as i64,
            s.bytes as i64,
            s.created_at,
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<SnapshotRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {SNAPSHOT_COLUMNS} FROM snapshots WHERE id = ?1"),
            params![id],
            SnapshotRow::from_row,
        )
        .optional()?)
}

/// Replaces the stored manifest while the snapshot is still available (the
/// package update run records the after-state hashes once verification ends).
pub fn set_manifest(conn: &Connection, id: &str, manifest_json: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE snapshots SET manifest_json = ?2 WHERE id = ?1 AND state = 'available'",
        params![id, manifest_json],
    )?;
    Ok(changed == 1)
}

pub fn mark_restored(conn: &Connection, id: &str, restored_at: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE snapshots SET state = 'restored', restored_at = ?2 WHERE id = ?1 AND state = 'available'",
        params![id, restored_at],
    )?;
    Ok(changed == 1)
}

pub fn mark_failed(conn: &Connection, id: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE snapshots SET state = 'failed' WHERE id = ?1 AND state = 'available'",
        params![id],
    )?;
    Ok(changed == 1)
}
