//! Module D repository (#24-#28, migration 0013): D service state, monitoring
//! periods, captured outbound events, browser-extension events and extension
//! installations. The D service is the single writer of `d_events` in
//! production; `crates/core` reads, deletes and records stop choices.

use crate::error::StoreError;
use crate::repos::{decode_cursor, encode_cursor};
use crate::rows::{
    DExtensionEventRow, DExtensionInstallationRow, DEventRow, DMonitoringPeriodRow,
    DServiceStateRow, NewDExtensionEventRow, NewDEventRow, NewDMonitoringPeriodRow,
    D_EVENT_COLUMNS, D_EXTENSION_EVENT_COLUMNS, D_EXTENSION_INSTALLATION_COLUMNS,
    D_MONITORING_PERIOD_COLUMNS, D_SERVICE_STATE_COLUMNS,
};
use duyarga_contract::d_event::{
    DBrowser, DExtensionInstallState, DRecordsAction, DServiceState, DStopReason,
};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// d_service_state (single row, id = 1; never seeded)
// ---------------------------------------------------------------------------

pub fn get_state(conn: &Connection) -> Result<Option<DServiceStateRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {D_SERVICE_STATE_COLUMNS} FROM d_service_state WHERE id = 1"),
            [],
            DServiceStateRow::from_row,
        )
        .optional()?)
}

pub fn upsert_state(conn: &Connection, row: &DServiceStateRow) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO d_service_state (id, state, consent_id, platform, service_version, permissions_json,
                                      enabled_at, started_at, stopped_at, last_event_at, lost_events,
                                      last_error_code, last_error_message)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(id) DO UPDATE SET
             state = excluded.state,
             consent_id = excluded.consent_id,
             platform = excluded.platform,
             service_version = excluded.service_version,
             permissions_json = excluded.permissions_json,
             enabled_at = excluded.enabled_at,
             started_at = excluded.started_at,
             stopped_at = excluded.stopped_at,
             last_event_at = excluded.last_event_at,
             lost_events = excluded.lost_events,
             last_error_code = excluded.last_error_code,
             last_error_message = excluded.last_error_message",
        params![
            row.state.as_str(),
            row.consent_id,
            row.platform.as_str(),
            row.service_version,
            row.permissions_json,
            row.enabled_at,
            row.started_at,
            row.stopped_at,
            row.last_event_at,
            row.lost_events as i64,
            row.last_error_code,
            row.last_error_message,
        ],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// d_monitoring_periods
// ---------------------------------------------------------------------------

pub fn insert_period(conn: &Connection, p: &NewDMonitoringPeriodRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO d_monitoring_periods (id, started_at, ended_at, stop_reason, records_action, event_count)
         VALUES (?1, ?2, NULL, NULL, 'pending', 0)",
        params![p.id, p.started_at],
    )?;
    Ok(())
}

pub fn get_period(conn: &Connection, id: &str) -> Result<Option<DMonitoringPeriodRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {D_MONITORING_PERIOD_COLUMNS} FROM d_monitoring_periods WHERE id = ?1"),
            params![id],
            DMonitoringPeriodRow::from_row,
        )
        .optional()?)
}

pub fn list_periods(conn: &Connection) -> Result<Vec<DMonitoringPeriodRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {D_MONITORING_PERIOD_COLUMNS} FROM d_monitoring_periods ORDER BY started_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map([], DMonitoringPeriodRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// The open monitoring period (`ended_at IS NULL`), if any.
pub fn open_period(conn: &Connection) -> Result<Option<DMonitoringPeriodRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {D_MONITORING_PERIOD_COLUMNS} FROM d_monitoring_periods
                 WHERE ended_at IS NULL ORDER BY started_at ASC, id ASC LIMIT 1"
            ),
            [],
            DMonitoringPeriodRow::from_row,
        )
        .optional()?)
}

/// The most recently closed period still awaiting a keep/delete decision (E-47).
pub fn latest_pending_stop_period(conn: &Connection) -> Result<Option<DMonitoringPeriodRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {D_MONITORING_PERIOD_COLUMNS} FROM d_monitoring_periods
                 WHERE ended_at IS NOT NULL AND records_action = 'pending'
                 ORDER BY ended_at DESC, id DESC LIMIT 1"
            ),
            [],
            DMonitoringPeriodRow::from_row,
        )
        .optional()?)
}

