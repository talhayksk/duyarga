//! `finding_decisions` repository: append-only decision history (#06/#08).

use crate::error::StoreError;
use crate::rows::{DecisionRow, NewDecisionRow, DECISION_COLUMNS};
use rusqlite::{params, Connection};

pub fn insert(conn: &Connection, d: &NewDecisionRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO finding_decisions (id, finding_id, session_id, option, status_before, status_after,
                                        user_note, own_proposal_text, ai_call_id, fix_id, approval_id,
                                        rescan_scan_id, outcome, is_bulk, decided_by, decided_at, client_request_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            d.id,
            d.finding_id,
            d.session_id,
            d.option,
            d.status_before.as_str(),
            d.status_after.as_str(),
            d.user_note,
            d.own_proposal_text,
            d.ai_call_id,
            d.fix_id,
            d.approval_id,
            d.rescan_scan_id,
            d.outcome,
            if d.is_bulk { 1 } else { 0 },
            d.decided_by,
            d.decided_at,
            d.client_request_id,
        ],
    )?;
    Ok(())
}

/// Full history of one finding, oldest first.
pub fn for_finding(conn: &Connection, finding_id: &str) -> Result<Vec<DecisionRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {DECISION_COLUMNS} FROM finding_decisions WHERE finding_id = ?1 ORDER BY decided_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![finding_id], DecisionRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Histories for a batch of findings (used by `findings.list`), oldest first per finding.
pub fn for_findings(
    conn: &Connection,
    finding_ids: &[String],
) -> Result<std::collections::HashMap<String, Vec<DecisionRow>>, StoreError> {
    let mut map: std::collections::HashMap<String, Vec<DecisionRow>> = std::collections::HashMap::new();
    if finding_ids.is_empty() {
        return Ok(map);
    }
    let placeholders = (1..=finding_ids.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT {DECISION_COLUMNS} FROM finding_decisions WHERE finding_id IN ({placeholders}) \
         ORDER BY decided_at ASC, id ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(finding_ids.iter()), DecisionRow::from_row)?;
    for row in rows {
        let row = row?;
        map.entry(row.finding_id.clone()).or_default().push(row);
    }
    Ok(map)
}

/// True when any decision row was recorded with this client request id (idempotent replay).
pub fn client_request_exists(conn: &Connection, client_request_id: &str) -> Result<bool, StoreError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM finding_decisions WHERE client_request_id = ?1",
        params![client_request_id],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}
