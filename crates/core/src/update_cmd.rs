//! Application update commands (`appUpdate.*`, architecture §5.2, §13.6 P0, #32).
//!
//! Flow: `check` (hourly/manual; the only network call is a read-only GET of
//! `latest.json`) -> `prepareInstall({version})` issues a single-use in-memory
//! confirmation token (10 minutes, `app_update_state.state = 'downloading'`;
//! nothing is downloaded) -> after the UI confirmation `install({confirm_token})`
//! stops module D when it is enabled (no approval; the period closes with
//! `stop_reason = 'upgrade'`), downloads and verifies the minisign signature,
//! then enters `installing` (the desktop shell restarts the application).
//!
//! The core never touches the network: every download / signature check /
//! install goes through the injected [`UpdateTransport`]. Production (P1,
//! `crates/app`) implements it with the Tauri updater plugin; tests inject a
//! scripted fake. On the next `Engine::open` after `installing`, the update
//! state returns to `idle` with `current_version` aligned to the running build,
//! and module D is resumed with a new monitoring period only when it was
//! enabled before the update stopped it (see `apply_open_recovery`).

use crate::d_cmd::{d_platform_from_os, DRuntime};
use crate::engine::{new_id, parse_params, sha256_hex, to_value, Engine};
use crate::mapping::{map_store_error, map_write_error};
use duyarga_contract::commands::*;
use duyarga_contract::d_event::{DServiceState, DStopReason};
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{AppUpdateEvent, Event};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{d as d_repo, update as update_repo};
use duyarga_store::rows::{AppUpdateStateRow, NewDMonitoringPeriodRow};
use duyarga_store::Database;
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// Confirmation token lifetime: 10 minutes (architecture §13.6 P0).
pub const CONFIRM_TTL_MS: u64 = 10 * 60 * 1000;

// ---------------------------------------------------------------------------
// Injectable runtime: transport (network/updater boundary) + clock
// ---------------------------------------------------------------------------

/// Result of the read-only `latest.json` check (architecture §13.6, #32).
/// `platforms` is already resolved to this build's platform by the transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppUpdateLatest {
    pub version: String,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    /// Minisign signature published for this platform in `latest.json`.
    pub signature: Option<String>,
    /// Download URL published for this platform in `latest.json`.
    pub url: Option<String>,
}

/// Verified update bytes returned by `UpdateTransport::download_and_verify`.
/// The transport has already checked the minisign signature; `bytes` is the
/// package handed back to `UpdateTransport::install`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedUpdate {
    pub version: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateTransportErrorKind {
    /// The channel/download could not be reached (offline, timeout, HTTP error).
    Network,
    /// The downloaded package failed minisign signature verification.
    Signature,
    /// The requested version is not offered by the channel.
    NotAvailable,
    /// Any other updater failure.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateTransportError {
    pub kind: UpdateTransportErrorKind,
    pub message: String,
}

impl UpdateTransportError {
    pub fn new(kind: UpdateTransportErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
}

/// Network/updater boundary for application updates. The core never opens a
/// connection itself: `fetch_latest` is the only call `appUpdate.check` makes
/// (GET `latest.json`); `download_and_verify` and `install` run only from
/// `appUpdate.install` after a valid confirmation token. A production
/// implementation lives in `crates/app` (P1, Tauri updater plugin).
pub trait UpdateTransport: Send + Sync {
    /// GET `latest.json` (read-only; never downloads or installs anything).
    fn fetch_latest(&self) -> Result<AppUpdateLatest, UpdateTransportError>;
    /// Download the package for `version` and verify its minisign signature.
    fn download_and_verify(&self, version: &str) -> Result<DownloadedUpdate, UpdateTransportError>;
    /// Install the already verified package.
    fn install(&self, update: &DownloadedUpdate) -> Result<(), UpdateTransportError>;
}

/// Clock boundary for the confirmation token expiry and `last_checked_at`.
pub trait UpdateClock: Send + Sync {
    /// Milliseconds since the Unix epoch (UTC).
    fn now_ms(&self) -> u64;
}

/// Production clock (system time; tests inject a deterministic fake).
pub struct SystemUpdateClock;

impl UpdateClock for SystemUpdateClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// Default transport when no updater bridge is injected: every network call
/// fails with `APP_UPDATE_NETWORK` (the core has no HTTP client).
pub struct UnavailableUpdateTransport;

impl UpdateTransport for UnavailableUpdateTransport {
    fn fetch_latest(&self) -> Result<AppUpdateLatest, UpdateTransportError> {
        Err(UpdateTransportError::new(
            UpdateTransportErrorKind::Network,
            "no application update transport is configured (the desktop shell injects one)",
        ))
    }