/// Closes an open period with a stop reason; `event_count` is updated when given.
pub fn close_period(
    conn: &Connection,
    id: &str,
    ended_at: &str,
    stop_reason: DStopReason,
    event_count: Option<u32>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE d_monitoring_periods
            SET ended_at = ?2, stop_reason = ?3, event_count = COALESCE(?4, event_count)
          WHERE id = ?1 AND ended_at IS NULL",
        params![
            id,
            ended_at,
            stop_reason.as_str(),
            event_count.map(|v| v as i64),
        ],
    )?;
    Ok(changed > 0)
}

/// Closes the open period for an application update (`stop_reason = 'upgrade'`).
/// The captured records are kept without asking (E-47 applies to user stops
/// only); the period is therefore never a pending stop choice.
pub fn close_period_for_upgrade(
    conn: &Connection,
    id: &str,
    ended_at: &str,
    event_count: Option<u32>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE d_monitoring_periods
            SET ended_at = ?2, stop_reason = 'upgrade', records_action = 'kept',
                event_count = COALESCE(?3, event_count)
          WHERE id = ?1 AND ended_at IS NULL",
        params![id, ended_at, event_count.map(|v| v as i64)],
    )?;
    Ok(changed > 0)
}

/// Closes every period still open (`ended_at IS NULL`) as a crash with a
/// pending keep/delete decision (startup recovery, architecture §13.3).
pub fn close_open_periods_as_crash(conn: &Connection, ended_at: &str) -> Result<u64, StoreError> {
    let changed = conn.execute(
        "UPDATE d_monitoring_periods
            SET ended_at = ?1, stop_reason = 'crash', records_action = 'pending'
          WHERE ended_at IS NULL",
        params![ended_at],
    )?;
    Ok(changed as u64)
}

/// Records the keep/delete choice of a closed period. Returns false when the
/// period does not exist or is not awaiting a decision.
pub fn set_records_action(
    conn: &Connection,
    id: &str,
    action: DRecordsAction,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE d_monitoring_periods SET records_action = ?2
          WHERE id = ?1 AND ended_at IS NOT NULL AND records_action = 'pending'",
        params![id, action.as_str()],
    )?;
    Ok(changed > 0)
}

// ---------------------------------------------------------------------------
// d_events
// ---------------------------------------------------------------------------

/// Inserts one captured outbound event (service writer / explicit fallback).
pub fn insert_event(conn: &Connection, e: &NewDEventRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO d_events (event_uuid, period_id, ts_utc, app_name, app_path, app_signer,
                               app_bundle_id, pid, dest_host, dest_host_source, dest_sni, dest_ip,
                               dest_port, protocol, direction, bytes_out, bytes_quality,
                               capture_backend, content_visibility, agent_version, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 'outbound', ?15, ?16,
                 ?17, 'not_visible', ?18, ?19)",
        params![
            e.event_uuid,
            e.period_id,
            e.ts_utc,
            e.app_name,
            e.app_path,
            e.app_signer,
            e.app_bundle_id,
            e.pid.map(|v| v as i64),
            e.dest_host,
            e.dest_host_source.as_str(),
            e.dest_sni,
            e.dest_ip,
            e.dest_port.map(|v| v as i64),
            e.protocol.as_str(),
            e.bytes_out as i64,
            e.bytes_quality.as_str(),
            e.capture_backend.as_str(),
            e.agent_version,
            e.created_at,
        ],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct DEventQuery<'a> {
    pub app_name: Option<&'a str>,
    pub dest_host: Option<&'a str>,
    pub dest_ip: Option<&'a str>,
    pub from_utc: Option<&'a str>,
    pub to_utc: Option<&'a str>,
    pub period_id: Option<&'a str>,
}

#[derive(Debug, Serialize, Deserialize)]
struct DEventCursor {
    ts_utc: String,
    id: i64,
}

