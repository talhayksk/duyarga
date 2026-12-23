//! `authorizations`, `active_runs`, `active_test_requests`, `active_test_evidence`
//! repositories (#11/#12 authorized active testing). Every SQL statement of the
//! active-testing tables lives here; the `active` crate never touches SQLite.

use crate::error::StoreError;
use crate::rows::*;
use rusqlite::{params, Connection, OptionalExtension};

// ---------------------------------------------------------------------------
// authorizations (one current row per workspace)
// ---------------------------------------------------------------------------

/// Saves the workspace's written authorization. The single row per workspace is
/// updated in place (same `id`) so past runs keep a valid FK; a new scope
/// changes `scope_hash`, which invalidates approvals prepared for the old scope.
pub fn upsert_authorization(
    conn: &Connection,
    a: &NewAuthorizationRow<'_>,
) -> Result<AuthorizationRow, StoreError> {
    conn.execute(
        "INSERT INTO authorizations (id, workspace_id, targets_json, scope_hash, statement_version,
                                     confirm_ownership, confirm_terms, accepted_by, accepted_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, 1, ?6, ?7)
         ON CONFLICT(workspace_id) DO UPDATE SET
             targets_json = excluded.targets_json,
             scope_hash = excluded.scope_hash,
             statement_version = excluded.statement_version,
             confirm_ownership = 1,
             confirm_terms = 1,
             accepted_by = excluded.accepted_by,
             accepted_at = excluded.accepted_at",
        params![
            a.id,
            a.workspace_id,
            a.targets_json,
            a.scope_hash,
            a.statement_version,
            a.accepted_by,
            a.accepted_at,
        ],
    )?;
    get_authorization(conn, a.workspace_id)?
        .ok_or_else(|| StoreError::new(crate::StoreErrorKind::NotFound, "authorization row missing after upsert"))
}

pub fn get_authorization(conn: &Connection, workspace_id: &str) -> Result<Option<AuthorizationRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {AUTHORIZATION_COLUMNS} FROM authorizations WHERE workspace_id = ?1"),
            params![workspace_id],
            AuthorizationRow::from_row,
        )
        .optional()?)
}

pub fn get_authorization_by_id(conn: &Connection, id: &str) -> Result<Option<AuthorizationRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {AUTHORIZATION_COLUMNS} FROM authorizations WHERE id = ?1"),
            params![id],
            AuthorizationRow::from_row,
        )
        .optional()?)
}

// ---------------------------------------------------------------------------
// active_runs
// ---------------------------------------------------------------------------

pub fn insert_run(conn: &Connection, r: &NewActiveRunRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO active_runs (id, session_id, workspace_id, authorization_id, approval_id, scope_hash,
                                  check_classes_json, budget_requests, rate_limit_per_sec, protected_paths_json,
                                  reflection_probes_json, status, stop_reason, requests_sent, findings_count,
                                  last_request_summary, started_at, finished_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'running', NULL, 0, 0, NULL, ?12, NULL)",
        params![
            r.id,
            r.session_id,
            r.workspace_id,
            r.authorization_id,
            r.approval_id,
            r.scope_hash,
            r.check_classes_json,
            r.budget_requests as i64,
            r.rate_limit_per_sec as i64,
            r.protected_paths_json,
            r.reflection_probes_json,
            r.started_at,
        ],
    )?;
    Ok(())
}

pub fn get_run(conn: &Connection, id: &str) -> Result<Option<ActiveRunRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {ACTIVE_RUN_COLUMNS} FROM active_runs WHERE id = ?1"),
            params![id],
            ActiveRunRow::from_row,
        )
        .optional()?)
}

/// Runs of one session, newest first.
pub fn list_runs_for_session(conn: &Connection, session_id: &str) -> Result<Vec<ActiveRunRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {ACTIVE_RUN_COLUMNS} FROM active_runs WHERE session_id = ?1
         ORDER BY started_at DESC, id DESC"
    ))?;
    let rows = stmt.query_map(params![session_id], ActiveRunRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Unconditional progress update after a request was sent (also recorded when
/// the run is already being stopped: the request really went out).
pub fn update_progress(
    conn: &Connection,
    run_id: &str,
    requests_sent: u32,
    last_request_summary: &str,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE active_runs SET requests_sent = ?2, last_request_summary = ?3 WHERE id = ?1",
        params![run_id, requests_sent as i64, last_request_summary],
    )?;
    Ok(())
}

pub fn increment_findings_count(conn: &Connection, run_id: &str) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE active_runs SET findings_count = findings_count + 1 WHERE id = ?1",
        params![run_id],
    )?;
    Ok(())
}

/// Terminal transition from the run task; false when the row is no longer
/// `running` (e.g. `run.stop` already finalised it).
pub fn finish_run(
    conn: &Connection,
    run_id: &str,
    status: &str,
    stop_reason: Option<&str>,
    finished_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE active_runs SET status = ?2, stop_reason = ?3, finished_at = ?4
         WHERE id = ?1 AND status = 'running'",
        params![run_id, status, stop_reason, finished_at],
    )?;
    Ok(changed == 1)
}

