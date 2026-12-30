//! Application update P0 tests (`appUpdate.*`, architecture §13.6, #32):
//! check (GET latest.json only), prepareInstall confirmation token (10 min,
//! single use, memory only), install (S3-07 order: download + minisign
//! verification through the injected transport FIRST, then D stop when enabled,
//! then install; `app_update_state` transitions, error codes, D resume on the
//! next open).

use chrono::{DateTime, Utc};
use duyarga_contract::commands::*;
use duyarga_contract::d_event::*;
use duyarga_contract::d_ipc::*;
use duyarga_contract::error::ErrorCode;
use duyarga_contract::event::Event;
use duyarga_contract::EventSink;
use duyarga_contract::{ApiError, Response};
use duyarga_core::d_cmd::{DClock, DControl, DControlError};
use duyarga_core::{
    ActiveRuntime, AiRuntime, AppUpdateLatest, DRuntime, DisabledPushSource, DownloadedUpdate,
    Engine, EngineConfig,
    ForgeRuntime, PackageRuntime, TestRuntime, UpdateClock, UpdateRuntime, UpdateTransport,
    UpdateTransportError, UpdateTransportErrorKind,
};
use duyarga_d_client::install::{DPlatformOps, PlatformError, ServiceOsState};
use duyarga_knowledge::devtools::MemoryFetcher;
use duyarga_knowledge::feeds::RULE_PACK_CHANNEL_BASE_URL;
use duyarga_store::repos::{d as d_repo, update as update_repo};
use duyarga_store::rows::{AppUpdateStateRow, DServiceStateRow};
use duyarga_store::Database;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-update-p0-{}-{name}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ok(resp: Response) -> Value {
    match resp {
        Response::Success { result, .. } => result,
        Response::Failure { error, .. } => panic!("expected success, got error: {error:?}"),
    }
}

fn err(resp: Response) -> ApiError {
    match resp {
        Response::Failure { error, .. } => error,
        other => panic!("expected error envelope, got: {other:?}"),
    }
}

fn parse_ts(value: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(value).unwrap().with_timezone(&Utc)
}

// ---------------------------------------------------------------------------
// Fakes
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RecordingSink {
    events: Mutex<Vec<Event>>,
}

impl RecordingSink {
    fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    fn update_events(&self) -> Vec<Value> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.name() == Event::APP_UPDATE)
            .map(|e| e.payload())
            .collect()
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: &Event) {
        self.events.lock().unwrap().push(event.clone());
    }
}

struct FakeDClock {
    now: Mutex<DateTime<Utc>>,
}

impl FakeDClock {
    fn new() -> Self {
        Self { now: Mutex::new(parse_ts("2026-12-29T12:00:00.000Z")) }
    }

    fn current(&self) -> String {
        self.now
            .lock()
            .unwrap()
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string()
    }
}

impl DClock for FakeDClock {
    fn now_utc(&self) -> String {
        self.current()
    }
}

struct FakeUpdateClock {
    now_ms: Mutex<u64>,
}

impl FakeUpdateClock {
    fn new(ms: u64) -> Self {
        Self { now_ms: Mutex::new(ms) }
    }

    fn advance(&self, ms: u64) {
        *self.now_ms.lock().unwrap() += ms;
    }
}

impl UpdateClock for FakeUpdateClock {
    fn now_ms(&self) -> u64 {
        *self.now_ms.lock().unwrap()
    }
}

struct ControlState {
    stop_reply: Mutex<Result<DIpcStopResult, DControlError>>,
    start_reply: Mutex<Option<Result<DIpcStartPeriodResult, DControlError>>>,
    log: Arc<Mutex<Vec<String>>>,
}

impl ControlState {
    fn new(log: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            stop_reply: Mutex::new(Ok(DIpcStopResult {
                period_id: None,
                ended_at: None,
                event_count: 0,
            })),
            start_reply: Mutex::new(None),
            log,
        }
    }

    fn set_stop_error(&self) {
        *self.stop_reply.lock().unwrap() = Err(DControlError::new("service unavailable"));
    }

    fn set_start_error(&self) {
        *self.start_reply.lock().unwrap() = Some(Err(DControlError::new("start failed")));
    }
}

struct FakeControl(Arc<ControlState>);

impl DControl for FakeControl {
    fn service_status(&self) -> Result<DIpcStatusResult, DControlError> {
        self.0.log.lock().unwrap().push("d.status".into());
        Ok(DIpcStatusResult {
            state: DServiceState::Enabled,
            running: true,
            service_version: "0.1.0".into(),
            active_period: None,
            lost_events: 0,
            last_event_at: None,
        })
    }

    fn start_period(
        &self,
        period_id: &str,
        _agent_version: &str,
    ) -> Result<DIpcStartPeriodResult, DControlError> {
        self.0.log.lock().unwrap().push("d.start_period".into());
        match self.0.start_reply.lock().unwrap().clone() {
            Some(reply) => reply,
            None => Ok(DIpcStartPeriodResult { period_id: period_id.to_string() }),
        }
    }

    fn stop(&self) -> Result<DIpcStopResult, DControlError> {
        self.0.log.lock().unwrap().push("d.stop".into());
        self.0.stop_reply.lock().unwrap().clone()
    }

    fn set_config(&self, _days: u32, _max: u32) -> Result<(), DControlError> {
        self.0.log.lock().unwrap().push("d.set_config".into());
        Ok(())
    }
}

