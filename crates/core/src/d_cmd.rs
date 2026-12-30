//! Module D commands (`d.*`, architecture §13.2/§13.3): opt-in activation via
//! two consents + a `d_activate` approval, stop flow with keep/delete decision,
//! read/delete of captured events, browser-extension status and matching.
//!
//! Every `d.*` command is behind the privacy consent gate. The core reads,
//! deletes and records stop choices in `d_events`/`d_extension_events`; the D
//! service remains the only writer of captured `d_events` in production.
//! Platform/service boundaries are injected through `DRuntime` so tests use
//! fake `DControl` + `DPlatformOps` + clock + `EventSink`.

use crate::engine::{
    approval_not_found, map_cursor_error, new_id, normalize_client_request_id, parse_params,
    to_value, Engine, LOCAL_USER,
};
use crate::mapping::{approval_row_to_dto, map_store_error, map_write_error};
use duyarga_contract::d_cmd::*;
use duyarga_contract::d_event::*;
use duyarga_contract::d_ipc::{
    DIpcStartPeriodResult, DIpcStatusResult, DIpcStopResult,
};
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{
    DExtensionStatusEvent, DInstallProgressEvent, DStatusEvent, Event,
};
use duyarga_contract::vocab::ConsentKind;
use duyarga_d_client::install::{ops, DPlatformOps, PlatformError, PlatformErrorKind, ServiceOsState};
use duyarga_d_client::{DServiceClient, IpcServiceClient, ServiceClientError};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::d::DEventQuery;
use duyarga_store::repos::{approvals, consents, d as d_repo, settings as settings_repo};
use duyarga_store::rows::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Injectable runtime: D service IPC + platform ops + clock
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DControlError {
    pub message: String,
}

impl DControlError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// High-level control boundary over the D service IPC (production wraps
/// `IpcServiceClient`; tests inject a fake).
pub trait DControl: Send + Sync {
    fn service_status(&self) -> Result<DIpcStatusResult, DControlError>;
    fn start_period(
        &self,
        period_id: &str,
        agent_version: &str,
    ) -> Result<DIpcStartPeriodResult, DControlError>;
    fn stop(&self) -> Result<DIpcStopResult, DControlError>;
    fn set_config(&self, retention_days: u32, retention_max_events: u32) -> Result<(), DControlError>;
}

/// Injectable clock for D timestamps (tests use a fixed/advancing clock).
pub trait DClock: Send + Sync {
    fn now_utc(&self) -> String;
}

pub struct SystemDClock;

impl DClock for SystemDClock {
    fn now_utc(&self) -> String {
        crate::engine::now_utc()
    }
}

struct IpcDControl {
    client: IpcServiceClient,
}

fn map_client_error(err: ServiceClientError) -> DControlError {
    DControlError::new(format!("{err:?}: {}", err.message))
}

impl DControl for IpcDControl {
    fn service_status(&self) -> Result<DIpcStatusResult, DControlError> {
        self.client
            .status()
            .map_err(map_client_error)
    }

    fn start_period(
        &self,
        period_id: &str,
        agent_version: &str,
    ) -> Result<DIpcStartPeriodResult, DControlError> {
        self.client
            .start_period(period_id, agent_version)
            .map_err(map_client_error)
    }

    fn stop(&self) -> Result<DIpcStopResult, DControlError> {
        self.client.stop().map_err(map_client_error)
    }

    fn set_config(&self, retention_days: u32, retention_max_events: u32) -> Result<(), DControlError> {
        self.client
            .set_config(retention_days, retention_max_events)
            .map_err(map_client_error)
    }
}

pub struct DRuntime {
    pub control: Arc<dyn DControl>,
    pub ops: Box<dyn DPlatformOps>,
    pub clock: Arc<dyn DClock>,
    /// Push subscription source for `evt.d.events` / `evt.d.status` (tests
    /// inject a scripted fake; production connects to the D service IPC).
    pub push: Arc<dyn crate::d_push::DPushSource>,
}

