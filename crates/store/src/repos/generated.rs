//! `generated_tests` repository (#14): AI-generated .NET test proposals, their
//! `test_write` approval, snapshot, auto-run link and state transitions.
//! State machine: `proposed → approved_written | rejected | failed` (terminal
//! states never go back; cancelling an approval keeps the proposal `proposed`).

use crate::error::StoreError;
use crate::rows::{
    GeneratedTestRow, NewGeneratedTestRow, GENERATED_TEST_COLUMNS,
};
use rusqlite::{params, Connection, OptionalExtension};

pub fn insert(conn: &Connection, g: &NewGeneratedTestRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO generated_tests (id, session_id, workspace_id, target, ai_call_id, selection_json,
                                      files_json, state, guard_result, test_expectation_changed,
                                      expectation_change_files_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            g.id,
            g.session_id,
            g.workspace_id,
            g.target,
            g.ai_call_id,
            g.selection_json,
            g.files_json,
            g.state,
            g.guard_result,
            if g.test_expectation_changed { 1 } else { 0 },
            g.expectation_change_files_json,
            g.created_at,
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<GeneratedTestRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {GENERATED_TEST_COLUMNS} FROM generated_tests WHERE id = ?1"),
            params![id],
            GeneratedTestRow::from_row,
        )
        .optional()?)
}

/// Attaches a pending `test_write` approval to a proposed row.
pub fn set_approval(conn: &Connection, id: &str, approval_id: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE generated_tests SET approval_id = ?2 WHERE id = ?1 AND state = 'proposed'",
        params![id, approval_id],
    )?;
    Ok(changed == 1)
}

/// `proposed → approved_written` with snapshot and optional auto-run id.
pub fn mark_approved_written(
    conn: &Connection,
    id: &str,
    approval_id: &str,
    snapshot_id: &str,
    written_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE generated_tests SET state = 'approved_written', approval_id = ?2, snapshot_id = ?3,
                written_at = ?4
         WHERE id = ?1 AND state = 'proposed'",
        params![id, approval_id, snapshot_id, written_at],
    )?;
    Ok(changed == 1)
}

/// Records the automatically started `generated_tests` test run.
pub fn set_run(conn: &Connection, id: &str, run_id: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE generated_tests SET run_id = ?2 WHERE id = ?1",
        params![id, run_id],
    )?;
    Ok(changed == 1)
}

pub fn mark_rejected(conn: &Connection, id: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE generated_tests SET state = 'rejected' WHERE id = ?1 AND state = 'proposed'",
        params![id],
    )?;
    Ok(changed == 1)
}

pub fn mark_failed(conn: &Connection, id: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE generated_tests SET state = 'failed' WHERE id = ?1 AND state = 'proposed'",
        params![id],
    )?;
    Ok(changed == 1)
}

/// Proposals of one session, oldest first (report section).
pub fn list_for_session(
    conn: &Connection,
    session_id: &str,
) -> Result<Vec<GeneratedTestRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {GENERATED_TEST_COLUMNS} FROM generated_tests WHERE session_id = ?1
         ORDER BY created_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![session_id], GeneratedTestRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