struct FakeOps {
    os_state: Mutex<ServiceOsState>,
}

impl FakeOps {
    fn new() -> Self {
        Self { os_state: Mutex::new(ServiceOsState::NotInstalled) }
    }

    fn set_os_state(&self, state: ServiceOsState) {
        *self.os_state.lock().unwrap() = state;
    }
}

impl DPlatformOps for FakeOps {
    fn probe_support(&self) -> Result<(), PlatformError> {
        Ok(())
    }

    fn install(
        &self,
        _data_dir: &Path,
        on_step: &dyn Fn(DInstallStep, DInstallStepStatus, Option<&str>),
    ) -> Result<(), PlatformError> {
        on_step(DInstallStep::Register, DInstallStepStatus::Ok, None);
        on_step(DInstallStep::Start, DInstallStepStatus::Ok, None);
        on_step(DInstallStep::Verify, DInstallStepStatus::Ok, None);
        Ok(())
    }

    fn uninstall(&self) -> Result<(), PlatformError> {
        Ok(())
    }

    fn os_state(&self) -> ServiceOsState {
        *self.os_state.lock().unwrap()
    }
}

struct TransportState {
    latest: Mutex<Result<AppUpdateLatest, UpdateTransportError>>,
    download: Mutex<Result<DownloadedUpdate, UpdateTransportError>>,
    install: Mutex<Result<(), UpdateTransportError>>,
    log: Arc<Mutex<Vec<String>>>,
}

impl TransportState {
    fn new(log: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            latest: Mutex::new(Ok(latest("1.1.0"))),
            download: Mutex::new(Ok(DownloadedUpdate {
                version: "1.1.0".into(),
                bytes: vec![1, 2, 3, 4],
            })),
            install: Mutex::new(Ok(())),
            log,
        }
    }

    fn set_latest(&self, value: Result<AppUpdateLatest, UpdateTransportError>) {
        *self.latest.lock().unwrap() = value;
    }

    fn set_latest_version(&self, version: &str) {
        self.set_latest(Ok(latest(version)));
    }

    fn set_download(&self, value: Result<DownloadedUpdate, UpdateTransportError>) {
        *self.download.lock().unwrap() = value;
    }

    fn set_install(&self, value: Result<(), UpdateTransportError>) {
        *self.install.lock().unwrap() = value;
    }
}

fn latest(version: &str) -> AppUpdateLatest {
    AppUpdateLatest {
        version: version.to_string(),
        notes: Some("notes".into()),
        pub_date: Some("2026-12-29T10:00:00.000Z".into()),
        signature: Some("sig".into()),
        url: Some("https://example.invalid/duyarga.msi".into()),
    }
}

struct FakeUpdateTransport(Arc<TransportState>);

impl UpdateTransport for FakeUpdateTransport {
    fn fetch_latest(&self) -> Result<AppUpdateLatest, UpdateTransportError> {
        self.0.log.lock().unwrap().push("fetch_latest".into());
        self.0.latest.lock().unwrap().clone()
    }

    fn download_and_verify(&self, version: &str) -> Result<DownloadedUpdate, UpdateTransportError> {
        self.0
            .log
            .lock()
            .unwrap()
            .push(format!("download_and_verify:{version}"));
        self.0.download.lock().unwrap().clone()
    }

    fn install(&self, update: &DownloadedUpdate) -> Result<(), UpdateTransportError> {
        self.0.log.lock().unwrap().push(format!("install:{}", update.version));
        self.0.install.lock().unwrap().clone()
    }
}

// ---------------------------------------------------------------------------
// Env
// ---------------------------------------------------------------------------

struct Env {
    _dir: PathBuf,
    data_dir: PathBuf,
    engine: Arc<Engine>,
    sink: Arc<RecordingSink>,
    d_clock: Arc<FakeDClock>,
    update_clock: Arc<FakeUpdateClock>,
    control: Arc<ControlState>,
    ops: Arc<FakeOps>,
    transport: Arc<TransportState>,
    log: Arc<Mutex<Vec<String>>>,
}

fn open_engine(
    data_dir: &Path,
    sink: Arc<RecordingSink>,
    d_clock: Arc<FakeDClock>,
    update_clock: Arc<FakeUpdateClock>,
    control: Arc<ControlState>,
    ops: Arc<FakeOps>,
    transport: Arc<TransportState>,
) -> Arc<Engine> {
    let d_runtime = Arc::new(DRuntime {
        control: Arc::new(FakeControl(control)),
        ops: Box::new(SharedOps(ops)),
        clock: d_clock,
        push: Arc::new(DisabledPushSource),
    });
    let update_runtime = Arc::new(UpdateRuntime::new(
        Arc::new(FakeUpdateTransport(transport)),
        update_clock,
    ));
    let config = EngineConfig {
        fetcher: Arc::new(MemoryFetcher::new()),
        rule_keys: vec![],
        channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
        started_at: Utc::now(),
    };
    Arc::new(
        Engine::open_with_update_runtime(
            data_dir,
            sink,
            config,
            AiRuntime::production(),
            Arc::new(ActiveRuntime::production()),
            Arc::new(TestRuntime::production()),
            Arc::new(PackageRuntime::production()),
            Arc::new(ForgeRuntime::production()),
            d_runtime,
            update_runtime,
        )
        .expect("engine opens"),
    )
}

struct SharedOps(Arc<FakeOps>);

