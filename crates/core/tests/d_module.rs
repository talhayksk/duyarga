//! Module D S0 tests: `d.*` command rules, `d_activate` approval flow, stop /
//! keep-delete choice, event listing + read-time extension matching, extension
//! status/enable rules, `runtime.stopAll`, startup recovery and contract
//! counts (architecture §13.2, §13.3, §13.8).

use chrono::{DateTime, Duration, Utc};
use duyarga_contract::d_event::*;
use duyarga_contract::d_ipc::*;
use duyarga_contract::error::ErrorCode;
use duyarga_contract::event::Event;
use duyarga_contract::{ApiError, EventSink, Response};
use duyarga_core::d_cmd::{DClock, DControl, DControlError};
use duyarga_core::{
    ActiveRuntime, AiRuntime, DRuntime, DisabledPushSource, Engine, EngineConfig, ForgeRuntime,
    PackageRuntime, TestRuntime,
};
use duyarga_d_client::install::{DPlatformOps, PlatformError, PlatformErrorKind, ServiceOsState};
use duyarga_knowledge::devtools::MemoryFetcher;
use duyarga_knowledge::feeds::RULE_PACK_CHANNEL_BASE_URL;
use duyarga_store::repos::d as d_repo;
use duyarga_store::rows::*;
use duyarga_store::Database;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-d-module-{}-{name}-{n}",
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
    DateTime::parse_from_rfc3339(value)
        .unwrap()
        .with_timezone(&Utc)
}

fn fmt_ts(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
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
}

impl EventSink for RecordingSink {
    fn emit(&self, event: &Event) {
        self.events.lock().unwrap().push(event.clone());
    }
}

struct FakeClock {
    now: Mutex<DateTime<Utc>>,
}

impl FakeClock {
    fn new() -> Self {
        Self {
            now: Mutex::new(parse_ts("2026-12-29T12:00:00.000Z")),
        }
    }

    fn advance(&self, seconds: i64) {
        let mut now = self.now.lock().unwrap();
        *now = *now + Duration::seconds(seconds);
    }

    fn current(&self) -> String {
        fmt_ts(*self.now.lock().unwrap())
    }
}

impl DClock for FakeClock {
    fn now_utc(&self) -> String {
        self.current()
    }
}

struct ControlState {
    status_reply: Mutex<Result<DIpcStatusResult, DControlError>>,
    start_reply: Mutex<Option<Result<DIpcStartPeriodResult, DControlError>>>,
    stop_reply: Mutex<Result<DIpcStopResult, DControlError>>,
    calls: Mutex<Vec<String>>,
    start_periods: Mutex<Vec<(String, String)>>,
    configs: Mutex<Vec<(u32, u32)>>,
}

fn ok_status() -> DIpcStatusResult {
    DIpcStatusResult {
        state: DServiceState::Enabled,
        running: true,
        service_version: "0.1.0".into(),
        active_period: None,
        lost_events: 0,
        last_event_at: None,
    }
}

impl ControlState {
    fn new() -> Self {
        Self {
            status_reply: Mutex::new(Ok(ok_status())),
            start_reply: Mutex::new(None),
            stop_reply: Mutex::new(Ok(DIpcStopResult {
                period_id: None,
                ended_at: None,
                event_count: 0,
            })),
            calls: Mutex::new(Vec::new()),
            start_periods: Mutex::new(Vec::new()),
            configs: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn status_calls(&self) -> usize {
        self.calls.lock().unwrap().iter().filter(|c| *c == "status").count()
    }

    fn set_status_error(&self) {
        *self.status_reply.lock().unwrap() = Err(DControlError::new("service unavailable"));
    }

    fn set_start_error(&self) {
        *self.start_reply.lock().unwrap() = Some(Err(DControlError::new("start failed")));
    }

    fn set_stop_reply(&self, reply: Result<DIpcStopResult, DControlError>) {
        *self.stop_reply.lock().unwrap() = reply;
    }

    fn set_stop_error(&self) {
        self.set_stop_reply(Err(DControlError::new("no answer")));
    }
}

struct FakeControl(Arc<ControlState>);

impl DControl for FakeControl {
    fn service_status(&self) -> Result<DIpcStatusResult, DControlError> {
        self.0.calls.lock().unwrap().push("status".into());
        self.0.status_reply.lock().unwrap().clone()
    }

    fn start_period(
        &self,
        period_id: &str,
        agent_version: &str,
    ) -> Result<DIpcStartPeriodResult, DControlError> {
        self.0.calls.lock().unwrap().push("start_period".into());
        self.0
            .start_periods
            .lock()
            .unwrap()
            .push((period_id.to_string(), agent_version.to_string()));
        match self.0.start_reply.lock().unwrap().clone() {
            Some(reply) => reply,
            None => Ok(DIpcStartPeriodResult {
                period_id: period_id.to_string(),
            }),
        }
    }

    fn stop(&self) -> Result<DIpcStopResult, DControlError> {
        self.0.calls.lock().unwrap().push("stop".into());
        self.0.stop_reply.lock().unwrap().clone()
    }

    fn set_config(&self, retention_days: u32, retention_max_events: u32) -> Result<(), DControlError> {
        self.0.calls.lock().unwrap().push("set_config".into());
        self.0
            .configs
            .lock()
            .unwrap()
            .push((retention_days, retention_max_events));
        Ok(())
    }
}

#[derive(Clone)]
enum InstallBehavior {
    Ok(Vec<(DInstallStep, DInstallStepStatus)>),
    Err(PlatformError, Vec<(DInstallStep, DInstallStepStatus)>),
}

fn happy_steps() -> Vec<(DInstallStep, DInstallStepStatus)> {
    vec![
        (DInstallStep::Elevation, DInstallStepStatus::Pending),
        (DInstallStep::Elevation, DInstallStepStatus::Ok),
        (DInstallStep::Register, DInstallStepStatus::Ok),
        (DInstallStep::Start, DInstallStepStatus::Ok),
        (DInstallStep::Verify, DInstallStepStatus::Ok),
    ]
}

struct OpsState {
    support: Mutex<Result<(), PlatformError>>,
    os_state: Mutex<ServiceOsState>,
    install: Mutex<InstallBehavior>,
    install_calls: AtomicU32,
}

impl OpsState {
    fn new() -> Self {
        Self {
            support: Mutex::new(Ok(())),
            os_state: Mutex::new(ServiceOsState::NotInstalled),
            install: Mutex::new(InstallBehavior::Ok(happy_steps())),
            install_calls: AtomicU32::new(0),
        }
    }

    fn set_support(&self, result: Result<(), PlatformError>) {
        *self.support.lock().unwrap() = result;
    }

    fn set_os_state(&self, state: ServiceOsState) {
        *self.os_state.lock().unwrap() = state;
    }

    fn set_install(&self, behavior: InstallBehavior) {
        *self.install.lock().unwrap() = behavior;
    }
}

struct SharedOps(Arc<OpsState>);

impl DPlatformOps for SharedOps {
    fn probe_support(&self) -> Result<(), PlatformError> {
        self.0.support.lock().unwrap().clone()
    }

    fn install(
        &self,
        _data_dir: &Path,
        on_step: &dyn Fn(DInstallStep, DInstallStepStatus, Option<&str>),
    ) -> Result<(), PlatformError> {
        self.0.install_calls.fetch_add(1, Ordering::SeqCst);
        let behavior = self.0.install.lock().unwrap().clone();
        match behavior {
            InstallBehavior::Ok(steps) => {
                for (step, status) in steps {
                    on_step(step, status, None);
                }
                Ok(())
            }
            InstallBehavior::Err(err, steps) => {
                for (step, status) in steps {
                    on_step(step, status, None);
                }
                Err(err)
            }
        }
    }

    fn uninstall(&self) -> Result<(), PlatformError> {
        Ok(())
    }

    fn os_state(&self) -> ServiceOsState {
        *self.0.os_state.lock().unwrap()
    }
}

struct DEnv {
    _dir: PathBuf,
    data_dir: PathBuf,
    engine: Arc<Engine>,
    sink: Arc<RecordingSink>,
    clock: Arc<FakeClock>,
    control: Arc<ControlState>,
    ops: Arc<OpsState>,
}

fn open_engine(
    data_dir: &Path,
    sink: Arc<RecordingSink>,
    clock: Arc<FakeClock>,
    control: Arc<ControlState>,
    ops: Arc<OpsState>,
) -> Arc<Engine> {
    let d_runtime = Arc::new(DRuntime {
        control: Arc::new(FakeControl(control)),
        ops: Box::new(SharedOps(ops)),
        clock,
        push: Arc::new(DisabledPushSource),
    });
    let config = EngineConfig {
        fetcher: Arc::new(MemoryFetcher::new()),
        rule_keys: vec![],
        channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
        started_at: Utc::now(),
    };
    Arc::new(
        Engine::open_with_d_runtime(
            data_dir,
            sink,
            config,
            AiRuntime::production(),
            Arc::new(ActiveRuntime::production()),
            Arc::new(TestRuntime::production()),
            Arc::new(PackageRuntime::production()),
            Arc::new(ForgeRuntime::production()),
            d_runtime,
        )
        .expect("engine opens"),
    )
}

impl DEnv {
    fn new(name: &str) -> Self {
        Self::with_parts(name, Arc::new(ControlState::new()), Arc::new(OpsState::new()), Arc::new(FakeClock::new()))
    }

    fn with_parts(
        name: &str,
        control: Arc<ControlState>,
        ops: Arc<OpsState>,
        clock: Arc<FakeClock>,
    ) -> Self {
        let dir = temp_dir(name);
        let data_dir = dir.join("data");
        let sink = Arc::new(RecordingSink::default());
        let engine = open_engine(&data_dir, sink.clone(), clock.clone(), control.clone(), ops.clone());
        Self {
            _dir: dir,
            data_dir,
            engine,
            sink,
            clock,
            control,
            ops,
        }
    }

    fn reopen(&self) -> Arc<Engine> {
        open_engine(
            &self.data_dir,
            self.sink.clone(),
            self.clock.clone(),
            self.control.clone(),
            self.ops.clone(),
        )
    }

    fn call(&self, method: &str, params: Value) -> Response {
        self.engine.call(method, params)
    }

    fn db_path(&self) -> PathBuf {
        self.data_dir.join("duyarga.db")
    }
}

fn grant_consent(engine: &Engine, kind: &str, text_id: &str, version: &str) -> String {
    let value = ok(engine.call(
        "consents.grant",
        json!({
            "kind": kind,
            "text_id": text_id,
            "text_version": version,
            "text_sha256": "a".repeat(64),
            "subject_label": "yerel kullanıcı"
        }),
    ));
    value["id"].as_str().expect("consent id").to_string()
}

fn grant_privacy(engine: &Engine) {
    grant_consent(engine, "privacy_onboarding", "privacy.v1", "1.0");
}

fn grant_d_consents(engine: &Engine) -> (String, String) {
    let activation = grant_consent(engine, "d_activation", "d_disclosure.v1", "1.0");
    let statement = grant_consent(engine, "d_institution_statement", "d_institution.v1", "1.0");
    (activation, statement)
}

/// Activates D through the real prepare → approve flow and returns the active period id.
fn activate_d(env: &DEnv) -> String {
    grant_privacy(&env.engine);
    let (activation, statement) = grant_d_consents(&env.engine);
    env.ops.set_os_state(ServiceOsState::Running);
    let prepared = ok(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, statement] }),
    ));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    ok(env.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let status = ok(env.call("d.status", json!({})));
    status["active_period"]["id"].as_str().expect("active period id").to_string()
}