impl DRuntime {
    /// Production runtime: real NDJSON IPC client, the platform ops module and
    /// the long-lived push subscription source.
    pub fn production(data_dir: &Path) -> Self {
        Self {
            control: Arc::new(IpcDControl {
                client: IpcServiceClient::new(data_dir),
            }),
            ops: ops(),
            clock: Arc::new(SystemDClock),
            push: Arc::new(crate::d_push::IpcPushSource::new(data_dir)),
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DActivatePayload {
    consent_ids: Vec<String>,
    platform: String,
    app_version: String,
}

fn d_not_activated(state: Option<DServiceState>) -> ApiError {
    ApiError::with_details(
        ErrorCode::DNotActivated,
        "Module D is not enabled.",
        json!({ "state": state.map(|s| s.as_str()).unwrap_or("disabled") }),
    )
}

fn d_already_enabled(state: DServiceState) -> ApiError {
    ApiError::with_details(
        ErrorCode::DAlreadyEnabled,
        "Module D is already enabled.",
        json!({ "state": state.as_str() }),
    )
}

pub(crate) fn d_platform_from_os(platform: &str) -> DPlatform {
    match platform {
        "windows" => DPlatform::Windows,
        "macos" => DPlatform::Macos,
        _ => DPlatform::Linux,
    }
}

fn setting_u32(conn: &rusqlite::Connection, key: &str, default: u32) -> u32 {
    settings_repo::get(conn, key)
        .ok()
        .flatten()
        .and_then(|v| v.as_u64())
        .map(|v| v.min(u32::MAX as u64) as u32)
        .unwrap_or(default)
}

fn extension_status_items(conn: &rusqlite::Connection) -> Result<Vec<DExtensionStatus>, ApiError> {
    let rows = d_repo::list_installations(conn).map_err(map_store_error)?;
    let mut items: Vec<DExtensionStatus> = Vec::with_capacity(3);
    for browser in [DBrowser::Chrome, DBrowser::Edge, DBrowser::Firefox] {
        match rows.iter().find(|r| r.browser == browser) {
            Some(row) => items.push(row.to_contract()),
            None => items.push(DExtensionStatus {
                browser,
                state: DExtensionInstallState::NotInstalled,
                extension_version: None,
                connected_at: None,
                last_seen_at: None,
                disabled_at: None,
            }),
        }
    }
    Ok(items)
}

fn extension_event_to_match(row: &DExtensionEventRow) -> Result<DExtensionMatch, ApiError> {
    let field_types: Vec<DFieldType> = serde_json::from_str(&row.field_types_json)
        .map_err(|e| ApiError::internal(format!("d_extension_events.field_types_json invalid: {e}")))?;
    let files: Vec<DExtensionFile> = match &row.files_json {
        Some(raw) => serde_json::from_str(raw)
            .map_err(|e| ApiError::internal(format!("d_extension_events.files_json invalid: {e}")))?,
        None => Vec::new(),
    };
    Ok(DExtensionMatch {
        event_id: row.id.clone(),
        browser: row.browser,
        extension_version: row.extension_version.clone(),
        site_host: row.site_host.clone(),
        kind: row.kind,
        field_types,
        files,
        observed_at: row.ts_utc.clone(),
    })
}

fn parse_utc(value: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(value.trim())
        .ok()
        .map(|dt| dt.with_timezone(&chrono::Utc))
}

fn fmt_utc(dt: chrono::DateTime<chrono::Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

fn ts_delta_ms(a: &str, b: &str) -> Option<i64> {
    let a = parse_utc(a)?;
    let b = parse_utc(b)?;
    Some((a - b).num_milliseconds().abs())
}

fn app_matches_browser(app_name: &str, browser: DBrowser) -> bool {
    let lower = app_name.trim().to_ascii_lowercase();
    let base = lower.strip_suffix(".exe").unwrap_or(&lower);
    match browser {
        DBrowser::Chrome => base == "chrome",
        DBrowser::Edge => base == "msedge",
        DBrowser::Firefox => base == "firefox",
    }
}

/// Read-time extension matching (architecture §13.2): same host
/// (`site_host == dest_host`), browser process name (`chrome`/`msedge`/`firefox`
/// = `app.name` lowercased), `|Δts| ≤ 5 s` → nearest single match.
fn best_extension_match(event: &DEventRow, candidates: &[DExtensionEventRow]) -> Option<usize> {
    let host = event.dest_host.as_deref()?.trim();
    if host.is_empty() {
        return None;
    }
    let mut best: Option<(i64, &str, &str, usize)> = None;
    for (index, candidate) in candidates.iter().enumerate() {
        if !candidate.site_host.eq_ignore_ascii_case(host) {
            continue;
        }
        if !app_matches_browser(&event.app_name, candidate.browser) {
            continue;
        }
        let Some(delta) = ts_delta_ms(&event.ts_utc, &candidate.ts_utc) else {
            continue;
        };
        if delta > 5_000 {
            continue;
        }
        let better = match &best {
            None => true,
            Some((best_delta, best_ts, best_id, _)) => {
                (delta, candidate.ts_utc.as_str(), candidate.id.as_str())
                    < (*best_delta, *best_ts, *best_id)
            }
        };
        if better {
            best = Some((delta, candidate.ts_utc.as_str(), candidate.id.as_str(), index));
        }
    }
    best.map(|(_, _, _, index)| index)
}

fn verified_consent(
    conn: &rusqlite::Connection,
    consent_id: &str,
    expected: ConsentKind,
) -> Result<(), ApiError> {
    let row = consents::get(conn, consent_id).map_err(map_store_error)?;
    let Some(row) = row else {
        return Err(ApiError::with_details(
            ErrorCode::ConsentRequired,
            format!("No consent with id {consent_id}."),
            json!({ "consent_kind": expected.as_str(), "consent_id": consent_id }),
        ));
    };
    if !row.granted || row.revoked_at.is_some() || row.kind != expected {
        return Err(ApiError::with_details(
            ErrorCode::ConsentRequired,
            format!("Consent {consent_id} is not an active {} consent.", expected.as_str()),
            json!({ "consent_kind": expected.as_str(), "consent_id": consent_id }),
        ));
    }
    Ok(())
}

/// Validates the two D activation consents: exactly two distinct ids, one
/// `d_activation` and one `d_institution_statement`, both granted and not
/// revoked. Returns `(d_activation_id, d_institution_statement_id)`.
fn verify_d_activate_consents(
    conn: &rusqlite::Connection,
    consent_ids: &[String],
) -> Result<(String, String), ApiError> {
    if consent_ids.len() != 2 {
        return Err(ApiError::param(
            "consent_ids",
            "exactly two consent ids are required (d_activation + d_institution_statement)",
        ));
    }
    let a = consent_ids[0].trim();
    let b = consent_ids[1].trim();
    if a.is_empty() || b.is_empty() || a == b {
        return Err(ApiError::param(
            "consent_ids",
            "consent_ids must be two distinct non-empty ids",
        ));
    }
    let mut activation: Option<String> = None;
    let mut statement: Option<String> = None;
    for id in [a, b] {
        let row = consents::get(conn, id).map_err(map_store_error)?.ok_or_else(|| {
            ApiError::with_details(
                ErrorCode::ConsentRequired,
                format!("No consent with id {id}."),
                json!({ "consent_id": id, "reason": "consent_not_found" }),
            )
        })?;
        if !row.granted || row.revoked_at.is_some() {
            return Err(ApiError::with_details(
                ErrorCode::ConsentRequired,
                format!("Consent {id} is not granted or was revoked."),
                json!({ "consent_id": id, "consent_kind": row.kind.as_str(), "reason": "consent_revoked" }),
            ));
        }
        match row.kind {
            ConsentKind::DActivation => {
                if activation.is_some() {
                    return Err(ApiError::param(
                        "consent_ids",
                        "both consents cannot be d_activation; one must be d_institution_statement",
                    ));
                }
                activation = Some(row.id);
            }
            ConsentKind::DInstitutionStatement => {
                if statement.is_some() {
                    return Err(ApiError::param(
                        "consent_ids",
                        "both consents cannot be d_institution_statement; one must be d_activation",
                    ));
                }
                statement = Some(row.id);
            }
            other => {
                return Err(ApiError::param(
                    "consent_ids",
                    format!(
                        "consent kind {} cannot be used for module D activation",
                        other.as_str()
                    ),
                ));
            }
        }
    }
    match (activation, statement) {
        (Some(act), Some(stmt)) => Ok((act, stmt)),
        _ => Err(ApiError::param(
            "consent_ids",
            "one d_activation and one d_institution_statement consent are required",
        )),
    }
}

fn platform_error_code(err: &PlatformError) -> (&'static str, DInstallStepStatus) {
    match err.kind {
        PlatformErrorKind::ElevationDenied => ("D_ELEVATION_DENIED", DInstallStepStatus::Denied),
        PlatformErrorKind::PermissionRequired => ("D_PERMISSION_REQUIRED", DInstallStepStatus::Denied),
        PlatformErrorKind::UnsupportedKernel => ("UNSUPPORTED_KERNEL", DInstallStepStatus::Failed),
        PlatformErrorKind::InstallFailed | PlatformErrorKind::Unavailable => {
            ("D_INSTALL_FAILED", DInstallStepStatus::Failed)
        }
    }
}

impl Engine {
    fn d_platform(&self) -> DPlatform {
        d_platform_from_os(&self.platform)
    }

    pub(crate) fn d_clock_now(&self) -> String {
        self.d_runtime.clock.now_utc()
    }

    /// Builds the current `DStatus` snapshot from the DB, the platform ops
    /// probe/OS state and settings (never mutates anything).
    pub(crate) fn build_d_status(&self) -> Result<DStatus, ApiError> {
        let (row, active_period, pending_stop_period, extension, retention_days, retention_max_events) = {
            let conn = self.db.conn();
            let row = d_repo::get_state(&conn).map_err(map_store_error)?;
            let active = d_repo::open_period(&conn).map_err(map_store_error)?.map(|p| p.to_contract());
            let pending = d_repo::latest_pending_stop_period(&conn)
                .map_err(map_store_error)?
                .map(|p| p.to_contract());
            let extension = extension_status_items(&conn)?;
            let days = setting_u32(&conn, "d_retention_days", 30);
            let max_events = setting_u32(&conn, "d_retention_max_events", 1_000_000);
            (row, active, pending, extension, days, max_events)
        };
        let (supported, unsupported_reason_code) = match self.d_runtime.ops.probe_support() {
            Ok(()) => (true, None),
            Err(err) => (false, Some(err.code().to_string())),
        };
        let (service_installed, service_running) = match self.d_runtime.ops.os_state() {
            ServiceOsState::Running => (true, true),
            ServiceOsState::Stopped => (true, false),
            ServiceOsState::NotInstalled | ServiceOsState::Unknown => (false, false),
        };
        Ok(match row {
            None => DStatus {
                state: DServiceState::Disabled,
                platform: self.d_platform(),
                supported,
                unsupported_reason_code,
                service_installed,
                service_running,
                consent_id: None,
                service_version: None,
                enabled_at: None,
                started_at: None,
                stopped_at: None,
                last_event_at: None,
                lost_events: 0,
                last_error_code: None,
                last_error_message: None,
                active_period,
                pending_stop_period,
                retention_days,
                retention_max_events,
                extension,
            },
            Some(row) => DStatus {
                state: row.state,
                platform: row.platform,
                supported,
                unsupported_reason_code,
                service_installed,
                service_running,
                consent_id: row.consent_id,
                service_version: row.service_version,
                enabled_at: row.enabled_at,
                started_at: row.started_at,
                stopped_at: row.stopped_at,
                last_event_at: row.last_event_at,
                lost_events: row.lost_events,
                last_error_code: row.last_error_code,
                last_error_message: row.last_error_message,
                active_period,
                pending_stop_period,
                retention_days,
                retention_max_events,
                extension,
            },
        })
    }

    // -----------------------------------------------------------------------
    // d.status
    // -----------------------------------------------------------------------

    pub(crate) fn cmd_d_status(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let _: DNoParams = parse_params(params)?;
        to_value(self.build_d_status()?)
    }

    // -----------------------------------------------------------------------
    // d.prepareActivate
    // -----------------------------------------------------------------------

    pub(crate) fn cmd_d_prepare_activate(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: DPrepareActivateParams = parse_params(params)?;
        let client_request_id = normalize_client_request_id(p.client_request_id.as_deref())?;
        let (activation_id, statement_id, existing_state) = {
            let conn = self.db.conn();
            let (activation_id, statement_id) = verify_d_activate_consents(&conn, &p.consent_ids)?;
            let state = d_repo::get_state(&conn).map_err(map_store_error)?.map(|r| r.state);
            (activation_id, statement_id, state)
        };
        if existing_state == Some(DServiceState::Enabled) {
            return Err(d_already_enabled(DServiceState::Enabled));
        }

        if let Some(cid) = &client_request_id {
            let existing = {
                let conn = self.db.conn();
                approvals::get_by_client_request(&conn, cid).map_err(map_store_error)?
            };
            if let Some(row) = existing {
                if row.kind != "d_activate" {
                    return Err(ApiError::param(
                        "client_request_id",
                        "client_request_id was already used for another approval",
                    ));
                }
                if row.status != "pending" {
                    return Err(crate::approval_cmd::approval_already_decided(&row));
                }
                return to_value(DPrepareActivateResult {
                    approval_id: row.id.clone(),
                    approval: approval_row_to_dto(&row)?,
                });
            }
        }

        let platform = self.d_platform();
        let payload = json!({
            "consent_ids": [activation_id, statement_id],
            "platform": platform.as_str(),
            "app_version": self.app_version,
        });
        let payload_json =
            serde_json::to_string(&payload).map_err(|e| ApiError::internal(e.to_string()))?;
        let payload_hash = duyarga_ai::canonical::hash_canonical(&payload)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let now = self.d_clock_now();
        let approval_id = new_id();
        {
            let conn = self.db.conn();
            approvals::insert(
                &conn,
                &NewApprovalRow {
                    id: &approval_id,
                    session_id: None,
                    kind: "d_activate",
                    subject_type: "d_service",
                    subject_id: "activate",
                    payload_json: &payload_json,
                    payload_hash: &payload_hash,
                    confirmations_json: None,
                    client_request_id: client_request_id.as_deref(),
                    requested_at: &now,
                },
            )
            .map_err(map_write_error)?;
        }
        let row = {
            let conn = self.db.conn();
            approvals::get(&conn, &approval_id).map_err(map_store_error)?
        }
        .ok_or_else(|| approval_not_found(&approval_id))?;
        to_value(DPrepareActivateResult {
            approval_id,
            approval: approval_row_to_dto(&row)?,
        })
    }

    // -----------------------------------------------------------------------
    // d_activate approval execution
    // -----------------------------------------------------------------------

    /// Executes an approved `d_activate` approval synchronously (architecture
    /// §13.2): re-validates the two consents, sets `state='enabling'`, runs the
    /// OS install with `evt.d.install_progress` steps, then either enables D
    /// (state enabled, `enabled_at/started_at`, consent id, new monitoring
    /// period + IPC `start_period`) or records the failure (`D_ELEVATION_DENIED`
    /// / `D_PERMISSION_REQUIRED` / `UNSUPPORTED_KERNEL` / `D_INSTALL_FAILED`).
    pub(crate) fn approve_d_activate(
        &self,
        approval: &ApprovalRow,
        payload: &Value,
        _now: &str,
    ) -> Result<DStatus, ApiError> {
        let p: DActivatePayload = serde_json::from_value(payload.clone())
            .map_err(|e| ApiError::internal(format!("d_activate approval payload invalid: {e}")))?;
        let platform = self.d_platform();
        if p.platform != platform.as_str() {
            return Err(ApiError::with_details(
                ErrorCode::ApprovalContextChanged,
                "The activation payload platform does not match this machine.",
                json!({ "approval_id": approval.id, "reason": "platform_changed" }),
            ));
        }
        let _ = &p.app_version;
        let clock_now = self.d_clock_now();

        // 1. Re-validate the two consents (they may have been revoked after prepare).
        let consent_check = {
            let conn = self.db.conn();
            verify_d_activate_consents(&conn, &p.consent_ids)
        };
        let (activation_consent_id, _statement_id) = match consent_check {
            Ok(ids) => ids,
            Err(err) => {
                let mut conn = self.db.conn();
                let _ = immediate_transaction(&mut conn, |tx| {
                    approvals::invalidate(tx, &approval.id, &clock_now, "consent_changed")?;
                    Ok(())
                });
                return Err(err);
            }
        };

        // 2. Consume the approval + set state 'enabling'.
        let consumed = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                let changed = approvals::mark_approved(tx, &approval.id, &clock_now, LOCAL_USER, None)?;
                if !changed {
                    return Ok(false);
                }
                let mut state = d_repo::get_state(tx)?.unwrap_or_else(|| d_repo::new_state_row(platform));
                state.platform = platform;
                state.state = DServiceState::Enabling;
                state.last_error_code = None;
                state.last_error_message = None;
                d_repo::upsert_state(tx, &state)?;
                Ok(true)
            })
            .map_err(map_write_error)?
        };
        if !consumed {
            let current = {
                let conn = self.db.conn();
                approvals::get(&conn, &approval.id).map_err(map_store_error)?
            }
            .ok_or_else(|| approval_not_found(&approval.id))?;
            return Err(crate::approval_cmd::approval_already_decided(&current));
        }

        // 3. Run the OS install with progress events.
        let progress: Mutex<(DInstallStep, DInstallStepStatus)> =
            Mutex::new((DInstallStep::Elevation, DInstallStepStatus::Pending));
        let on_step = |step: DInstallStep, status: DInstallStepStatus, error_code: Option<&str>| {
            *progress.lock().unwrap() = (step, status);
            self.emit(Event::DInstallProgress(DInstallProgressEvent {
                step,
                status,
                error_code: error_code.map(|s| s.to_string()),
            }));
        };
        let install_result = self.d_runtime.ops.install(&self.data_dir, &on_step);

        match install_result {
            Ok(()) => {
                // Native messaging host manifests: optional, a failure never disables D.
                let _ = duyarga_d_client::nm_install::ensure_host_manifest(&self.data_dir);

                // Ensure a final verify/ok step was reported.
                let last = *progress.lock().unwrap();
                if last != (DInstallStep::Verify, DInstallStepStatus::Ok) {
                    self.emit(Event::DInstallProgress(DInstallProgressEvent {
                        step: DInstallStep::Verify,
                        status: DInstallStepStatus::Ok,
                        error_code: None,
                    }));
                }

                // Start the first monitoring period through the service IPC.
                let period_id = new_id();
                let started_at = self.d_clock_now();
                match self.d_runtime.control.start_period(&period_id, &self.app_version) {
                    Ok(result) => {
                        let period_id = result.period_id;
                        let saved = {
                            let mut conn = self.db.conn();
                            immediate_transaction(&mut conn, |tx| {
                                let mut state = d_repo::get_state(tx)?
                                    .unwrap_or_else(|| d_repo::new_state_row(platform));
                                state.platform = platform;
                                state.state = DServiceState::Enabled;
                                state.consent_id = Some(activation_consent_id.clone());
                                state.service_version = Some(self.app_version.clone());
                                state.enabled_at = Some(started_at.clone());
                                state.started_at = Some(started_at.clone());
                                state.stopped_at = None;
                                state.last_error_code = None;
                                state.last_error_message = None;
                                d_repo::upsert_state(tx, &state)?;
                                d_repo::insert_period(
                                    tx,
                                    &NewDMonitoringPeriodRow {
                                        id: &period_id,
                                        started_at: &started_at,
                                    },
                                )?;
                                let result_json =
                                    json!({ "state": "enabled", "period_id": period_id }).to_string();
                                approvals::mark_executed(tx, &approval.id, &started_at, &result_json)?;
                                Ok((state.lost_events, state.last_event_at.clone()))
                            })
                            .map_err(map_write_error)?
                        };
                        self.emit(Event::DStatus(DStatusEvent {
                            state: DServiceState::Enabled,
                            lost_events: saved.0,
                            last_event_at: saved.1,
                        }));
                        // D is enabled now: start the long-lived IPC push loop.
                        self.d_push.start();
                        self.build_d_status()
                    }
                    Err(err) => {
                        // Service installed but did not answer start_period: record a failure.
                        self.emit(Event::DInstallProgress(DInstallProgressEvent {
                            step: DInstallStep::Verify,
                            status: DInstallStepStatus::Failed,
                            error_code: Some("D_INSTALL_FAILED".to_string()),
                        }));
                        self.fail_d_activate(
                            approval,
                            platform,
                            "D_INSTALL_FAILED",
                            &format!("The D service did not accept start_period: {}", err.message),
                            &started_at,
                        )
                    }
                }
            }
            Err(err) => {
                let (code, step_status) = platform_error_code(&err);
                let step = progress.lock().unwrap().0;
                // Always report the final failed/denied step with its error code.
                self.emit(Event::DInstallProgress(DInstallProgressEvent {
                    step,
                    status: step_status,
                    error_code: Some(code.to_string()),
                }));
                self.fail_d_activate(approval, platform, code, &err.message, &self.d_clock_now())
            }
        }
    }

    fn fail_d_activate(
        &self,
        approval: &ApprovalRow,
        platform: DPlatform,
        code: &str,
        message: &str,
        now: &str,
    ) -> Result<DStatus, ApiError> {
        let (lost_events, last_event_at) = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                let mut state = d_repo::get_state(tx)?
                    .unwrap_or_else(|| d_repo::new_state_row(platform));
                state.platform = platform;
                state.state = DServiceState::Disabled;
                state.last_error_code = Some(code.to_string());
                state.last_error_message = Some(message.to_string());
                state.enabled_at = None;
                state.started_at = None;
                state.stopped_at = None;
                d_repo::upsert_state(tx, &state)?;
                let result_json = json!({ "state": "disabled", "error_code": code }).to_string();
                approvals::mark_failed(tx, &approval.id, now, code, &result_json)?;
                Ok((state.lost_events, state.last_event_at.clone()))
            })
            .map_err(map_write_error)?
        };
        self.emit(Event::DStatus(DStatusEvent {
            state: DServiceState::Disabled,
            lost_events,
            last_event_at,
        }));
        self.build_d_status()
    }

    /// Rejection of a `d_activate` approval: D stays disabled with a recorded
    /// error and a denied install step.
    pub(crate) fn reject_d_activate(&self, _approval: &ApprovalRow) -> Result<DStatus, ApiError> {
        let clock_now = self.d_clock_now();
        let platform = self.d_platform();
        let (lost_events, last_event_at) = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                let mut state = d_repo::get_state(tx)?
                    .unwrap_or_else(|| d_repo::new_state_row(platform));
                state.platform = platform;
                state.state = DServiceState::Disabled;
                state.last_error_code = Some("D_ELEVATION_DENIED".to_string());
                state.last_error_message =
                    Some("The user rejected module D activation.".to_string());
                d_repo::upsert_state(tx, &state)?;
                Ok((state.lost_events, state.last_event_at.clone()))
            })
            .map_err(map_write_error)?
        };
        let _ = clock_now;
        self.emit(Event::DInstallProgress(DInstallProgressEvent {
            step: DInstallStep::Elevation,
            status: DInstallStepStatus::Denied,
            error_code: Some("D_ELEVATION_DENIED".to_string()),
        }));
        self.emit(Event::DStatus(DStatusEvent {
            state: DServiceState::Disabled,
            lost_events,
            last_event_at,
        }));
        self.build_d_status()
    }

    // -----------------------------------------------------------------------
    // d.stop / d.resolveStopChoice
    // -----------------------------------------------------------------------

    pub(crate) fn cmd_d_stop(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let _: DNoParams = parse_params(params)?;
        let now = self.d_clock_now();
        to_value(self.perform_d_stop(&now)?)
    }

    /// Stops module D: IPC `stop` (10 s client timeout) → service closes the
    /// period (`user_stop`, `pending`) and stops/disables itself; if the
    /// service is unreachable and not running, the core closes the open period
    /// (fallback); if it still runs, `D_SERVICE_UNAVAILABLE` and the state is
    /// restored to `enabled`.
    fn perform_d_stop(&self, now: &str) -> Result<DStopResult, ApiError> {
        self.perform_d_stop_with(now, DStopReason::UserStop)
    }

    /// Same flow with an explicit stop reason: `DStopReason::Upgrade` is used
    /// by the application update (`appUpdate.install`) - the period closes with
    /// `stop_reason = 'upgrade'` and its records are kept without asking
    /// (E-47 applies to user stops only).
    pub(crate) fn perform_d_stop_with(
        &self,
        now: &str,
        reason: DStopReason,
    ) -> Result<DStopResult, ApiError> {
        let platform = self.d_platform();
        let (previous, open_period) = {
            let conn = self.db.conn();
            let state = d_repo::get_state(&conn).map_err(map_store_error)?;
            let Some(mut state) = state else {
                return Err(d_not_activated(None));
            };
            if state.state != DServiceState::Enabled {
                return Err(d_not_activated(Some(state.state)));
            }
            let open = d_repo::open_period(&conn).map_err(map_store_error)?;
            state.state = DServiceState::Stopping;
            d_repo::upsert_state(&conn, &state).map_err(map_write_error)?;
            (state, open)
        };

        match self.d_runtime.control.stop() {
            Ok(stop_result) => {
                let period_id = stop_result
                    .period_id
                    .clone()
                    .or_else(|| open_period.as_ref().map(|p| p.id.clone()))
                    .unwrap_or_default();
                let ended_at = stop_result
                    .ended_at
                    .clone()
                    .unwrap_or_else(|| now.to_string());
                let (lost_events, last_event_at, records_action, event_count) = {
                    let mut conn = self.db.conn();
                    immediate_transaction(&mut conn, |tx| {
                        if !period_id.is_empty() {
                            if let Some(period) = d_repo::get_period(tx, &period_id)? {
                                if period.ended_at.is_none() {
                                    if reason == DStopReason::Upgrade {
                                        d_repo::close_period_for_upgrade(
                                            tx,
                                            &period_id,
                                            &ended_at,
                                            Some(stop_result.event_count),
                                        )?;
                                    } else {
                                        d_repo::close_period(
                                            tx,
                                            &period_id,
                                            &ended_at,
                                            reason,
                                            Some(stop_result.event_count),
                                        )?;
                                    }
                                }
                            }
                        }
                        let mut state = d_repo::get_state(tx)?
                            .unwrap_or_else(|| d_repo::new_state_row(platform));
                        state.state = DServiceState::Disabled;
                        state.stopped_at = Some(ended_at.clone());
                        state.last_error_code = None;
                        state.last_error_message = None;
                        d_repo::upsert_state(tx, &state)?;
                        let period = if period_id.is_empty() {
                            None
                        } else {
                            d_repo::get_period(tx, &period_id)?
                        };
                        let records_action = period
                            .as_ref()
                            .map(|p| p.records_action)
                            .unwrap_or(DRecordsAction::Pending);
                        let event_count = period
                            .as_ref()
                            .map(|p| p.event_count)
                            .unwrap_or(stop_result.event_count);
                        Ok((
                            state.lost_events,
                            state.last_event_at.clone(),
                            records_action,
                            event_count,
                        ))
                    })
                    .map_err(map_write_error)?
                };
                self.emit(Event::DStatus(DStatusEvent {
                    state: DServiceState::Disabled,
                    lost_events,
                    last_event_at,
                }));
                // The service stopped and closed the IPC pipe: end the push loop.
                self.d_push.stop();
                Ok(DStopResult {
                    state: DServiceState::Disabled,
                    period_id,
                    event_count,
                    records_action,
                })
            }
            Err(_ipc_err) => {
                let os_state = self.d_runtime.ops.os_state();
                if os_state == ServiceOsState::Running {
                    // Service still runs but did not answer: restore enabled and fail.
                    let conn = self.db.conn();
                    let mut restored = previous;
                    restored.state = DServiceState::Enabled;
                    d_repo::upsert_state(&conn, &restored).map_err(map_write_error)?;
                    return Err(ApiError::with_details(
                        ErrorCode::DServiceUnavailable,
                        "The D service is still running but did not answer the stop request.",
                        json!({ "state": "enabled", "reason": "service_stop_unanswered" }),
                    ));
                }
                // Service is gone: core fallback closes the open period.
                let (period_id, event_count, lost_events, last_event_at) = {
                    let mut conn = self.db.conn();
                    immediate_transaction(&mut conn, |tx| {
                        let mut event_count = 0u32;
                        let mut period_id = String::new();
                        if let Some(period) = open_period.as_ref() {
                            period_id = period.id.clone();
                            event_count = d_repo::count_events_for_period(tx, &period.id)?;
                            if period.ended_at.is_none() {
                                if reason == DStopReason::Upgrade {
                                    d_repo::close_period_for_upgrade(
                                        tx,
                                        &period.id,
                                        now,
                                        Some(event_count),
                                    )?;
                                } else {
                                    d_repo::close_period(
                                        tx,
                                        &period.id,
                                        now,
                                        reason,
                                        Some(event_count),
                                    )?;
                                }
                            }
                        }
                        let mut state = d_repo::get_state(tx)?
                            .unwrap_or_else(|| d_repo::new_state_row(platform));
                        state.state = DServiceState::Disabled;
                        state.stopped_at = Some(now.to_string());
                        state.last_error_code = None;
                        state.last_error_message = None;
                        d_repo::upsert_state(tx, &state)?;
                        Ok((period_id, event_count, state.lost_events, state.last_event_at.clone()))
                    })
                    .map_err(map_write_error)?
                };
                self.emit(Event::DStatus(DStatusEvent {
                    state: DServiceState::Disabled,
                    lost_events,
                    last_event_at,
                }));
                self.d_push.stop();
                Ok(DStopResult {
                    state: DServiceState::Disabled,
                    period_id,
                    event_count,
                    records_action: if reason == DStopReason::Upgrade {
                        DRecordsAction::Kept
                    } else {
                        DRecordsAction::Pending
                    },
                })
            }
        }
    }

    /// `runtime.stopAll()` D branch: only runs when D is enabled.
    pub(crate) fn stop_d_for_runtime_stop_all(&self) -> Result<bool, ApiError> {
        let enabled = {
            let conn = self.db.conn();
            d_repo::get_state(&conn)
                .map_err(map_store_error)?
                .map(|r| r.state == DServiceState::Enabled)
                .unwrap_or(false)
        };
        if !enabled {
            return Ok(false);
        }
        let now = self.d_clock_now();
        self.perform_d_stop(&now)?;
        Ok(true)
    }

    pub(crate) fn cmd_d_resolve_stop_choice(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: DResolveStopChoiceParams = parse_params(params)?;
        let period_id = p.period_id.trim();
        if period_id.is_empty() {
            return Err(ApiError::param("period_id", "period_id must not be empty"));
        }
        let result = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                let period = d_repo::get_period(tx, period_id)?;
                let Some(period) = period else {
                    return Ok(Err(ApiError::with_details(
                        ErrorCode::DStopNotPending,
                        format!("No monitoring period with id {period_id}."),
                        json!({ "period_id": period_id, "reason": "period_not_found" }),
                    )));
                };
                if period.ended_at.is_none() || period.records_action != DRecordsAction::Pending {
                    return Ok(Err(ApiError::with_details(
                        ErrorCode::DStopNotPending,
                        "The monitoring period is not awaiting a keep/delete decision.",
                        json!({
                            "period_id": period_id,
                            "records_action": period.records_action.as_str(),
                            "ended": period.ended_at.is_some(),
                        }),
                    )));
                }
                match p.action {
                    DStopChoiceAction::Keep => {
                        let changed = d_repo::set_records_action(tx, period_id, DRecordsAction::Kept)?;
                        if !changed {
                            return Ok(Err(ApiError::with_details(
                                ErrorCode::DStopNotPending,
                                "The monitoring period is no longer awaiting a decision.",
                                json!({ "period_id": period_id }),
                            )));
                        }
                        Ok(Ok(DResolveStopChoiceResult {
                            period_id: period_id.to_string(),
                            records_action: DRecordsAction::Kept,
                            deleted_events: 0,
                            deleted_extension_events: 0,
                        }))
                    }
                    DStopChoiceAction::Delete => {
                        let deleted_events = d_repo::delete_events_for_period(tx, period_id)?;
                        let deleted_extension_events =
                            d_repo::delete_extension_events_for_period(tx, period_id)?;
                        let changed = d_repo::set_records_action(tx, period_id, DRecordsAction::Deleted)?;
                        if !changed {
                            return Ok(Err(ApiError::with_details(
                                ErrorCode::DStopNotPending,
                                "The monitoring period is no longer awaiting a decision.",
                                json!({ "period_id": period_id }),
                            )));
                        }
                        Ok(Ok(DResolveStopChoiceResult {
                            period_id: period_id.to_string(),
                            records_action: DRecordsAction::Deleted,
                            deleted_events,
                            deleted_extension_events,
                        }))
                    }
                }
            })
            .map_err(map_write_error)?
        };
        match result {
            Ok(res) => to_value(res),
            Err(err) => Err(err),
        }
    }

    // -----------------------------------------------------------------------
    // d.events.*
    // -----------------------------------------------------------------------

    fn event_item_for(
        &self,
        conn: &rusqlite::Connection,
        row: &DEventRow,
    ) -> Result<DEventItem, ApiError> {
        event_item_for_conn(conn, row)
    }

    pub(crate) fn cmd_d_events_list(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: DEventsListParams = parse_params(params)?;
        let limit = p.limit.unwrap_or(50).clamp(1, 200);
        let query = DEventQuery {
            app_name: p.filter.app_name.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            dest_host: p.filter.dest_host.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            dest_ip: p.filter.dest_ip.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            from_utc: p.filter.from_utc.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            to_utc: p.filter.to_utc.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            period_id: p.filter.period_id.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        };
        let (items, extension_items, next_cursor) = {
            let conn = self.db.conn();
            let (rows, next_cursor) =
                d_repo::list_events(&conn, &query, limit, p.cursor.as_deref())
                    .map_err(map_cursor_error)?;
            // Candidate extension events around the page's events for read-time matching.
            let candidates_for_matching: Vec<DExtensionEventRow> = if rows.is_empty() {
                Vec::new()
            } else {
                let mut min_dt: Option<chrono::DateTime<chrono::Utc>> = None;
                let mut max_dt: Option<chrono::DateTime<chrono::Utc>> = None;
                for row in &rows {
                    if let Some(dt) = parse_utc(&row.ts_utc) {
                        min_dt = Some(min_dt.map_or(dt, |m| m.min(dt)));
                        max_dt = Some(max_dt.map_or(dt, |m| m.max(dt)));
                    }
                }
                match (min_dt, max_dt) {
                    (Some(min), Some(max)) => {
                        let from = fmt_utc(min - chrono::Duration::seconds(5));
                        let to = fmt_utc(max + chrono::Duration::seconds(5));
                        d_repo::list_extension_events_range(&conn, Some(&from), Some(&to))
                            .map_err(map_store_error)?
                    }
                    _ => Vec::new(),
                }
            };
            let mut matched_extension_ids: BTreeSet<String> = BTreeSet::new();
            let mut items: Vec<DEventItem> = Vec::with_capacity(rows.len());
            for row in &rows {
                let extension_match = match best_extension_match(row, &candidates_for_matching) {
                    Some(index) => {
                        let candidate = &candidates_for_matching[index];
                        matched_extension_ids.insert(candidate.id.clone());
                        Some(extension_event_to_match(candidate)?)
                    }
                    None => None,
                };
                items.push(DEventItem {
                    id: row.id,
                    period_id: row.period_id.clone(),
                    event: row.to_contract(),
                    extension_match,
                });
            }
            // Unmatched extension events in the same time window (independent rows).
            let extension_items: Vec<DExtensionMatch> = {
                let (from, to) = match (&query.from_utc, &query.to_utc) {
                    (from, to) if from.is_some() || to.is_some() => {
                        (from.map(|s| s.to_string()), to.map(|s| s.to_string()))
                    }
                    _ => {
                        let mut min_dt: Option<chrono::DateTime<chrono::Utc>> = None;
                        let mut max_dt: Option<chrono::DateTime<chrono::Utc>> = None;
                        for row in &rows {
                            if let Some(dt) = parse_utc(&row.ts_utc) {
                                min_dt = Some(min_dt.map_or(dt, |m| m.min(dt)));
                                max_dt = Some(max_dt.map_or(dt, |m| m.max(dt)));
                            }
                        }
                        match (min_dt, max_dt) {
                            (Some(min), Some(max)) => (
                                Some(fmt_utc(min - chrono::Duration::seconds(5))),
                                Some(fmt_utc(max + chrono::Duration::seconds(5))),
                            ),
                            _ => (None, None),
                        }
                    }
                };
                if from.is_none() && to.is_none() {
                    Vec::new()
                } else {
                    let rows = d_repo::list_extension_events_range(
                        &conn,
                        from.as_deref(),
                        to.as_deref(),
                    )
                    .map_err(map_store_error)?;
                    let mut out: Vec<DExtensionMatch> = Vec::new();
                    for row in rows {
                        if matched_extension_ids.contains(&row.id) {
                            continue;
                        }
                        out.push(extension_event_to_match(&row)?);
                        if out.len() >= 200 {
                            break;
                        }
                    }
                    out
                }
            };
            (items, extension_items, next_cursor)
        };
        to_value(DEventsListResult {
            items,
            extension_items,
            next_cursor,
        })
    }

    pub(crate) fn cmd_d_events_get(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: DEventsGetParams = parse_params(params)?;
        let event_uuid = p.event_uuid.trim();
        if event_uuid.is_empty() {
            return Err(ApiError::param("event_uuid", "event_uuid must not be empty"));
        }
        let conn = self.db.conn();
        let row = d_repo::get_event_by_uuid(&conn, event_uuid)
            .map_err(map_store_error)?
            .ok_or_else(|| {
                ApiError::with_details(
                    ErrorCode::NotFound,
                    format!("No D event with uuid {event_uuid}"),
                    json!({ "event_uuid": event_uuid }),
                )
            })?;
        to_value(self.event_item_for(&conn, &row)?)
    }

    pub(crate) fn cmd_d_events_delete(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: DEventsDeleteParams = parse_params(params)?;
        let uuids: Vec<String> = p
            .event_uuids
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let result = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                // Collect existing events + matched extension events before deleting.
                let mut existing: Vec<DEventRow> = Vec::new();
                for uuid in &uuids {
                    if let Some(row) = d_repo::get_event_by_uuid(tx, uuid)? {
                        existing.push(row);
                    }
                }
                let mut matched_ext_ids: BTreeSet<String> = BTreeSet::new();
                if !existing.is_empty() {
                    let mut min_dt: Option<chrono::DateTime<chrono::Utc>> = None;
                    let mut max_dt: Option<chrono::DateTime<chrono::Utc>> = None;
                    for row in &existing {
                        if let Some(dt) = parse_utc(&row.ts_utc) {
                            min_dt = Some(min_dt.map_or(dt, |m| m.min(dt)));
                            max_dt = Some(max_dt.map_or(dt, |m| m.max(dt)));
                        }
                    }
                    if let (Some(min), Some(max)) = (min_dt, max_dt) {
                        let from = fmt_utc(min - chrono::Duration::seconds(5));
                        let to = fmt_utc(max + chrono::Duration::seconds(5));
                        let candidates = d_repo::list_extension_events_range(tx, Some(&from), Some(&to))?;
                        for row in &existing {
                            if let Some(index) = best_extension_match(row, &candidates) {
                                matched_ext_ids.insert(candidates[index].id.clone());
                            }
                        }
                    }
                }
                let deleted_events = d_repo::delete_events_by_uuids(tx, &uuids)?;
                let ext_ids: Vec<String> = matched_ext_ids.into_iter().collect();
                let deleted_extension_events = d_repo::delete_extension_events_by_ids(tx, &ext_ids)?;
                // Only count extension deletions for events that actually existed.
                let deleted_extension_events = if existing.is_empty() {
                    0
                } else {
                    deleted_extension_events
                };
                Ok(DDeleteEventsResult {
                    deleted_events,
                    deleted_extension_events,
                })
            })
            .map_err(map_write_error)?
        };
        to_value(result)
    }

    pub(crate) fn cmd_d_events_delete_all(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let _: DNoParams = parse_params(params)?;
        let result = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                let deleted_events = d_repo::delete_all_events(tx)?;
                let deleted_extension_events = d_repo::delete_all_extension_events(tx)?;
                Ok(DDeleteAllResult {
                    deleted_events,
                    deleted_extension_events,
                })
            })
            .map_err(map_write_error)?
        };
        // S3-04: "Verileri sil" also removes the extension spool (queued page
        // submits the service did not ingest yet) and the cached extension
        // config, so deleted data is not re-ingested on the next start and no
        // domain metadata is left behind in the data directory.
        if let Err(err) = duyarga_d_client::nm_listener::delete_extension_data(&self.data_dir) {
            return Err(ApiError::new(
                ErrorCode::DbWriteFailed,
                format!("cannot delete extension data: {err}"),
            ));
        }
        to_value(result)
    }

    // -----------------------------------------------------------------------
    // d.extension.*
    // -----------------------------------------------------------------------

    pub(crate) fn cmd_d_extension_status(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let _: DNoParams = parse_params(params)?;
        let (items, d_enabled) = {
            let conn = self.db.conn();
            let items = extension_status_items(&conn)?;
            let d_enabled = d_repo::get_state(&conn)
                .map_err(map_store_error)?
                .map(|r| r.state == DServiceState::Enabled)
                .unwrap_or(false);
            (items, d_enabled)
        };
        to_value(DExtensionStatusResult { items, d_enabled })
    }

    pub(crate) fn cmd_d_extension_set_enabled(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: DExtensionSetEnabledParams = parse_params(params)?;
        let now = self.d_clock_now();
        let status = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                let state = d_repo::get_state(tx)?;
                let d_enabled = state
                    .as_ref()
                    .map(|r| r.state == DServiceState::Enabled)
                    .unwrap_or(false);
                if p.enabled {
                    let Some(consent_id) = p.consent_id.as_deref().map(str::trim).filter(|s| !s.is_empty())
                    else {
                        return Ok(Err(ApiError::param(
                            "consent_id",
                            "consent_id is required to enable the browser extension",
                        )));
                    };
                    if let Err(err) = verified_consent(tx, consent_id, ConsentKind::ExtensionActivation) {
                        return Ok(Err(err));
                    }
                    if !d_enabled {
                        return Ok(Err(d_not_activated(state.as_ref().map(|r| r.state))));
                    }
                    let Some(existing) = d_repo::get_installation(tx, p.browser)? else {
                        return Ok(Err(extension_not_available(p.browser)));
                    };
                    if existing.state == DExtensionInstallState::NotInstalled {
                        return Ok(Err(extension_not_available(p.browser)));
                    }
                    let updated = DExtensionInstallationRow {
                        browser: p.browser,
                        state: DExtensionInstallState::Enabled,
                        extension_version: existing.extension_version.clone(),
                        connected_at: existing.connected_at.clone(),
                        last_seen_at: existing.last_seen_at.clone(),
                        disabled_at: None,
                        consent_id: Some(consent_id.to_string()),
                    };
                    d_repo::upsert_installation(tx, &updated)?;
                    Ok(Ok(updated.to_contract()))
                } else {
                    let existing = d_repo::get_installation(tx, p.browser)?;
                    let updated = DExtensionInstallationRow {
                        browser: p.browser,
                        state: DExtensionInstallState::InstalledDisabled,
                        extension_version: existing.as_ref().and_then(|r| r.extension_version.clone()),
                        connected_at: existing.as_ref().and_then(|r| r.connected_at.clone()),
                        last_seen_at: existing.as_ref().and_then(|r| r.last_seen_at.clone()),
                        disabled_at: Some(now.clone()),
                        consent_id: existing.as_ref().and_then(|r| r.consent_id.clone()),
                    };
                    d_repo::upsert_installation(tx, &updated)?;
                    Ok(Ok(updated.to_contract()))
                }
            })
            .map_err(map_write_error)?
        };
        match status {
            Ok(status) => {
                self.emit(Event::DExtensionStatus(DExtensionStatusEvent {
                    browser: status.browser,
                    state: status.state,
                }));
                to_value(status)
            }
            Err(err) => Err(err),
        }
    }

    /// Called after `settings.set`/`settings.setMany` changed a retention key:
    /// pushes the current values to the D service when D is enabled.
    pub(crate) fn sync_d_retention_config(&self) {
        let (enabled, days, max_events) = {
            let conn = self.db.conn();
            let enabled = d_repo::get_state(&conn)
                .ok()
                .flatten()
                .map(|r| r.state == DServiceState::Enabled)
                .unwrap_or(false);
            (
                enabled,
                setting_u32(&conn, "d_retention_days", 30),
                setting_u32(&conn, "d_retention_max_events", 1_000_000),
            )
        };
        if enabled {
            let _ = self.d_runtime.control.set_config(days, max_events);
        }
    }
}

