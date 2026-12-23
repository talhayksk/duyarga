use crate::error::StoreError;
use crate::repos::{decode_cursor, encode_cursor};
use crate::rows::{FindingRow, NewFindingRow, FINDING_COLUMNS};
use duyarga_contract::vocab::{FindingStatus, Origin, Severity};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const DEFAULT_FINDINGS_LIMIT: u32 = 50;
pub const MAX_FINDINGS_LIMIT: u32 = 200;

#[derive(Debug, Clone, Default)]
pub struct FindingQuery {
    pub session_id: String,
    pub severity: Vec<Severity>,
    pub origin: Vec<Origin>,
    pub status: Vec<FindingStatus>,
    pub file: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct FindingsCursor {
    r: i64,
    k: i64,
    e: f64,
    f: String,
    i: String,
}

pub struct FindingPage {
    pub rows: Vec<FindingRow>,
    pub next_cursor: Option<String>,
    pub total: u32,
}

fn push_in_clause(
    sql: &mut String,
    args: &mut Vec<SqlValue>,
    column: &str,
    values: &[&str],
) {
    if values.is_empty() {
        return;
    }
    sql.push_str(&format!(" AND {column} IN ("));
    for (idx, value) in values.iter().enumerate() {
        if idx > 0 {
            sql.push(',');
        }
        sql.push('?');
        args.push(SqlValue::Text((*value).to_string()));
    }
    sql.push(')');
}

fn filter_sql(query: &FindingQuery) -> (String, Vec<SqlValue>) {
    let mut sql = String::from(" WHERE session_id = ?");
    let mut args: Vec<SqlValue> = vec![SqlValue::Text(query.session_id.clone())];
    let sev: Vec<&str> = query.severity.iter().map(|s| s.as_str()).collect();
    push_in_clause(&mut sql, &mut args, "severity", &sev);
    let origin: Vec<&str> = query.origin.iter().map(|o| o.as_str()).collect();
    push_in_clause(&mut sql, &mut args, "origin", &origin);
    let status: Vec<&str> = query.status.iter().map(|s| s.as_str()).collect();
    push_in_clause(&mut sql, &mut args, "status", &status);
    if let Some(file) = &query.file {
        sql.push_str(" AND file_path = ?");
        args.push(SqlValue::Text(file.clone()));
    }
    (sql, args)
}

pub fn insert_many(conn: &Connection, rows: &[NewFindingRow], now: &str) -> Result<(), StoreError> {
    insert_many_inner(conn, rows, now, true)
}

/// Active-test findings have no scan: `first_scan_id`/`last_scan_id` stay NULL
/// (`findings.scan_id` of `NewFindingRow` is ignored).
pub fn insert_active(conn: &Connection, rows: &[NewFindingRow], now: &str) -> Result<(), StoreError> {
    insert_many_inner(conn, rows, now, false)
}

fn insert_many_inner(
    conn: &Connection,
    rows: &[NewFindingRow],
    now: &str,
    with_scan: bool,
) -> Result<(), StoreError> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut stmt = conn.prepare(
        "INSERT INTO findings (id, session_id, workspace_id, origin, rule_id, rule_pack_version, title, description, why,
                               fix_guidance_json, cwe_id, cwe_title, category, severity, severity_source, confidence,
                               file_path, start_line, end_line, location_json, snippet_masked, snippet_sha256,
                               dependency_json, fingerprint, status, status_note, first_scan_id, last_scan_id,
                               verified_by_scan_id, supersedes_finding_id, first_seen_at, last_seen_at, verified_at,
                               fixed_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22,
                 ?23, ?24, 'open', NULL, ?25, ?26, NULL, ?27, ?28, ?28, NULL, NULL, ?28, ?28)",
    )?;
    for r in rows {
        let (first_scan, last_scan): (Option<&str>, Option<&str>) = if with_scan {
            (Some(r.scan_id.as_str()), Some(r.scan_id.as_str()))
        } else {
            (None, None)
        };
        stmt.execute(rusqlite::params![
            r.id,
            r.session_id,
            r.workspace_id,
            r.origin.as_str(),
            r.rule_id,
            r.rule_pack_version,
            r.title,
            r.description,
            r.why,
            r.fix_guidance_json,
            r.cwe_id,
            r.cwe_title,
            r.category,
            r.severity.as_str(),
            r.severity_source,
            r.confidence.map(|c| c.as_str()),
            r.file_path,
            r.start_line.map(|v| v as i64),
            r.end_line.map(|v| v as i64),
            r.location_json,
            r.snippet_masked,
            r.snippet_sha256,
            r.dependency_json,
            r.fingerprint,
            first_scan,
            last_scan,
            r.supersedes_finding_id,
            now,
        ])?;
    }
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<FindingRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {FINDING_COLUMNS} FROM findings WHERE id = ?1"),
            rusqlite::params![id],
            FindingRow::from_row,
        )
        .optional()?)
}