/// Lists events with AND-ed filters, newest first (`ts_utc DESC, id DESC`),
/// keyset-paginated by `(ts_utc, id)`. Limit is clamped to 1..=200.
pub fn list_events(
    conn: &Connection,
    query: &DEventQuery<'_>,
    limit: u32,
    cursor: Option<&str>,
) -> Result<(Vec<DEventRow>, Option<String>), StoreError> {
    let limit = limit.clamp(1, 200);
    let decoded = match cursor {
        Some(c) => Some(
            serde_json::from_str::<DEventCursor>(&decode_cursor(c)?)
                .map_err(|e| StoreError::invalid(format!("invalid cursor: {e}")))?,
        ),
        None => None,
    };
    let mut clauses: Vec<&str> = Vec::new();
    let mut values: Vec<SqlValue> = Vec::new();
    if let Some(v) = query.app_name {
        clauses.push("app_name = ?");
        values.push(SqlValue::Text(v.to_string()));
    }
    if let Some(v) = query.dest_host {
        clauses.push("dest_host = ?");
        values.push(SqlValue::Text(v.to_string()));
    }
    if let Some(v) = query.dest_ip {
        clauses.push("dest_ip = ?");
        values.push(SqlValue::Text(v.to_string()));
    }
    if let Some(v) = query.from_utc {
        clauses.push("ts_utc >= ?");
        values.push(SqlValue::Text(v.to_string()));
    }
    if let Some(v) = query.to_utc {
        clauses.push("ts_utc <= ?");
        values.push(SqlValue::Text(v.to_string()));
    }
    if let Some(v) = query.period_id {
        clauses.push("period_id = ?");
        values.push(SqlValue::Text(v.to_string()));
    }
    if let Some(c) = &decoded {
        clauses.push("(ts_utc < ? OR (ts_utc = ? AND id < ?))");
        values.push(SqlValue::Text(c.ts_utc.clone()));
        values.push(SqlValue::Text(c.ts_utc.clone()));
        values.push(SqlValue::Integer(c.id));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let fetch = (limit + 1) as i64;
    let sql = format!(
        "SELECT {D_EVENT_COLUMNS} FROM d_events {where_sql} ORDER BY ts_utc DESC, id DESC LIMIT ?"
    );
    values.push(SqlValue::Integer(fetch));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(values.iter()), DEventRow::from_row)?;
    let mut out: Vec<DEventRow> = Vec::new();
    for row in rows {
        out.push(row?);
    }
    let next_cursor = if out.len() as u32 > limit {
        out.truncate(limit as usize);
        let last = out.last().expect("limit >= 1");
        Some(encode_cursor(
            &serde_json::to_string(&DEventCursor {
                ts_utc: last.ts_utc.clone(),
                id: last.id,
            })
            .expect("cursor serializes"),
        ))
    } else {
        None
    };
    Ok((out, next_cursor))
}

pub fn get_event_by_uuid(conn: &Connection, event_uuid: &str) -> Result<Option<DEventRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {D_EVENT_COLUMNS} FROM d_events WHERE event_uuid = ?1"),
            params![event_uuid],
            DEventRow::from_row,
        )
        .optional()?)
}

/// Deletes events by uuid (unknown uuids are ignored — idempotent).
pub fn delete_events_by_uuids(conn: &Connection, event_uuids: &[String]) -> Result<u32, StoreError> {
    let mut deleted = 0u64;
    for uuid in event_uuids {
        deleted += conn.execute("DELETE FROM d_events WHERE event_uuid = ?1", params![uuid])? as u64;
    }
    Ok(deleted as u32)
}

pub fn delete_all_events(conn: &Connection) -> Result<u32, StoreError> {
    Ok(conn.execute("DELETE FROM d_events", [])? as u32)
}

pub fn delete_events_for_period(conn: &Connection, period_id: &str) -> Result<u32, StoreError> {
    Ok(conn.execute("DELETE FROM d_events WHERE period_id = ?1", params![period_id])? as u32)
}

// ---------------------------------------------------------------------------
// d_extension_events
// ---------------------------------------------------------------------------

/// Inserts one browser-extension submission; duplicates on
/// `(ts_utc, browser, site_host, kind)` are ignored. Returns true when inserted.
pub fn insert_extension_event(
    conn: &Connection,
    e: &NewDExtensionEventRow<'_>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "INSERT OR IGNORE INTO d_extension_events (id, period_id, ts_utc, browser, extension_version,
                                                   site_host, kind, field_types_json, files_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            e.id,
            e.period_id,
            e.ts_utc,
            e.browser.as_str(),
            e.extension_version,
            e.site_host,
            e.kind.as_str(),
            e.field_types_json,
            e.files_json,
        ],
    )?;
    Ok(changed > 0)
}