    fn download_and_verify(&self, _version: &str) -> Result<DownloadedUpdate, UpdateTransportError> {
        Err(UpdateTransportError::new(
            UpdateTransportErrorKind::Network,
            "no application update transport is configured (the desktop shell injects one)",
        ))
    }

    fn install(&self, _update: &DownloadedUpdate) -> Result<(), UpdateTransportError> {
        Err(UpdateTransportError::new(
            UpdateTransportErrorKind::Failed,
            "no application update transport is configured (the desktop shell injects one)",
        ))
    }
}

/// In-memory confirmation token issued by `appUpdate.prepareInstall` and
/// consumed (single use) by `appUpdate.install`. Never persisted: the token is
/// stored as a SHA-256 hash and expires after [`CONFIRM_TTL_MS`].
struct PendingInstall {
    token_hash: String,
    version: String,
    expires_at_ms: u64,
}

/// Application update runtime injected into the engine.
pub struct UpdateRuntime {
    pub transport: Arc<dyn UpdateTransport>,
    pub clock: Arc<dyn UpdateClock>,
    pending: Mutex<Option<PendingInstall>>,
}

impl UpdateRuntime {
    pub fn new(transport: Arc<dyn UpdateTransport>, clock: Arc<dyn UpdateClock>) -> Self {
        Self { transport, clock, pending: Mutex::new(None) }
    }

    /// Production default: no network transport (P1 injects the Tauri updater
    /// bridge) and the system clock.
    pub fn production() -> Self {
        Self::new(Arc::new(UnavailableUpdateTransport), Arc::new(SystemUpdateClock))
    }
}

impl Default for UpdateRuntime {
    fn default() -> Self {
        Self::production()
    }
}

/// `1700000000000` -> `2026-12-29T16:00:00.000Z` (UTC, ms precision).
fn ts_from_ms(ms: u64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms as i64)
        .unwrap_or_else(chrono::Utc::now)
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

/// Error code mapped from the transport error kind (the four `APP_UPDATE_*`
/// codes are the only error codes the update flow produces).
fn transport_code(kind: UpdateTransportErrorKind) -> ErrorCode {
    match kind {
        UpdateTransportErrorKind::Network => ErrorCode::AppUpdateNetwork,
        UpdateTransportErrorKind::Signature => ErrorCode::AppUpdateSignature,
        UpdateTransportErrorKind::NotAvailable => ErrorCode::AppUpdateNotAvailable,
        UpdateTransportErrorKind::Failed => ErrorCode::AppUpdateFailed,
    }
}

/// Semver precedence (build metadata ignored; a pre-release sorts before the
/// release). Returns `None` when either side is not a `major.minor.patch`
/// version with optional `-prerelease` / `+build`.
fn version_cmp(a: &str, b: &str) -> Option<Ordering> {
    fn parse(v: &str) -> Option<(u64, u64, u64, Vec<String>)> {
        let v = v.strip_prefix('v').unwrap_or(v);
        let (core, build) = match v.split_once('+') {
            Some((c, b)) => (c, Some(b)),
            None => (v, None),
        };
        if let Some(b) = build {
            if b.is_empty() || b.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '.' || c == '-')) {
                return None;
            }
        }
        let (core, pre) = match core.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (core, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next()?.parse::<u64>().ok()?;
        let patch = parts.next()?.parse::<u64>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let prerelease: Vec<String> = match pre {
            Some(p) => {
                if p.is_empty() {
                    return None;
                }
                let ids: Vec<String> = p.split('.').map(|s| s.to_string()).collect();
                if ids.iter().any(|id| {
                    id.is_empty()
                        || id.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '-'))
                }) {
                    return None;
                }
                ids
            }
            None => Vec::new(),
        };
        Some((major, minor, patch, prerelease))
    }

    let (a_major, a_minor, a_patch, a_pre) = parse(a)?;
    let (b_major, b_minor, b_patch, b_pre) = parse(b)?;
    let core = (a_major, a_minor, a_patch).cmp(&(b_major, b_minor, b_patch));
    if core != Ordering::Equal {
        return Some(core);
    }
    match (a_pre.is_empty(), b_pre.is_empty()) {
        (true, true) => Some(Ordering::Equal),
        (true, false) => Some(Ordering::Greater),
        (false, true) => Some(Ordering::Less),
        (false, false) => {
            for (x, y) in a_pre.iter().zip(b_pre.iter()) {
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(nx), Ok(ny)) => nx.cmp(&ny),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return Some(ord);
                }
            }
            Some(a_pre.len().cmp(&b_pre.len()))
        }
    }
}