fn seed_event(
    db_path: &Path,
    uuid: &str,
    ts: &str,
    app: &str,
    host: Option<&str>,
    ip: &str,
    period_id: Option<&str>,
) {
    let db = Database::open(db_path, ts).unwrap();
    let conn = db.conn();
    d_repo::insert_event(
        &conn,
        &NewDEventRow {
            event_uuid: uuid,
            period_id,
            ts_utc: ts,
            app_name: app,
            app_path: Some("C:/Apps/app.exe"),
            app_signer: None,
            app_bundle_id: None,
            pid: Some(1234),
            dest_host: host,
            dest_host_source: if host.is_some() { DHostSource::Dns } else { DHostSource::Unknown },
            dest_sni: None,
            dest_ip: Some(ip),
            dest_port: Some(443),
            protocol: DProtocol::Tcp,
            bytes_out: 2048,
            bytes_quality: DBytesQuality::Approximate,
            capture_backend: DCaptureBackend::WinEtwKernelNetwork,
            agent_version: "0.1.0",
            created_at: ts,
        },
    )
    .unwrap();
}

#[allow(clippy::too_many_arguments)]
fn seed_extension_event(
    db_path: &Path,
    id: &str,
    ts: &str,
    browser: DBrowser,
    host: &str,
    kind: DExtensionKind,
    period_id: Option<&str>,
) {
    let db = Database::open(db_path, ts).unwrap();
    let conn = db.conn();
    d_repo::insert_extension_event(
        &conn,
        &NewDExtensionEventRow {
            id,
            period_id,
            ts_utc: ts,
            browser,
            extension_version: "1.0.0",
            site_host: host,
            kind,
            field_types_json: r#"["email","password"]"#,
            files_json: Some(r#"[{"name":"teklif.pdf","mime":"application/pdf"}]"#),
        },
    )
    .unwrap();
}

// ---------------------------------------------------------------------------
// 1. Privacy gate + d.status synthesis
// ---------------------------------------------------------------------------

#[test]
fn privacy_gate_blocks_every_d_command_before_consent() {
    let env = DEnv::new("gate");
    let cases: Vec<(&str, Value)> = vec![
        ("d.status", json!({})),
        ("d.prepareActivate", json!({ "consent_ids": ["a", "b"] })),
        ("d.stop", json!({})),
        ("d.resolveStopChoice", json!({ "period_id": "p1", "action": "keep" })),
        ("d.events.list", json!({ "filter": {} })),
        ("d.events.get", json!({ "event_uuid": "u1" })),
        ("d.events.delete", json!({ "event_uuids": ["u1"] })),
        ("d.events.deleteAll", json!({})),
        ("d.extension.status", json!({})),
        ("d.extension.setEnabled", json!({ "browser": "chrome", "enabled": false })),
    ];
    for (method, params) in cases {
        let e = err(env.call(method, params));
        assert_eq!(e.code, ErrorCode::ConsentRequired, "{method} must be behind the privacy gate");
        assert_eq!(e.details.unwrap()["consent_kind"], "privacy_onboarding", "{method}");
    }
}

#[test]
fn status_synthesizes_disabled_and_reflects_ops_probe_and_settings() {
    let env = DEnv::new("status");
    grant_privacy(&env.engine);

    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(status["supported"], true);
    assert_eq!(status["service_installed"], false);
    assert_eq!(status["service_running"], false);
    assert_eq!(status["lost_events"], 0);
    assert_eq!(status["retention_days"], 30);
    assert_eq!(status["retention_max_events"], 1_000_000);
    assert!(status.get("active_period").is_none());
    assert!(status.get("pending_stop_period").is_none());
    assert!(status.get("last_error_code").is_none());
    let expected_platform = match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        _ => "linux",
    };
    assert_eq!(status["platform"], expected_platform);
    let extensions = status["extension"].as_array().unwrap();
    assert_eq!(extensions.len(), 3, "chrome, edge, firefox are always listed");
    let browsers: Vec<&str> = extensions.iter().map(|e| e["browser"].as_str().unwrap()).collect();
    assert_eq!(browsers, vec!["chrome", "edge", "firefox"]);
    assert!(extensions.iter().all(|e| e["state"] == "not_installed"));

    // Unknown fields are rejected on no-param commands.
    assert_eq!(err(env.call("d.status", json!({ "bogus": true }))).code, ErrorCode::InvalidParams);

    // Unsupported platform backend surfaces supported=false + reason code.
    env.ops.set_support(Err(PlatformError::new(
        PlatformErrorKind::UnsupportedKernel,
        "no BTF",
    )));
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["supported"], false);
    assert_eq!(status["unsupported_reason_code"], "UNSUPPORTED_KERNEL");

    env.ops.set_support(Ok(()));
    env.ops.set_os_state(ServiceOsState::Running);
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["supported"], true);
    assert_eq!(status["service_installed"], true);
    assert_eq!(status["service_running"], true);
}