pub fn get_extension_event(conn: &Connection, id: &str) -> Result<Option<DExtensionEventRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {D_EXTENSION_EVENT_COLUMNS} FROM d_extension_events WHERE id = ?1"),
            params![id],
            DExtensionEventRow::from_row,
        )
        .optional()?)
}

/// Lists extension events inside an optional UTC range, newest first. Used for
/// read-time matching and the unmatched `extension_items` rows.
pub fn list_extension_events(
    conn: &Connection,
    from_utc: Option<&str>,
    to_utc: Option<&str>,
    limit: u32,
) -> Result<Vec<DExtensionEventRow>, StoreError> {
    let limit = limit.clamp(1, 200) as i64;
    let mut clauses: Vec<&str> = Vec::new();
    let mut values: Vec<SqlValue> = Vec::new();
    if let Some(v) = from_utc {
        clauses.push("ts_utc >= ?");
        values.push(SqlValue::Text(v.to_string()));
    }
    if let Some(v) = to_utc {
        clauses.push("ts_utc <= ?");
        values.push(SqlValue::Text(v.to_string()));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let sql = format!(
        "SELECT {D_EXTENSION_EVENT_COLUMNS} FROM d_extension_events {where_sql}
         ORDER BY ts_utc DESC, id DESC LIMIT ?"
    );
    values.push(SqlValue::Integer(limit));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(values.iter()), DExtensionEventRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Lists every extension event inside an optional UTC range, newest first
/// (no page cap — used for read-time matching and the unmatched items list).
pub fn list_extension_events_range(
    conn: &Connection,
    from_utc: Option<&str>,
    to_utc: Option<&str>,
) -> Result<Vec<DExtensionEventRow>, StoreError> {
    let mut clauses: Vec<&str> = Vec::new();
    let mut values: Vec<SqlValue> = Vec::new();
    if let Some(v) = from_utc {
        clauses.push("ts_utc >= ?");
        values.push(SqlValue::Text(v.to_string()));
    }
    if let Some(v) = to_utc {
        clauses.push("ts_utc <= ?");
        values.push(SqlValue::Text(v.to_string()));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let sql = format!(
        "SELECT {D_EXTENSION_EVENT_COLUMNS} FROM d_extension_events {where_sql}
         ORDER BY ts_utc DESC, id DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(values.iter()), DExtensionEventRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Number of captured network events linked to one monitoring period (used by
/// the core stop fallback when the service is already gone).
pub fn count_events_for_period(conn: &Connection, period_id: &str) -> Result<u32, StoreError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM d_events WHERE period_id = ?1",
        params![period_id],
        |r| r.get(0),
    )?;
    Ok(count as u32)
}

pub fn delete_extension_events_by_ids(conn: &Connection, ids: &[String]) -> Result<u32, StoreError> {
    let mut deleted = 0u64;
    for id in ids {
        deleted +=
            conn.execute("DELETE FROM d_extension_events WHERE id = ?1", params![id])? as u64;
    }
    Ok(deleted as u32)
}

pub fn delete_all_extension_events(conn: &Connection) -> Result<u32, StoreError> {
    Ok(conn.execute("DELETE FROM d_extension_events", [])? as u32)
}

pub fn delete_extension_events_for_period(conn: &Connection, period_id: &str) -> Result<u32, StoreError> {
    Ok(conn.execute(
        "DELETE FROM d_extension_events WHERE period_id = ?1",
        params![period_id],
    )? as u32)
}

// ---------------------------------------------------------------------------
// d_extension_installations
// ---------------------------------------------------------------------------

pub fn get_installation(
    conn: &Connection,
    browser: DBrowser,
) -> Result<Option<DExtensionInstallationRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {D_EXTENSION_INSTALLATION_COLUMNS} FROM d_extension_installations WHERE browser = ?1"
            ),
            params![browser.as_str()],
            DExtensionInstallationRow::from_row,
        )
        .optional()?)
}

