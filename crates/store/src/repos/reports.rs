//! `reports` repository (#10): exported report records plus the read-only
//! session snapshot the report crate builds the content model from.

use crate::error::StoreError;
use crate::repos::scans::SCAN_COLUMNS;
use crate::repos::{kb, sessions, workspaces};
use crate::rows::*;
use rusqlite::{params, Connection, OptionalExtension};

pub fn insert(conn: &Connection, r: &NewReportRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO reports (id, session_id, format, target_path, bytes, sha256, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            r.id,
            r.session_id,
            r.format,
            r.target_path,
            r.bytes as i64,
            r.sha256,
            r.created_at,
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<ReportRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {REPORT_COLUMNS} FROM reports WHERE id = ?1"),
            params![id],
            ReportRow::from_row,
        )
        .optional()?)
}

/// Exported reports of a session, oldest first.
pub fn for_session(conn: &Connection, session_id: &str) -> Result<Vec<ReportRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {REPORT_COLUMNS} FROM reports WHERE session_id = ?1 ORDER BY created_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![session_id], ReportRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Read-only snapshot of everything the evidence report needs for one session
/// (ticket #10). All ordering is deterministic; no AI context content is read.
pub struct SessionReportData {
    pub session: SessionRow,
    pub workspace: WorkspaceRow,
    pub scans: Vec<ScanRow>,
    pub findings: Vec<FindingRow>,
    pub decisions: Vec<DecisionRow>,
    pub fixes: Vec<FixRow>,
    pub approvals: Vec<ApprovalRow>,
    pub ai_calls: Vec<AiCallRow>,
    pub snapshots: Vec<SnapshotRow>,
    pub update_runs: Vec<UpdateRunRow>,
    /// Active test runs of the session (#11/#12).
    pub active_runs: Vec<ActiveRunRow>,
    /// Current written authorization of the session's workspace (0..1 rows).
    pub active_authorizations: Vec<AuthorizationRow>,
    /// Evidenced active-test findings of the session (with their request).
    pub active_evidence: Vec<ActiveEvidenceViewRow>,
    /// Test runs of the session (#13/#15), oldest first.
    pub test_runs: Vec<TestRunRow>,
    /// Results of those runs, in run then result order.
    pub test_results: Vec<TestResultRow>,
    /// Generated test proposals of the session (#14), oldest first.
    pub generated_tests: Vec<GeneratedTestRow>,
    /// Package updates of the session (#19/#20), oldest first.
    pub updates: Vec<UpdateRow>,
    /// Executed git actions of the session (#21/#22), oldest first.
    pub git_actions: Vec<GitActionRow>,
    /// Pull request records of the session (#22), oldest PR first.
    pub pr_records: Vec<PrRecordRow>,
    /// Auto plans of the session (#23), oldest first.
    pub auto_plans: Vec<AutoPlanRow>,
    /// Steps of those auto plans, plan order then step order.
    pub auto_plan_steps: Vec<AutoPlanStepRow>,
}

fn query_rows<T>(
    conn: &Connection,
    sql: &str,
    session_id: &str,
    map: fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, StoreError> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![session_id], map)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn load_session_report(
    conn: &Connection,
    session_id: &str,
) -> Result<Option<SessionReportData>, StoreError> {
    let Some(session) = sessions::get(conn, session_id)? else {
        return Ok(None);
    };
    let workspace = workspaces::get(conn, &session.workspace_id)?.ok_or_else(|| {
        StoreError::new(
            crate::error::StoreErrorKind::NotFound,
            format!("workspace {} of session {session_id} is missing", session.workspace_id),
        )
    })?;
    let scans = query_rows(
        conn,
        &format!("SELECT {SCAN_COLUMNS} FROM scans WHERE session_id = ?1 ORDER BY started_at ASC, id ASC"),
        session_id,
        ScanRow::from_row,
    )?;
    let findings = query_rows(
        conn,
        &format!(
            "SELECT {FINDING_COLUMNS} FROM findings WHERE session_id = ?1 \
             ORDER BY CASE severity WHEN 'critical' THEN 5 WHEN 'high' THEN 4 WHEN 'medium' THEN 3 \
                  WHEN 'low' THEN 2 WHEN 'info' THEN 1 ELSE 0 END DESC, fingerprint ASC, id ASC"
        ),
        session_id,
        FindingRow::from_row,
    )?;
    let decisions = query_rows(
        conn,
        &format!(
            "SELECT {DECISION_COLUMNS} FROM finding_decisions WHERE session_id = ?1 \
             ORDER BY decided_at ASC, id ASC"
        ),
        session_id,
        DecisionRow::from_row,
    )?;
    let fixes = query_rows(
        conn,
        &format!("SELECT {FIX_COLUMNS} FROM fixes WHERE session_id = ?1 ORDER BY created_at ASC, id ASC"),
        session_id,
        FixRow::from_row,
    )?;
    let approvals = query_rows(
        conn,
        &format!(
            "SELECT {APPROVAL_COLUMNS} FROM approvals WHERE session_id = ?1 ORDER BY requested_at ASC, id ASC"
        ),
        session_id,
        ApprovalRow::from_row,
    )?;
    let ai_calls = query_rows(
        conn,
        &format!(
            "SELECT {AI_CALL_COLUMNS} FROM ai_calls WHERE session_id = ?1 ORDER BY created_at ASC, id ASC"
        ),
        session_id,
        AiCallRow::from_row,
    )?;
    let snapshots = query_rows(
        conn,
        &format!(
            "SELECT {SNAPSHOT_COLUMNS} FROM snapshots WHERE session_id = ?1 ORDER BY created_at ASC, id ASC"
        ),
        session_id,
        SnapshotRow::from_row,
    )?;
    let update_runs = kb::list_update_runs(conn, 200)?;
    let active_runs = crate::repos::active::list_runs_for_session(conn, session_id)?;
    let active_authorizations = match crate::repos::active::get_authorization(conn, &session.workspace_id)? {
        Some(row) => vec![row],
        None => Vec::new(),
    };
    let active_evidence = crate::repos::active::evidence_for_session(conn, session_id)?;
    let test_runs = crate::repos::tests::runs_for_session(conn, session_id)?;
    let test_results = crate::repos::tests::results_for_session(conn, session_id)?;
    let generated_tests = crate::repos::generated::list_for_session(conn, session_id)?;
    let updates = query_rows(
        conn,
        &format!(
            "SELECT {UPDATE_COLUMNS} FROM updates WHERE session_id = ?1 ORDER BY created_at ASC, id ASC"
        ),
        session_id,
        UpdateRow::from_row,
    )?;
    let git_actions = crate::repos::git::list_git_actions_for_session(conn, session_id)?;
    let pr_records = crate::repos::git::list_prs_for_session(conn, session_id)?;
    let auto_plans = crate::repos::auto_plan::plans_for_session(conn, session_id)?;
    let auto_plan_steps = crate::repos::auto_plan::steps_for_session(conn, session_id)?;
    Ok(Some(SessionReportData {
        session,
        workspace,
        scans,
        findings,
        decisions,
        fixes,
        approvals,
        ai_calls,
        snapshots,
        update_runs,
        active_runs,
        active_authorizations,
        active_evidence,
        test_runs,
        test_results,
        generated_tests,
        updates,
        git_actions,
        pr_records,
        auto_plans,
        auto_plan_steps,
    }))
}