/// `appUpdate.check` (`NoParams`): read-only GET `latest.json` through the
/// transport, compare versions, persist `last_checked_at` / `last_check_status`
/// and emit `evt.appUpdate` when an update is available. A failed check is a
/// result (`status` `offline`/`error` + `error_code`), not an error envelope.
/// The hourly schedule is driven by the shell; the core performs one check per
/// call.
pub(crate) fn run_check(engine: &Engine, params: Value) -> Result<Value, ApiError> {
    engine.require_privacy_consent()?;
    let _: NoParams = parse_params(params)?;
    let now = ts_from_ms(engine.update_runtime.clock.now_ms());
    let current = engine.app_version.clone();
    let mut row = load_or_initial(engine, &current)?;
    row.current_version = current.clone();
    // A `downloading` row is only meaningful while the in-memory prepared
    // install token exists and has not expired (10 min). When the confirmation
    // is cancelled (or simply times out) nothing will be installed; a fresh
    // check normalizes the stale state back to `idle` and drops the dead token.
    let stale_downloading = if row.state == AppUpdateState::Downloading {
        let now_ms = engine.update_runtime.clock.now_ms();
        let mut pending = engine
            .update_runtime
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match pending.as_ref() {
            Some(p) if now_ms > p.expires_at_ms => {
                *pending = None;
                true
            }
            Some(_) => false,
            None => true,
        }
    } else {
        false
    };
    if stale_downloading {
        row.state = AppUpdateState::Idle;
        row.signature_status = None;
    }
    let result = match engine.update_runtime.transport.fetch_latest() {
        Ok(latest) => {
            row.last_checked_at = Some(now);
            match version_cmp(&latest.version, &current) {
                Some(Ordering::Greater) => {
                    row.latest_version = Some(latest.version.clone());
                    row.last_check_status = AppUpdateCheckStatus::Available;
                    row.last_error = None;
                    if row.state == AppUpdateState::Failed {
                        // A fresh available version clears the previous failure.
                        row.state = AppUpdateState::Idle;
                    }
                    save_state(engine, &row)?;
                    engine.emit(Event::AppUpdate(AppUpdateEvent {
                        state: row.state,
                        latest_version: row.latest_version.clone(),
                    }));
                    AppUpdateCheckResult {
                        current_version: current,
                        channel: row.channel,
                        latest_version: row.latest_version.clone(),
                        status: AppUpdateCheckStatus::Available,
                        error_code: None,
                    }
                }
                Some(_) => {
                    row.latest_version = Some(latest.version.clone());
                    row.last_check_status = AppUpdateCheckStatus::UpToDate;
                    row.last_error = None;
                    save_state(engine, &row)?;
                    if stale_downloading {
                        engine.emit(Event::AppUpdate(AppUpdateEvent {
                            state: row.state,
                            latest_version: row.latest_version.clone(),
                        }));
                    }
                    AppUpdateCheckResult {
                        current_version: current,
                        channel: row.channel,
                        latest_version: row.latest_version.clone(),
                        status: AppUpdateCheckStatus::UpToDate,
                        error_code: None,
                    }
                }
                None => {
                    row.last_check_status = AppUpdateCheckStatus::Error;
                    row.last_error = Some(ErrorCode::AppUpdateFailed.code_str().to_string());
                    save_state(engine, &row)?;
                    if stale_downloading {
                        engine.emit(Event::AppUpdate(AppUpdateEvent {
                            state: row.state,
                            latest_version: row.latest_version.clone(),
                        }));
                    }
                    AppUpdateCheckResult {
                        current_version: current,
                        channel: row.channel,
                        latest_version: row.latest_version.clone(),
                        status: AppUpdateCheckStatus::Error,
                        error_code: Some(ErrorCode::AppUpdateFailed.code_str().to_string()),
                    }
                }
            }
        }
        Err(err) => {
            let code = transport_code(err.kind);
            let status = match err.kind {
                UpdateTransportErrorKind::Network => AppUpdateCheckStatus::Offline,
                _ => AppUpdateCheckStatus::Error,
            };
            row.last_checked_at = Some(now);
            row.last_check_status = status;
            row.last_error = Some(code.code_str().to_string());
            save_state(engine, &row)?;
            if stale_downloading {
                engine.emit(Event::AppUpdate(AppUpdateEvent {
                    state: row.state,
                    latest_version: row.latest_version.clone(),
                }));
            }
            AppUpdateCheckResult {
                current_version: current,
                channel: row.channel,
                latest_version: row.latest_version.clone(),
                status,
                error_code: Some(code.code_str().to_string()),
            }
        }
    };
    to_value(result)
}