/// Builds the UI item for a stored `d_events` row (read-time extension match
/// in the same +-5 s window). Shared by `d.events.*` and the IPC push loop
/// (`crate::d_push`); read-only, never writes `d_events`.
pub(crate) fn event_item_for_conn(
    conn: &rusqlite::Connection,
    row: &DEventRow,
) -> Result<DEventItem, ApiError> {
    let candidates = {
        let (from, to) = match parse_utc(&row.ts_utc) {
            Some(dt) => (
                fmt_utc(dt - chrono::Duration::seconds(5)),
                fmt_utc(dt + chrono::Duration::seconds(5)),
            ),
            None => (row.ts_utc.clone(), row.ts_utc.clone()),
        };
        d_repo::list_extension_events_range(conn, Some(&from), Some(&to))
            .map_err(map_store_error)?
    };
    let extension_match = match best_extension_match(row, &candidates) {
        Some(index) => Some(extension_event_to_match(&candidates[index])?),
        None => None,
    };
    Ok(DEventItem {
        id: row.id,
        period_id: row.period_id.clone(),
        event: row.to_contract(),
        extension_match,
    })
}

fn extension_not_available(browser: DBrowser) -> ApiError {
    ApiError::with_details(
        ErrorCode::DExtensionNotAvailable,
        format!(
            "The browser extension is not installed for {}.",
            browser.as_str()
        ),
        json!({ "browser": browser.as_str() }),
    )
}
