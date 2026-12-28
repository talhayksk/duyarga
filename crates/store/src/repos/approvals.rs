//! `approvals` repository: the single prepare → approve → execute gate (#08).

use crate::error::StoreError;
use crate::repos::{decode_cursor, encode_cursor};
use crate::rows::{ApprovalRow, NewApprovalRow, APPROVAL_COLUMNS};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub fn insert(conn: &Connection, a: &NewApprovalRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO approvals (id, session_id, kind, subject_type, subject_id, status, payload_json, payload_hash,
                                confirmations_json, client_request_id, requested_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6, ?7, ?8, ?9, ?10)",
        params![
            a.id,
            a.session_id,
            a.kind,
            a.subject_type,
            a.subject_id,
            a.payload_json,
            a.payload_hash,
            a.confirmations_json,
            a.client_request_id,
            a.requested_at,
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<ApprovalRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {APPROVAL_COLUMNS} FROM approvals WHERE id = ?1"),
            params![id],
            ApprovalRow::from_row,
        )
        .optional()?)
}

pub fn get_by_client_request(
    conn: &Connection,
    client_request_id: &str,
) -> Result<Option<ApprovalRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {APPROVAL_COLUMNS} FROM approvals WHERE client_request_id = ?1"),
            params![client_request_id],
            ApprovalRow::from_row,
        )
        .optional()?)
}

/// Pending approval opened for a subject (fix), newest first.
pub fn pending_for_subject(
    conn: &Connection,
    subject_type: &str,
    subject_id: &str,
) -> Result<Option<ApprovalRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {APPROVAL_COLUMNS} FROM approvals
                 WHERE subject_type = ?1 AND subject_id = ?2 AND status = 'pending'
                 ORDER BY requested_at DESC, id DESC LIMIT 1"
            ),
            params![subject_type, subject_id],
            ApprovalRow::from_row,
        )
        .optional()?)
}

/// Newest approval of any status opened for a subject (e.g. a generated test).
pub fn latest_for_subject(
    conn: &Connection,
    subject_type: &str,
    subject_id: &str,
) -> Result<Option<ApprovalRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {APPROVAL_COLUMNS} FROM approvals
                 WHERE subject_type = ?1 AND subject_id = ?2
                 ORDER BY requested_at DESC, id DESC LIMIT 1"
            ),
            params![subject_type, subject_id],
            ApprovalRow::from_row,
        )
        .optional()?)
}

#[derive(Debug, Serialize, Deserialize)]
struct ApprovalCursor {
    requested_at: String,
    id: String,
}

pub struct ApprovalPage {
    pub rows: Vec<ApprovalRow>,
    pub next_cursor: Option<String>,
    pub total: u32,
}

/// Lists approvals of a session newest-first, optionally filtered by status.
pub fn list(
    conn: &Connection,
    session_id: &str,
    status: Option<&str>,
    limit: u32,
    cursor: Option<&str>,
) -> Result<ApprovalPage, StoreError> {
    let limit = limit.clamp(1, 200);
    let total: i64 = match status {
        Some(s) => conn.query_row(
            "SELECT COUNT(*) FROM approvals WHERE session_id = ?1 AND status = ?2",
            params![session_id, s],
            |row| row.get(0),
        )?,
        None => conn.query_row(
            "SELECT COUNT(*) FROM approvals WHERE session_id = ?1",
            params![session_id],
            |row| row.get(0),
        )?,
    };
    let decoded = match cursor {
        Some(c) => Some(
            serde_json::from_str::<ApprovalCursor>(&decode_cursor(c)?)
                .map_err(|e| StoreError::invalid(format!("invalid cursor: {e}")))?,
        ),
        None => None,
    };
    let fetch = (limit + 1) as i64;
    let mut out: Vec<ApprovalRow> = Vec::new();
    match (status, decoded) {
        (None, None) => {
            let mut stmt = conn.prepare(&format!(
                "SELECT {APPROVAL_COLUMNS} FROM approvals WHERE session_id = ?1
                 ORDER BY requested_at DESC, id DESC LIMIT ?2"
            ))?;
            for row in stmt.query_map(params![session_id, fetch], ApprovalRow::from_row)? {
                out.push(row?);
            }
        }
        (Some(s), None) => {
            let mut stmt = conn.prepare(&format!(
                "SELECT {APPROVAL_COLUMNS} FROM approvals WHERE session_id = ?1 AND status = ?2
                 ORDER BY requested_at DESC, id DESC LIMIT ?3"
            ))?;
            for row in stmt.query_map(params![session_id, s, fetch], ApprovalRow::from_row)? {
                out.push(row?);
            }
        }
        (None, Some(c)) => {
            let mut stmt = conn.prepare(&format!(
                "SELECT {APPROVAL_COLUMNS} FROM approvals
                 WHERE session_id = ?1 AND ((requested_at < ?2) OR (requested_at = ?2 AND id < ?3))
                 ORDER BY requested_at DESC, id DESC LIMIT ?4"
            ))?;
            for row in stmt.query_map(params![session_id, c.requested_at, c.id, fetch], ApprovalRow::from_row)? {
                out.push(row?);
            }
        }
        (Some(s), Some(c)) => {
            let mut stmt = conn.prepare(&format!(
                "SELECT {APPROVAL_COLUMNS} FROM approvals
                 WHERE session_id = ?1 AND status = ?2
                   AND ((requested_at < ?3) OR (requested_at = ?3 AND id < ?4))
                 ORDER BY requested_at DESC, id DESC LIMIT ?5"
            ))?;
            for row in stmt.query_map(
                params![session_id, s, c.requested_at, c.id, fetch],
                ApprovalRow::from_row,
            )? {
                out.push(row?);
            }
        }
    }
    let next_cursor = if out.len() as u32 > limit {
        out.truncate(limit as usize);
        let last = out.last().expect("limit >= 1");
        Some(encode_cursor(
            &serde_json::to_string(&ApprovalCursor {
                requested_at: last.requested_at.clone(),
                id: last.id.clone(),
            })
            .expect("cursor serializes"),
        ))
    } else {
        None
    };
    Ok(ApprovalPage {
        rows: out,
        next_cursor,
        total: total as u32,
    })
}