impl DPlatformOps for SharedOps {
    fn probe_support(&self) -> Result<(), PlatformError> {
        self.0.probe_support()
    }

    fn install(
        &self,
        data_dir: &Path,
        on_step: &dyn Fn(DInstallStep, DInstallStepStatus, Option<&str>),
    ) -> Result<(), PlatformError> {
        self.0.install(data_dir, on_step)
    }

    fn uninstall(&self) -> Result<(), PlatformError> {
        self.0.uninstall()
    }

    fn os_state(&self) -> ServiceOsState {
        self.0.os_state()
    }
}

impl Env {
    fn new(name: &str) -> Self {
        let dir = temp_dir(name);
        let data_dir = dir.join("data");
        let sink = Arc::new(RecordingSink::default());
        let d_clock = Arc::new(FakeDClock::new());
        let update_clock = Arc::new(FakeUpdateClock::new(1_800_000_000_000));
        let log = Arc::new(Mutex::new(Vec::new()));
        let control = Arc::new(ControlState::new(log.clone()));
        let ops = Arc::new(FakeOps::new());
        let transport = Arc::new(TransportState::new(log.clone()));
        let engine = open_engine(
            &data_dir,
            sink.clone(),
            d_clock.clone(),
            update_clock.clone(),
            control.clone(),
            ops.clone(),
            transport.clone(),
        );
        Self {
            _dir: dir,
            data_dir,
            engine,
            sink,
            d_clock,
            update_clock,
            control,
            ops,
            transport,
            log,
        }
    }

    /// Re-opens the engine on the same data dir with the same fakes (app
    /// restart; the in-memory confirmation token is gone).
    fn reopen(&self) -> Arc<Engine> {
        open_engine(
            &self.data_dir,
            self.sink.clone(),
            self.d_clock.clone(),
            self.update_clock.clone(),
            self.control.clone(),
            self.ops.clone(),
            self.transport.clone(),
        )
    }

