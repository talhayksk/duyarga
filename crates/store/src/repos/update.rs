//! Application update state repository (migration 0014, architecture §4.5,
//! §13.6 P0): the single `app_update_state` row (id = 1, never seeded),
//! startup recovery and the D "enabled before update" marker used to resume
//! module D after an update restart.

use crate::error::StoreError;
use crate::rows::{AppUpdateStateRow, APP_UPDATE_STATE_COLUMNS};
use duyarga_contract::commands::{AppUpdateCheckStatus, AppUpdateState};
use rusqlite::{params, Connection, OptionalExtension};

/// Outcome of the startup recovery of the update state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppUpdateRecovery {
    /// A row was in `installing`: the application restarted after an update
    /// (`current_version` is now the running build).
    pub installed: bool,
    /// A row was still `downloading` (the in-memory confirmation token is
    /// gone): it becomes `failed` (`APP_UPDATE_FAILED`).
    pub interrupted: bool,
    /// D was enabled before the update stopped it (the latest monitoring
    /// period was closed with `stop_reason = 'upgrade'` and D is disabled with
    /// no open period): the core must start the service / a new period.
    pub d_should_resume: bool,
}

pub fn get_state(conn: &Connection) -> Result<Option<AppUpdateStateRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {APP_UPDATE_STATE_COLUMNS} FROM app_update_state WHERE id = 1"),
            [],
            AppUpdateStateRow::from_row,
        )
        .optional()?)
}

pub fn upsert_state(conn: &Connection, row: &AppUpdateStateRow) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO app_update_state (id, channel, current_version, latest_version, last_checked_at,
                                       last_check_status, state, signature_status, last_error)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(id) DO UPDATE SET
             channel = excluded.channel,
             current_version = excluded.current_version,
             latest_version = excluded.latest_version,
             last_checked_at = excluded.last_checked_at,
             last_check_status = excluded.last_check_status,
             state = excluded.state,
             signature_status = excluded.signature_status,
             last_error = excluded.last_error",
        params![
            row.channel.as_str(),
            row.current_version,
            row.latest_version,
            row.last_checked_at,
            row.last_check_status.as_str(),
            row.state.as_str(),
            row.signature_status.map(|s| s.as_str()),
            row.last_error,
        ],
    )?;
    Ok(())
}

/// Was D enabled before the update stopped it? The update stop closes the open
/// monitoring period with `stop_reason = 'upgrade'` and keeps its records
/// (`records_action = 'kept'`); D is disabled with no open period. When that
/// period is the latest one, the restart after `installing` resumes D.
fn d_enabled_before_update(conn: &Connection) -> Result<bool, StoreError> {
    let open: Option<String> = conn
        .query_row(
            "SELECT id FROM d_monitoring_periods WHERE ended_at IS NULL LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if open.is_some() {
        return Ok(false);
    }
    let latest: Option<(Option<String>, String)> = conn
        .query_row(
            "SELECT stop_reason, records_action FROM d_monitoring_periods
              ORDER BY started_at DESC, id DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((stop_reason, records_action)) = latest else {
        return Ok(false);
    };
    if stop_reason.as_deref() != Some("upgrade") || records_action != "kept" {
        return Ok(false);
    }
    let d_state: Option<String> = conn
        .query_row("SELECT state FROM d_service_state WHERE id = 1", [], |row| row.get(0))
        .optional()?;
    Ok(d_state.as_deref() == Some("disabled"))
}

/// Startup recovery (called once per `Engine::open`, after migration):
/// - `installing` -> `idle` with `current_version = app_version` (the update
///   restart happened); `latest_version`/`last_check_status` reset; reports
///   whether D must be resumed (D was enabled before the update stop).
/// - `downloading` -> `failed` (`APP_UPDATE_FAILED`): the confirmation token
///   lives only in memory and is gone after a restart.
/// - `current_version` is always aligned with the running build.
pub fn recover_on_open(conn: &Connection, app_version: &str) -> Result<AppUpdateRecovery, StoreError> {
    let Some(mut row) = get_state(conn)? else {
        return Ok(AppUpdateRecovery::default());
    };
    let mut recovery = AppUpdateRecovery::default();
    let mut changed = false;
    if row.state == AppUpdateState::Installing {
        recovery.installed = true;
        recovery.d_should_resume = d_enabled_before_update(conn)?;
        row.state = AppUpdateState::Idle;
        row.current_version = app_version.to_string();
        row.latest_version = None;
        row.last_check_status = AppUpdateCheckStatus::Idle;
        row.last_error = None;
        changed = true;
    } else if row.state == AppUpdateState::Downloading {
        recovery.interrupted = true;
        row.state = AppUpdateState::Failed;
        row.last_error = Some("APP_UPDATE_FAILED".to_string());
        changed = true;
    }
    if row.current_version != app_version {
        row.current_version = app_version.to_string();
        changed = true;
    }
    if changed {
        upsert_state(conn, &row)?;
    }
    Ok(recovery)
}