/// `appUpdate.prepareInstall({version})`: validates that the last check
/// reported exactly `version` as available, records `state = 'downloading'`
/// and issues a single-use confirmation token held only in memory for 10
/// minutes. Nothing is downloaded here; no transport call is made.
pub(crate) fn run_prepare_install(engine: &Engine, params: Value) -> Result<Value, ApiError> {
    engine.require_privacy_consent()?;
    let p: AppUpdatePrepareInstallParams = parse_params(params)?;
    let version = p.version.trim();
    if version.is_empty()
        || version.len() > 64
        || version.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(ApiError::with_details(
            ErrorCode::InvalidParams,
            "version must be a non-empty version string of at most 64 characters without whitespace.",
            json!({ "field": "version" }),
        ));
    }
    let current = engine.app_version.clone();
    let mut row = load_or_initial(engine, &current)?;
    row.current_version = current.clone();
    if row.state == AppUpdateState::Installing {
        return Err(ApiError::with_details(
            ErrorCode::AppUpdateFailed,
            "An application update is already installing; wait for the restart.",
            json!({ "state": row.state.as_str() }),
        ));
    }
    let not_available = |reason: &str| {
        ApiError::with_details(
            ErrorCode::AppUpdateNotAvailable,
            format!("The update version {version} is not available from the channel."),
            json!({ "version": version, "reason": reason, "latest_version": row.latest_version }),
        )
    };
    if row.latest_version.as_deref() != Some(version) {
        return Err(not_available("version_not_latest"));
    }
    if row.last_check_status != AppUpdateCheckStatus::Available {
        return Err(not_available("not_available"));
    }
    if version_cmp(version, &current) != Some(Ordering::Greater) {
        return Err(not_available("version_not_newer"));
    }

    let now_ms = engine.update_runtime.clock.now_ms();
    // Two v7 UUIDs: each carries 74 getrandom-backed random bits (the workspace
    // uuid build enables only the `v7` feature; no extra dependency is added).
    let token = format!("{}{}", uuid::Uuid::now_v7().simple(), uuid::Uuid::now_v7().simple());
    let token_hash = sha256_hex(token.as_bytes());
    row.state = AppUpdateState::Downloading;
    row.signature_status = Some(AppUpdateSignatureStatus::Pending);
    row.last_error = None;
    save_state(engine, &row)?;
    *engine.update_runtime.pending.lock().unwrap() = Some(PendingInstall {
        token_hash,
        version: version.to_string(),
        expires_at_ms: now_ms.saturating_add(CONFIRM_TTL_MS),
    });
    engine.emit(Event::AppUpdate(AppUpdateEvent {
        state: AppUpdateState::Downloading,
        latest_version: Some(version.to_string()),
    }));
    to_value(AppUpdatePrepareInstallResult { confirm_token: token })
}

