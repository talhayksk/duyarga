//! `test_runs`, `test_results` repositories (#13/#15 existing-test execution).
//! Every SQL statement of the test-result tables lives here; `crates/testkit`
//! never touches SQLite.
//!
//! Result ordering (architecture §5.4): `outcome_rank (failed, skipped, passed),
//! name ASC, id ASC`. The cursor of `tests.results` is the base64url JSON
//! `{rank, name, id}` of the last returned row.

use crate::error::StoreError;
use crate::repos::{decode_cursor, encode_cursor};
use crate::rows::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub fn insert_run(conn: &Connection, r: &NewTestRunRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO test_runs (id, session_id, workspace_id, framework, target, filter, status,
                                totals_passed, totals_failed, totals_skipped, totals_total,
                                started_at, finished_at, duration_ms, error_code, error_message, created_at,
                                \"trigger\")
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running', 0, 0, 0, 0, ?7, NULL, NULL, NULL, NULL, ?8, ?9)",
        params![
            r.id,
            r.session_id,
            r.workspace_id,
            r.framework,
            r.target,
            r.filter,
            r.started_at,
            r.created_at,
            r.trigger,
        ],
    )?;
    Ok(())
}

pub fn get_run(conn: &Connection, id: &str) -> Result<Option<TestRunRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {TEST_RUN_COLUMNS} FROM test_runs WHERE id = ?1"),
            params![id],
            TestRunRow::from_row,
        )
        .optional()?)
}

/// History for `tests.history`: newest first (`started_at DESC, id DESC`),
/// optionally filtered by framework.
pub fn list_history(
    conn: &Connection,
    framework: Option<&str>,
    limit: u32,
) -> Result<Vec<TestRunRow>, StoreError> {
    let limit = limit.clamp(1, 200) as i64;
    let mut out = Vec::new();
    match framework {
        Some(fw) => {
            let mut stmt = conn.prepare(&format!(
                "SELECT {TEST_RUN_COLUMNS} FROM test_runs WHERE framework = ?1
                 ORDER BY started_at DESC, id DESC LIMIT ?2"
            ))?;
            let rows = stmt.query_map(params![fw, limit], TestRunRow::from_row)?;
            for row in rows {
                out.push(row?);
            }
        }
        None => {
            let mut stmt = conn.prepare(&format!(
                "SELECT {TEST_RUN_COLUMNS} FROM test_runs ORDER BY started_at DESC, id DESC LIMIT ?1"
            ))?;
            let rows = stmt.query_map(params![limit], TestRunRow::from_row)?;
            for row in rows {
                out.push(row?);
            }
        }
    }
    Ok(out)
}

/// Runs of one session, oldest first (report section).
pub fn runs_for_session(conn: &Connection, session_id: &str) -> Result<Vec<TestRunRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {TEST_RUN_COLUMNS} FROM test_runs WHERE session_id = ?1 ORDER BY started_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![session_id], TestRunRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Terminal transition from the run task. Returns false when the row is no
/// longer `running` (e.g. `tests.cancel` already marked it cancelled).
#[allow(clippy::too_many_arguments)]
pub fn finish_run(
    conn: &Connection,
    run_id: &str,
    status: &str,
    totals: (u32, u32, u32, u32),
    finished_at: &str,
    duration_ms: Option<u64>,
    error_code: Option<&str>,
    error_message: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE test_runs SET status = ?2, totals_passed = ?3, totals_failed = ?4, totals_skipped = ?5,
                totals_total = ?6, finished_at = ?7, duration_ms = ?8, error_code = ?9, error_message = ?10
         WHERE id = ?1 AND status = 'running'",
        params![
            run_id,
            status,
            totals.0 as i64,
            totals.1 as i64,
            totals.2 as i64,
            totals.3 as i64,
            finished_at,
            duration_ms.map(|d| d as i64),
            error_code,
            error_message,
        ],
    )?;
    Ok(changed == 1)
}