// ---------------------------------------------------------------------------
// 2. prepareActivate
// ---------------------------------------------------------------------------

#[test]
fn prepare_activate_validates_consents_and_is_idempotent() {
    let env = DEnv::new("prepare");
    grant_privacy(&env.engine);

    // Unknown / duplicate / wrong-kind ids are rejected.
    let e = err(env.call("d.prepareActivate", json!({ "consent_ids": ["nope-1", "nope-2"] })));
    assert_eq!(e.code, ErrorCode::ConsentRequired);
    let e = err(env.call("d.prepareActivate", json!({ "consent_ids": ["same", "same"] })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let e = err(env.call("d.prepareActivate", json!({ "consent_ids": ["only-one"] })));
    assert_eq!(e.code, ErrorCode::InvalidParams);

    let act2 = grant_consent(&env.engine, "d_activation", "d_disclosure.v2", "1.0");
    let (activation, statement) = grant_d_consents(&env.engine);
    let e = err(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, act2] }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams, "two d_activation consents are not accepted");

    // Revoked consent is rejected.
    let extra = grant_consent(&env.engine, "d_activation", "d_disclosure.v3", "1.0");
    ok(env.call("consents.revoke", json!({ "id": extra })));
    let e = err(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [extra, statement] }),
    ));
    assert_eq!(e.code, ErrorCode::ConsentRequired, "revoked consent cannot activate D");

    // Valid pair → pending d_activate approval with the frozen payload shape.
    let first = ok(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [statement, activation], "client_request_id": "req-d-1" }),
    ));
    let approval_id = first["approval_id"].as_str().unwrap().to_string();
    let approval = &first["approval"];
    assert_eq!(approval["kind"], "d_activate");
    assert_eq!(approval["session_id"], Value::Null);
    assert_eq!(approval["subject_type"], "d_service");
    assert_eq!(approval["subject_id"], "activate");
    assert_eq!(approval["status"], "pending");
    assert_eq!(approval["requested_at"], env.clock.current());
    assert_eq!(approval["payload"]["consent_ids"], json!([activation, statement]));
    assert_eq!(approval["payload"]["platform"], approval["payload"]["platform"]);
    assert_eq!(approval["payload"]["app_version"], "0.1.0");
    assert_eq!(approval["payload"].as_object().unwrap().len(), 3);
    assert_eq!(approval["payload_hash"].as_str().unwrap().len(), 64);

    // Same client_request_id → same approval_id.
    let again = ok(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, statement], "client_request_id": "req-d-1" }),
    ));
    assert_eq!(again["approval_id"], approval_id);
    assert_eq!(again["approval"]["approval_id"], approval_id);

    // Unknown fields are rejected.
    let e = err(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, statement], "extra": true }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
}

// ---------------------------------------------------------------------------
// 3. approve / reject d_activate
// ---------------------------------------------------------------------------

#[test]
fn approve_activate_runs_install_steps_enables_d_and_starts_period() {
    let env = DEnv::new("approve");
    grant_privacy(&env.engine);
    let (activation, statement) = grant_d_consents(&env.engine);
    env.ops.set_os_state(ServiceOsState::Running);
    let prepared = ok(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, statement] }),
    ));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    env.sink.take();

    let decided = ok(env.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["approval"]["result"]["state"], "enabled");
    let period_id = decided["d_status"]["active_period"]["id"].as_str().unwrap().to_string();
    assert_eq!(decided["approval"]["result"]["period_id"], period_id);
    let d_status = &decided["d_status"];
    assert_eq!(d_status["state"], "enabled");
    assert_eq!(d_status["consent_id"], activation);
    assert_eq!(d_status["enabled_at"], env.clock.current());
    assert_eq!(d_status["started_at"], env.clock.current());
    assert_eq!(d_status["service_running"], true);
    assert_eq!(d_status["active_period"]["records_action"], "pending");
    assert_eq!(d_status["active_period"]["event_count"], 0);
    assert!(d_status.get("last_error_code").is_none());

    // The service IPC start_period was called once with the same period id.
    let starts = env.control.start_periods.lock().unwrap().clone();
    assert_eq!(starts, vec![(period_id.clone(), "0.1.0".to_string())]);

    // Events: install steps in order, then evt.d.status enabled.
    let events = env.sink.take();
    let progress: Vec<(String, String)> = events
        .iter()
        .filter_map(|e| match e {
            Event::DInstallProgress(p) => {
                Some((p.step.as_str().to_string(), p.status.as_str().to_string()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        progress,
        vec![
            ("elevation".into(), "pending".into()),
            ("elevation".into(), "ok".into()),
            ("register".into(), "ok".into()),
            ("start".into(), "ok".into()),
            ("verify".into(), "ok".into()),
        ]
    );
    let status_event = events.iter().find_map(|e| match e {
        Event::DStatus(s) => Some(s),
        _ => None,
    });
    let status_event = status_event.expect("evt.d.status emitted");
    assert_eq!(status_event.state, DServiceState::Enabled);
    assert_eq!(events.last().unwrap().name(), "evt.d.status");

    // Status persists and prepareActivate now returns D_ALREADY_ENABLED.
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "enabled");
    assert_eq!(status["active_period"]["id"], period_id);
    let e = err(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, statement] }),
    ));
    assert_eq!(e.code, ErrorCode::DAlreadyEnabled);
}

