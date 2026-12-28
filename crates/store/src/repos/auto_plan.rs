//! `auto_plans` and `auto_plan_steps` repositories (#23, architecture �4.5).

use crate::error::StoreError;
use crate::rows::*;
use rusqlite::{params, Connection, OptionalExtension};

pub fn insert_plan(conn: &Connection, p: &NewAutoPlanRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO auto_plans (id, session_id, state, base_head_sha, created_at, closed_at, close_reason)
         VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL)",
        params![p.id, p.session_id, p.state, p.base_head_sha, p.created_at],
    )?;
    Ok(())
}

pub fn get_plan(conn: &Connection, id: &str) -> Result<Option<AutoPlanRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {AUTO_PLAN_COLUMNS} FROM auto_plans WHERE id = ?1"),
            params![id],
            AutoPlanRow::from_row,
        )
        .optional()?)
}

/// Plans of a session, oldest first.
pub fn plans_for_session(conn: &Connection, session_id: &str) -> Result<Vec<AutoPlanRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {AUTO_PLAN_COLUMNS} FROM auto_plans WHERE session_id = ?1 ORDER BY created_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![session_id], AutoPlanRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Plans of a session that are still active (`proposed` | `in_progress`), newest first.
pub fn active_plans_for_session(conn: &Connection, session_id: &str) -> Result<Vec<AutoPlanRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {AUTO_PLAN_COLUMNS} FROM auto_plans
         WHERE session_id = ?1 AND state IN ('proposed','in_progress')
         ORDER BY created_at DESC, id DESC"
    ))?;
    let rows = stmt.query_map(params![session_id], AutoPlanRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Plans of every session of a workspace, oldest first (used by `auto_plans` lookups).
pub fn plans_for_workspace(conn: &Connection, workspace_id: &str) -> Result<Vec<AutoPlanRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT p.id, p.session_id, p.state, p.base_head_sha, p.created_at, p.closed_at, p.close_reason
         FROM auto_plans p JOIN sessions s ON s.id = p.session_id
         WHERE s.workspace_id = ?1 ORDER BY p.created_at ASC, p.id ASC"
    ))?;
    let rows = stmt.query_map(params![workspace_id], AutoPlanRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn update_plan_state(
    conn: &Connection,
    id: &str,
    state: &str,
    closed_at: Option<&str>,
    close_reason: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE auto_plans SET state = ?2, closed_at = COALESCE(?3, closed_at), close_reason = COALESCE(?4, close_reason)
         WHERE id = ?1",
        params![id, state, closed_at, close_reason],
    )?;
    Ok(changed == 1)
}

pub fn insert_step(conn: &Connection, s: &NewAutoPlanStepRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO auto_plan_steps (id, plan_id, ord, kind, params_json, params_edited, state,
                                      approval_id, git_action_id, error_message, result_summary)
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, NULL, NULL, NULL, NULL)",
        params![s.id, s.plan_id, s.ord, s.kind, s.params_json, s.state],
    )?;
    Ok(())
}

pub fn get_step(conn: &Connection, id: &str) -> Result<Option<AutoPlanStepRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {AUTO_PLAN_STEP_COLUMNS} FROM auto_plan_steps WHERE id = ?1"),
            params![id],
            AutoPlanStepRow::from_row,
        )
        .optional()?)
}

pub fn steps_for_plan(conn: &Connection, plan_id: &str) -> Result<Vec<AutoPlanStepRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {AUTO_PLAN_STEP_COLUMNS} FROM auto_plan_steps WHERE plan_id = ?1 ORDER BY ord ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![plan_id], AutoPlanStepRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// All steps of the plans of a session, plan order then step order (report data).
pub fn steps_for_session(conn: &Connection, session_id: &str) -> Result<Vec<AutoPlanStepRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT s.id, s.plan_id, s.ord, s.kind, s.params_json, s.params_edited, s.state,
                s.approval_id, s.git_action_id, s.error_message, s.result_summary
         FROM auto_plan_steps s JOIN auto_plans p ON p.id = s.plan_id
         WHERE p.session_id = ?1 ORDER BY p.created_at ASC, p.id ASC, s.ord ASC, s.id ASC"
    ))?;
    let rows = stmt.query_map(params![session_id], AutoPlanStepRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn set_step_state(
    conn: &Connection,
    id: &str,
    state: &str,
    error_message: Option<&str>,
    result_summary: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE auto_plan_steps SET state = ?2, error_message = ?3, result_summary = ?4 WHERE id = ?1",
        params![id, state, error_message, result_summary],
    )?;
    Ok(changed == 1)
}