/// Fills the totals/finish fields of a run that `tests.cancel` already moved to
/// `cancelled` (completed results parsed before the process stopped are kept).
pub fn finalize_cancelled(
    conn: &Connection,
    run_id: &str,
    totals: (u32, u32, u32, u32),
    finished_at: &str,
    duration_ms: Option<u64>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE test_runs SET totals_passed = ?2, totals_failed = ?3, totals_skipped = ?4,
                totals_total = ?5, finished_at = COALESCE(finished_at, ?6), duration_ms = ?7
         WHERE id = ?1 AND status = 'cancelled'",
        params![
            run_id,
            totals.0 as i64,
            totals.1 as i64,
            totals.2 as i64,
            totals.3 as i64,
            finished_at,
            duration_ms.map(|d| d as i64),
        ],
    )?;
    Ok(changed == 1)
}

/// User cancel: `running -> cancelled` (idempotent; terminal runs are untouched).
pub fn mark_cancelled(conn: &Connection, run_id: &str, finished_at: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE test_runs SET status = 'cancelled', finished_at = COALESCE(finished_at, ?2)
         WHERE id = ?1 AND status = 'running'",
        params![run_id, finished_at],
    )?;
    Ok(changed == 1)
}

/// Startup recovery: runs left `running` by a crash/app exit become `crashed`
/// (no auto-restart); completed results stay, pending results are absent.
pub fn recover_running(conn: &Connection, now: &str) -> Result<u64, StoreError> {
    let changed = conn.execute(
        "UPDATE test_runs SET status = 'crashed', error_code = 'APP_RESTARTED',
                error_message = 'The application stopped while the test run was running.',
                finished_at = COALESCE(finished_at, ?1)
         WHERE status = 'running'",
        params![now],
    )?;
    Ok(changed as u64)
}

// ---------------------------------------------------------------------------
// test_results
// ---------------------------------------------------------------------------

pub fn insert_results(conn: &Connection, rows: &[NewTestResultRow<'_>]) -> Result<(), StoreError> {
    let mut stmt = conn.prepare(
        "INSERT INTO test_results (id, run_id, test_key, name, framework, status, duration_ms,
                                   failure_message, location_file, location_line, stack_trace,
                                   remaining_steps_json, screenshot_path, output_excerpt, created_at,
                                   is_generated)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
    )?;
    for r in rows {
        stmt.execute(params![
            r.id,
            r.run_id,
            r.test_key,
            r.name,
            r.framework,
            r.status,
            r.duration_ms.map(|d| d as i64),
            r.failure_message,
            r.location_file,
            r.location_line.map(|l| l as i64),
            r.stack_trace,
            r.remaining_steps_json,
            r.screenshot_path,
            r.output_excerpt,
            r.created_at,
            if r.is_generated { 1 } else { 0 },
        ])?;
    }
    Ok(())
}

/// One result row by id (`tests.fix.prepareAi`, #16).
pub fn get_result(conn: &Connection, id: &str) -> Result<Option<TestResultRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {TEST_RESULT_COLUMNS} FROM test_results WHERE id = ?1"),
            params![id],
            TestResultRow::from_row,
        )
        .optional()?)
}

/// One result of a run by `test_key` (single-test rerun verification, #16).
pub fn result_for_run_key(
    conn: &Connection,
    run_id: &str,
    test_key: &str,
) -> Result<Option<TestResultRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {TEST_RESULT_COLUMNS} FROM test_results WHERE run_id = ?1 AND test_key = ?2"),
            params![run_id, test_key],
            TestResultRow::from_row,
        )
        .optional()?)
}

const OUTCOME_ORDER: &str = "CASE status WHEN 'failed' THEN 0 WHEN 'skipped' THEN 1 ELSE 2 END";

/// All results of one run in the shared result order (`failed, skipped, passed`
/// then `name ASC, id ASC`).
pub fn results_for_run(conn: &Connection, run_id: &str) -> Result<Vec<TestResultRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {TEST_RESULT_COLUMNS} FROM test_results WHERE run_id = ?1
         ORDER BY {OUTCOME_ORDER} ASC, name ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![run_id], TestResultRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// All results of one run filtered to the given outcomes (`None` = all).
