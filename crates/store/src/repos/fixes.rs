//! `fixes` repository (#08).

use crate::error::StoreError;
use crate::rows::{FixRow, NewFixRow, FIX_COLUMNS};
use rusqlite::{params, Connection, OptionalExtension};

pub fn insert(conn: &Connection, f: &NewFixRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO fixes (id, session_id, finding_id, test_result_id, update_id, origin, ai_call_id, state,
                            base_manifest_json, files_json, diff_json, summary_added, summary_removed,
                            guard_result, touches_tests, test_expectation_changed, created_at, root_cause)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
        params![
            f.id,
            f.session_id,
            f.finding_id,
            f.test_result_id,
            f.update_id,
            f.origin,
            f.ai_call_id,
            f.state,
            f.base_manifest_json,
            f.files_json,
            f.diff_json,
            f.summary_added as i64,
            f.summary_removed as i64,
            f.guard_result,
            if f.touches_tests { 1 } else { 0 },
            if f.test_expectation_changed { 1 } else { 0 },
            f.created_at,
            f.root_cause,
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<FixRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {FIX_COLUMNS} FROM fixes WHERE id = ?1"),
            params![id],
            FixRow::from_row,
        )
        .optional()?)
}

/// Attaches an approval row to a proposed fix (only while still `proposed`).
pub fn set_approval(conn: &Connection, id: &str, approval_id: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE fixes SET approval_id = ?2 WHERE id = ?1 AND state = 'proposed'",
        params![id, approval_id],
    )?;
    Ok(changed == 1)
}

pub fn mark_rejected(conn: &Connection, id: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE fixes SET state = 'rejected' WHERE id = ?1 AND state = 'proposed'",
        params![id],
    )?;
    Ok(changed == 1)
}

pub fn mark_invalidated(conn: &Connection, id: &str, reason: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE fixes SET state = 'invalidated', invalidated_reason = ?2 WHERE id = ?1 AND state = 'proposed'",
        params![id, reason],
    )?;
    Ok(changed == 1)
}

pub fn mark_applied(
    conn: &Connection,
    id: &str,
    approval_id: &str,
    snapshot_id: &str,
    applied_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE fixes SET state = 'applied', approval_id = ?2, snapshot_id = ?3, applied_at = ?4
         WHERE id = ?1 AND state = 'proposed'",
        params![id, approval_id, snapshot_id, applied_at],
    )?;
    Ok(changed == 1)
}

pub fn mark_failed(conn: &Connection, id: &str, reason: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE fixes SET state = 'failed', invalidated_reason = ?2 WHERE id = ?1 AND state = 'proposed'",
        params![id, reason],
    )?;
    Ok(changed == 1)
}

pub fn mark_rescan(conn: &Connection, id: &str, scan_id: &str, outcome: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE fixes SET rescan_scan_id = ?2, rescan_outcome = ?3 WHERE id = ?1 AND state = 'applied'",
        params![id, scan_id, outcome],
    )?;
    Ok(changed == 1)
}

/// Records an `unverified` rescan outcome when no rescan row could be created
/// (e.g. another scan held the single running slot).
pub fn set_rescan_outcome(conn: &Connection, id: &str, outcome: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE fixes SET rescan_outcome = ?2 WHERE id = ?1 AND state = 'applied'",
        params![id, outcome],
    )?;
    Ok(changed == 1)
}

pub fn set_test_expectation_changed(conn: &Connection, id: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE fixes SET test_expectation_changed = 1 WHERE id = ?1",
        params![id],
    )?;
    Ok(changed == 1)
}

pub fn mark_reverted(conn: &Connection, id: &str, reverted_at: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE fixes SET state = 'reverted', reverted_at = ?2 WHERE id = ?1 AND state = 'applied'",
        params![id, reverted_at],
    )?;
    Ok(changed == 1)
}

/// Latest fix linked to a package update (`origin='ai_update_fix'`, #20).
pub fn latest_for_update(conn: &Connection, update_id: &str) -> Result<Option<FixRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {FIX_COLUMNS} FROM fixes WHERE update_id = ?1 ORDER BY created_at DESC, id DESC LIMIT 1"
            ),
            params![update_id],
            FixRow::from_row,
        )
        .optional()?)
}

/// All fixes linked to a package update, oldest first (#20).
pub fn list_for_update(conn: &Connection, update_id: &str) -> Result<Vec<FixRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {FIX_COLUMNS} FROM fixes WHERE update_id = ?1 ORDER BY created_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![update_id], FixRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Records the single-test rerun of an applied test fix (#16): run id, outcome
/// (`passed | failed | skipped`), optional note and the verification outcome
/// (`verified | still_open | unverified`).
pub fn set_rerun(
    conn: &Connection,
    id: &str,
    rerun_run_id: Option<&str>,
    rerun_outcome: Option<&str>,
    rerun_note: Option<&str>,
    rescan_outcome: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE fixes SET rerun_run_id = ?2, rerun_outcome = ?3, rerun_note = ?4, rescan_outcome = ?5
         WHERE id = ?1 AND state = 'applied'",
        params![id, rerun_run_id, rerun_outcome, rerun_note, rescan_outcome],
    )?;
    Ok(changed == 1)
}