    fn call(&self, method: &str, params: Value) -> Response {
        self.engine.call(method, params)
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn clear_log(&self) {
        self.log.lock().unwrap().clear();
    }

    fn db_state(&self) -> Option<AppUpdateStateRow> {
        let db = Database::open(&self.data_dir.join("duyarga.db"), "2026-12-29T12:00:00.000Z").unwrap();
        let conn = db.conn();
        update_repo::get_state(&conn).unwrap()
    }

    fn d_state(&self) -> Option<DServiceStateRow> {
        let db = Database::open(&self.data_dir.join("duyarga.db"), "2026-12-29T12:00:00.000Z").unwrap();
        let conn = db.conn();
        d_repo::get_state(&conn).unwrap()
    }

    fn grant_privacy(&self) {
        let value = ok(self.engine.call(
            "consents.grant",
            json!({
                "kind": "privacy_onboarding",
                "text_id": "privacy.v1",
                "text_version": "1.0",
                "text_sha256": "a".repeat(64),
                "subject_label": "yerel kullanıcı"
            }),
        ));
        assert_eq!(value["granted"], true);
    }

    /// Activates module D through the real prepare -> approve flow; returns the
    /// active period id.
    fn activate_d(&self) -> String {
        self.ops.set_os_state(ServiceOsState::Running);
        let activation = ok(self.engine.call(
            "consents.grant",
            json!({
                "kind": "d_activation",
                "text_id": "d_disclosure.v1",
                "text_version": "1.0",
                "text_sha256": "b".repeat(64),
                "subject_label": "yerel kullanıcı"
            }),
        ));
        let statement = ok(self.engine.call(
            "consents.grant",
            json!({
                "kind": "d_institution_statement",
                "text_id": "d_institution.v1",
                "text_version": "1.0",
                "text_sha256": "c".repeat(64),
                "subject_label": "yerel kullanıcı"
            }),
        ));
        let prepared = ok(self.engine.call(
            "d.prepareActivate",
            json!({ "consent_ids": [activation["id"], statement["id"]] }),
        ));
        ok(self.engine.call(
            "approvals.decide",
            json!({ "approval_id": prepared["approval_id"], "decision": "approve" }),
        ));
        let status = ok(self.engine.call("d.status", json!({})));
        assert_eq!(status["state"], "enabled");
        status["active_period"]["id"].as_str().unwrap().to_string()
    }

    fn prepare_available(&self) -> String {
        let checked = ok(self.call("appUpdate.check", json!({})));
        assert_eq!(checked["status"], "available", "check: {checked}");
        let prepared = ok(self.call("appUpdate.prepareInstall", json!({ "version": "1.1.0" })));
        prepared["confirm_token"].as_str().unwrap().to_string()
    }
}

fn assert_is_update_event(events: &[Value], expected: &[(&str, Option<&str>)]) {
    assert_eq!(events.len(), expected.len(), "events: {events:?}");
    for (i, (event, (state, version))) in events.iter().zip(expected.iter()).enumerate() {
        assert_eq!(event["state"], *state, "event {i}: {event}");
        match version {
            Some(v) => assert_eq!(event["latest_version"], *v, "event {i}: {event}"),
            None => assert!(event.get("latest_version").is_none(), "event {i}: {event}"),
        }
    }
}

// ---------------------------------------------------------------------------
// 1. Privacy gate
// ---------------------------------------------------------------------------

#[test]
fn privacy_gate_blocks_every_app_update_command_before_consent() {
    let env = Env::new("gate");
    let cases: Vec<(&str, Value)> = vec![
        ("appUpdate.check", json!({})),
        ("appUpdate.prepareInstall", json!({ "version": "1.1.0" })),
        ("appUpdate.install", json!({ "confirm_token": "t" })),
    ];
    for (method, params) in cases {
        let e = err(env.call(method, params));
        assert_eq!(e.code, ErrorCode::ConsentRequired, "{method} must be behind the privacy gate");
        assert_eq!(e.details.unwrap()["consent_kind"], "privacy_onboarding", "{method}");
    }
    assert!(env.log().is_empty(), "no transport or D call before consent");
    assert!(env.db_state().is_none(), "no state row before consent");
}

// ---------------------------------------------------------------------------
// 2. check
// ---------------------------------------------------------------------------

#[test]
fn check_reports_up_to_date_and_available_and_only_fetches_latest_json() {
    let env = Env::new("check");
    env.grant_privacy();
    let current = env!("CARGO_PKG_VERSION");
    env.sink.take();

    // Same version as the running build -> up_to_date, no update event.
    env.transport.set_latest_version(current);
    let checked = ok(env.call("appUpdate.check", json!({})));
    assert_eq!(checked["status"], "up_to_date");
    assert_eq!(checked["current_version"], current);
    assert_eq!(checked["channel"], "stable");
    assert_eq!(checked["latest_version"], current);
    assert!(checked.get("error_code").is_none());
    assert!(env.sink.update_events().is_empty(), "no evt.appUpdate when up to date");
    let row = env.db_state().expect("state row persisted by check");
    assert_eq!(row.last_check_status, AppUpdateCheckStatus::UpToDate);
    assert_eq!(row.state, AppUpdateState::Idle);
    assert_eq!(row.last_checked_at.as_deref(), Some("2027-01-15T08:00:00.000Z"));
    assert_eq!(row.last_error, None);

    // Newer version -> available + evt.appUpdate; still only GET latest.json.
    env.update_clock.advance(60_000);
    env.transport.set_latest_version("1.1.0");
    let checked = ok(env.call("appUpdate.check", json!({})));
    assert_eq!(checked["status"], "available");
    assert_eq!(checked["latest_version"], "1.1.0");
    assert_eq!(checked["current_version"], current);
    assert!(checked.get("error_code").is_none());
    assert_is_update_event(&env.sink.update_events(), &[("idle", Some("1.1.0"))]);
    let row = env.db_state().unwrap();
    assert_eq!(row.last_check_status, AppUpdateCheckStatus::Available);
    assert_eq!(row.latest_version.as_deref(), Some("1.1.0"));
    assert_eq!(row.last_checked_at.as_deref(), Some("2027-01-15T08:01:00.000Z"));
    assert_eq!(
        env.log(),
        vec!["fetch_latest", "fetch_latest"],
        "check only calls GET latest.json (never download/install)"
    );

    // Unknown fields are accepted for the no-param check (NoParams contract).
    env.transport.set_latest_version("2.0.0-beta.1");
    let checked = ok(env.call("appUpdate.check", json!({})));
    assert_eq!(checked["status"], "available");
    assert_eq!(checked["latest_version"], "2.0.0-beta.1");

    // An invalid latest version is an `error` result, not an error envelope.
    env.transport.set_latest_version("not-a-version");
    let checked = ok(env.call("appUpdate.check", json!({})));
    assert_eq!(checked["status"], "error");
    assert_eq!(checked["error_code"], "APP_UPDATE_FAILED");
    assert_eq!(checked["latest_version"], "2.0.0-beta.1", "the last known latest version is kept");
}

#[test]
fn check_network_failure_is_an_offline_result_with_error_code() {
    let env = Env::new("offline");
    env.grant_privacy();
    env.transport.set_latest(Err(UpdateTransportError::new(
        UpdateTransportErrorKind::Network,
        "connection refused",
    )));
    let checked = ok(env.call("appUpdate.check", json!({})));
    assert_eq!(checked["status"], "offline");
    assert_eq!(checked["error_code"], "APP_UPDATE_NETWORK");
    assert!(checked.get("latest_version").is_none());
    let row = env.db_state().unwrap();
    assert_eq!(row.last_check_status, AppUpdateCheckStatus::Offline);
    assert_eq!(row.last_error.as_deref(), Some("APP_UPDATE_NETWORK"));
    assert_eq!(row.state, AppUpdateState::Idle);
    assert!(env.sink.update_events().is_empty(), "no evt.appUpdate on a failed check");

    env.transport.set_latest(Err(UpdateTransportError::new(
        UpdateTransportErrorKind::Failed,
        "bad json",
    )));
    let checked = ok(env.call("appUpdate.check", json!({})));
    assert_eq!(checked["status"], "error");
    assert_eq!(checked["error_code"], "APP_UPDATE_FAILED");
}

// ---------------------------------------------------------------------------
// 3. prepareInstall
// ---------------------------------------------------------------------------

#[test]
fn prepare_install_requires_the_available_version_and_never_downloads() {
    let env = Env::new("prepare");
    env.grant_privacy();
    env.sink.take();

    // Before any check: nothing is available.
    let e = err(env.call("appUpdate.prepareInstall", json!({ "version": "1.1.0" })));
    assert_eq!(e.code, ErrorCode::AppUpdateNotAvailable);
    assert_eq!(e.details.unwrap()["reason"], "version_not_latest");

    ok(env.call("appUpdate.check", json!({})));
    env.sink.take();

    // Wrong version -> not available; empty/whitespace version -> INVALID_PARAMS.
    let e = err(env.call("appUpdate.prepareInstall", json!({ "version": "1.2.0" })));
    assert_eq!(e.code, ErrorCode::AppUpdateNotAvailable);
    assert_eq!(e.details.unwrap()["reason"], "version_not_latest");
    let e = err(env.call("appUpdate.prepareInstall", json!({ "version": "   " })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let e = err(env.call("appUpdate.prepareInstall", json!({ "version": "1.1.0", "extra": true })));
    assert_eq!(e.code, ErrorCode::InvalidParams);

    // Correct version -> token + downloading; nothing is downloaded.
    let prepared = ok(env.call("appUpdate.prepareInstall", json!({ "version": "1.1.0" })));
    let token = prepared["confirm_token"].as_str().expect("token");
    assert_eq!(token.len(), 64, "64 hex chars");
    assert!(token.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(
        env.log(),
        vec!["fetch_latest"],
        "prepareInstall never downloads (no download/install transport call)"
    );
    let row = env.db_state().unwrap();
    assert_eq!(row.state, AppUpdateState::Downloading);
    assert_eq!(row.signature_status, Some(AppUpdateSignatureStatus::Pending));
    assert_eq!(row.last_error, None);
    assert_eq!(row.latest_version.as_deref(), Some("1.1.0"));
    assert_is_update_event(&env.sink.update_events(), &[("downloading", Some("1.1.0"))]);

    // Preparing again replaces the pending token (the old one becomes invalid).
    let prepared2 = ok(env.call("appUpdate.prepareInstall", json!({ "version": "1.1.0" })));
    let token2 = prepared2["confirm_token"].as_str().unwrap().to_string();
    assert_ne!(token, token2);
    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateNotAvailable);
    assert_eq!(e.details.unwrap()["reason"], "token_mismatch");
    assert_eq!(env.db_state().unwrap().state, AppUpdateState::Downloading, "a mismatched token changes nothing");
    // ...and the replacement token still works.
    let installed = ok(env.call("appUpdate.install", json!({ "confirm_token": token2 })));
    assert_eq!(installed["state"], "installing");
}

// ---------------------------------------------------------------------------
// 4. install: download+verify before D stop (S3-07) + happy path
// ---------------------------------------------------------------------------

#[test]
fn install_downloads_and_verifies_then_stops_enabled_d_and_installs() {
    let env = Env::new("install-d");
    env.grant_privacy();
    let old_period = env.activate_d();
    env.sink.take();
    let token = env.prepare_available();
    assert_eq!(env.log().last().map(|s| s.as_str()), Some("fetch_latest"));
    env.clear_log();
    env.sink.take();

    let result = ok(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(result["state"], "installing");
    assert_eq!(result["installed_version"], "1.1.0");
    assert_eq!(
        env.log(),
        vec!["download_and_verify:1.1.0", "d.stop", "install:1.1.0"],
        "S3-07: the package is downloaded and verified first, then D is stopped (no approval) and the verified package is installed"
    );

    // D: period closed as `upgrade`, records kept (no E-47 question), D disabled.
    let d = env.d_state().unwrap();
    assert_eq!(d.state, DServiceState::Disabled);
    assert_eq!(d.last_error_code, None);
    let db = Database::open(&env.data_dir.join("duyarga.db"), "2026-12-29T12:00:00.000Z").unwrap();
    let conn = db.conn();
    let period = d_repo::get_period(&conn, &old_period).unwrap().unwrap();
    assert_eq!(period.stop_reason, Some(DStopReason::Upgrade));
    assert_eq!(period.records_action, DRecordsAction::Kept);
    assert!(period.ended_at.is_some());
    assert!(d_repo::latest_pending_stop_period(&conn).unwrap().is_none(), "update stop never asks keep/delete");
    drop(conn);

    // app_update_state: installing + verified signature.
    let row = env.db_state().unwrap();
    assert_eq!(row.state, AppUpdateState::Installing);
    assert_eq!(row.signature_status, Some(AppUpdateSignatureStatus::Verified));
    assert_eq!(row.current_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(row.last_error, None);
    assert_is_update_event(&env.sink.update_events(), &[("installing", Some("1.1.0"))]);
    assert!(
        env.sink.events.lock().unwrap().iter().any(|e| e.name() == Event::D_STATUS),
        "the D stop emits evt.d.status"
    );

    // Next app open: D was enabled before the update -> new period; state idle.
    env.clear_log();
    env.sink.take();
    let reopened = env.reopen();
    let log = env.log();
    assert_eq!(log.iter().filter(|l| *l == "d.start_period").count(), 1, "log: {log:?}");
    let status = ok(reopened.call("d.status", json!({})));
    assert_eq!(status["state"], "enabled");
    let new_period = status["active_period"]["id"].as_str().unwrap().to_string();
    assert_ne!(new_period, old_period, "a new monitoring period starts");
    let row = env.db_state().unwrap();
    assert_eq!(row.state, AppUpdateState::Idle);
    assert_eq!(row.latest_version, None);
    assert_eq!(row.last_check_status, AppUpdateCheckStatus::Idle);
    assert_eq!(row.last_error, None);
    assert_eq!(row.current_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(row.signature_status, Some(AppUpdateSignatureStatus::Verified));
    let db = Database::open(&env.data_dir.join("duyarga.db"), "2026-12-29T12:00:00.000Z").unwrap();
    let conn = db.conn();
    let new_row = d_repo::get_period(&conn, &new_period).unwrap().unwrap();
    assert!(new_row.ended_at.is_none(), "the new period is open");
    drop(conn);
}

#[test]
fn install_with_d_disabled_never_calls_stop() {
    let env = Env::new("install-nod");
    env.grant_privacy();
    let token = env.prepare_available();
    env.clear_log();
    env.sink.take();

    let result = ok(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(result["state"], "installing");
    assert_eq!(
        env.log(),
        vec!["download_and_verify:1.1.0", "install:1.1.0"],
        "D is disabled: stop is never called"
    );
    assert!(env.d_state().is_none(), "D state is not created when D was never activated");

    let reopened = env.reopen();
    assert!(
        !env.log().iter().any(|l| l.starts_with("d.")),
        "no D call on open when D was disabled before the update: {:?}",
        env.log()
    );
    let status = ok(reopened.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(env.db_state().unwrap().state, AppUpdateState::Idle);
}

#[test]
fn d_stop_failure_aborts_install_before_installing_the_package() {
    let env = Env::new("dstop-fail");
    env.grant_privacy();
    env.activate_d();
    let token = env.prepare_available();
    env.control.set_stop_error();
    env.clear_log();

    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateFailed);
    let details = e.details.unwrap();
    assert_eq!(details["stage"], "d_stop");
    assert_eq!(details["cause"], "D_SERVICE_UNAVAILABLE");
    assert_eq!(
        env.log(),
        vec!["download_and_verify:1.1.0", "d.stop"],
        "S3-07: verification happens first; a failed D stop aborts before any install"
    );
    assert!(!env.log().iter().any(|l| l.starts_with("install:")));
    let row = env.db_state().unwrap();
    assert_eq!(row.state, AppUpdateState::Failed);
    assert_eq!(row.last_error.as_deref(), Some("APP_UPDATE_FAILED"));
    // The token was consumed by the attempt.
    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateNotAvailable);
    assert_eq!(e.details.unwrap()["reason"], "no_pending_install");
}

// ---------------------------------------------------------------------------
// 5. Signature and transport failures
// ---------------------------------------------------------------------------

#[test]
fn signature_failure_sets_failed_and_keeps_the_current_version_running() {
    let env = Env::new("signature");
    env.grant_privacy();
    env.activate_d();
    let current = env!("CARGO_PKG_VERSION");
    let token = env.prepare_available();
    env.transport.set_download(Err(UpdateTransportError::new(
        UpdateTransportErrorKind::Signature,
        "minisign signature does not match",
    )));
    env.clear_log();
    env.sink.take();

    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateSignature);
    let details = e.details.unwrap();
    assert_eq!(details["stage"], "download");
    assert_eq!(details["kind"], "Signature");
    assert_eq!(
        env.log(),
        vec!["download_and_verify:1.1.0"],
        "S3-07: verification fails before D is touched; the package is never installed"
    );
    // S3-07: D keeps monitoring on a signature failure (never stopped).
    let d = env.d_state().expect("D state row");
    assert_eq!(d.state, DServiceState::Enabled, "D stays enabled after a failed verification");
    let db = Database::open(&env.data_dir.join("duyarga.db"), "2026-12-29T12:00:00.000Z").unwrap();
    let conn = db.conn();
    let open = d_repo::open_period(&conn).unwrap().expect("active period stays open");
    assert!(open.ended_at.is_none(), "the monitoring period stays open: {open:?}");
    assert_eq!(open.stop_reason, None);
    drop(conn);
    let row = env.db_state().unwrap();
    assert_eq!(row.state, AppUpdateState::Failed);
    assert_eq!(row.signature_status, Some(AppUpdateSignatureStatus::Rejected));
    assert_eq!(row.last_error.as_deref(), Some("APP_UPDATE_SIGNATURE"));
    assert_eq!(row.current_version, current, "the current version keeps running");
    assert_eq!(row.latest_version.as_deref(), Some("1.1.0"));
    assert_is_update_event(&env.sink.update_events(), &[("failed", Some("1.1.0"))]);
    // The retry below stops D only once the new package verifies; D is still
    // enabled until then.
    assert_eq!(env.d_state().unwrap().state, DServiceState::Enabled);
    // app.info still reports the running build.
    let info = ok(env.call("app.info", json!({})));
    assert_eq!(info["app_version"], current);

    // A new check resets the failed state to idle and allows another prepared install.
    env.transport.set_download(Ok(DownloadedUpdate { version: "1.1.0".into(), bytes: vec![9] }));
    let checked = ok(env.call("appUpdate.check", json!({})));
    assert_eq!(checked["status"], "available");
    assert_eq!(env.db_state().unwrap().state, AppUpdateState::Idle, "a fresh available check clears the failure");
    env.sink.take();
    let token = ok(env.call("appUpdate.prepareInstall", json!({ "version": "1.1.0" })))["confirm_token"]
        .as_str()
        .unwrap()
        .to_string();
    let installed = ok(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(installed["state"], "installing");
    assert_eq!(env.db_state().unwrap().signature_status, Some(AppUpdateSignatureStatus::Verified));
}

#[test]
fn network_failure_leaves_d_enabled_and_its_period_open() {
    let env = Env::new("net-d");
    env.grant_privacy();
    let period = env.activate_d();
    let token = env.prepare_available();
    env.transport.set_download(Err(UpdateTransportError::new(
        UpdateTransportErrorKind::Network,
        "connection reset",
    )));
    env.clear_log();
    env.sink.take();

    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateNetwork);
    assert_eq!(
        env.log(),
        vec!["download_and_verify:1.1.0"],
        "S3-07: a network failure never stops D and never installs"
    );
    let d = env.d_state().expect("D state row");
    assert_eq!(d.state, DServiceState::Enabled, "D keeps monitoring after a download failure");
    let db = Database::open(&env.data_dir.join("duyarga.db"), "2026-12-29T12:00:00.000Z").unwrap();
    let conn = db.conn();
    let open = d_repo::get_period(&conn, &period).unwrap().expect("period row");
    assert!(open.ended_at.is_none(), "the period is still open: {open:?}");
    assert_eq!(open.stop_reason, None);
    assert_eq!(open.records_action, DRecordsAction::Pending);
    drop(conn);
    let row = env.db_state().unwrap();
    assert_eq!(row.state, AppUpdateState::Failed);
    assert_eq!(row.last_error.as_deref(), Some("APP_UPDATE_NETWORK"));
    assert_eq!(row.signature_status, Some(AppUpdateSignatureStatus::Pending));
    assert!(!env.sink.events.lock().unwrap().iter().any(|e| e.name() == Event::D_STATUS));
}

#[test]
fn transport_failures_map_to_network_and_failed_error_codes() {
    // (a) download network failure -> APP_UPDATE_NETWORK; signature stays pending.
    let env = Env::new("net");
    env.grant_privacy();
    let token = env.prepare_available();
    env.transport.set_download(Err(UpdateTransportError::new(
        UpdateTransportErrorKind::Network,
        "connection reset",
    )));
    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateNetwork);
    let row = env.db_state().unwrap();
    assert_eq!(row.state, AppUpdateState::Failed);
    assert_eq!(row.last_error.as_deref(), Some("APP_UPDATE_NETWORK"));
    assert_eq!(row.signature_status, Some(AppUpdateSignatureStatus::Pending));
    assert!(!env.log().iter().any(|l| l.starts_with("install:")));

    // (b) install failure after a verified download -> APP_UPDATE_FAILED, verified kept.
    let env = Env::new("install-fail");
    env.grant_privacy();
    let token = env.prepare_available();
    env.transport.set_install(Err(UpdateTransportError::new(
        UpdateTransportErrorKind::Failed,
        "installer could not write",
    )));
    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateFailed);
    assert_eq!(e.details.unwrap()["stage"], "install");
    let row = env.db_state().unwrap();
    assert_eq!(row.state, AppUpdateState::Failed);
    assert_eq!(row.signature_status, Some(AppUpdateSignatureStatus::Verified));
    assert_eq!(row.last_error.as_deref(), Some("APP_UPDATE_FAILED"));
    assert_eq!(env.db_state().unwrap().state, AppUpdateState::Failed);

    // (c) transport returns a different version -> APP_UPDATE_FAILED + rejected.
    let env = Env::new("wrong-version");
    env.grant_privacy();
    let token = env.prepare_available();
    env.transport.set_download(Ok(DownloadedUpdate { version: "9.9.9".into(), bytes: vec![] }));
    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateFailed);
    assert_eq!(e.details.unwrap()["returned_version"], "9.9.9");
    let row = env.db_state().unwrap();
    assert_eq!(row.signature_status, Some(AppUpdateSignatureStatus::Rejected));
    assert!(!env.log().iter().any(|l| l.starts_with("install:")));

    // (d) download NotAvailable -> APP_UPDATE_NOT_AVAILABLE.
    let env = Env::new("not-available");
    env.grant_privacy();
    let token = env.prepare_available();
    env.transport.set_download(Err(UpdateTransportError::new(
        UpdateTransportErrorKind::NotAvailable,
        "no asset for this platform",
    )));
    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateNotAvailable);
    assert_eq!(env.db_state().unwrap().last_error.as_deref(), Some("APP_UPDATE_NOT_AVAILABLE"));
}

// ---------------------------------------------------------------------------
// 6. Confirmation token rules
// ---------------------------------------------------------------------------

#[test]
fn confirm_token_is_single_use_and_expires_after_ten_minutes() {
    let env = Env::new("token");
    env.grant_privacy();

    // No prepared install yet.
    let e = err(env.call("appUpdate.install", json!({ "confirm_token": "deadbeef" })));
    assert_eq!(e.code, ErrorCode::AppUpdateNotAvailable);
    assert_eq!(e.details.unwrap()["reason"], "no_pending_install");
    assert!(env.db_state().is_none(), "an unknown token creates no state row");

    let token = env.prepare_available();
    // A wrong token does not consume the valid one.
    let e = err(env.call("appUpdate.install", json!({ "confirm_token": format!("{token}ff") })));
    assert_eq!(e.code, ErrorCode::AppUpdateNotAvailable);
    assert_eq!(e.details.unwrap()["reason"], "token_mismatch");
    assert_eq!(env.db_state().unwrap().state, AppUpdateState::Downloading);

    // Advance exactly past the 10 minute window.
    env.update_clock.advance(10 * 60 * 1000 + 1);
    env.clear_log();
    env.sink.take();
    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateNotAvailable);
    let details = e.details.unwrap();
    assert_eq!(details["reason"], "expired_token");
    assert!(env.log().is_empty(), "an expired token never downloads: {:?}", env.log());
    let row = env.db_state().unwrap();
    assert_eq!(row.state, AppUpdateState::Failed);
    assert_eq!(row.last_error.as_deref(), Some("APP_UPDATE_NOT_AVAILABLE"));
    assert_is_update_event(&env.sink.update_events(), &[("failed", Some("1.1.0"))]);