pub fn results_for_run_filtered(
    conn: &Connection,
    run_id: &str,
    outcomes: Option<&[String]>,
) -> Result<Vec<TestResultRow>, StoreError> {
    let Some(outcomes) = outcomes.filter(|o| !o.is_empty()) else {
        return results_for_run(conn, run_id);
    };
    let placeholders = (0..outcomes.len())
        .map(|i| format!("?{}", i + 2))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT {TEST_RESULT_COLUMNS} FROM test_results WHERE run_id = ?1 AND status IN ({placeholders})
         ORDER BY {OUTCOME_ORDER} ASC, name ASC, id ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut values: Vec<rusqlite::types::Value> = Vec::with_capacity(outcomes.len() + 1);
    values.push(rusqlite::types::Value::Text(run_id.to_string()));
    for outcome in outcomes {
        values.push(rusqlite::types::Value::Text(outcome.clone()));
    }
    let refs: Vec<&dyn rusqlite::ToSql> = values.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
    let rows = stmt.query_map(refs.as_slice(), TestResultRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

#[derive(Debug, Serialize, Deserialize)]
struct ResultsCursor {
    rank: u32,
    name: String,
    id: String,
}

fn outcome_rank(status: &str) -> u32 {
    match status {
        "failed" => 0,
        "skipped" => 1,
        _ => 2,
    }
}

/// `tests.results` page: outcome filter + stable `(rank, name, id)` cursor.
/// `limit` is clamped to 1..=200 (default 50 at the caller).
pub fn results_page(
    conn: &Connection,
    run_id: &str,
    outcomes: Option<&[String]>,
    limit: u32,
    cursor: Option<&str>,
) -> Result<(Vec<TestResultRow>, Option<String>), StoreError> {
    let limit = limit.clamp(1, 200) as usize;
    let decoded: Option<ResultsCursor> = match cursor {
        Some(c) => Some(
            serde_json::from_str(&decode_cursor(c)?)
                .map_err(|e| StoreError::invalid(format!("invalid cursor: {e}")))?,
        ),
        None => None,
    };
    let all = results_for_run_filtered(conn, run_id, outcomes)?;
    let mut rows: Vec<TestResultRow> = match decoded {
        None => all,
        Some(c) => all
            .into_iter()
            .filter(|row| {
                let rank = outcome_rank(&row.status);
                (rank, row.name.as_str(), row.id.as_str())
                    > (c.rank, c.name.as_str(), c.id.as_str())
            })
            .collect(),
    };
    let next_cursor = if rows.len() > limit {
        rows.truncate(limit);
        let last = rows.last().expect("limit >= 1");
        Some(encode_cursor(
            &serde_json::to_string(&ResultsCursor {
                rank: outcome_rank(&last.status),
                name: last.name.clone(),
                id: last.id.clone(),
            })
            .expect("cursor serializes"),
        ))
    } else {
        None
    };
    Ok((rows, next_cursor))
}

/// Results of every run of one session, ordered by run and result order (report).
pub fn results_for_session(conn: &Connection, session_id: &str) -> Result<Vec<TestResultRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT r.id AS id, r.run_id AS run_id, r.test_key AS test_key, r.name AS name, r.framework AS framework,
                r.status AS status, r.duration_ms AS duration_ms, r.failure_message AS failure_message,
                r.location_file AS location_file, r.location_line AS location_line, r.stack_trace AS stack_trace,
                r.remaining_steps_json AS remaining_steps_json, r.screenshot_path AS screenshot_path,
                r.output_excerpt AS output_excerpt, r.created_at AS created_at,
                r.is_generated AS is_generated
         FROM test_results r JOIN test_runs t ON t.id = r.run_id
         WHERE t.session_id = ?1
         ORDER BY t.started_at ASC, t.id ASC,
                  CASE r.status WHEN 'failed' THEN 0 WHEN 'skipped' THEN 1 ELSE 2 END ASC,
                  r.name ASC, r.id ASC",
    )?;
    let rows = stmt.query_map(params![session_id], TestResultRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