/// `appUpdate.install({confirm_token})`: consumes the single-use token (valid
/// for 10 minutes), stops module D when it is enabled (no approval; the
/// update stop closes the period with `stop_reason = 'upgrade'` and keeps the
/// records), downloads + verifies through the transport (a signature failure
/// is `APP_UPDATE_SIGNATURE` and the current version keeps running), then
/// enters `installing` and returns `{state, installed_version}`.
pub(crate) fn run_install(engine: &Engine, params: Value) -> Result<Value, ApiError> {
    engine.require_privacy_consent()?;
    let p: AppUpdateInstallParams = parse_params(params)?;
    let token_hash = sha256_hex(p.confirm_token.as_bytes());
    let pending = {
        let mut guard = engine.update_runtime.pending.lock().unwrap();
        match guard.as_ref() {
            Some(p) if p.token_hash == token_hash => guard.take(),
            Some(_) => {
                return Err(ApiError::with_details(
                    ErrorCode::AppUpdateNotAvailable,
                    "The confirmation token does not match the prepared update install.",
                    json!({ "reason": "token_mismatch" }),
                ))
            }
            None => {
                return Err(ApiError::with_details(
                    ErrorCode::AppUpdateNotAvailable,
                    "No prepared update install is pending (confirm the install again).",
                    json!({ "reason": "no_pending_install" }),
                ))
            }
        }
    }
    .expect("matching pending install");

    let current = engine.app_version.clone();
    let mut row = load_or_initial(engine, &current)?;
    row.current_version = current.clone();
    let version = pending.version.clone();
    let now_ms = engine.update_runtime.clock.now_ms();
    if now_ms > pending.expires_at_ms {
        // The token expired: the prepared install is void.
        return fail_install(
            engine,
            row,
            ErrorCode::AppUpdateNotAvailable,
            "The confirmation token has expired; prepare the install again.".to_string(),
            json!({
                "version": version,
                "reason": "expired_token",
                "expired_at": ts_from_ms(pending.expires_at_ms),
            }),
            None,
        );
    }
    if row.state != AppUpdateState::Downloading {
        let state = row.state.as_str();
        return fail_install(
            engine,
            row,
            ErrorCode::AppUpdateNotAvailable,
            "The prepared update install is no longer pending.".to_string(),
            json!({ "version": version, "reason": "not_downloading", "state": state }),
            None,
        );
    }

    // 1. Download + minisign verification FIRST (S3-07): D keeps monitoring
    //    while the package is fetched and its signature is checked. A network
    //    or signature failure leaves D running and its period open.
    let download = match engine.update_runtime.transport.download_and_verify(&version) {
        Ok(d) => d,
        Err(err) => {
            let signature = if err.kind == UpdateTransportErrorKind::Signature {
                Some(Some(AppUpdateSignatureStatus::Rejected))
            } else {
                None
            };
            let code = transport_code(err.kind);
            return fail_install(
                engine,
                row,
                code,
                format!("The update {version} could not be downloaded and verified: {}", err.message),
                json!({ "version": version, "stage": "download", "kind": format!("{:?}", err.kind) }),
                signature,
            );
        }
    };
    if download.version != version {
        return fail_install(
            engine,
            row,
            ErrorCode::AppUpdateFailed,
            format!("The updater returned version {} instead of {version}.", download.version),
            json!({ "version": version, "stage": "download", "returned_version": download.version }),
            Some(Some(AppUpdateSignatureStatus::Rejected)),
        );
    }
    row.signature_status = Some(AppUpdateSignatureStatus::Verified);

    // 2. Only after a verified package: when D is enabled stop it (no approval;
    //    the period closes with `stop_reason = 'upgrade'`). Disabled D never
    //    sees a stop call. A stop failure aborts before installing anything.
    let d_enabled = {
        let conn = engine.db.conn();
        d_repo::get_state(&conn)
            .map_err(map_store_error)?
            .map(|r| r.state == DServiceState::Enabled)
            .unwrap_or(false)
    };
    if d_enabled {
        let d_now = engine.d_clock_now();
        if let Err(err) = engine.perform_d_stop_with(&d_now, DStopReason::Upgrade) {
            return fail_install(
                engine,
                row,
                ErrorCode::AppUpdateFailed,
                format!("Module D could not be stopped before the update: {}", err.message),
                json!({ "version": version, "stage": "d_stop", "cause": err.code_str() }),
                None,
            );
        }
    }

    // 3. Install the verified package.
    if let Err(err) = engine.update_runtime.transport.install(&download) {
        let code = transport_code(err.kind);
        return fail_install(
            engine,
            row,
            code,
            format!("The update {version} could not be installed: {}", err.message),
            json!({ "version": version, "stage": "install", "kind": format!("{:?}", err.kind) }),
            None,
        );
    }

    // 4. installing: the shell restarts the application; on the next open the
    //    state returns to idle and D resumes when it was enabled before.
    row.state = AppUpdateState::Installing;
    row.last_error = None;
    save_state(engine, &row)?;
    engine.emit(Event::AppUpdate(AppUpdateEvent {
        state: AppUpdateState::Installing,
        latest_version: Some(version.clone()),
    }));
    to_value(AppUpdateInstallResult {
        state: AppUpdateState::Installing,
        installed_version: Some(version),
    })
}