    // Re-prepare and install within the window.
    env.sink.take();
    let token = ok(env.call("appUpdate.prepareInstall", json!({ "version": "1.1.0" })))["confirm_token"]
        .as_str()
        .unwrap()
        .to_string();
    let result = ok(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(result["state"], "installing");

    // The token is single use: a second call is rejected.
    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateNotAvailable);
    assert_eq!(e.details.unwrap()["reason"], "no_pending_install");
}

#[test]
fn cancelled_prepare_returns_to_idle_after_the_token_expires() {
    let env = Env::new("cancelled-prepare");
    env.grant_privacy();
    let token = env.prepare_available();
    assert_eq!(env.db_state().unwrap().state, AppUpdateState::Downloading);
    env.clear_log();
    env.sink.take();

    // A check while the prepared token is still valid keeps the pending install.
    let checked = ok(env.call("appUpdate.check", json!({})));
    assert_eq!(checked["status"], "available");
    assert_eq!(
        env.db_state().unwrap().state,
        AppUpdateState::Downloading,
        "a valid pending token must survive an intervening check"
    );

    // The user closed the confirmation dialog and the 10 minute token expires.
    env.update_clock.advance(10 * 60 * 1000 + 1);
    env.sink.take();
    let checked = ok(env.call("appUpdate.check", json!({})));
    assert_eq!(checked["status"], "available");
    let row = env.db_state().unwrap();
    assert_eq!(
        row.state,
        AppUpdateState::Idle,
        "a stale downloading row (no valid pending token) is normalized to idle"
    );
    assert_eq!(row.signature_status, None);
    assert_is_update_event(&env.sink.update_events(), &[("idle", Some("1.1.0"))]);

    // The dead token was dropped: installing with it reports no pending install.
    let e = err(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateNotAvailable);
    assert_eq!(e.details.unwrap()["reason"], "no_pending_install");
    assert_eq!(env.db_state().unwrap().state, AppUpdateState::Idle);
    assert_eq!(
        env.log(),
        vec!["fetch_latest", "fetch_latest"],
        "check never downloads or installs"
    );
}

