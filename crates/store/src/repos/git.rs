//! `git_actions`, `pr_records` and `ci_polls` repositories (#21/#22, architecture
//! �4.5). Every SQL statement for the git action log, pull request records and
//! CI poll summaries lives here; the core never writes SQL.

use crate::error::StoreError;
use crate::rows::*;
use rusqlite::{params, Connection, OptionalExtension};

// ---------------------------------------------------------------------------
// git_actions
// ---------------------------------------------------------------------------

pub fn insert_git_action(conn: &Connection, a: &NewGitActionRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO git_actions (id, session_id, approval_id, kind, status, files_json, branch, remote,
                                  remote_url, commit_sha, pr_number, pr_url, output_summary, error_code,
                                  error_message, started_at, finished_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            a.id,
            a.session_id,
            a.approval_id,
            a.kind,
            a.status,
            a.files_json,
            a.branch,
            a.remote,
            a.remote_url,
            a.commit_sha,
            a.pr_number,
            a.pr_url,
            a.output_summary,
            a.error_code,
            a.error_message,
            a.started_at,
            a.finished_at,
        ],
    )?;
    Ok(())
}

pub fn get_git_action(conn: &Connection, id: &str) -> Result<Option<GitActionRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {GIT_ACTION_COLUMNS} FROM git_actions WHERE id = ?1"),
            params![id],
            GitActionRow::from_row,
        )
        .optional()?)
}

/// Git actions of a session, oldest first (deterministic report ordering).
pub fn list_git_actions_for_session(conn: &Connection, session_id: &str) -> Result<Vec<GitActionRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {GIT_ACTION_COLUMNS} FROM git_actions WHERE session_id = ?1 ORDER BY started_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![session_id], GitActionRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn latest_git_action_for_purpose(
    conn: &Connection,
    session_id: &str,
    kind: &str,
) -> Result<Option<GitActionRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {GIT_ACTION_COLUMNS} FROM git_actions
                 WHERE session_id = ?1 AND kind = ?2 AND status = 'succeeded'
                 ORDER BY started_at DESC, id DESC LIMIT 1"
            ),
            params![session_id, kind],
            GitActionRow::from_row,
        )
        .optional()?)
}

// ---------------------------------------------------------------------------
// pr_records
// ---------------------------------------------------------------------------

pub fn insert_pr_record(conn: &Connection, p: &NewPrRecordRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO pr_records (id, session_id, workspace_id, git_action_id, number, url, title,
                                 head_branch, base_branch, repo_owner, repo_name, remote_name, head_sha,
                                 state, last_ci_status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            p.id,
            p.session_id,
            p.workspace_id,
            p.git_action_id,
            p.number,
            p.url,
            p.title,
            p.head_branch,
            p.base_branch,
            p.repo_owner,
            p.repo_name,
            p.remote_name,
            p.head_sha,
            p.state,
            p.last_ci_status,
        ],
    )?;
    Ok(())
}

pub fn get_pr_record(conn: &Connection, id: &str) -> Result<Option<PrRecordRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {PR_RECORD_COLUMNS} FROM pr_records WHERE id = ?1"),
            params![id],
            PrRecordRow::from_row,
        )
        .optional()?)
}

pub fn get_pr_by_workspace_number(
    conn: &Connection,
    workspace_id: &str,
    number: i64,
) -> Result<Option<PrRecordRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {PR_RECORD_COLUMNS} FROM pr_records WHERE workspace_id = ?1 AND number = ?2"
            ),
            params![workspace_id, number],
            PrRecordRow::from_row,
        )
        .optional()?)
}

/// Pull requests of a workspace, oldest first (deterministic ordering).
pub fn list_prs_for_workspace(conn: &Connection, workspace_id: &str) -> Result<Vec<PrRecordRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PR_RECORD_COLUMNS} FROM pr_records WHERE workspace_id = ?1 ORDER BY number ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![workspace_id], PrRecordRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn list_prs_for_session(conn: &Connection, session_id: &str) -> Result<Vec<PrRecordRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PR_RECORD_COLUMNS} FROM pr_records WHERE session_id = ?1 ORDER BY number ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![session_id], PrRecordRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Updates the last known CI state of a PR record.
pub fn update_pr_ci(
    conn: &Connection,
    id: &str,
    last_ci_status: &str,
    checked_at: &str,
    summary_json: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE pr_records SET last_ci_status = ?2, last_ci_checked_at = ?3, last_ci_summary_json = ?4
         WHERE id = ?1",
        params![id, last_ci_status, checked_at, summary_json],
    )?;
    Ok(changed == 1)
}

// ---------------------------------------------------------------------------
// ci_polls
// ---------------------------------------------------------------------------

pub fn insert_ci_poll(conn: &Connection, p: &NewCiPollRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO ci_polls (id, pr_id, polled_at, overall, failed_step_name, failed_step_url,
                               failed_step_summary, checks_json, error)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            p.id,
            p.pr_id,
            p.polled_at,
            p.overall,
            p.failed_step_name,
            p.failed_step_url,
            p.failed_step_summary,
            p.checks_json,
            p.error,
        ],
    )?;
    Ok(())
}

/// Keeps only the newest `keep` polls of a PR (architecture �6.5: last 100).
pub fn prune_ci_polls(conn: &Connection, pr_id: &str, keep: u32) -> Result<u64, StoreError> {
    let removed = conn.execute(
        "DELETE FROM ci_polls WHERE pr_id = ?1 AND id NOT IN (
             SELECT id FROM ci_polls WHERE pr_id = ?1 ORDER BY polled_at DESC, id DESC LIMIT ?2
         )",
        params![pr_id, keep as i64],
    )?;
    Ok(removed as u64)
}

pub fn list_ci_polls(conn: &Connection, pr_id: &str) -> Result<Vec<CiPollRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {CI_POLL_COLUMNS} FROM ci_polls WHERE pr_id = ?1 ORDER BY polled_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![pr_id], CiPollRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Findings of the session that have an applied, rescan-verified fix
/// (deterministic commit-message / branch-name suggestion source, #21/#23).
pub fn verified_fix_findings_for_session(
    conn: &Connection,
    session_id: &str,
) -> Result<Vec<FindingRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {FINDING_COLUMNS} FROM findings
         WHERE id IN (
             SELECT finding_id FROM fixes
             WHERE session_id = ?1 AND state = 'applied' AND rescan_outcome = 'verified'
               AND finding_id IS NOT NULL
         )
         ORDER BY title ASC, id ASC LIMIT 5"
    ))?;
    let rows = stmt.query_map(params![session_id], FindingRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