pub fn list_installations(conn: &Connection) -> Result<Vec<DExtensionInstallationRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {D_EXTENSION_INSTALLATION_COLUMNS} FROM d_extension_installations ORDER BY browser ASC"
    ))?;
    let rows = stmt.query_map([], DExtensionInstallationRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn upsert_installation(
    conn: &Connection,
    row: &DExtensionInstallationRow,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO d_extension_installations (browser, state, extension_version, connected_at,
                                                last_seen_at, disabled_at, consent_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(browser) DO UPDATE SET
             state = excluded.state,
             extension_version = excluded.extension_version,
             connected_at = excluded.connected_at,
             last_seen_at = excluded.last_seen_at,
             disabled_at = excluded.disabled_at,
             consent_id = excluded.consent_id",
        params![
            row.browser.as_str(),
            row.state.as_str(),
            row.extension_version,
            row.connected_at,
            row.last_seen_at,
            row.disabled_at,
            row.consent_id,
        ],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Startup recovery (architecture §13.3): single write pass on Engine::open
// ---------------------------------------------------------------------------

/// Applies the D startup recovery rules:
/// 1. `state='enabling'` → `disabled`, `last_error_code='D_INSTALL_FAILED'`;
/// 2. `state='stopping'` → `disabled`, `stopped_at=now` (+ crash closure below);
/// 3. `state='enabled'` and the service IPC does not answer → `error`,
///    `last_error_code='D_SERVICE_UNAVAILABLE'` (the open period stays open);
/// 4. an open period (`ended_at IS NULL`) while the state is neither `enabled`
///    nor `error` (service unavailable) → closed as `crash` (pending).
///
/// `ipc_answers` is the result of asking the service for its status.
pub fn recover_on_open(
    conn: &Connection,
    now: &str,
    ipc_answers: bool,
) -> Result<(), StoreError> {
    let Some(mut row) = get_state(conn)? else {
        return Ok(());
    };
    let mut changed = false;
    match row.state {
        DServiceState::Enabling => {
            row.state = DServiceState::Disabled;
            row.last_error_code = Some("D_INSTALL_FAILED".to_string());
            row.last_error_message =
                Some("The application stopped while module D was being enabled.".to_string());
            changed = true;
        }
        DServiceState::Stopping => {
            row.state = DServiceState::Disabled;
            row.stopped_at = Some(now.to_string());
            changed = true;
        }
        DServiceState::Enabled => {
            if !ipc_answers {
                row.state = DServiceState::Error;
                row.last_error_code = Some("D_SERVICE_UNAVAILABLE".to_string());
                row.last_error_message =
                    Some("The D service did not answer IPC after the application started.".to_string());
                changed = true;
            }
        }
        DServiceState::Disabled | DServiceState::Error => {}
    }
    if changed {
        upsert_state(conn, &row)?;
    }
    if row.state != DServiceState::Enabled && row.state != DServiceState::Error {
        close_open_periods_as_crash(conn, now)?;
    } else if row.state == DServiceState::Error && ipc_answers {
        // Defensive: an `error` state with an answering service still has no
        // active monitoring period; close stale open periods as crash.
        close_open_periods_as_crash(conn, now)?;
    }
    Ok(())
}

/// Synthesises the initial disabled state row fields for a platform (used by
/// the core when recording activation/stop transitions).
pub fn new_state_row(platform: duyarga_contract::d_event::DPlatform) -> DServiceStateRow {
    DServiceStateRow {
        id: 1,
        state: DServiceState::Disabled,
        consent_id: None,
        platform,
        service_version: None,
        permissions_json: None,
        enabled_at: None,
        started_at: None,
        stopped_at: None,
        last_event_at: None,
        lost_events: 0,
        last_error_code: None,
        last_error_message: None,
    }
}

/// Marks an extension installation disabled/installed without a consent.
pub fn set_installation_state(
    conn: &Connection,
    browser: DBrowser,
    state: DExtensionInstallState,
    disabled_at: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE d_extension_installations SET state = ?2, disabled_at = COALESCE(?3, disabled_at)
          WHERE browser = ?1",
        params![browser.as_str(), state.as_str(), disabled_at],
    )?;
    Ok(changed > 0)
}