#[test]
fn prepare_is_rejected_while_installing() {
    let env = Env::new("installing");
    env.grant_privacy();
    let token = env.prepare_available();
    ok(env.call("appUpdate.install", json!({ "confirm_token": token })));
    let e = err(env.call("appUpdate.prepareInstall", json!({ "version": "1.1.0" })));
    assert_eq!(e.code, ErrorCode::AppUpdateFailed);
    assert_eq!(e.details.unwrap()["state"], "installing");
    assert_eq!(env.db_state().unwrap().state, AppUpdateState::Installing);
}

#[test]
fn startup_recovery_marks_interrupted_download_as_failed_and_drops_the_token() {
    let env = Env::new("interrupted");
    env.grant_privacy();
    let token = env.prepare_available();
    assert_eq!(env.db_state().unwrap().state, AppUpdateState::Downloading);

    let reopened = env.reopen();
    let row = env.db_state().unwrap();
    assert_eq!(row.state, AppUpdateState::Failed);
    assert_eq!(row.last_error.as_deref(), Some("APP_UPDATE_FAILED"));
    assert_eq!(row.latest_version.as_deref(), Some("1.1.0"));
    // The in-memory token did not survive the restart.
    let e = err(reopened.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(e.code, ErrorCode::AppUpdateNotAvailable);
    assert_eq!(e.details.unwrap()["reason"], "no_pending_install");
}

// ---------------------------------------------------------------------------
// 7. D resume on open failure
// ---------------------------------------------------------------------------

#[test]
fn d_resume_failure_on_open_keeps_d_closed_and_is_not_retried() {
    let env = Env::new("dresume-fail");
    env.grant_privacy();
    env.activate_d();
    let token = env.prepare_available();
    ok(env.call("appUpdate.install", json!({ "confirm_token": token })));
    assert_eq!(env.d_state().unwrap().state, DServiceState::Disabled);

    env.control.set_start_error();
    env.clear_log();
    let reopened = env.reopen();
    let status = ok(reopened.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(status["last_error_code"], "D_SERVICE_UNAVAILABLE");
    let row = env.db_state().unwrap();
    assert_eq!(row.state, AppUpdateState::Idle, "the installing marker is consumed once");
    assert_eq!(
        env.log().iter().filter(|l| *l == "d.start_period").count(),
        1,
        "one resume attempt: {:?}",
        env.log()
    );

    // A second open does not retry the resume.
    env.clear_log();
    let reopened_again = env.reopen();
    assert!(
        !env.log().iter().any(|l| l == "d.start_period"),
        "no repeated resume attempt: {:?}",
        env.log()
    );
    let status = ok(reopened_again.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
}

#[test]
fn open_without_update_state_row_is_a_noop() {
    let env = Env::new("noop");
    env.grant_privacy();
    assert!(env.db_state().is_none());
    let reopened = env.reopen();
    assert!(env.db_state().is_none(), "opening never seeds app_update_state");
    let checked = ok(reopened.call("appUpdate.check", json!({})));
    assert_eq!(checked["status"], "available");
}