#[test]
fn reject_and_install_failures_map_codes_and_keep_d_disabled() {
    let cases: Vec<(PlatformErrorKind, &str, &str, Vec<(DInstallStep, DInstallStepStatus)>)> = vec![
        (
            PlatformErrorKind::ElevationDenied,
            "D_ELEVATION_DENIED",
            "denied",
            vec![(DInstallStep::Elevation, DInstallStepStatus::Pending)],
        ),
        (
            PlatformErrorKind::PermissionRequired,
            "D_PERMISSION_REQUIRED",
            "denied",
            vec![(DInstallStep::Elevation, DInstallStepStatus::Ok)],
        ),
        (
            PlatformErrorKind::UnsupportedKernel,
            "UNSUPPORTED_KERNEL",
            "failed",
            vec![(DInstallStep::Elevation, DInstallStepStatus::Ok)],
        ),
        (
            PlatformErrorKind::InstallFailed,
            "D_INSTALL_FAILED",
            "failed",
            vec![(DInstallStep::Register, DInstallStepStatus::Failed)],
        ),
    ];
    for (i, (kind, expected_code, expected_step_status, steps)) in cases.into_iter().enumerate() {
        let env = DEnv::new(&format!("fail-{i}"));
        grant_privacy(&env.engine);
        let (activation, statement) = grant_d_consents(&env.engine);
        let prepared = ok(env.call(
            "d.prepareActivate",
            json!({ "consent_ids": [activation, statement] }),
        ));
        let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
        env.ops.set_install(InstallBehavior::Err(
            PlatformError::new(kind, "install failed in test"),
            steps,
        ));
        env.sink.take();
        let decided = ok(env.call(
            "approvals.decide",
            json!({ "approval_id": approval_id, "decision": "approve" }),
        ));
        assert_eq!(decided["approval"]["status"], "failed", "{expected_code}");
        assert_eq!(decided["approval"]["invalidated_reason"], expected_code);
        assert_eq!(decided["approval"]["result"]["error_code"], expected_code);
        let status = &decided["d_status"];
        assert_eq!(status["state"], "disabled", "{expected_code}");
        assert_eq!(status["last_error_code"], expected_code);
        assert_eq!(status["last_error_message"], "install failed in test");
        assert!(status.get("active_period").is_none());
        let status_now = ok(env.call("d.status", json!({})));
        assert_eq!(status_now["state"], "disabled");
        assert_eq!(status_now["last_error_code"], expected_code);
        assert!(env.control.start_periods.lock().unwrap().is_empty());

        let events = env.sink.take();
        let final_progress = events
            .iter()
            .rev()
            .find_map(|e| match e {
                Event::DInstallProgress(p) => Some(p),
                _ => None,
            })
            .expect("install progress event");
        assert_eq!(final_progress.status.as_str(), expected_step_status, "{expected_code}");
        assert_eq!(final_progress.error_code.as_deref(), Some(expected_code));
        let last_status = events
            .iter()
            .rev()
            .find_map(|e| match e {
                Event::DStatus(s) => Some(s),
                _ => None,
            })
            .expect("evt.d.status event");
        assert_eq!(last_status.state, DServiceState::Disabled);
    }

    // User rejection (approvals.decide reject).
    let env = DEnv::new("reject");
    grant_privacy(&env.engine);
    let (activation, statement) = grant_d_consents(&env.engine);
    let prepared = ok(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, statement] }),
    ));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    env.sink.take();
    let rejected = ok(env.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "reject" }),
    ));
    assert_eq!(rejected["approval"]["status"], "rejected");
    assert_eq!(rejected["d_status"]["state"], "disabled");
    assert_eq!(rejected["d_status"]["last_error_code"], "D_ELEVATION_DENIED");
    let events = env.sink.take();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::DInstallProgress(p)
            if p.step == DInstallStep::Elevation
                && p.status == DInstallStepStatus::Denied
                && p.error_code.as_deref() == Some("D_ELEVATION_DENIED")
    )));
    assert!(events.iter().any(|e| matches!(e, Event::DStatus(s) if s.state == DServiceState::Disabled)));
    assert!(env.control.start_periods.lock().unwrap().is_empty());
}

#[test]
fn approve_activate_revalidates_consents_and_start_period_failure_is_recorded() {
    // Consent revoked between prepare and approve → CONSENT_REQUIRED + invalidated.
    let env = DEnv::new("consent-revoked");
    grant_privacy(&env.engine);
    let (activation, statement) = grant_d_consents(&env.engine);
    let prepared = ok(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, statement] }),
    ));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    ok(env.call("consents.revoke", json!({ "id": statement })));
    let e = err(env.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ConsentRequired);
    let approval = ok(env.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(approval["status"], "invalidated");
    assert_eq!(approval["invalidated_reason"], "consent_changed");
    assert_eq!(env.ops.install_calls.load(Ordering::SeqCst), 0, "install never started");
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");

    // start_period IPC failure after install → D_INSTALL_FAILED, no open period.
    let env = DEnv::new("start-fail");
    grant_privacy(&env.engine);
    let (activation, statement) = grant_d_consents(&env.engine);
    env.control.set_start_error();
    let prepared = ok(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, statement] }),
    ));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    env.sink.take();
    let decided = ok(env.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["d_status"]["state"], "disabled");
    assert_eq!(decided["d_status"]["last_error_code"], "D_INSTALL_FAILED");
    assert!(decided["d_status"].get("active_period").is_none());
    let events = env.sink.take();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::DInstallProgress(p)
            if p.step == DInstallStep::Verify
                && p.status == DInstallStepStatus::Failed
                && p.error_code.as_deref() == Some("D_INSTALL_FAILED")
    )));
}

// ---------------------------------------------------------------------------
// 4. d.stop / resolveStopChoice / runtime.stopAll
// ---------------------------------------------------------------------------

#[test]
fn stop_flow_requires_enabled_and_closes_period_with_stop_result() {
    let env = DEnv::new("stop-ok");
    grant_privacy(&env.engine);
    let e = err(env.call("d.stop", json!({})));
    assert_eq!(e.code, ErrorCode::DNotActivated);

    let period_id = activate_d(&env);
    env.sink.take();
    env.clock.advance(60);
    let ended_at = env.clock.current();
    env.control.set_stop_reply(Ok(DIpcStopResult {
        period_id: Some(period_id.clone()),
        ended_at: Some(ended_at.clone()),
        event_count: 5,
    }));
    env.ops.set_os_state(ServiceOsState::Stopped);

    let stopped = ok(env.call("d.stop", json!({})));
    assert_eq!(stopped["state"], "disabled");
    assert_eq!(stopped["period_id"], period_id);
    assert_eq!(stopped["event_count"], 5);
    assert_eq!(stopped["records_action"], "pending");
    assert!(env.control.calls().contains(&"stop".to_string()));

    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(status["stopped_at"], ended_at);
    assert!(status.get("active_period").is_none());
    assert_eq!(status["pending_stop_period"]["id"], period_id);
    assert_eq!(status["pending_stop_period"]["stop_reason"], "user_stop");
    assert_eq!(status["pending_stop_period"]["records_action"], "pending");
    assert_eq!(status["pending_stop_period"]["event_count"], 5);
    let events = env.sink.take();
    assert!(events.iter().any(|e| matches!(e, Event::DStatus(s) if s.state == DServiceState::Disabled)));

    // Already stopped: D_NOT_ACTIVATED.
    assert_eq!(err(env.call("d.stop", json!({}))).code, ErrorCode::DNotActivated);
}

#[test]
fn stop_falls_back_to_core_close_when_service_is_gone_and_errors_when_it_still_runs() {
    // Fallback: IPC fails, OS says the service is not running.
    let env = DEnv::new("stop-fallback");
    let period_id = activate_d(&env);
    seed_event(&env.db_path(), "ev-1", "2026-12-29T12:00:05.000Z", "chrome.exe", Some("a.example.com"), "203.0.113.1", Some(&period_id));
    seed_event(&env.db_path(), "ev-2", "2026-12-29T12:00:06.000Z", "msedge.exe", Some("b.example.com"), "203.0.113.2", Some(&period_id));
    env.control.set_stop_error();
    env.ops.set_os_state(ServiceOsState::Stopped);
    env.clock.advance(30);
    let stopped = ok(env.call("d.stop", json!({})));
    assert_eq!(stopped["state"], "disabled");
    assert_eq!(stopped["period_id"], period_id);
    assert_eq!(stopped["event_count"], 2, "fallback counts events of the open period");
    assert_eq!(stopped["records_action"], "pending");
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(status["pending_stop_period"]["stop_reason"], "user_stop");
    assert_eq!(status["pending_stop_period"]["event_count"], 2);

    // Still running: D_SERVICE_UNAVAILABLE and the state is restored to enabled.
    let env = DEnv::new("stop-running");
    let period_id = activate_d(&env);
    env.control.set_stop_error();
    env.ops.set_os_state(ServiceOsState::Running);
    let e = err(env.call("d.stop", json!({})));
    assert_eq!(e.code, ErrorCode::DServiceUnavailable);
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "enabled");
    assert_eq!(status["active_period"]["id"], period_id);

    // The service can still be stopped afterwards.
    env.control.set_stop_reply(Ok(DIpcStopResult {
        period_id: Some(period_id.clone()),
        ended_at: Some(env.clock.current()),
        event_count: 0,
    }));
    env.ops.set_os_state(ServiceOsState::Stopped);
    let stopped = ok(env.call("d.stop", json!({})));
    assert_eq!(stopped["period_id"], period_id);
}

