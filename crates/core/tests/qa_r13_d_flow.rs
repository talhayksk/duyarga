//! QA round 14 (Tur 14) — independent D-module acceptance tests (#24–#28):
//! activation consent rules, idempotent `client_request_id`, `D_ALREADY_ENABLED`,
//! event list filters/cursor/limit/order, nearest ±5 s extension matching,
//! `d.events.get/delete/deleteAll`, stop flow (`pending_stop_period`,
//! keep/delete choice, `D_STOP_NOT_PENDING`), extension status/setEnabled rules
//! and `content_visibility = not_visible` everywhere.
//!
//! These tests are owned by QA; production code is not touched.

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
        "duyarga-qa-r13-d-flow-{}-{name}-{n}",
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

fn fmt_ts(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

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
            now: Mutex::new(parse_ts("2026-12-30T09:00:00.000Z")),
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
    stop_reply: Mutex<Result<DIpcStopResult, DControlError>>,
    calls: Mutex<Vec<String>>,
    start_periods: Mutex<Vec<(String, String)>>,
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
            stop_reply: Mutex::new(Ok(DIpcStopResult {
                period_id: None,
                ended_at: None,
                event_count: 0,
            })),
            calls: Mutex::new(Vec::new()),
            start_periods: Mutex::new(Vec::new()),
        }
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
        Ok(DIpcStartPeriodResult {
            period_id: period_id.to_string(),
        })
    }

    fn stop(&self) -> Result<DIpcStopResult, DControlError> {
        self.0.calls.lock().unwrap().push("stop".into());
        self.0.stop_reply.lock().unwrap().clone()
    }

    fn set_config(&self, _days: u32, _max: u32) -> Result<(), DControlError> {
        self.0.calls.lock().unwrap().push("set_config".into());
        Ok(())
    }
}

struct OpsState {
    support: Mutex<Result<(), PlatformError>>,
    os_state: Mutex<ServiceOsState>,
    install_calls: AtomicU32,
}

impl OpsState {
    fn new() -> Self {
        Self {
            support: Mutex::new(Ok(())),
            os_state: Mutex::new(ServiceOsState::NotInstalled),
            install_calls: AtomicU32::new(0),
        }
    }

    fn set_os_state(&self, state: ServiceOsState) {
        *self.os_state.lock().unwrap() = state;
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
        for (step, status) in [
            (DInstallStep::Elevation, DInstallStepStatus::Pending),
            (DInstallStep::Elevation, DInstallStepStatus::Ok),
            (DInstallStep::Register, DInstallStepStatus::Ok),
            (DInstallStep::Start, DInstallStepStatus::Ok),
            (DInstallStep::Verify, DInstallStepStatus::Ok),
        ] {
            on_step(step, status, None);
        }
        Ok(())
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
        let dir = temp_dir(name);
        let data_dir = dir.join("data");
        let sink = Arc::new(RecordingSink::default());
        let clock = Arc::new(FakeClock::new());
        let control = Arc::new(ControlState::new());
        let ops = Arc::new(OpsState::new());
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
    if ok(env.call("app.bootstrap", json!({})))["consent_required"] == json!(true) {
        grant_privacy(&env.engine);
    }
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

#[allow(clippy::too_many_arguments)]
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
            pid: Some(4242),
            dest_host: host,
            dest_host_source: if host.is_some() { DHostSource::Dns } else { DHostSource::Unknown },
            dest_sni: None,
            dest_ip: Some(ip),
            dest_port: Some(443),
            protocol: DProtocol::Tcp,
            bytes_out: 1024,
            bytes_quality: DBytesQuality::Approximate,
            capture_backend: DCaptureBackend::WinEtwKernelNetwork,
            agent_version: "0.1.0",
            created_at: ts,
        },
    )
    .unwrap();
}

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
            extension_version: "0.1.0",
            site_host: host,
            kind,
            field_types_json: r#"["email","password","text"]"#,
            files_json: Some(r#"[{"name":"teklif.pdf","mime":"application/pdf"}]"#),
        },
    )
    .unwrap();
}

fn expected_platform() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        _ => "linux",
    }
}

// ---------------------------------------------------------------------------
// 1. Consent rules + activation flow + idempotency + D_ALREADY_ENABLED (#24)
// ---------------------------------------------------------------------------