fn load_or_initial(engine: &Engine, current_version: &str) -> Result<AppUpdateStateRow, ApiError> {
    let conn = engine.db.conn();
    let mut row = update_repo::get_state(&conn)
        .map_err(map_store_error)?
        .unwrap_or_else(|| AppUpdateStateRow::initial(current_version));
    row.current_version = current_version.to_string();
    Ok(row)
}

fn save_state(engine: &Engine, row: &AppUpdateStateRow) -> Result<(), ApiError> {
    let conn = engine.db.conn();
    update_repo::upsert_state(&conn, row).map_err(map_write_error)
}

/// Marks the update state `failed` with the error code, emits `evt.appUpdate`
/// and returns the error envelope. `signature_status` is only changed when a
/// value is given (`Some(None)` clears it).
fn fail_install(
    engine: &Engine,
    mut row: AppUpdateStateRow,
    code: ErrorCode,
    message: String,
    details: Value,
    signature_status: Option<Option<AppUpdateSignatureStatus>>,
) -> Result<Value, ApiError> {
    row.state = AppUpdateState::Failed;
    row.last_error = Some(code.code_str().to_string());
    if let Some(signature) = signature_status {
        row.signature_status = signature;
    }
    save_state(engine, &row)?;
    engine.emit(Event::AppUpdate(AppUpdateEvent {
        state: AppUpdateState::Failed,
        latest_version: row.latest_version.clone(),
    }));
    Err(ApiError::with_details(code, message, details))
}

/// Engine startup recovery for `app_update_state` and D resume (§13.6):
/// - after `installing`, the app restarted into the new version: the state
///   returns to `idle` with `current_version` = the running build;
/// - a `downloading` row left by a crash becomes `failed` (`APP_UPDATE_FAILED`);
/// - D "etkinleştirme öncesi durum" (the state before the update stop): when
///   the update had stopped an `enabled` D (latest monitoring period closed
///   with `stop_reason = 'upgrade'`, records kept, no open period, D disabled),
///   a new monitoring period is started through the service IPC; if the service
///   does not answer, D stays disabled with `D_SERVICE_UNAVAILABLE`. A D that
///   was not enabled before the update stays closed.
pub(crate) fn apply_open_recovery(
    db: &Database,
    d_runtime: &DRuntime,
    now: &str,
    app_version: &str,
) -> Result<(), ApiError> {
    let recovery = {
        let conn = db.conn();
        update_repo::recover_on_open(&conn, app_version).map_err(map_store_error)?
    };
    if !recovery.d_should_resume {
        return Ok(());
    }
    let platform = d_platform_from_os(std::env::consts::OS);
    let period_id = new_id();
    let started = d_runtime.control.start_period(&period_id, app_version);
    let mut conn = db.conn();
    immediate_transaction(&mut conn, |tx| {
        let mut state = d_repo::get_state(tx)?.unwrap_or_else(|| d_repo::new_state_row(platform));
        match &started {
            Ok(result) => {
                state.state = DServiceState::Enabled;
                state.service_version = Some(app_version.to_string());
                state.started_at = Some(now.to_string());
                state.stopped_at = None;
                state.last_error_code = None;
                state.last_error_message = None;
                d_repo::upsert_state(tx, &state)?;
                d_repo::insert_period(
                    tx,
                    &NewDMonitoringPeriodRow { id: &result.period_id, started_at: now },
                )?;
            }
            Err(err) => {
                state.state = DServiceState::Disabled;
                state.stopped_at = Some(now.to_string());
                state.last_error_code = Some("D_SERVICE_UNAVAILABLE".to_string());
                state.last_error_message = Some(format!(
                    "The D service did not accept a new monitoring period after the update: {}",
                    err.message
                ));
                d_repo::upsert_state(tx, &state)?;
            }
        }
        Ok(())
    })
    .map_err(map_write_error)?;
    Ok(())
}