#[test]
fn resolve_stop_choice_keep_and_delete_counts_and_keeps_event_count() {
    let env = DEnv::new("stop-choice");
    let period_id = activate_d(&env);
    seed_event(&env.db_path(), "ev-del-1", "2026-12-29T12:00:05.000Z", "chrome.exe", Some("a.example.com"), "203.0.113.1", Some(&period_id));
    seed_event(&env.db_path(), "ev-del-2", "2026-12-29T12:00:06.000Z", "msedge.exe", Some("b.example.com"), "203.0.113.2", Some(&period_id));
    seed_extension_event(&env.db_path(), "ext-del-1", "2026-12-29T12:00:05.500Z", DBrowser::Chrome, "a.example.com", DExtensionKind::FormSubmit, Some(&period_id));
    seed_extension_event(&env.db_path(), "ext-del-2", "2026-12-29T12:00:06.500Z", DBrowser::Edge, "b.example.com", DExtensionKind::XhrSubmit, Some(&period_id));

    // Open period cannot be resolved yet.
    let e = err(env.call(
        "d.resolveStopChoice",
        json!({ "period_id": period_id, "action": "delete" }),
    ));
    assert_eq!(e.code, ErrorCode::DStopNotPending);
    let e = err(env.call(
        "d.resolveStopChoice",
        json!({ "period_id": "no-such-period", "action": "keep" }),
    ));
    assert_eq!(e.code, ErrorCode::DStopNotPending);

    env.control.set_stop_reply(Ok(DIpcStopResult {
        period_id: Some(period_id.clone()),
        ended_at: Some(env.clock.current()),
        event_count: 2,
    }));
    env.ops.set_os_state(ServiceOsState::Stopped);
    ok(env.call("d.stop", json!({})));

    // Delete first: events + extension events of the period are removed,
    // event_count remains a counter, records_action = deleted.
    let deleted = ok(env.call(
        "d.resolveStopChoice",
        json!({ "period_id": period_id, "action": "delete" }),
    ));
    assert_eq!(deleted["records_action"], "deleted");
    assert_eq!(deleted["deleted_events"], 2);
    assert_eq!(deleted["deleted_extension_events"], 2);
    let listed = ok(env.call("d.events.list", json!({ "filter": {} })));
    assert!(listed["items"].as_array().unwrap().is_empty());
    assert!(listed["extension_items"].as_array().unwrap().is_empty());
    let status = ok(env.call("d.status", json!({})));
    assert!(status.get("pending_stop_period").is_none(), "deleted period is no longer pending");
    let period = {
        let db = Database::open(&env.db_path(), "2026-12-29T12:05:00.000Z").unwrap();
        let conn = db.conn();
        d_repo::get_period(&conn, &period_id).unwrap().unwrap()
    };
    assert_eq!(period.records_action, DRecordsAction::Deleted);
    assert_eq!(period.event_count, 2, "event_count stays as a counter");

    // Second resolution → D_STOP_NOT_PENDING.
    let e = err(env.call(
        "d.resolveStopChoice",
        json!({ "period_id": period_id, "action": "keep" }),
    ));
    assert_eq!(e.code, ErrorCode::DStopNotPending);

    // Keep path on a second period.
    env.sink.take();
    env.ops.set_os_state(ServiceOsState::Running);
    let (activation, statement) = {
        // Reuse existing active consents (consents.grant returns the active rows).
        let list = ok(env.call("consents.list", json!({})));
        let items = list["items"].as_array().unwrap();
        let act = items.iter().find(|c| c["kind"] == "d_activation" && c["granted"] == true && c["revoked_at"].is_null()).unwrap()["id"].as_str().unwrap().to_string();
        let stmt = items.iter().find(|c| c["kind"] == "d_institution_statement" && c["granted"] == true && c["revoked_at"].is_null()).unwrap()["id"].as_str().unwrap().to_string();
        (act, stmt)
    };
    let prepared = ok(env.call("d.prepareActivate", json!({ "consent_ids": [activation, statement] })));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let decided = ok(env.call("approvals.decide", json!({ "approval_id": approval_id, "decision": "approve" })));
    let period2 = decided["d_status"]["active_period"]["id"].as_str().unwrap().to_string();
    seed_event(&env.db_path(), "ev-keep-1", "2026-12-29T12:01:00.000Z", "chrome.exe", Some("a.example.com"), "203.0.113.1", Some(&period2));
    env.control.set_stop_reply(Ok(DIpcStopResult {
        period_id: Some(period2.clone()),
        ended_at: Some(env.clock.current()),
        event_count: 1,
    }));
    env.ops.set_os_state(ServiceOsState::Stopped);
    ok(env.call("d.stop", json!({})));
    let kept = ok(env.call(
        "d.resolveStopChoice",
        json!({ "period_id": period2, "action": "keep" }),
    ));
    assert_eq!(kept["records_action"], "kept");
    assert_eq!(kept["deleted_events"], 0);
    assert_eq!(kept["deleted_extension_events"], 0);
    let listed = ok(env.call("d.events.list", json!({ "filter": {} })));
    assert_eq!(listed["items"].as_array().unwrap().len(), 1, "kept records stay readable");
}

#[test]
fn runtime_stop_all_stops_d_and_reports_d_stopped() {
    let env = DEnv::new("stop-all");
    grant_privacy(&env.engine);
    let all = ok(env.call("runtime.stopAll", json!({})));
    assert_eq!(all["d_stopped"], false);

    let period_id = activate_d(&env);
    env.control.set_stop_reply(Ok(DIpcStopResult {
        period_id: Some(period_id.clone()),
        ended_at: Some(env.clock.current()),
        event_count: 0,
    }));
    env.ops.set_os_state(ServiceOsState::Stopped);
    let all = ok(env.call("runtime.stopAll", json!({})));
    assert_eq!(all["d_stopped"], true);
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(status["pending_stop_period"]["id"], period_id);

    let all = ok(env.call("runtime.stopAll", json!({})));
    assert_eq!(all["d_stopped"], false);
}

// ---------------------------------------------------------------------------
// 5. d.events.* + read-time matching
// ---------------------------------------------------------------------------

fn seed_event_matrix(env: &DEnv, period_id: &str) {
    let db = env.db_path();
    seed_event(&db, "u1", "2026-12-29T12:00:00.000Z", "chrome.exe", Some("a.example.com"), "203.0.113.1", Some(period_id));
    seed_event(&db, "u2", "2026-12-29T12:00:10.000Z", "msedge.exe", Some("b.example.com"), "203.0.113.2", Some(period_id));
    seed_event(&db, "u3", "2026-12-29T12:00:20.000Z", "chrome.exe", Some("a.example.com"), "203.0.113.1", Some(period_id));
    seed_event(&db, "u4", "2026-12-29T12:00:30.000Z", "other.exe", Some("c.example.com"), "203.0.113.3", Some(period_id));
    seed_event(&db, "u5", "2026-12-29T12:00:40.000Z", "firefox.exe", Some("d.example.com"), "203.0.113.4", Some(period_id));
    // ext1 matches u3 (chrome / a.example.com / +1 s).
    seed_extension_event(&db, "ext1", "2026-12-29T12:00:21.000Z", DBrowser::Chrome, "a.example.com", DExtensionKind::FormSubmit, Some(period_id));
    // ext2 does not match u2 (browser firefox vs event msedge) nor any other event.
    seed_extension_event(&db, "ext2", "2026-12-29T12:00:10.500Z", DBrowser::Firefox, "b.example.com", DExtensionKind::FormSubmit, Some(period_id));
    // ext3 has no matching event (edge vs firefox app).
    seed_extension_event(&db, "ext3", "2026-12-29T12:00:41.500Z", DBrowser::Edge, "d.example.com", DExtensionKind::XhrSubmit, Some(period_id));
    // ext4 is 6 s from u2 → outside the ±5 s rule; also no match for u3 (6 s, host differs).
    seed_extension_event(&db, "ext4", "2026-12-29T12:00:16.000Z", DBrowser::Edge, "b.example.com", DExtensionKind::FormSubmit, Some(period_id));
    // ext5 matches u2 (msedge / b.example.com / +2 s).
    seed_extension_event(&db, "ext5", "2026-12-29T12:00:12.000Z", DBrowser::Edge, "b.example.com", DExtensionKind::XhrSubmit, Some(period_id));
}