/// User stop: `running → stopped` with `stop_reason='stopped_by_user'`.
pub fn mark_stopped(conn: &Connection, run_id: &str, stop_reason: &str, finished_at: &str) -> Result<bool, StoreError> {
    finish_run(conn, run_id, "stopped", Some(stop_reason), finished_at)
}

/// Startup recovery: runs left `running` by a crash/exit never resume sending
/// requests; they become `failed` with reason `interrupted` (requests sent and
/// scope record stay). Pending approvals are untouched (they never time out).
pub fn recover_running(conn: &Connection, now: &str) -> Result<u64, StoreError> {
    let changed = conn.execute(
        "UPDATE active_runs SET status = 'failed', stop_reason = 'interrupted',
                finished_at = COALESCE(finished_at, ?1)
         WHERE status = 'running'",
        params![now],
    )?;
    Ok(changed as u64)
}

// ---------------------------------------------------------------------------
// active_test_requests
// ---------------------------------------------------------------------------

pub fn insert_request(conn: &Connection, r: &NewActiveRequestRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO active_test_requests (id, run_id, seq, check_class, method, url, host,
                                           request_summary_json, response_summary_json, status_code,
                                           duration_ms, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            r.id,
            r.run_id,
            r.seq as i64,
            r.check_class,
            r.method,
            r.url,
            r.host,
            r.request_summary_json,
            r.response_summary_json,
            r.status_code.map(|s| s as i64),
            r.duration_ms.map(|d| d as i64),
            r.created_at,
        ],
    )?;
    Ok(())
}

pub fn get_request(conn: &Connection, id: &str) -> Result<Option<ActiveRequestRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {ACTIVE_REQUEST_COLUMNS} FROM active_test_requests WHERE id = ?1"),
            params![id],
            ActiveRequestRow::from_row,
        )
        .optional()?)
}

pub fn request_by_seq(conn: &Connection, run_id: &str, seq: u32) -> Result<Option<ActiveRequestRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {ACTIVE_REQUEST_COLUMNS} FROM active_test_requests WHERE run_id = ?1 AND seq = ?2"),
            params![run_id, seq as i64],
            ActiveRequestRow::from_row,
        )
        .optional()?)
}

/// Requests of one run, oldest first (report and evidence views).
pub fn list_requests_for_run(conn: &Connection, run_id: &str) -> Result<Vec<ActiveRequestRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {ACTIVE_REQUEST_COLUMNS} FROM active_test_requests WHERE run_id = ?1 ORDER BY seq ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![run_id], ActiveRequestRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// active_test_evidence
// ---------------------------------------------------------------------------

pub fn insert_evidence(conn: &Connection, e: &NewActiveEvidenceRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO active_test_evidence (id, run_id, request_id, finding_id, check_class, summary,
                                           reproduction_steps_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            e.id,
            e.run_id,
            e.request_id,
            e.finding_id,
            e.check_class,
            e.summary,
            e.reproduction_steps_json,
            e.created_at,
        ],
    )?;
    Ok(())
}

const EVIDENCE_VIEW_SELECT: &str = "SELECT e.id AS evidence_id, e.run_id AS run_id, e.finding_id AS finding_id, \
e.check_class AS check_class, e.summary AS summary, e.reproduction_steps_json AS reproduction_steps_json, \
e.created_at AS created_at, r.method AS method, r.url AS url, r.request_summary_json AS request_summary_json, \
r.response_summary_json AS response_summary_json \
FROM active_test_evidence e LEFT JOIN active_test_requests r ON r.id = e.request_id";

/// Evidence of one finding (for `findings.get` on active-origin findings).
pub fn evidence_for_finding(
    conn: &Connection,
    finding_id: &str,
) -> Result<Option<ActiveEvidenceViewRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("{EVIDENCE_VIEW_SELECT} WHERE e.finding_id = ?1"),
            params![finding_id],
            ActiveEvidenceViewRow::from_row,
        )
        .optional()?)
}

/// Evidenced findings of one run, in the order the findings were recorded.
pub fn evidence_for_run(conn: &Connection, run_id: &str) -> Result<Vec<ActiveEvidenceViewRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "{EVIDENCE_VIEW_SELECT} WHERE e.run_id = ?1 ORDER BY e.created_at ASC, e.id ASC"
    ))?;
    let rows = stmt.query_map(params![run_id], ActiveEvidenceViewRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Evidence rows of all findings of one session (report active-test section).
pub fn evidence_for_session(
    conn: &Connection,
    session_id: &str,
) -> Result<Vec<ActiveEvidenceViewRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "{EVIDENCE_VIEW_SELECT} JOIN findings f ON f.id = e.finding_id \
         WHERE f.session_id = ?1 ORDER BY e.created_at ASC, e.id ASC"
    ))?;
    let rows = stmt.query_map(params![session_id], ActiveEvidenceViewRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
