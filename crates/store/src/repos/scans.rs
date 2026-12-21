use crate::error::StoreError;
use crate::repos::{decode_cursor, encode_cursor};
use crate::rows::ScanRow;
use duyarga_contract::vocab::{ScanKind, ScanTrigger};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const SCAN_COLUMNS: &str = "id, session_id, workspace_id, kind, trigger, parents_json, status, started_at, finished_at, \
duration_ms, files_total, files_scanned, files_skipped_json, kb_snapshot_version, rule_pack_versions_json, summary_json, \
error_code, error_message";

pub struct NewScan<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub workspace_id: &'a str,
    pub kind: ScanKind,
    pub trigger: ScanTrigger,
    pub parents_json: Option<&'a str>,
    pub started_at: &'a str,
    pub kb_snapshot_version: &'a str,
    pub rule_pack_versions_json: &'a str,
}

pub struct CompleteScan<'a> {
    pub id: &'a str,
    pub finished_at: &'a str,
    pub duration_ms: u64,
    pub files_total: u32,
    pub files_scanned: u32,
    pub files_skipped_json: &'a str,
    pub summary_json: &'a str,
}

pub fn insert_running(conn: &Connection, s: &NewScan<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO scans (id, session_id, workspace_id, kind, trigger, parents_json, status, started_at, finished_at,
                            duration_ms, files_total, files_scanned, files_skipped_json, kb_snapshot_version,
                            rule_pack_versions_json, summary_json, error_code, error_message)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running', ?7, NULL, NULL, NULL, NULL, NULL, ?8, ?9, NULL, NULL, NULL)",
        params![
            s.id,
            s.session_id,
            s.workspace_id,
            s.kind.as_str(),
            s.trigger.as_str(),
            s.parents_json,
            s.started_at,
            s.kb_snapshot_version,
            s.rule_pack_versions_json,
        ],
    )?;
    Ok(())
}

/// Completes a running scan. Returns false when the scan is no longer `running`
/// (cancelled or interrupted meanwhile) — the caller must then roll back.
pub fn complete_running(conn: &Connection, c: &CompleteScan<'_>) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE scans SET status = 'completed', finished_at = ?2, duration_ms = ?3, files_total = ?4,
               files_scanned = ?5, files_skipped_json = ?6, summary_json = ?7
         WHERE id = ?1 AND status = 'running'",
        params![
            c.id,
            c.finished_at,
            c.duration_ms as i64,
            c.files_total as i64,
            c.files_scanned as i64,
            c.files_skipped_json,
            c.summary_json,
        ],
    )?;
    Ok(changed == 1)
}

/// Marks a running scan as cancelled (no partial findings are persisted).
pub fn mark_cancelled(
    conn: &Connection,
    id: &str,
    finished_at: &str,
    duration_ms: Option<u64>,
    files_total: Option<u32>,
    files_scanned: Option<u32>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE scans SET status = 'cancelled', finished_at = ?2, duration_ms = ?3, files_total = ?4, files_scanned = ?5
         WHERE id = ?1 AND status = 'running'",
        params![
            id,
            finished_at,
            duration_ms.map(|v| v as i64),
            files_total.map(|v| v as i64),
            files_scanned.map(|v| v as i64),
        ],
    )?;
    Ok(changed == 1)
}

pub fn mark_failed(
    conn: &Connection,
    id: &str,
    finished_at: &str,
    error_code: &str,
    error_message: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE scans SET status = 'failed', finished_at = ?2, error_code = ?3, error_message = ?4
         WHERE id = ?1 AND status = 'running'",
        params![id, finished_at, error_code, error_message],
    )?;
    Ok(changed == 1)
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<ScanRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {SCAN_COLUMNS} FROM scans WHERE id = ?1"),
            params![id],
            ScanRow::from_row,
        )
        .optional()?)
}

pub fn latest_for_workspace(conn: &Connection, workspace_id: &str) -> Result<Option<ScanRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {SCAN_COLUMNS} FROM scans WHERE workspace_id = ?1 ORDER BY started_at DESC, id DESC LIMIT 1"
            ),
            params![workspace_id],
            ScanRow::from_row,
        )
        .optional()?)
}

#[derive(Debug, Serialize, Deserialize)]
struct ScanCursor {
    started_at: String,
    id: String,
}

/// Lists scans newest-first with a stable `(started_at, id)` cursor.
pub fn list(
    conn: &Connection,
    limit: u32,
    cursor: Option<&str>,
) -> Result<(Vec<ScanRow>, Option<String>), StoreError> {
    let limit = limit.clamp(1, 200);
    let decoded = match cursor {
        Some(c) => Some(
            serde_json::from_str::<ScanCursor>(&decode_cursor(c)?)
                .map_err(|e| StoreError::invalid(format!("invalid cursor: {e}")))?,
        ),
        None => None,
    };
    let fetch = (limit + 1) as i64;
    let mut out: Vec<ScanRow> = Vec::new();
    match decoded {
        None => {
            let mut stmt = conn.prepare(&format!(
                "SELECT {SCAN_COLUMNS} FROM scans ORDER BY started_at DESC, id DESC LIMIT ?1"
            ))?;
            let rows = stmt.query_map(params![fetch], ScanRow::from_row)?;
            for row in rows {
                out.push(row?);
            }
        }
        Some(c) => {
            let mut stmt = conn.prepare(&format!(
                "SELECT {SCAN_COLUMNS} FROM scans
                 WHERE (started_at < ?1) OR (started_at = ?1 AND id < ?2)
                 ORDER BY started_at DESC, id DESC LIMIT ?3"
            ))?;
            let rows = stmt.query_map(params![c.started_at, c.id, fetch], ScanRow::from_row)?;
            for row in rows {
                out.push(row?);
            }
        }
    }
    let next_cursor = if out.len() as u32 > limit {
        out.truncate(limit as usize);
        let last = out.last().expect("limit >= 1");
        Some(encode_cursor(
            &serde_json::to_string(&ScanCursor {
                started_at: last.started_at.clone(),
                id: last.id.clone(),
            })
            .expect("cursor serializes"),
        ))
    } else {
        None
    };
    Ok((out, next_cursor))
}

/// Startup recovery (architecture §3.4): scans left `running` by a crash become
/// `interrupted` with no partial results (findings are only written in the
/// completion transaction, so none exist for them).
pub fn recover_interrupted(conn: &Connection, now: &str) -> Result<u64, StoreError> {
    let changed = conn.execute(
        "UPDATE scans SET status = 'interrupted', finished_at = ?1, error_code = 'APP_RESTARTED',
               error_message = 'The application stopped while the scan was running.'
         WHERE status = 'running'",
        params![now],
    )?;
    Ok(changed as u64)
}