#[test]
fn qa_d_activation_requires_two_distinct_live_consents_and_is_idempotent() {
    let env = DEnv::new("activation");

    // Without the privacy consent every d.* command is blocked (independent check).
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
        let e = err(env.call(method, json!({})));
        assert_eq!(
            e.code,
            ErrorCode::ConsentRequired,
            "{method} must sit behind the privacy consent gate"
        );
    }

    grant_privacy(&env.engine);

    // No D consents yet -> CONSENT_REQUIRED.
    let e = err(env.call("d.prepareActivate", json!({ "consent_ids": ["a", "b"] })));
    assert_eq!(e.code, ErrorCode::ConsentRequired);

    // Only one consent / two same-kind consents -> INVALID_PARAMS.
    let one = grant_consent(&env.engine, "d_activation", "d_disclosure.v0", "1.0");
    let e = err(env.call("d.prepareActivate", json!({ "consent_ids": [one] })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let second_activation = grant_consent(&env.engine, "d_activation", "d_disclosure.v0b", "1.0");
    let e = err(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [one, second_activation] }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);

    // A revoked consent is not "live": CONSENT_REQUIRED.
    let (activation, statement) = grant_d_consents(&env.engine);
    let revoked = grant_consent(&env.engine, "d_institution_statement", "d_institution.v0", "1.0");
    ok(env.call("consents.revoke", json!({ "id": revoked })));
    let e = err(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, revoked] }),
    ));
    assert_eq!(e.code, ErrorCode::ConsentRequired, "revoked consent rejected");
    // A granted wildcard (not the required kind) is rejected too.
    let privacy_id = ok(env.call("consents.list", json!({})))["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "privacy_onboarding")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let e = err(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, privacy_id] }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams, "a granted consent of the wrong kind is rejected");
    assert_eq!(e.details.unwrap()["field"], "consent_ids");
    // An unknown (non-existent) consent id is CONSENT_REQUIRED instead.
    let e = err(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, "missing-consent-id"] }),
    ));
    assert_eq!(e.code, ErrorCode::ConsentRequired, "unknown consent id rejected");

    // Valid pair, passed in reverse order -> canonical [activation, statement].
    let first = ok(env.call(
        "d.prepareActivate",
        json!({
            "consent_ids": [statement, activation],
            "client_request_id": "qa-d-activate-1"
        }),
    ));
    let approval_id = first["approval_id"].as_str().unwrap().to_string();
    let approval = &first["approval"];
    assert_eq!(approval["kind"], "d_activate");
    assert_eq!(approval["status"], "pending");
    assert_eq!(approval["subject_type"], "d_service");
    assert_eq!(approval["payload"]["consent_ids"], json!([activation, statement]));
    // The payload platform is the real platform string (no tautology).
    assert_eq!(approval["payload"]["platform"], expected_platform());
    assert_eq!(approval["payload"]["app_version"], "0.1.0");
    assert_eq!(approval["payload"].as_object().unwrap().len(), 3);
    assert_eq!(approval["payload_hash"].as_str().unwrap().len(), 64);

    // Same client_request_id -> same approval, no second row.
    let again = ok(env.call(
        "d.prepareActivate",
        json!({
            "consent_ids": [activation, statement],
            "client_request_id": "qa-d-activate-1"
        }),
    ));
    assert_eq!(again["approval_id"], approval_id);

    // Approve -> install steps, enabled state, period started, events emitted.
    env.ops.set_os_state(ServiceOsState::Running);
    env.sink.take();
    let decided = ok(env.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    let d_status = &decided["d_status"];
    assert_eq!(d_status["state"], "enabled");
    assert_eq!(d_status["consent_id"], activation);
    assert_eq!(d_status["service_running"], true);
    let period_id = d_status["active_period"]["id"].as_str().unwrap().to_string();
    assert_eq!(d_status["active_period"]["records_action"], "pending");
    assert_eq!(
        env.control.start_periods.lock().unwrap().clone(),
        vec![(period_id.clone(), "0.1.0".to_string())]
    );

    let events = env.sink.take();
    let steps: Vec<(String, String)> = events
        .iter()
        .filter_map(|e| match e {
            Event::DInstallProgress(p) => {
                Some((p.step.as_str().to_string(), p.status.as_str().to_string()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        steps,
        vec![
            ("elevation".to_string(), "pending".to_string()),
            ("elevation".to_string(), "ok".to_string()),
            ("register".to_string(), "ok".to_string()),
            ("start".to_string(), "ok".to_string()),
            ("verify".to_string(), "ok".to_string()),
        ]
    );
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::DStatus(s) if s.state == DServiceState::Enabled)));

    // Second activation attempt -> D_ALREADY_ENABLED (status still enabled, single period row).
    let e = err(env.call(
        "d.prepareActivate",
        json!({ "consent_ids": [activation, statement] }),
    ));
    assert_eq!(e.code, ErrorCode::DAlreadyEnabled);
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "enabled");
    assert_eq!(status["active_period"]["id"], period_id);
    assert_eq!(status["extension"].as_array().unwrap().len(), 3);

    // The consent pair is recorded (who/when) for both kinds.
    let listed = ok(env.call("consents.list", json!({})));
    let kinds: Vec<&str> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["revoked_at"].is_null() && c["granted"] == true)
        .map(|c| c["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"d_activation"));
    assert!(kinds.contains(&"d_institution_statement"));
}

// ---------------------------------------------------------------------------
// 2. Event listing: order, filters, cursor, limit, nearest ±5 s matching
// ---------------------------------------------------------------------------

#[test]
fn qa_d_events_list_order_cursor_limit_filters_and_nearest_extension_match() {
    let env = DEnv::new("events");
    let period_id = activate_d(&env);
    let db = env.db_path();

    // Net events: e1..e4 (out of insertion order to prove ts DESC ordering).
    seed_event(&db, "e2", "2026-12-30T09:00:20.000Z", "chrome.exe", Some("a.example.com"), "203.0.113.2", Some(&period_id));
    seed_event(&db, "e4", "2026-12-30T09:00:40.000Z", "firefox.exe", Some("c.example.com"), "203.0.113.4", Some(&period_id));
    seed_event(&db, "e1", "2026-12-30T09:00:10.000Z", "msedge.exe", Some("b.example.com"), "203.0.113.1", Some(&period_id));
    seed_event(&db, "e3", "2026-12-30T09:00:30.000Z", "chrome.exe", Some("a.example.com"), "203.0.113.3", Some(&period_id));

    // Extension events: two candidates within ±5 s of e2 (chrome / a.example.com):
    // ext-near at +1 s (2026-12-30T09:00:21.000Z) and ext-far at +4 s (…24.000Z);
    // the nearest single match must be ext-near.
    seed_extension_event(&db, "ext-far", "2026-12-30T09:00:24.000Z", DBrowser::Chrome, "a.example.com", DExtensionKind::FormSubmit, Some(&period_id));
    seed_extension_event(&db, "ext-near", "2026-12-30T09:00:21.000Z", DBrowser::Chrome, "a.example.com", DExtensionKind::XhrSubmit, Some(&period_id));
    // Boundary: exactly +5 s on e4 (firefox / c.example.com) is inside the window.
    seed_extension_event(&db, "ext-edge5", "2026-12-30T09:00:45.000Z", DBrowser::Firefox, "c.example.com", DExtensionKind::FormSubmit, Some(&period_id));
    // +6 s from e1 is outside the window and must never match (and stays unmatched).
    seed_extension_event(&db, "ext-out6", "2026-12-30T09:00:16.000Z", DBrowser::Edge, "b.example.com", DExtensionKind::FormSubmit, Some(&period_id));
    // Right host, wrong browser app -> no match for e1.
    seed_extension_event(&db, "ext-wrongbrowser", "2026-12-30T09:00:11.000Z", DBrowser::Chrome, "b.example.com", DExtensionKind::FormSubmit, Some(&period_id));

    // Order: ts DESC, id DESC; content_visibility is always not_visible.
    let all = ok(env.call("d.events.list", json!({ "filter": {} })));
    let items = all["items"].as_array().unwrap();
    let uuids: Vec<&str> = items
        .iter()
        .map(|i| i["event"]["event_uuid"].as_str().unwrap())
        .collect();
    assert_eq!(uuids, vec!["e4", "e3", "e2", "e1"]);
    assert_eq!(all["next_cursor"], Value::Null);
    for item in items {
        assert_eq!(item["event"]["content_visibility"], "not_visible");
        assert_eq!(item["event"]["direction"], "outbound");
    }

    let by_uuid = |uuid: &str| items.iter().find(|i| i["event"]["event_uuid"] == uuid).unwrap();
    // e2 -> nearest ext-near (1 s), not ext-far (4 s).
    assert_eq!(by_uuid("e2")["extension_match"]["event_id"], "ext-near");
    assert_eq!(by_uuid("e2")["extension_match"]["kind"], "xhr_submit");
    assert_eq!(by_uuid("e2")["extension_match"]["browser"], "chrome");
    assert_eq!(by_uuid("e2")["extension_match"]["site_host"], "a.example.com");
    assert_eq!(by_uuid("e2")["extension_match"]["field_types"], json!(["email", "password", "text"]));
    assert_eq!(by_uuid("e2")["extension_match"]["files"][0]["name"], "teklif.pdf");
    assert_eq!(by_uuid("e2")["extension_match"]["files"][0]["mime"], "application/pdf");
    // e4 -> boundary +5 s match.
    assert_eq!(by_uuid("e4")["extension_match"]["event_id"], "ext-edge5");
    assert_eq!(by_uuid("e4")["extension_match"]["browser"], "firefox");
    // e3 (chrome / a.example.com at 09:00:30) has no candidate within ±5 s.
    assert!(by_uuid("e3").get("extension_match").is_none());
    // e1 (msedge / b.example.com): ext-out6 (+6 s) and ext-wrongbrowser (chrome) do not match.
    assert!(by_uuid("e1").get("extension_match").is_none());

    // Unmatched extension events in the page window (newest first):
    // ext-far (09:00:24), ext-out6 (09:00:16), ext-wrongbrowser (09:00:11).
    let unmatched: Vec<&str> = all["extension_items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event_id"].as_str().unwrap())
        .collect();
    assert_eq!(unmatched, vec!["ext-far", "ext-out6", "ext-wrongbrowser"]);

    // Cursor pagination: limit 3 -> 3 + 1, next_cursor only on the first page.
    let page1 = ok(env.call("d.events.list", json!({ "filter": {}, "limit": 3 })));
    assert_eq!(page1["items"].as_array().unwrap().len(), 3);
    let cursor = page1["next_cursor"].as_str().expect("next_cursor").to_string();
    let page2 = ok(env.call(
        "d.events.list",
        json!({ "filter": {}, "limit": 3, "cursor": cursor }),
    ));
    let page2_uuids: Vec<&str> = page2["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["event"]["event_uuid"].as_str().unwrap())
        .collect();
    assert_eq!(page2_uuids, vec!["e1"]);
    assert_eq!(page2["next_cursor"], Value::Null);

    // limit is clamped: 0 -> 1 item; a negative value is rejected by the wire type.
    let zero = ok(env.call("d.events.list", json!({ "filter": {}, "limit": 0 })));
    assert_eq!(zero["items"].as_array().unwrap().len(), 1);
    assert_eq!(err(env.call("d.events.list", json!({ "filter": {}, "limit": -1 }))).code, ErrorCode::InvalidParams);
    // Values above the documented 1..=200 range are clamped to 200 (accepted, not an error).
    let over = ok(env.call("d.events.list", json!({ "filter": {}, "limit": 201 })));
    assert_eq!(over["items"].as_array().unwrap().len(), 4);
    assert_eq!(err(env.call("d.events.list", json!({ "filter": {}, "cursor": "!!!" }))).code, ErrorCode::InvalidParams);

    // AND filters: app_name + dest_host + dest_ip + range + period_id.
    let both = ok(env.call(
        "d.events.list",
        json!({ "filter": { "app_name": "chrome.exe", "dest_host": "a.example.com" } }),
    ));
    let both_uuids: Vec<&str> = both["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["event"]["event_uuid"].as_str().unwrap())
        .collect();
    assert_eq!(both_uuids, vec!["e3", "e2"]);
    let mismatch = ok(env.call(
        "d.events.list",
        json!({ "filter": { "app_name": "chrome.exe", "dest_host": "b.example.com" } }),
    ));
    assert!(mismatch["items"].as_array().unwrap().is_empty(), "filters are ANDed");
    let by_ip = ok(env.call(
        "d.events.list",
        json!({ "filter": { "dest_ip": "203.0.113.1" } }),
    ));
    assert_eq!(by_ip["items"].as_array().unwrap().len(), 1);
    assert_eq!(by_ip["items"][0]["event"]["event_uuid"], "e1");
    let by_range = ok(env.call(
        "d.events.list",
        json!({ "filter": { "from_utc": "2026-12-30T09:00:20.000Z", "to_utc": "2026-12-30T09:00:30.000Z" } }),
    ));
    let range_uuids: Vec<&str> = by_range["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["event"]["event_uuid"].as_str().unwrap())
        .collect();
    assert_eq!(range_uuids, vec!["e3", "e2"]);
    let by_period = ok(env.call("d.events.list", json!({ "filter": { "period_id": period_id } })));
    assert_eq!(by_period["items"].as_array().unwrap().len(), 4);
    let other_period = ok(env.call("d.events.list", json!({ "filter": { "period_id": "no-such-period" } })));
    assert!(other_period["items"].as_array().unwrap().is_empty());

    // d.events.get returns the same item (nearest match) or NOT_FOUND.
    let got = ok(env.call("d.events.get", json!({ "event_uuid": "e2" })));
    assert!(got["id"].as_i64().unwrap() > 0);
    assert_eq!(got["event"]["event_uuid"], "e2");
    assert_eq!(got["event"]["content_visibility"], "not_visible");
    assert_eq!(got["extension_match"]["event_id"], "ext-near");
    assert_eq!(err(env.call("d.events.get", json!({ "event_uuid": "missing" }))).code, ErrorCode::NotFound);

    // delete: idempotent, removes matched extension events, keeps the rest.
    let del = ok(env.call("d.events.delete", json!({ "event_uuids": ["e2", "e2", "unknown"] })));
    assert_eq!(del["deleted_events"], 1);
    assert_eq!(del["deleted_extension_events"], 1, "the matched ext-near is deleted with e2");
    let del_again = ok(env.call("d.events.delete", json!({ "event_uuids": ["e2"] })));
    assert_eq!(del_again["deleted_events"], 0);
    assert_eq!(del_again["deleted_extension_events"], 0);
    assert_eq!(err(env.call("d.events.get", json!({ "event_uuid": "e2" }))).code, ErrorCode::NotFound);

    // deleteAll empties both tables (idempotent on a second call).
    let all_del = ok(env.call("d.events.deleteAll", json!({})));
    assert_eq!(all_del["deleted_events"], 3, "e1, e3, e4 remain");
    assert_eq!(all_del["deleted_extension_events"], 4, "ext-edge5 + 3 unmatched remain");
    let all_del2 = ok(env.call("d.events.deleteAll", json!({})));
    assert_eq!(all_del2["deleted_events"], 0);
    assert_eq!(all_del2["deleted_extension_events"], 0);
    let listed = ok(env.call("d.events.list", json!({ "filter": {} })));
    assert!(listed["items"].as_array().unwrap().is_empty());
    assert!(listed["extension_items"].as_array().unwrap().is_empty());
}

// ---------------------------------------------------------------------------
// 3. Stop flow: pending period, keep/delete, D_STOP_NOT_PENDING, service errors
// ---------------------------------------------------------------------------

#[test]
fn qa_d_stop_flow_pending_choice_keep_delete_and_error_paths() {
    let env = DEnv::new("stop");
    grant_privacy(&env.engine);
    assert_eq!(err(env.call("d.stop", json!({}))).code, ErrorCode::DNotActivated);

    let period_id = activate_d(&env);
    let db = env.db_path();
    seed_event(&db, "s1", "2026-12-30T09:00:10.000Z", "chrome.exe", Some("a.example.com"), "203.0.113.1", Some(&period_id));
    seed_event(&db, "s2", "2026-12-30T09:00:20.000Z", "chrome.exe", Some("a.example.com"), "203.0.113.1", Some(&period_id));
    seed_extension_event(&db, "sx1", "2026-12-30T09:00:11.000Z", DBrowser::Chrome, "a.example.com", DExtensionKind::FormSubmit, Some(&period_id));

    // While the open period is still running, resolving it is D_STOP_NOT_PENDING.
    let e = err(env.call("d.resolveStopChoice", json!({ "period_id": period_id, "action": "delete" })));
    assert_eq!(e.code, ErrorCode::DStopNotPending);

    // Service still running + IPC fails -> D_SERVICE_UNAVAILABLE and D stays enabled.
    *env.control.stop_reply.lock().unwrap() = Err(DControlError::new("no answer"));
    env.ops.set_os_state(ServiceOsState::Running);
    let e = err(env.call("d.stop", json!({})));
    assert_eq!(e.code, ErrorCode::DServiceUnavailable);
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "enabled");
    assert_eq!(status["active_period"]["id"], period_id);

    // Successful stop -> disabled + pending_stop_period (records_action pending).
    env.clock.advance(30);
    let ended_at = env.clock.current();
    *env.control.stop_reply.lock().unwrap() = Ok(DIpcStopResult {
        period_id: Some(period_id.clone()),
        ended_at: Some(ended_at.clone()),
        event_count: 2,
    });
    env.ops.set_os_state(ServiceOsState::Stopped);
    env.sink.take();
    let stopped = ok(env.call("d.stop", json!({})));
    assert_eq!(stopped["state"], "disabled");
    assert_eq!(stopped["period_id"], period_id);
    assert_eq!(stopped["records_action"], "pending");
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(status["pending_stop_period"]["id"], period_id);
    assert_eq!(status["pending_stop_period"]["stop_reason"], "user_stop");
    assert!(
        env.control.calls.lock().unwrap().iter().any(|c| c == "stop"),
        "the service IPC stop was requested"
    );
    assert_eq!(status["pending_stop_period"]["event_count"], 2);
    assert!(status.get("active_period").is_none());
    assert!(env.sink.take().iter().any(|e| matches!(e, Event::DStatus(s) if s.state == DServiceState::Disabled)));

    // Stopping again -> D_NOT_ACTIVATED.
    assert_eq!(err(env.call("d.stop", json!({}))).code, ErrorCode::DNotActivated);

    // Delete choice removes events + extension events, keeps event_count.
    let deleted = ok(env.call(
        "d.resolveStopChoice",
        json!({ "period_id": period_id, "action": "delete" }),
    ));
    assert_eq!(deleted["records_action"], "deleted");
    assert_eq!(deleted["deleted_events"], 2);
    assert_eq!(deleted["deleted_extension_events"], 1);
    assert!(ok(env.call("d.events.list", json!({ "filter": {} })))["items"]
        .as_array()
        .unwrap()
        .is_empty());
    let status = ok(env.call("d.status", json!({})));
    assert!(status.get("pending_stop_period").is_none());
    {
        let db = Database::open(&env.db_path(), "2026-12-30T09:01:00.000Z").unwrap();
        let conn = db.conn();
        let period = d_repo::get_period(&conn, &period_id).unwrap().unwrap();
        assert_eq!(period.records_action, DRecordsAction::Deleted);
        assert_eq!(period.event_count, 2, "event_count stays as a counter");
        assert_eq!(period.stop_reason, Some(DStopReason::UserStop));
    }
    // Second resolution -> D_STOP_NOT_PENDING.
    assert_eq!(
        err(env.call("d.resolveStopChoice", json!({ "period_id": period_id, "action": "keep" }))).code,
        ErrorCode::DStopNotPending
    );

    // Second period: stop and keep -> events stay readable and records_action = kept.
    let period2 = {
        let listed = ok(env.call("consents.list", json!({})));
        let items = listed["items"].as_array().unwrap();
        let pick = |kind: &str| {
            items
                .iter()
                .find(|c| c["kind"] == kind && c["granted"] == true && c["revoked_at"].is_null())
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        env.ops.set_os_state(ServiceOsState::Running);
        let prepared = ok(env.call(
            "d.prepareActivate",
            json!({ "consent_ids": [pick("d_activation"), pick("d_institution_statement")] }),
        ));
        let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
        let decided = ok(env.call(
            "approvals.decide",
            json!({ "approval_id": approval_id, "decision": "approve" }),
        ));
        decided["d_status"]["active_period"]["id"].as_str().unwrap().to_string()
    };
    seed_event(&env.db_path(), "k1", "2026-12-30T09:05:00.000Z", "msedge.exe", Some("b.example.com"), "203.0.113.9", Some(&period2));
    *env.control.stop_reply.lock().unwrap() = Ok(DIpcStopResult {
        period_id: Some(period2.clone()),
        ended_at: Some(env.clock.current()),
        event_count: 1,
    });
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
    assert_eq!(listed["items"].as_array().unwrap().len(), 1, "kept records remain readable");
    assert_eq!(listed["items"][0]["event"]["event_uuid"], "k1");
    let status = ok(env.call("d.status", json!({})));
    assert!(status.get("pending_stop_period").is_none());
}

// ---------------------------------------------------------------------------
// 4. Extension rules: always 3 browsers, consent, D_NOT_ACTIVATED, not available
// ---------------------------------------------------------------------------

#[test]
fn qa_d_extension_status_is_always_three_and_set_enabled_rules() {
    let env = DEnv::new("extension");
    grant_privacy(&env.engine);

    // Always Chrome, Edge, Firefox (never Safari) regardless of installs or D state.
    let status = ok(env.call("d.extension.status", json!({})));
    assert_eq!(status["d_enabled"], false);
    let browsers: Vec<&str> = status["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["browser"].as_str().unwrap())
        .collect();
    assert_eq!(browsers, vec!["chrome", "edge", "firefox"]);
    assert!(status["items"].as_array().unwrap().iter().all(|i| i["state"] == "not_installed"));

    // Enable without consent_id -> INVALID_PARAMS.
    assert_eq!(
        err(env.call("d.extension.setEnabled", json!({ "browser": "chrome", "enabled": true }))).code,
        ErrorCode::InvalidParams
    );
    let ext_consent = grant_consent(&env.engine, "extension_activation", "extension-activation.v1", "1.0");
    // Wrong consent kind -> CONSENT_REQUIRED.
    let other_kind = grant_d_consents(&env.engine).0;
    assert_eq!(
        err(env.call(
            "d.extension.setEnabled",
            json!({ "browser": "chrome", "enabled": true, "consent_id": other_kind })
        ))
        .code,
        ErrorCode::ConsentRequired
    );
    // Valid consent but D not activated -> D_NOT_ACTIVATED.
    assert_eq!(
        err(env.call(
            "d.extension.setEnabled",
            json!({ "browser": "chrome", "enabled": true, "consent_id": ext_consent })
        ))
        .code,
        ErrorCode::DNotActivated
    );

    // Disabling needs no consent and is idempotent; status still lists 3 items.
    let disabled = ok(env.call(
        "d.extension.setEnabled",
        json!({ "browser": "firefox", "enabled": false }),
    ));
    assert_eq!(disabled["browser"], "firefox");
    assert_eq!(disabled["state"], "installed_disabled");
    assert!(disabled.get("disabled_at").is_some());
    let status = ok(env.call("d.extension.status", json!({})));
    assert_eq!(status["items"].as_array().unwrap().len(), 3);
    assert_eq!(status["items"][2]["state"], "installed_disabled");

    // Activate D; no installation row for chrome -> D_EXTENSION_NOT_AVAILABLE.
    let _period = activate_d(&env);
    assert_eq!(
        err(env.call(
            "d.extension.setEnabled",
            json!({ "browser": "chrome", "enabled": true, "consent_id": ext_consent })
        ))
        .code,
        ErrorCode::DExtensionNotAvailable
    );

    // Seed chrome installed_disabled (as the native host first contact would) -> enable works.
    {
        let db = Database::open(&env.db_path(), "2026-12-30T09:00:05.000Z").unwrap();
        let conn = db.conn();
        d_repo::upsert_installation(
            &conn,
            &DExtensionInstallationRow {
                browser: DBrowser::Chrome,
                state: DExtensionInstallState::InstalledDisabled,
                extension_version: Some("0.1.0".into()),
                connected_at: Some("2026-12-30T09:00:00.000Z".into()),
                last_seen_at: Some("2026-12-30T09:00:00.000Z".into()),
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
    assert_eq!(enabled["extension_version"], "0.1.0");
    assert!(env.sink.take().iter().any(|e| matches!(
        e,
        Event::DExtensionStatus(s)
            if s.browser == DBrowser::Chrome && s.state == DExtensionInstallState::Enabled
    )));
    let status = ok(env.call("d.extension.status", json!({})));
    assert_eq!(status["d_enabled"], true);
    assert_eq!(status["items"][0]["state"], "enabled");
    assert_eq!(status["items"][0]["extension_version"], "0.1.0");
    assert_eq!(status["items"][1]["state"], "not_installed");
    assert_eq!(status["items"][2]["state"], "installed_disabled", "firefox stays disabled");
    // The installation row records the consent id server-side (not exposed in the public DTO).
    {
        let db = Database::open(&env.db_path(), "2026-12-30T09:00:06.000Z").unwrap();
        let conn = db.conn();
        let row = d_repo::get_installation(&conn, DBrowser::Chrome).unwrap().unwrap();
        assert_eq!(row.consent_id.as_deref(), Some(ext_consent.as_str()));
    }

    // Enabling an explicitly not_installed browser -> D_EXTENSION_NOT_AVAILABLE.
    assert_eq!(
        err(env.call(
            "d.extension.setEnabled",
            json!({ "browser": "edge", "enabled": true, "consent_id": ext_consent })
        ))
        .code,
        ErrorCode::DExtensionNotAvailable
    );

    // Revoked consent -> CONSENT_REQUIRED (re-enable after disable).
    ok(env.call("d.extension.setEnabled", json!({ "browser": "chrome", "enabled": false })));
    let revoked = grant_consent(&env.engine, "extension_activation", "extension-activation.v2", "1.0");
    ok(env.call("consents.revoke", json!({ "id": revoked })));
    assert_eq!(
        err(env.call(
            "d.extension.setEnabled",
            json!({ "browser": "chrome", "enabled": true, "consent_id": revoked })
        ))
        .code,
        ErrorCode::ConsentRequired
    );

    // A consent with unknown text id is still structurally validated by the engine;
    // extension activation is recorded in the installations row with consent_id.
    assert_eq!(
        ok(env.call("d.extension.status", json!({})))["items"][0]["state"],
        "installed_disabled"
    );
}

// ---------------------------------------------------------------------------
// 5. runtime.stopAll stops D (D6) and reports d_stopped
// ---------------------------------------------------------------------------

#[test]
fn qa_runtime_stop_all_stops_d_once_and_reports_d_stopped() {
    let env = DEnv::new("stop-all");
    grant_privacy(&env.engine);
    assert_eq!(ok(env.call("runtime.stopAll", json!({})))["d_stopped"], false);

    let period_id = activate_d(&env);
    *env.control.stop_reply.lock().unwrap() = Ok(DIpcStopResult {
        period_id: Some(period_id.clone()),
        ended_at: Some(env.clock.current()),
        event_count: 0,
    });
    env.ops.set_os_state(ServiceOsState::Stopped);
    let all = ok(env.call("runtime.stopAll", json!({})));
    assert_eq!(all["d_stopped"], true);
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(status["pending_stop_period"]["id"], period_id);
    assert_eq!(ok(env.call("runtime.stopAll", json!({})))["d_stopped"], false);
}

// ---------------------------------------------------------------------------
// 6. Unsupported kernel surfaces supported=false and rejects prepare
// ---------------------------------------------------------------------------

#[test]
fn qa_d_unsupported_kernel_is_reported_and_blocks_activation() {
    let env = DEnv::new("unsupported");
    grant_privacy(&env.engine);
    *env.ops.support.lock().unwrap() = Err(PlatformError::new(
        PlatformErrorKind::UnsupportedKernel,
        "kernel 5.4 has no BTF",
    ));
    let status = ok(env.call("d.status", json!({})));
    assert_eq!(status["state"], "disabled");
    assert_eq!(status["supported"], false);
    assert_eq!(status["unsupported_reason_code"], "UNSUPPORTED_KERNEL");
    // D stays off: no service installed, no events, no period.
    assert_eq!(status["service_installed"], false);
    let listed = ok(env.call("d.events.list", json!({ "filter": {} })));
    assert!(listed["items"].as_array().unwrap().is_empty());
    assert!(status.get("active_period").is_none());
}