#[test]
fn events_list_filters_paginates_and_matches_extension_events_at_read_time() {
    let env = DEnv::new("events-list");
    let period_id = activate_d(&env);
    seed_event_matrix(&env, &period_id);

    // Full page: ps order ts DESC, id DESC.
    let all = ok(env.call("d.events.list", json!({ "filter": {} })));
    let items = all["items"].as_array().unwrap();
    let uuids: Vec<&str> = items
        .iter()
        .map(|i| i["event"]["event_uuid"].as_str().unwrap())
        .collect();
    assert_eq!(uuids, vec!["u5", "u4", "u3", "u2", "u1"]);
    assert!(all["next_cursor"].is_null());
    assert_eq!(items[0]["event"]["content_visibility"], "not_visible");
    assert_eq!(items[0]["event"]["direction"], "outbound");
    // Matching: u3 → ext1, u2 → ext5, others none.
    let by_uuid = |uuid: &str| items.iter().find(|i| i["event"]["event_uuid"] == uuid).unwrap();
    assert_eq!(by_uuid("u3")["extension_match"]["event_id"], "ext1");
    assert_eq!(by_uuid("u3")["extension_match"]["kind"], "form_submit");
    assert_eq!(by_uuid("u3")["extension_match"]["browser"], "chrome");
    assert_eq!(by_uuid("u3")["extension_match"]["site_host"], "a.example.com");
    assert_eq!(by_uuid("u3")["extension_match"]["field_types"][0], "email");
    assert_eq!(by_uuid("u3")["extension_match"]["files"][0]["name"], "teklif.pdf");
    assert_eq!(by_uuid("u3")["extension_match"]["observed_at"], "2026-12-29T12:00:21.000Z");
    assert_eq!(by_uuid("u2")["extension_match"]["event_id"], "ext5");
    assert!(by_uuid("u5").get("extension_match").is_none());
    assert!(by_uuid("u4").get("extension_match").is_none());
    assert!(by_uuid("u1").get("extension_match").is_none());
    // Unmatched extension events in the page window, newest first.
    let unmatched: Vec<&str> = all["extension_items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event_id"].as_str().unwrap())
        .collect();
    assert_eq!(unmatched, vec!["ext3", "ext4", "ext2"]);

    // Cursor pagination (limit 2 → 2, 2, 1) and limited extension window.
    let page1 = ok(env.call("d.events.list", json!({ "filter": {}, "limit": 2 })));
    assert_eq!(page1["items"].as_array().unwrap().len(), 2);
    let cursor1 = page1["next_cursor"].as_str().expect("cursor").to_string();
    let page1_unmatched: Vec<&str> = page1["extension_items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event_id"].as_str().unwrap())
        .collect();
    assert_eq!(page1_unmatched, vec!["ext3"], "extension items follow the page's time window");
    // Deleting the row at the cursor keeps the cursor usable (no error).
    ok(env.call("d.events.delete", json!({ "event_uuids": ["u4"] })));
    let page2 = ok(env.call("d.events.list", json!({ "filter": {}, "limit": 2, "cursor": cursor1 })));
    let page2_uuids: Vec<&str> = page2["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["event"]["event_uuid"].as_str().unwrap())
        .collect();
    assert_eq!(page2_uuids, vec!["u3", "u2"]);
    let cursor2 = page2["next_cursor"].as_str().unwrap().to_string();
    let page3 = ok(env.call("d.events.list", json!({ "filter": {}, "limit": 2, "cursor": cursor2 })));
    assert_eq!(page3["items"].as_array().unwrap().len(), 1);
    assert!(page3["next_cursor"].is_null());

    // AND filters: app_name / dest_host / dest_ip / range / period_id.
    let by_app = ok(env.call("d.events.list", json!({ "filter": { "app_name": "chrome.exe" } })));
    let uuids: Vec<&str> = by_app["items"].as_array().unwrap().iter().map(|i| i["event"]["event_uuid"].as_str().unwrap()).collect();
    assert_eq!(uuids, vec!["u3", "u1"]);
    let by_host = ok(env.call("d.events.list", json!({ "filter": { "dest_host": "b.example.com", "app_name": "msedge.exe" } })));
    let uuids: Vec<&str> = by_host["items"].as_array().unwrap().iter().map(|i| i["event"]["event_uuid"].as_str().unwrap()).collect();
    assert_eq!(uuids, vec!["u2"]);
    let by_ip = ok(env.call("d.events.list", json!({ "filter": { "dest_ip": "203.0.113.4" } })));
    let ip_uuids: Vec<&str> = by_ip["items"].as_array().unwrap().iter().map(|i| i["event"]["event_uuid"].as_str().unwrap()).collect();
    assert_eq!(ip_uuids, vec!["u5"]);
    let deleted_ip = ok(env.call("d.events.list", json!({ "filter": { "dest_ip": "203.0.113.3" } })));
    assert!(deleted_ip["items"].as_array().unwrap().is_empty(), "u4 was deleted above");
    let by_range = ok(env.call(
        "d.events.list",
        json!({ "filter": { "from_utc": "2026-12-29T12:00:10.000Z", "to_utc": "2026-12-29T12:00:20.000Z" } }),
    ));
    let uuids: Vec<&str> = by_range["items"].as_array().unwrap().iter().map(|i| i["event"]["event_uuid"].as_str().unwrap()).collect();
    assert_eq!(uuids, vec!["u3", "u2"]);
    // The range also narrows unmatched extension items (ext4 + ext2; ext5 matched).
    let range_unmatched: Vec<&str> = by_range["extension_items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event_id"].as_str().unwrap())
        .collect();
    assert_eq!(range_unmatched, vec!["ext4", "ext2"]);
    let by_period = ok(env.call("d.events.list", json!({ "filter": { "period_id": period_id } })));
    assert_eq!(by_period["items"].as_array().unwrap().len(), 4, "u4 was deleted above");
    let none = ok(env.call("d.events.list", json!({ "filter": { "app_name": "missing.exe" } })));
    assert!(none["items"].as_array().unwrap().is_empty());
    // limit is clamped to 1..=200; invalid cursor is INVALID_PARAMS.
    let zero = ok(env.call("d.events.list", json!({ "filter": {}, "limit": 0 })));
    assert_eq!(zero["items"].as_array().unwrap().len(), 1);
    let bad = err(env.call("d.events.list", json!({ "filter": {}, "cursor": "!!!" })));
    assert_eq!(bad.code, ErrorCode::InvalidParams);

    // d.events.get: matched enrichment; unknown uuid → NOT_FOUND.
    let got = ok(env.call("d.events.get", json!({ "event_uuid": "u3" })));
    assert!(got["id"].as_i64().unwrap() > 0);
    assert_eq!(got["event"]["event_uuid"], "u3");
    assert_eq!(got["extension_match"]["event_id"], "ext1");
    let got_none = ok(env.call("d.events.get", json!({ "event_uuid": "u5" })));
    assert!(got_none.get("extension_match").is_none());
    assert_eq!(err(env.call("d.events.get", json!({ "event_uuid": "nope" }))).code, ErrorCode::NotFound);
    assert_eq!(err(env.call("d.events.get", json!({ "event_uuid": " " }))).code, ErrorCode::InvalidParams);

    // delete: idempotent, deletes matched extension events too.
    let del = ok(env.call("d.events.delete", json!({ "event_uuids": ["u3", "unknown-uuid"] })));
    assert_eq!(del["deleted_events"], 1);
    assert_eq!(del["deleted_extension_events"], 1, "matched ext1 removed with u3");
    let del_again = ok(env.call("d.events.delete", json!({ "event_uuids": ["u3"] })));
    assert_eq!(del_again["deleted_events"], 0);
    assert_eq!(del_again["deleted_extension_events"], 0);
    assert_eq!(err(env.call("d.events.get", json!({ "event_uuid": "u3" }))).code, ErrorCode::NotFound);

    // deleteAll removes every remaining event + extension event.
    let all_del = ok(env.call("d.events.deleteAll", json!({})));
    assert_eq!(all_del["deleted_events"], 3, "u1, u2, u5 remain");
    assert_eq!(all_del["deleted_extension_events"], 4, "ext2, ext3, ext4, ext5 remain");
    let listed = ok(env.call("d.events.list", json!({ "filter": {} })));
    assert!(listed["items"].as_array().unwrap().is_empty());
    assert!(listed["extension_items"].as_array().unwrap().is_empty());
}