/// Decision transition (`leave`/`accept_risk`/`clearDecision`): sets the status directly.
pub fn set_decision_status(
    conn: &Connection,
    id: &str,
    status: FindingStatus,
    updated_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE findings SET status = ?2, status_note = NULL, updated_at = ?3 WHERE id = ?1",
        rusqlite::params![id, status.as_str(), updated_at],
    )?;
    Ok(changed == 1)
}

/// Marks a finding verified by a verification rescan (clears any status note).
pub fn mark_verified(
    conn: &Connection,
    id: &str,
    scan_id: &str,
    verified_at: &str,
    fixed_at: &str,
    updated_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE findings SET status = 'verified', status_note = NULL, verified_by_scan_id = ?2,
                verified_at = ?3, fixed_at = ?4, updated_at = ?5 WHERE id = ?1",
        rusqlite::params![id, scan_id, verified_at, fixed_at, updated_at],
    )?;
    Ok(changed == 1)
}

/// A verification rescan could not complete: the fix is applied but unverified.
pub fn mark_fixed_unverified(
    conn: &Connection,
    id: &str,
    fixed_at: &str,
    updated_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE findings SET status = 'fixed_unverified', status_note = NULL, fixed_at = ?2, updated_at = ?3
         WHERE id = ?1",
        rusqlite::params![id, fixed_at, updated_at],
    )?;
    Ok(changed == 1)
}

/// The finding is still produced after the rescan: stays `open` with the note `hâlâ açık`.
pub fn mark_still_open(
    conn: &Connection,
    id: &str,
    status_note: &str,
    updated_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE findings SET status = 'open', status_note = ?2, fixed_at = NULL, updated_at = ?3 WHERE id = ?1",
        rusqlite::params![id, status_note, updated_at],
    )?;
    Ok(changed == 1)
}

/// Revert / clear: back to `open` and clear verification evidence.
pub fn reopen(
    conn: &Connection,
    id: &str,
    updated_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE findings SET status = 'open', status_note = NULL, verified_by_scan_id = NULL, verified_at = NULL,
                fixed_at = NULL, updated_at = ?2 WHERE id = ?1",
        rusqlite::params![id, updated_at],
    )?;
    Ok(changed == 1)
}

/// Keeps `last_seen_at`/`last_scan_id` fresh when a rescan produces an already-known finding.
pub fn touch_last_seen(
    conn: &Connection,
    id: &str,
    scan_id: &str,
    seen_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE findings SET last_scan_id = ?2, last_seen_at = ?3, updated_at = ?3 WHERE id = ?1",
        rusqlite::params![id, scan_id, seen_at],
    )?;
    Ok(changed == 1)
}

/// Minimal identity row used by rescan matching/linking.
#[derive(Debug, Clone, PartialEq)]
pub struct FindingIdentityRow {
    pub id: String,
    pub fingerprint: String,
    pub rule_id: Option<String>,
    pub file_path: Option<String>,
    pub status: FindingStatus,
}