pub fn set_step_approval(conn: &Connection, id: &str, approval_id: Option<&str>) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE auto_plan_steps SET approval_id = ?2 WHERE id = ?1",
        params![id, approval_id],
    )?;
    Ok(changed == 1)
}

pub fn set_step_git_action(conn: &Connection, id: &str, git_action_id: Option<&str>) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE auto_plan_steps SET git_action_id = ?2 WHERE id = ?1",
        params![id, git_action_id],
    )?;
    Ok(changed == 1)
}

pub fn set_step_params(
    conn: &Connection,
    id: &str,
    params_json: &str,
    params_edited: bool,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE auto_plan_steps SET params_json = ?2, params_edited = ?3 WHERE id = ?1",
        params![id, params_json, if params_edited { 1 } else { 0 }],
    )?;
    Ok(changed == 1)
}

/// Startup recovery (#23): a step left `approved`/`running` by a crash becomes
/// `failed` (`APP_RESTARTED`) without re-running; its pending approval is
/// invalidated, later `awaiting_approval` steps of the same plan become
/// `stopped`, and the plan becomes `stopped_failed`. Returns the recovered
/// step count.
pub fn recover_running(conn: &Connection, now: &str) -> Result<u64, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {AUTO_PLAN_STEP_COLUMNS} FROM auto_plan_steps WHERE state IN ('approved','running')"
    ))?;
    let interrupted: Vec<AutoPlanStepRow> = stmt
        .query_map([], AutoPlanStepRow::from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    let mut recovered = 0u64;
    for step in &interrupted {
        conn.execute(
            "UPDATE auto_plan_steps SET state = 'failed', error_message = ?2, result_summary = ?3
             WHERE id = ?1 AND state IN ('approved','running')",
            params![
                step.id,
                "APP_RESTARTED: uygulama yeniden başlatıldı; adım yarıda kaldı ve otomatik yeniden denenmedi.",
                "Uygulama yeniden başlatıldığı için adım tamamlanamadı."
            ],
        )?;
        recovered += 1;
        // Pending approval of the interrupted step can never be executed now.
        conn.execute(
            "UPDATE approvals SET status = 'invalidated', invalidated_reason = 'app_restarted',
                    decided_at = COALESCE(decided_at, ?1)
             WHERE subject_type = 'auto_plan_step' AND subject_id = ?2 AND status = 'pending'",
            params![now, step.id],
        )?;
        // Hard stop: every later step that was still waiting can no longer run.
        conn.execute(
            "UPDATE auto_plan_steps SET state = 'stopped'
             WHERE plan_id = ?1 AND ord > ?2 AND state = 'awaiting_approval'",
            params![step.plan_id, step.ord],
        )?;
        conn.execute(
            "UPDATE auto_plan_steps SET state = 'stopped'
             WHERE plan_id = ?1 AND state IN ('approved','running') AND id <> ?2",
            params![step.plan_id, step.id],
        )?;
        conn.execute(
            "UPDATE auto_plans SET state = 'stopped_failed', closed_at = COALESCE(closed_at, ?2),
                    close_reason = COALESCE(close_reason, 'app_restarted')
             WHERE id = ?1 AND state IN ('proposed','in_progress')",
            params![step.plan_id, now],
        )?;
    }
    Ok(recovered)
}

/// Returns a plan to `in_progress` after `retryStep` (clears close fields).
pub fn reset_plan_active(conn: &Connection, id: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE auto_plans SET state = 'in_progress', closed_at = NULL, close_reason = NULL WHERE id = ?1",
        params![id],
    )?;
    Ok(changed == 1)
}

/// Steps of a given kind and state across all plans (used for `ci_watch`
/// updates on `git.pr.refreshCi`).
pub fn steps_by_kind_state(
    conn: &Connection,
    kind: &str,
    state: &str,
) -> Result<Vec<AutoPlanStepRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {AUTO_PLAN_STEP_COLUMNS} FROM auto_plan_steps WHERE kind = ?1 AND state = ?2 ORDER BY id ASC"
    ))?;
    let rows = stmt.query_map(params![kind, state], AutoPlanStepRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