/// Startup recovery (architecture §5.3-2): approvals left `approved` (but not
/// yet executed) by a crash become `invalidated` with reason `app_restarted`.
pub fn invalidate_approved_on_restart(conn: &Connection, now: &str) -> Result<u64, StoreError> {
    let changed = conn.execute(
        "UPDATE approvals SET status = 'invalidated', invalidated_reason = 'app_restarted',
                decided_at = COALESCE(decided_at, ?1)
         WHERE status = 'approved'",
        params![now],
    )?;
    Ok(changed as u64)
}

/// `pending → approved`; false when the row was no longer pending.
pub fn mark_approved(
    conn: &Connection,
    id: &str,
    decided_at: &str,
    decided_by: &str,
    confirmations_json: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE approvals SET status = 'approved', decided_at = ?2, decided_by = ?3,
                confirmations_json = COALESCE(?4, confirmations_json)
         WHERE id = ?1 AND status = 'pending'",
        params![id, decided_at, decided_by, confirmations_json],
    )?;
    Ok(changed == 1)
}

/// `pending → rejected`; false when the row was no longer pending.
pub fn mark_rejected(
    conn: &Connection,
    id: &str,
    decided_at: &str,
    decided_by: &str,
    confirmations_json: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE approvals SET status = 'rejected', decided_at = ?2, decided_by = ?3,
                confirmations_json = COALESCE(?4, confirmations_json)
         WHERE id = ?1 AND status = 'pending'",
        params![id, decided_at, decided_by, confirmations_json],
    )?;
    Ok(changed == 1)
}

/// `pending → cancelled`; false when the row was no longer pending.
pub fn mark_cancelled(conn: &Connection, id: &str, now: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE approvals SET status = 'cancelled', decided_at = ?2, invalidated_reason = 'cancelled_by_user'
         WHERE id = ?1 AND status = 'pending'",
        params![id, now],
    )?;
    Ok(changed == 1)
}

/// `pending → invalidated` (context changed); false when the row was no longer pending.
pub fn invalidate(conn: &Connection, id: &str, now: &str, reason: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE approvals SET status = 'invalidated', decided_at = ?2, invalidated_reason = ?3
         WHERE id = ?1 AND status = 'pending'",
        params![id, now, reason],
    )?;
    Ok(changed == 1)
}

/// `approved → executed`; false when the row was not approved.
pub fn mark_executed(
    conn: &Connection,
    id: &str,
    executed_at: &str,
    result_json: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE approvals SET status = 'executed', executed_at = ?2, result_json = ?3
         WHERE id = ?1 AND status = 'approved'",
        params![id, executed_at, result_json],
    )?;
    Ok(changed == 1)
}

/// `approved → failed`; false when the row was not approved.
pub fn mark_failed(
    conn: &Connection,
    id: &str,
    now: &str,
    reason: &str,
    result_json: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE approvals SET status = 'failed', executed_at = ?2, invalidated_reason = ?3, result_json = ?4
         WHERE id = ?1 AND status = 'approved'",
        params![id, now, reason, result_json],
    )?;
    Ok(changed == 1)
}

/// `pending -> invalidated` for every pending approval of a subject (e.g. an
/// auto-plan step whose params changed or whose plan was closed/rejected).
pub fn invalidate_pending_for_subject(
    conn: &Connection,
    subject_type: &str,
    subject_id: &str,
    now: &str,
    reason: &str,
) -> Result<u64, StoreError> {
    let changed = conn.execute(
        "UPDATE approvals SET status = 'invalidated', decided_at = ?3, invalidated_reason = ?4
         WHERE subject_type = ?1 AND subject_id = ?2 AND status = 'pending'",
        params![subject_type, subject_id, now, reason],
    )?;
    Ok(changed as u64)
}

/// Stores the executed result JSON on an already decided approval (git actions
/// write the action DTO after the action row exists, #21/#22).
pub fn set_result_json(conn: &Connection, id: &str, result_json: &str) -> Result<u64, StoreError> {
    let changed = conn.execute(
        "UPDATE approvals SET result_json = ?2 WHERE id = ?1",
        params![id, result_json],
    )?;
    Ok(changed as u64)
}

/// `pending -> failed` / `approved -> failed` (a blocked git action consumes
/// the pending approval as failed with the block reason, #21/#22).
pub fn mark_failed_from_pending(
    conn: &Connection,
    id: &str,
    now: &str,
    reason: &str,
    result_json: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE approvals SET status = 'failed', executed_at = ?2, invalidated_reason = ?3, result_json = ?4
         WHERE id = ?1 AND status IN ('pending','approved')",
        params![id, now, reason, result_json],
    )?;
    Ok(changed == 1)
}