// ---------------------------------------------------------------------------
// 6. d.extension.*
// ---------------------------------------------------------------------------

#[test]
fn extension_status_and_set_enabled_rules() {
    let env = DEnv::new("extension");
    grant_privacy(&env.engine);

    let status = ok(env.call("d.extension.status", json!({})));
    assert_eq!(status["d_enabled"], false);
    assert_eq!(status["items"].as_array().unwrap().len(), 3);

    // Enable requires a granted extension_activation consent.
    let e = err(env.call("d.extension.setEnabled", json!({ "browser": "chrome", "enabled": true })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let ext_consent = grant_consent(&env.engine, "extension_activation", "extension.v1", "1.0");
    let wrong_kind = grant_d_consents(&env.engine).0;
    let e = err(env.call(
        "d.extension.setEnabled",
        json!({ "browser": "chrome", "enabled": true, "consent_id": wrong_kind }),
    ));
    assert_eq!(e.code, ErrorCode::ConsentRequired);
    // Valid consent but D is not enabled.
    let e = err(env.call(
        "d.extension.setEnabled",
        json!({ "browser": "chrome", "enabled": true, "consent_id": ext_consent }),
    ));
    assert_eq!(e.code, ErrorCode::DNotActivated);

    // Activate D (it re-grants its own consents fine).
    let _period_id = activate_d(&env);
    let revoked = grant_consent(&env.engine, "extension_activation", "extension.v2", "1.0");
    ok(env.call("consents.revoke", json!({ "id": revoked })));
    let e = err(env.call(
        "d.extension.setEnabled",
        json!({ "browser": "chrome", "enabled": true, "consent_id": revoked }),
    ));
    assert_eq!(e.code, ErrorCode::ConsentRequired, "revoked consent is rejected");

    // Installed row missing → D_EXTENSION_NOT_AVAILABLE.
    let e = err(env.call(
        "d.extension.setEnabled",
        json!({ "browser": "chrome", "enabled": true, "consent_id": ext_consent }),
    ));
    assert_eq!(e.code, ErrorCode::DExtensionNotAvailable);

    // Seed installations: chrome installed_disabled, edge not_installed.
    {
        let db = Database::open(&env.db_path(), "2026-12-29T12:00:01.000Z").unwrap();
        let conn = db.conn();
        d_repo::upsert_installation(
            &conn,
            &DExtensionInstallationRow {
                browser: DBrowser::Chrome,
                state: DExtensionInstallState::InstalledDisabled,
                extension_version: Some("1.0.0".into()),
                connected_at: Some("2026-12-29T12:00:00.000Z".into()),
                last_seen_at: Some("2026-12-29T12:00:00.000Z".into()),
                disabled_at: None,
                consent_id: None,
            },
        )
        .unwrap();
        d_repo::upsert_installation(
            &conn,
            &DExtensionInstallationRow {
                browser: DBrowser::Edge,
                state: DExtensionInstallState::NotInstalled,
                extension_version: None,
                connected_at: None,
                last_seen_at: None,
                disabled_at: None,
                consent_id: None,
            },
        )
        .unwrap();
    }
    env.sink.take();
    let enabled = ok(env.call(
        "d.extension.setEnabled",
        json!({ "browser": "chrome", "enabled": true, "consent_id": ext_consent }),
    ));
    assert_eq!(enabled["browser"], "chrome");
    assert_eq!(enabled["state"], "enabled");
    assert_eq!(enabled["extension_version"], "1.0.0");
    assert!(enabled.get("disabled_at").is_none());
    let events = env.sink.take();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::DExtensionStatus(s)
            if s.browser == DBrowser::Chrome && s.state == DExtensionInstallState::Enabled
    )));
    let status = ok(env.call("d.extension.status", json!({})));
    assert_eq!(status["d_enabled"], true);
    assert_eq!(status["items"][0]["state"], "enabled");
    assert_eq!(status["items"][1]["state"], "not_installed");
    assert_eq!(status["items"][2]["state"], "not_installed");
    {
        let db = Database::open(&env.db_path(), "2026-12-29T12:00:02.000Z").unwrap();
        let conn = db.conn();
        let row = d_repo::get_installation(&conn, DBrowser::Chrome).unwrap().unwrap();
        assert_eq!(row.consent_id.as_deref(), Some(ext_consent.as_str()));
    }

    // Enabling an explicitly not_installed browser is rejected.
    let e = err(env.call(
        "d.extension.setEnabled",
        json!({ "browser": "edge", "enabled": true, "consent_id": ext_consent }),
    ));
    assert_eq!(e.code, ErrorCode::DExtensionNotAvailable);

    // Disable needs no consent: installed_disabled + disabled_at + event.
    env.clock.advance(10);
    env.sink.take();
    let disabled = ok(env.call(
        "d.extension.setEnabled",
        json!({ "browser": "chrome", "enabled": false }),
    ));
    assert_eq!(disabled["state"], "installed_disabled");
    assert_eq!(disabled["disabled_at"], env.clock.current());
    let events = env.sink.take();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::DExtensionStatus(s)
            if s.browser == DBrowser::Chrome && s.state == DExtensionInstallState::InstalledDisabled
    )));

    // Disabling a browser without a row also records installed_disabled + disabled_at.
    let disabled_firefox = ok(env.call(
        "d.extension.setEnabled",
        json!({ "browser": "firefox", "enabled": false }),
    ));
    assert_eq!(disabled_firefox["state"], "installed_disabled");
    assert_eq!(disabled_firefox["disabled_at"], env.clock.current());
    let status = ok(env.call("d.extension.status", json!({})));
    assert_eq!(status["items"][2]["state"], "installed_disabled");
}

// ---------------------------------------------------------------------------
// 7. Startup recovery (§13.3) through Engine::open
// ---------------------------------------------------------------------------