pub fn identities_for_session(
    conn: &Connection,
    session_id: &str,
) -> Result<Vec<FindingIdentityRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, fingerprint, rule_id, file_path, status FROM findings WHERE session_id = ?1",
    )?;
    let rows = stmt.query_map(rusqlite::params![session_id], |row| {
        let status: String = row.get("status")?;
        let parsed: FindingStatus = status.parse().map_err(|e: String| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
            )
        })?;
        Ok(FindingIdentityRow {
            id: row.get("id")?,
            fingerprint: row.get("fingerprint")?,
            rule_id: row.get("rule_id")?,
            file_path: row.get("file_path")?,
            status: parsed,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn count(conn: &Connection, query: &FindingQuery) -> Result<u32, StoreError> {
    let (where_sql, args) = filter_sql(query);
    let sql = format!("SELECT COUNT(*) FROM findings{}", where_sql);
    let total: i64 = conn.query_row(&sql, params_from_iter(args.iter()), |row| row.get(0))?;
    Ok(total as u32)
}

/// Lists findings ordered by `severity_rank DESC, kev DESC, epss DESC, fingerprint ASC, id ASC`.
pub fn list(
    conn: &Connection,
    query: &FindingQuery,
    cursor: Option<&str>,
    limit: Option<u32>,
) -> Result<FindingPage, StoreError> {
    let limit = limit
        .unwrap_or(DEFAULT_FINDINGS_LIMIT)
        .clamp(1, MAX_FINDINGS_LIMIT);
    let total = count(conn, query)?;
    let (where_sql, mut args) = filter_sql(query);
    let decoded = match cursor {
        Some(c) => Some(
            serde_json::from_str::<FindingsCursor>(&decode_cursor(c)?)
                .map_err(|e| StoreError::invalid(format!("invalid cursor: {e}")))?,
        ),
        None => None,
    };

    let base_sql = format!(
        "SELECT {FINDING_COLUMNS}, \
                CASE severity WHEN 'critical' THEN 5 WHEN 'high' THEN 4 WHEN 'medium' THEN 3 \
                     WHEN 'low' THEN 2 WHEN 'info' THEN 1 ELSE 0 END AS severity_rank, \
                COALESCE(CAST(json_extract(dependency_json, '$.kev') AS INTEGER), 0) AS kev_rank, \
                COALESCE(CAST(json_extract(dependency_json, '$.epss') AS REAL), -1.0) AS epss_rank \
         FROM findings{where_sql}"
    );
    // SQLite does not accept output aliases in WHERE, so the cursor predicate
    // is evaluated on a derived table that carries the computed rank columns.
    let sql = match &decoded {
        Some(c) => {
            args.push(SqlValue::Integer(c.r));
            args.push(SqlValue::Integer(c.r));
            args.push(SqlValue::Integer(c.k));
            args.push(SqlValue::Integer(c.k));
            args.push(SqlValue::Real(c.e));
            args.push(SqlValue::Real(c.e));
            args.push(SqlValue::Text(c.f.clone()));
            args.push(SqlValue::Text(c.f.clone()));
            args.push(SqlValue::Text(c.i.clone()));
            args.push(SqlValue::Integer((limit + 1) as i64));
            format!(
                "SELECT {FINDING_COLUMNS} FROM ({base_sql}) \
                 WHERE (severity_rank < ? OR (severity_rank = ? AND (kev_rank < ? OR (kev_rank = ? AND \
                        (epss_rank < ? OR (epss_rank = ? AND (fingerprint > ? OR (fingerprint = ? AND id > ?)))))))) \
                 ORDER BY severity_rank DESC, kev_rank DESC, epss_rank DESC, fingerprint ASC, id ASC LIMIT ?"
            )
        }
        None => {
            args.push(SqlValue::Integer((limit + 1) as i64));
            format!(
                "{base_sql} ORDER BY severity_rank DESC, kev_rank DESC, epss_rank DESC, fingerprint ASC, id ASC LIMIT ?"
            )
        }
    };

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(args.iter()), FindingRow::from_row)?;
    let mut out: Vec<FindingRow> = Vec::new();
    for row in rows {
        out.push(row?);
    }
    let next_cursor = if out.len() as u32 > limit {
        out.truncate(limit as usize);
        let last = out.last().expect("limit >= 1");
        let r = severity_rank(last.severity);
        let (k, e) = dependency_ranks(last.dependency_json.as_deref());
        Some(encode_cursor(
            &serde_json::to_string(&FindingsCursor {
                r,
                k,
                e,
                f: last.fingerprint.clone(),
                i: last.id.clone(),
            })
            .expect("cursor serializes"),
        ))
    } else {
        None
    };
    Ok(FindingPage {
        rows: out,
        next_cursor,
        total,
    })
}

fn severity_rank(severity: Severity) -> i64 {
    severity.rank() as i64
}

fn dependency_ranks(dependency_json: Option<&str>) -> (i64, f64) {
    let Some(raw) = dependency_json else {
        return (0, -1.0);
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return (0, -1.0);
    };
    let kev = if value.get("kev").and_then(|v| v.as_bool()) == Some(true) {
        1
    } else {
        0
    };
    let epss = value.get("epss").and_then(|v| v.as_f64()).unwrap_or(-1.0);
    (kev, epss)
}

pub struct CountsData {
    pub total: u32,
    pub by_status: std::collections::BTreeMap<String, u32>,
    pub by_severity: std::collections::BTreeMap<String, u32>,
    pub by_origin: std::collections::BTreeMap<String, u32>,
}

pub fn counts(conn: &Connection, session_id: &str) -> Result<CountsData, StoreError> {
    let mut by_status: std::collections::BTreeMap<String, u32> = FindingStatus::ALL
        .iter()
        .map(|s| (s.as_str().to_string(), 0))
        .collect();
    let mut by_severity: std::collections::BTreeMap<String, u32> = Severity::ALL
        .iter()
        .map(|s| (s.as_str().to_string(), 0))
        .collect();
    let mut by_origin: std::collections::BTreeMap<String, u32> = Origin::ALL
        .iter()
        .map(|s| (s.as_str().to_string(), 0))
        .collect();
    let mut total: u32 = 0;

    let mut stmt = conn.prepare(
        "SELECT status, COUNT(*) FROM findings WHERE session_id = ?1 GROUP BY status",
    )?;
    let rows = stmt.query_map(rusqlite::params![session_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    for row in rows {
        let (key, n) = row?;
        total += n as u32;
        by_status.insert(key, n as u32);
    }

    let mut stmt = conn.prepare(
        "SELECT severity, COUNT(*) FROM findings WHERE session_id = ?1 GROUP BY severity",
    )?;
    let rows = stmt.query_map(rusqlite::params![session_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    for row in rows {
        let (key, n) = row?;
        by_severity.insert(key, n as u32);
    }

    let mut stmt = conn.prepare(
        "SELECT origin, COUNT(*) FROM findings WHERE session_id = ?1 GROUP BY origin",
    )?;
    let rows = stmt.query_map(rusqlite::params![session_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    for row in rows {
        let (key, n) = row?;
        by_origin.insert(key, n as u32);
    }

    Ok(CountsData {
        total,
        by_status,
        by_severity,
        by_origin,
    })
}