#[test]
fn startup_recovery_rules_apply_on_engine_open() {
    // 1. enabling → disabled + D_INSTALL_FAILED; stale open period → crash/pending.
    let env = DEnv::new("rec-enabling");
    {
        let db = Database::open(&env.db_path(), "2026-12-29T11:59:00.000Z").unwrap();
        let conn = db.conn();
        let mut row = d_repo::new_state_row(DPlatform::Windows);
        row.state = DServiceState::Enabling;
        d_repo::upsert_state(&conn, &row).unwrap();
        d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p-en", started_at: "2026-12-29T11:59:00.000Z" }).unwrap();
    }
    let engine = env.reopen();
    grant_privacy(&engine);
    let status = ok(engine.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(status["last_error_code"], "D_INSTALL_FAILED");
    assert_eq!(status["pending_stop_period"]["id"], "p-en");
    assert_eq!(status["pending_stop_period"]["stop_reason"], "crash");
    assert_eq!(status["pending_stop_period"]["records_action"], "pending");
    assert!(status.get("active_period").is_none());

    // 2. stopping → disabled + stopped_at, open period closed as crash.
    let env = DEnv::new("rec-stopping");
    {
        let db = Database::open(&env.db_path(), "2026-12-29T11:59:00.000Z").unwrap();
        let conn = db.conn();
        let mut row = d_repo::new_state_row(DPlatform::Windows);
        row.state = DServiceState::Stopping;
        d_repo::upsert_state(&conn, &row).unwrap();
        d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p-st", started_at: "2026-12-29T11:59:00.000Z" }).unwrap();
    }
    let engine = env.reopen();
    grant_privacy(&engine);
    let status = ok(engine.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(status["pending_stop_period"]["id"], "p-st");
    assert_eq!(status["pending_stop_period"]["stop_reason"], "crash");
    assert!(status.get("stopped_at").is_some());

    // 3. enabled + IPC answer → stays enabled, period untouched, status asked once.
    let env = DEnv::new("rec-enabled-ok");
    {
        let db = Database::open(&env.db_path(), "2026-12-29T11:59:00.000Z").unwrap();
        let conn = db.conn();
        let mut row = d_repo::new_state_row(DPlatform::Windows);
        row.state = DServiceState::Enabled;
        d_repo::upsert_state(&conn, &row).unwrap();
        d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p-live", started_at: "2026-12-29T11:59:00.000Z" }).unwrap();
    }
    env.ops.set_os_state(ServiceOsState::Running);
    let engine = env.reopen();
    grant_privacy(&engine);
    assert_eq!(env.control.status_calls(), 1, "IPC status asked once on open");
    let status = ok(engine.call("d.status", json!({})));
    assert_eq!(status["state"], "enabled");
    assert_eq!(status["active_period"]["id"], "p-live");
    assert!(status.get("last_error_code").is_none());

    // 4. enabled + no IPC answer → error + D_SERVICE_UNAVAILABLE, period stays open.
    let env = DEnv::new("rec-enabled-err");
    {
        let db = Database::open(&env.db_path(), "2026-12-29T11:59:00.000Z").unwrap();
        let conn = db.conn();
        let mut row = d_repo::new_state_row(DPlatform::Windows);
        row.state = DServiceState::Enabled;
        d_repo::upsert_state(&conn, &row).unwrap();
        d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p-open", started_at: "2026-12-29T11:59:00.000Z" }).unwrap();
    }
    env.control.set_status_error();
    let engine = env.reopen();
    grant_privacy(&engine);
    let status = ok(engine.call("d.status", json!({})));
    assert_eq!(status["state"], "error");
    assert_eq!(status["last_error_code"], "D_SERVICE_UNAVAILABLE");
    assert_eq!(status["active_period"]["id"], "p-open", "open period is not closed while the service may restart");

    // 5. ended_at NULL while state disabled → crash.
    let env = DEnv::new("rec-disabled-open");
    {
        let db = Database::open(&env.db_path(), "2026-12-29T11:59:00.000Z").unwrap();
        let conn = db.conn();
        let mut row = d_repo::new_state_row(DPlatform::Windows);
        row.state = DServiceState::Disabled;
        d_repo::upsert_state(&conn, &row).unwrap();
        d_repo::insert_period(&conn, &NewDMonitoringPeriodRow { id: "p-stale", started_at: "2026-12-29T11:59:00.000Z" }).unwrap();
    }
    let engine = env.reopen();
    grant_privacy(&engine);
    let status = ok(engine.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(status["pending_stop_period"]["id"], "p-stale");
    assert_eq!(status["pending_stop_period"]["stop_reason"], "crash");
    assert!(status.get("active_period").is_none());

    // 6. No state row: no IPC call, status stays synthesized disabled.
    let env = DEnv::new("rec-none");
    env.control.set_status_error();
    let engine = env.reopen();
    grant_privacy(&engine);
    assert_eq!(env.control.status_calls(), 0, "no D IPC call for a fresh database");
    let status = ok(engine.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert!(status.get("last_error_code").is_none());
}

// ---------------------------------------------------------------------------
// 8. Retention settings → IPC set_config
// ---------------------------------------------------------------------------

#[test]
fn retention_setting_changes_push_set_config_only_while_d_is_enabled() {
    let env = DEnv::new("retention");
    grant_privacy(&env.engine);
    ok(env.call("settings.set", json!({ "key": "d_retention_days", "value": 10 })));
    assert!(env.control.configs.lock().unwrap().is_empty(), "no IPC call while D is disabled");
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["retention_days"], 10);
    assert_eq!(status["retention_max_events"], 1_000_000);

    activate_d(&env);
    env.control.configs.lock().unwrap().clear();
    ok(env.call("settings.set", json!({ "key": "d_retention_days", "value": 14 })));
    assert_eq!(env.control.configs.lock().unwrap().clone(), vec![(14, 1_000_000)]);
    ok(env.call(
        "settings.setMany",
        json!({ "values": { "d_retention_days": 7, "d_retention_max_events": 500 } }),
    ));
    assert_eq!(env.control.configs.lock().unwrap().last().copied(), Some((7, 500)));
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["retention_days"], 7);
    assert_eq!(status["retention_max_events"], 500);
    // Non-retention settings never call set_config.
    let before = env.control.configs.lock().unwrap().len();
    ok(env.call("settings.set", json!({ "key": "auto_select_enabled", "value": true })));
    assert_eq!(env.control.configs.lock().unwrap().len(), before);
}

// ---------------------------------------------------------------------------
// 9. Contract counts + source invariants
// ---------------------------------------------------------------------------

#[test]
fn contract_counts_and_d_events_writer_rule() {
    let engine_src = include_str!("../src/engine.rs");
    let start = engine_src.find("match method {").expect("dispatch match");
    let rest = &engine_src[start..];
    let end = rest.find("other =>").expect("unknown method arm");
    let block = &rest[..end];
    let arms = block
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            trimmed.starts_with('"') && trimmed.contains("=>")
        })
        .count();
    assert_eq!(arms, 105, "92 base + 10 d.* + 3 appUpdate.* dispatch arms");
    for method in [
        "d.status",
        "d.prepareActivate",
        "d.stop",
        "d.resolveStopChoice",
        "d.events.list",
        "d.events.get",
        "d.events.delete",
        "d.events.deleteAll",
        "d.extension.status",
        "d.extension.setEnabled",
    ] {
        assert!(
            block.contains(&format!("\"{method}\" =>")),
            "dispatch arm missing for {method}"
        );
    }
    assert_eq!(ErrorCode::ALL.len(), 118, "105 base + 9 module-D + 4 app-update error codes");

    // The core never writes captured d_events while the service is running.
    let d_cmd_src = include_str!("../src/d_cmd.rs");
    assert!(!d_cmd_src.contains("INSERT INTO d_events"));
    assert!(!engine_src.contains("INSERT INTO d_events"));
    // D unit/stub timestamps are injectable (no direct now_utc in d flow timestamps).
    assert!(d_cmd_src.contains("self.d_runtime.clock.now_utc()"));
}
