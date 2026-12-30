//! Module D IPC push subscription tests (architecture §13.2/§13.4):
//! `evt.d.events` / `evt.d.status` mapping, section-independent DB resolution
//! (SELECT only - no `INSERT INTO d_events`), the 200-event cap with `dropped`,
//! bounded reconnect, stop on `d.stop`, no connection while D is disabled, and
//! a real Windows named-pipe test against the S1 `d_agent` IPC server.

use chrono::Utc;
use duyarga_contract::d_event::*;
use duyarga_contract::d_ipc::*;
use duyarga_contract::event::{Event, EventSink};
use duyarga_contract::Response;
use duyarga_core::d_cmd::{DClock, DControl, DControlError};
use duyarga_core::d_push::{
    DIpcPush, DPushConnection, DPushSource, MAX_EVENTS_PER_EVENT_BATCH, MAX_SUBSCRIBE_ATTEMPTS,
};
use duyarga_core::{
    ActiveRuntime, AiRuntime, DRuntime, Engine, EngineConfig, ForgeRuntime, PackageRuntime,
    TestRuntime,
};
use duyarga_d_client::install::{
    DPlatformOps, PlatformError, ServiceOsState, StepCallback,
};
use duyarga_knowledge::devtools::MemoryFetcher;
use duyarga_knowledge::feeds::RULE_PACK_CHANNEL_BASE_URL;
use duyarga_store::repos::d as d_repo;
use duyarga_store::rows::{DEventRow, NewDEventRow};
use duyarga_store::Database;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const NOW: &str = "2026-12-29T12:00:00.000Z";
const WAIT: Duration = Duration::from_secs(5);

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-d-push-{}-{name}-{n}",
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

// ---------------------------------------------------------------------------
// Sink, clock, control, platform ops fakes
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RecordingSink {
    events: Mutex<Vec<Event>>,
}

impl EventSink for RecordingSink {
    fn emit(&self, event: &Event) {
        self.events.lock().unwrap().push(event.clone());
    }
}

impl RecordingSink {
    fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    fn wait_for(&self, what: &str, pred: impl Fn(&Event) -> bool, timeout: Duration) -> Event {
        let deadline = Instant::now() + timeout;
        loop {
            {
                let mut events = self.events.lock().unwrap();
                if let Some(pos) = events.iter().position(|event| pred(event)) {
                    return events.remove(pos);
                }
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}; seen: {:?}",
                self.events.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

struct FakeClock;

impl DClock for FakeClock {
    fn now_utc(&self) -> String {
        NOW.to_string()
    }
}

struct ControlState {
    calls: Mutex<Vec<String>>,
    stop_reply: Mutex<Option<Result<DIpcStopResult, DControlError>>>,
    /// When set, `stop()` flips this flag: the real service stops the IPC
    /// server as part of its stop flow, so the real-pipe test links them.
    server_stop: Mutex<Option<Arc<AtomicBool>>>,
}

impl ControlState {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            stop_reply: Mutex::new(None),
            server_stop: Mutex::new(None),
        }
    }

    fn set_server_stop(&self, flag: Arc<AtomicBool>) {
        *self.server_stop.lock().unwrap() = Some(flag);
    }
}

struct FakeControl(Arc<ControlState>);

impl DControl for FakeControl {
    fn service_status(&self) -> Result<DIpcStatusResult, DControlError> {
        self.0.calls.lock().unwrap().push("status".into());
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
        self.0.calls.lock().unwrap().push("start_period".into());
        Ok(DIpcStartPeriodResult {
            period_id: period_id.to_string(),
        })
    }

    fn stop(&self) -> Result<DIpcStopResult, DControlError> {
        self.0.calls.lock().unwrap().push("stop".into());
        if let Some(flag) = self.0.server_stop.lock().unwrap().as_ref() {
            flag.store(true, Ordering::SeqCst);
        }
        if let Some(reply) = self.0.stop_reply.lock().unwrap().clone() {
            return reply;
        }
        Ok(DIpcStopResult {
            period_id: None,
            ended_at: Some(NOW.to_string()),
            event_count: 0,
        })
    }

    fn set_config(&self, _days: u32, _max: u32) -> Result<(), DControlError> {
        self.0.calls.lock().unwrap().push("set_config".into());
        Ok(())
    }
}

struct FakeOps;

impl DPlatformOps for FakeOps {
    fn probe_support(&self) -> Result<(), PlatformError> {
        Ok(())
    }

    fn install(&self, _data_dir: &Path, on_step: StepCallback<'_>) -> Result<(), PlatformError> {
        on_step(DInstallStep::Elevation, DInstallStepStatus::Ok, None);
        on_step(DInstallStep::Register, DInstallStepStatus::Ok, None);
        on_step(DInstallStep::Start, DInstallStepStatus::Ok, None);
        on_step(DInstallStep::Verify, DInstallStepStatus::Ok, None);
        Ok(())
    }

    fn uninstall(&self) -> Result<(), PlatformError> {
        Ok(())
    }

    fn os_state(&self) -> ServiceOsState {
        ServiceOsState::Running
    }
}

// ---------------------------------------------------------------------------
// Scripted fake push source
// ---------------------------------------------------------------------------

struct ConnState {
    queue: Mutex<VecDeque<Result<DIpcPush, ()>>>,
    cond: Condvar,
    peer_closed: AtomicBool,
    stop: Arc<AtomicBool>,
}

struct FakePushState {
    connect_calls: AtomicU32,
    closed_connections: AtomicU32,
    /// Scripted connect outcomes (true = open, false = fail); once empty the
    /// `default_fail` flag decides.
    plans: Mutex<VecDeque<bool>>,
    default_fail: AtomicBool,
    open: Mutex<Vec<Arc<ConnState>>>,
}

/// Scripted push source: connections deliver frames sent by the test through
/// `send`, can be ended (`end_connections`) or failed (`fail_connections`),
/// and connect attempts follow `plans` (then `default_fail`).
struct FakeSource {
    state: Arc<FakePushState>,
}

struct FakeConnection {
    state: Arc<ConnState>,
    parent: Arc<FakePushState>,
}

impl Drop for FakeConnection {
    fn drop(&mut self) {
        self.parent.closed_connections.fetch_add(1, Ordering::SeqCst);
        let mut open = self.parent.open.lock().unwrap();
        open.retain(|existing| !Arc::ptr_eq(existing, &self.state));
    }
}

impl DPushConnection for FakeConnection {
    fn next_push(&mut self) -> Result<Option<DIpcPush>, DControlError> {
        let mut queue = self.state.queue.lock().unwrap();
        loop {
            if self.state.stop.load(Ordering::SeqCst) {
                return Ok(None);
            }
            if let Some(item) = queue.pop_front() {
                return match item {
                    Ok(message) => Ok(Some(message)),
                    Err(()) => Err(DControlError::new("simulated push connection failure")),
                };
            }
            if self.state.peer_closed.load(Ordering::SeqCst) {
                return Ok(None);
            }
            let (guard, _) = self
                .state
                .cond
                .wait_timeout(queue, Duration::from_millis(10))
                .unwrap_or_else(|e| e.into_inner());
            queue = guard;
        }
    }
}

impl FakeSource {
    fn new() -> Arc<Self> {
        Self::with_plans(Vec::new(), false)
    }

    fn always_failing() -> Arc<Self> {
        Self::with_plans(Vec::new(), true)
    }

    fn with_plans(plans: Vec<bool>, default_fail: bool) -> Arc<Self> {
        Arc::new(Self {
            state: Arc::new(FakePushState {
                connect_calls: AtomicU32::new(0),
                closed_connections: AtomicU32::new(0),
                plans: Mutex::new(plans.into()),
                default_fail: AtomicBool::new(default_fail),
                open: Mutex::new(Vec::new()),
            }),
        })
    }

    fn connect_calls(&self) -> u32 {
        self.state.connect_calls.load(Ordering::SeqCst)
    }

    fn closed_connections(&self) -> u32 {
        self.state.closed_connections.load(Ordering::SeqCst)
    }

    fn open_connections(&self) -> usize {
        self.state.open.lock().unwrap().len()
    }

    fn wait_for_open(&self, count: usize, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            if self.open_connections() >= count {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {count} open subscription(s); open={} connect_calls={}",
                self.open_connections(),
                self.connect_calls()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Delivers one frame to every open fake connection. Returns false when no
    /// connection is open.
    fn send(&self, message: DIpcPush) -> bool {
        let open = self.state.open.lock().unwrap().clone();
        if open.is_empty() {
            return false;
        }
        for conn in &open {
            conn.queue.lock().unwrap().push_back(Ok(message.clone()));
            conn.cond.notify_all();
        }
        true
    }

    /// Simulates the service closing the connection (EOF on the next read).
    fn end_connections(&self) {
        let open = self.state.open.lock().unwrap().clone();
        for conn in &open {
            conn.peer_closed.store(true, Ordering::SeqCst);
            conn.cond.notify_all();
        }
    }

    /// Simulates an I/O/protocol error on the open connection.
    fn fail_connections(&self) {
        let open = self.state.open.lock().unwrap().clone();
        for conn in &open {
            conn.queue.lock().unwrap().push_back(Err(()));
            conn.cond.notify_all();
        }
    }
}

impl DPushSource for FakeSource {
    fn connect(&self, stop: &Arc<AtomicBool>) -> Result<Box<dyn DPushConnection>, DControlError> {
        self.state.connect_calls.fetch_add(1, Ordering::SeqCst);
        let planned = self.state.plans.lock().unwrap().pop_front();
        let open = match planned {
            Some(value) => value,
            None => !self.state.default_fail.load(Ordering::SeqCst),
        };
        if !open {
            return Err(DControlError::new("simulated connect failure"));
        }
        let conn = Arc::new(ConnState {
            queue: Mutex::new(VecDeque::new()),
            cond: Condvar::new(),
            peer_closed: AtomicBool::new(false),
            stop: stop.clone(),
        });
        self.state.open.lock().unwrap().push(conn.clone());
        Ok(Box::new(FakeConnection {
            state: conn,
            parent: self.state.clone(),
        }))
    }
}

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

fn open_engine_with_push(
    data_dir: &Path,
    sink: Arc<RecordingSink>,
    control: Arc<ControlState>,
    push: Arc<dyn DPushSource>,
) -> Arc<Engine> {
    let d_runtime = Arc::new(DRuntime {
        control: Arc::new(FakeControl(control)),
        ops: Box::new(FakeOps),
        clock: Arc::new(FakeClock),
        push,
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

struct Env {
    _dir: PathBuf,
    data_dir: PathBuf,
    engine: Arc<Engine>,
    sink: Arc<RecordingSink>,
    source: Arc<FakeSource>,
}

impl Env {
    fn with_source(name: &str, source: Arc<FakeSource>) -> Self {
        let dir = temp_dir(name);
        let data_dir = dir.join("data");
        let sink = Arc::new(RecordingSink::default());
        let control = Arc::new(ControlState::new());
        let engine = open_engine_with_push(&data_dir, sink.clone(), control, source.clone());
        Self {
            _dir: dir,
            data_dir,
            engine,
            sink,
            source,
        }
    }

    fn new(name: &str) -> Self {
        Self::with_source(name, FakeSource::new())
    }

    fn db_path(&self) -> PathBuf {
        self.data_dir.join("duyarga.db")
    }

    fn call(&self, method: &str, params: Value) -> Response {
        self.engine.call(method, params)
    }

    fn activate(&self) -> String {
        let privacy = ok(self.call(
            "consents.grant",
            json!({
                "kind": "privacy_onboarding",
                "text_id": "privacy.v1",
                "text_version": "1.0",
                "text_sha256": "a".repeat(64),
                "subject_label": "yerel kullanıcı"
            }),
        ));
        assert!(privacy["id"].is_string());
        let activation = ok(self.call(
            "consents.grant",
            json!({
                "kind": "d_activation",
                "text_id": "d_disclosure.v1",
                "text_version": "1.0",
                "text_sha256": "a".repeat(64),
                "subject_label": "yerel kullanıcı"
            }),
        ))["id"]
            .as_str()
            .unwrap()
            .to_string();
        let statement = ok(self.call(
            "consents.grant",
            json!({
                "kind": "d_institution_statement",
                "text_id": "d_institution.v1",
                "text_version": "1.0",
                "text_sha256": "a".repeat(64),
                "subject_label": "yerel kullanıcı"
            }),
        ))["id"]
            .as_str()
            .unwrap()
            .to_string();
        let prepared = ok(self.call(
            "d.prepareActivate",
            json!({ "consent_ids": [activation, statement] }),
        ));
        let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
        ok(self.call(
            "approvals.decide",
            json!({ "approval_id": approval_id, "decision": "approve" }),
        ));
        let status = ok(self.call("d.status", json!({})));
        status["active_period"]["id"]
            .as_str()
            .expect("active period id")
            .to_string()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        self.source.end_connections();
    }
}

fn seed_event_row(db_path: &Path, uuid: &str, ts: &str, host: &str, period_id: Option<&str>) -> DEventRow {
    let db = Database::open(db_path, NOW).unwrap();
    let conn = db.conn();
    d_repo::insert_event(
        &conn,
        &NewDEventRow {
            event_uuid: uuid,
            period_id,
            ts_utc: ts,
            app_name: "chrome.exe",
            app_path: Some("C:/Apps/chrome.exe"),
            app_signer: None,
            app_bundle_id: None,
            pid: Some(1234),
            dest_host: Some(host),
            dest_host_source: DHostSource::Dns,
            dest_sni: None,
            dest_ip: Some("203.0.113.10"),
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
    d_repo::get_event_by_uuid(&conn, uuid).unwrap().unwrap()
}

fn seed_extension_event(db_path: &Path, id: &str, ts: &str, browser: DBrowser, host: &str, period_id: Option<&str>) {
    let db = Database::open(db_path, NOW).unwrap();
    let conn = db.conn();
    d_repo::insert_extension_event(
        &conn,
        &duyarga_store::rows::NewDExtensionEventRow {
            id,
            period_id,
            ts_utc: ts,
            browser,
            extension_version: "1.0.0",
            site_host: host,
            kind: DExtensionKind::FormSubmit,
            field_types_json: r#"["email"]"#,
            files_json: None,
        },
    )
    .unwrap();
}

fn pushed_event(uuid: &str, ts: &str, host: &str, bytes_out: u64) -> DEvent {
    DEvent {
        event_uuid: uuid.to_string(),
        ts_utc: ts.to_string(),
        app: DApp {
            name: "chrome.exe".to_string(),
            path: Some("C:/Apps/chrome.exe".to_string()),
            signer: None,
            bundle_id: None,
        },
        pid: Some(1234),
        dest: DDest {
            host: Some(host.to_string()),
            host_source: DHostSource::Dns,
            sni: None,
            ip: Some("203.0.113.10".to_string()),
            port: Some(443),
            protocol: DProtocol::Tcp,
        },
        direction: DDirection::Outbound,
        bytes_out,
        bytes_quality: DBytesQuality::Approximate,
        capture_backend: DCaptureBackend::WinEtwKernelNetwork,
        content_visibility: DContentVisibility::NotVisible,
        agent_version: "0.1.0".to_string(),
    }
}

fn events_push(period_id: &str, events: Vec<DEvent>, lost_events: u32) -> DIpcPush {
    DIpcPush::Events(DIpcEvents {
        v: 1,
        kind: DMsgEvents::Tag,
        period_id: period_id.to_string(),
        events,
        lost_events,
    })
}

fn status_push(state: DServiceState, lost_events: u32, last_event_at: Option<&str>) -> DIpcPush {
    DIpcPush::Status(DIpcStatusPush {
        v: 1,
        kind: DMsgStatus::Tag,
        state,
        lost_events,
        last_event_at: last_event_at.map(str::to_string),
    })
}

fn devent_events_of(event: &Event) -> Option<&duyarga_contract::event::DEventsEvent> {
    match event {
        Event::DEvents(payload) => Some(payload),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// 1. Mapping, dropped, no writes
// ---------------------------------------------------------------------------

#[test]
fn events_push_maps_persisted_rows_and_counts_unpersisted_events_as_dropped() {
    let env = Env::new("map");
    let period_id = env.activate();
    env.source.wait_for_open(1, WAIT);
    assert!(env.engine.is_d_push_active(), "push loop runs while D is enabled");

    // Persisted rows (as the service writer would have stored them) + one
    // extension event matching e2.
    let row1 = seed_event_row(&env.db_path(), "e1", "2026-12-29T12:00:01.000Z", "a.example.com", Some(&period_id));
    let row2 = seed_event_row(&env.db_path(), "e2", "2026-12-29T12:00:10.000Z", "b.example.com", Some(&period_id));
    seed_extension_event(&env.db_path(), "ext-1", "2026-12-29T12:00:11.000Z", DBrowser::Chrome, "b.example.com", Some(&period_id));

    let sent = env.source.send(events_push(
        &period_id,
        vec![
            pushed_event("e1", "2026-12-29T12:00:01.000Z", "a.example.com", 2048),
            pushed_event("ghost", "2026-12-29T12:00:05.000Z", "ghost.example.com", 10),
            pushed_event("e2", "2026-12-29T12:00:10.000Z", "b.example.com", 2048),
        ],
        3,
    ));
    assert!(sent);

    let event = env.sink.wait_for("evt.d.events", |e| devent_events_of(e).is_some(), WAIT);
    let payload = devent_events_of(&event).expect("DEvents");
    assert_eq!(payload.dropped, 1, "the unpersisted event is skipped and counted");
    assert_eq!(payload.events.len(), 2);
    assert_eq!(payload.events[0].id, row1.id, "id comes from d_events");
    assert_eq!(payload.events[0].period_id.as_deref(), Some(period_id.as_str()));
    assert_eq!(payload.events[0].event.event_uuid, "e1");
    assert_eq!(payload.events[0].event.bytes_out, 2048);
    assert_eq!(payload.events[0].event.content_visibility, DContentVisibility::NotVisible);
    assert!(payload.events[0].extension_match.is_none());
    assert_eq!(payload.events[1].id, row2.id);
    assert_eq!(payload.events[1].period_id.as_deref(), Some(period_id.as_str()));
    assert_eq!(payload.events[1].event.event_uuid, "e2");
    let ext = payload.events[1].extension_match.as_ref().expect("read-time extension match");
    assert_eq!(ext.site_host, "b.example.com");
    assert_eq!(ext.browser, DBrowser::Chrome);

    // The core never fabricated a row for the unknown uuid (SELECT only).
    let db = Database::open(&env.db_path(), NOW).unwrap();
    let conn = db.conn();
    assert!(d_repo::get_event_by_uuid(&conn, "ghost").unwrap().is_none());
    let all = d_repo::list_events(&conn, &Default::default(), 200, None).unwrap().0;
    assert_eq!(all.len(), 2, "no rows inserted by the push path");

    // A push whose events are all unknown still reports them in `dropped`
    // with an empty `events` list.
    assert!(env.source.send(events_push(
        &period_id,
        vec![pushed_event("deleted-later", "2026-12-29T12:00:20.000Z", "x.example.com", 1)],
        0,
    )));
    let event = env.sink.wait_for("evt.d.events (all dropped)", |e| devent_events_of(e).is_some(), WAIT);
    let payload = devent_events_of(&event).expect("DEvents");
    assert!(payload.events.is_empty());
    assert_eq!(payload.dropped, 1);
}

#[test]
fn events_push_caps_at_two_hundred_keeps_the_newest_and_reports_the_excess_as_dropped() {
    let env = Env::new("cap");
    let period_id = env.activate();
    env.source.wait_for_open(1, WAIT);

    const TOTAL: usize = 205;
    let db = Database::open(&env.db_path(), NOW).unwrap();
    {
        let conn = db.conn();
        for i in 0..TOTAL {
            let uuid = format!("bulk-{i:03}");
            let ts = format!("2026-12-29T12:{:02}:{:02}.000Z", i / 60, i % 60);
            d_repo::insert_event(
                &conn,
                &NewDEventRow {
                    event_uuid: &uuid,
                    period_id: Some(&period_id),
                    ts_utc: &ts,
                    app_name: "chrome.exe",
                    app_path: None,
                    app_signer: None,
                    app_bundle_id: None,
                    pid: None,
                    dest_host: Some("bulk.example.com"),
                    dest_host_source: DHostSource::Dns,
                    dest_sni: None,
                    dest_ip: Some("203.0.113.20"),
                    dest_port: Some(443),
                    protocol: DProtocol::Tcp,
                    bytes_out: 1,
                    bytes_quality: DBytesQuality::Exact,
                    capture_backend: DCaptureBackend::WinEtwKernelNetwork,
                    agent_version: "0.1.0",
                    created_at: &ts,
                },
            )
            .unwrap();
        }
    }
    let pushed: Vec<DEvent> = (0..TOTAL)
        .map(|i| {
            let ts = format!("2026-12-29T12:{:02}:{:02}.000Z", i / 60, i % 60);
            pushed_event(&format!("bulk-{i:03}"), &ts, "bulk.example.com", 1)
        })
        .collect();
    assert!(env.source.send(events_push(&period_id, pushed, 7)));
    let event = env.sink.wait_for("evt.d.events (cap)", |e| devent_events_of(e).is_some(), WAIT);
    let payload = devent_events_of(&event).expect("DEvents");
    assert_eq!(payload.events.len(), MAX_EVENTS_PER_EVENT_BATCH);
    assert_eq!(payload.events.len(), 200);
    assert_eq!(payload.dropped, 5, "the 5 oldest excess events are dropped");
    assert_eq!(payload.events[0].event.event_uuid, "bulk-005", "newest 200 survive");
    assert_eq!(payload.events[199].event.event_uuid, "bulk-204");
}

#[test]
fn status_push_forwards_state_lost_events_and_last_event_at() {
    let env = Env::new("status");
    env.activate();
    env.source.wait_for_open(1, WAIT);
    env.sink.take(); // drop the activation evt.d.status

    assert!(env.source.send(status_push(
        DServiceState::Enabled,
        9,
        Some("2026-12-29T12:00:05.000Z"),
    )));
    let event = env
        .sink
        .wait_for("evt.d.status", |e| matches!(e, Event::DStatus(_)), WAIT);
    match event {
        Event::DStatus(status) => {
            assert_eq!(status.state, DServiceState::Enabled);
            assert_eq!(status.lost_events, 9);
            assert_eq!(status.last_event_at.as_deref(), Some("2026-12-29T12:00:05.000Z"));
        }
        other => panic!("unexpected event {other:?}"),
    }

    // A later invalidation (service error state, no last_event_at) is forwarded as-is.
    assert!(env.source.send(status_push(DServiceState::Error, 12, None)));
    let event = env
        .sink
        .wait_for("evt.d.status (error)", |e| matches!(e, Event::DStatus(_)), WAIT);
    match event {
        Event::DStatus(status) => {
            assert_eq!(status.state, DServiceState::Error);
            assert_eq!(status.lost_events, 12);
            assert!(status.last_event_at.is_none());
        }
        other => panic!("unexpected event {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// 2. Lifecycle: disabled, stop, reconnect, bounded retries
// ---------------------------------------------------------------------------

#[test]
fn disabled_d_never_opens_a_subscription() {
    let env = Env::new("disabled");
    // Fresh data dir: D is disabled, the loop must not start or connect.
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(env.source.connect_calls(), 0);
    assert!(!env.engine.is_d_push_active());
    env.call("consents.grant", json!({
        "kind": "privacy_onboarding",
        "text_id": "privacy.v1",
        "text_version": "1.0",
        "text_sha256": "a".repeat(64),
        "subject_label": "yerel kullanıcı"
    }));
    ok(env.call("d.status", json!({})));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(env.source.connect_calls(), 0);

    // Activation switches the loop on; d.stop switches it off for good.
    env.activate();
    env.source.wait_for_open(1, WAIT);
    assert!(env.engine.is_d_push_active());
    ok(env.call("d.stop", json!({})));
    assert!(!env.engine.is_d_push_active());
    let after_stop = env.source.connect_calls();
    let closed = env.source.closed_connections();
    assert!(closed >= 1, "the subscription connection is closed on stop");
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(env.source.connect_calls(), after_stop, "no reconnect after stop");
}

#[test]
fn d_stop_exits_the_loop_and_does_not_reconnect() {
    let env = Env::new("stop");
    let period_id = env.activate();
    env.source.wait_for_open(1, WAIT);
    assert!(env.engine.is_d_push_active());
    env.sink.take();

    // The service closes/answers; the core stop flow must join the loop thread.
    let stopped = ok(env.call("d.stop", json!({})));
    assert_eq!(stopped["state"], "disabled");
    assert!(!env.engine.is_d_push_active(), "loop thread ended before d.stop returned");
    assert!(env.source.closed_connections() >= 1);
    assert!(env.source.open_connections() == 0);
    assert!(!env.source.send(events_push(&period_id, vec![], 0)));
    let calls_after_stop = env.source.connect_calls();
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(env.source.connect_calls(), calls_after_stop);
    // Only the core's own evt.d.status(disabled) is emitted after stop; no
    // push-derived events arrive.
    let events = env.sink.take();
    assert!(
        events.iter().all(|e| matches!(e, Event::DStatus(s) if s.state == DServiceState::Disabled)),
        "unexpected events after stop: {events:?}"
    );
}

#[test]
fn dropped_connection_reconnects_and_continues_delivering_pushes() {
    let env = Env::new("reconnect");
    let period_id = env.activate();
    env.source.wait_for_open(1, WAIT);
    assert_eq!(env.source.connect_calls(), 1);

    // EOF: the loop reconnects (attempts reset on a fresh connection).
    env.source.end_connections();
    let deadline = Instant::now() + WAIT;
    while env.source.connect_calls() < 2 {
        assert!(Instant::now() < deadline, "expected a reconnect");
        std::thread::sleep(Duration::from_millis(5));
    }
    seed_event_row(&env.db_path(), "after-eof", "2026-12-29T12:00:30.000Z", "c.example.com", Some(&period_id));
    assert!(env.source.send(events_push(
        &period_id,
        vec![pushed_event("after-eof", "2026-12-29T12:00:30.000Z", "c.example.com", 2048)],
        0,
    )));
    let event = env.sink.wait_for("evt.d.events after EOF", |e| devent_events_of(e).is_some(), WAIT);
    assert_eq!(devent_events_of(&event).unwrap().events[0].event.event_uuid, "after-eof");

    // Error on the connection: same reconnect behaviour.
    env.source.fail_connections();
    let deadline = Instant::now() + WAIT;
    while env.source.connect_calls() < 3 {
        assert!(Instant::now() < deadline, "expected a reconnect after the connection error");
        std::thread::sleep(Duration::from_millis(5));
    }
    seed_event_row(&env.db_path(), "after-error", "2026-12-29T12:00:40.000Z", "d.example.com", Some(&period_id));
    assert!(env.source.send(events_push(
        &period_id,
        vec![pushed_event("after-error", "2026-12-29T12:00:40.000Z", "d.example.com", 2048)],
        0,
    )));
    let event = env.sink.wait_for("evt.d.events after error", |e| devent_events_of(e).is_some(), WAIT);
    assert_eq!(devent_events_of(&event).unwrap().events[0].event.event_uuid, "after-error");
}

#[test]
fn transient_connect_failures_are_retried_until_the_connection_opens() {
    // Two failed connect attempts, then success (default open).
    let source = FakeSource::with_plans(vec![false, false, true], false);
    let env = Env::with_source("retry-ok", source);
    let period_id = env.activate();
    env.source.wait_for_open(1, WAIT);
    assert_eq!(env.source.connect_calls(), 3, "two failures + one success");
    assert!(env.engine.is_d_push_active());

    seed_event_row(&env.db_path(), "retry-e1", "2026-12-29T12:00:50.000Z", "e.example.com", Some(&period_id));
    assert!(env.source.send(events_push(
        &period_id,
        vec![pushed_event("retry-e1", "2026-12-29T12:00:50.000Z", "e.example.com", 2048)],
        0,
    )));
    let event = env.sink.wait_for("evt.d.events after retry", |e| devent_events_of(e).is_some(), WAIT);
    assert_eq!(devent_events_of(&event).unwrap().events[0].event.event_uuid, "retry-e1");
}

#[test]
fn unreachable_service_stops_after_the_bounded_retry_budget() {
    let source = FakeSource::always_failing();
    let env = Env::with_source("retry-limit", source);
    env.activate();
    assert!(env.engine.is_d_push_active(), "loop starts when D is enabled");

    let deadline = Instant::now() + Duration::from_secs(5);
    while env.engine.is_d_push_active() {
        assert!(
            Instant::now() < deadline,
            "loop must stop after {MAX_SUBSCRIBE_ATTEMPTS} failed attempts (calls={})",
            env.source.connect_calls()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        env.source.connect_calls(),
        MAX_SUBSCRIBE_ATTEMPTS,
        "the retry budget is bounded"
    );
    // Further waiting does not spawn new attempts.
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(env.source.connect_calls(), MAX_SUBSCRIBE_ATTEMPTS);
}

#[test]
fn enabled_state_at_open_starts_the_subscription_loop() {
    // First run: activate D, then drop the engine (simulated app restart with
    // the stored state enabled; the service still answers).
    let dir = temp_dir("reopen");
    let data_dir = dir.join("data");
    let sink = Arc::new(RecordingSink::default());
    let control = Arc::new(ControlState::new());
    let source1 = FakeSource::new();
    {
        let engine = open_engine_with_push(&data_dir, sink.clone(), control.clone(), source1.clone());
        let env = Env {
            _dir: dir.clone(),
            data_dir: data_dir.clone(),
            engine,
            sink: sink.clone(),
            source: source1.clone(),
        };
        env.activate();
        env.source.wait_for_open(1, WAIT);
    }
    // Wait until the old connection is released by the stopped loop thread.
    let deadline = Instant::now() + WAIT;
    while source1.closed_connections() == 0 {
        assert!(Instant::now() < deadline, "old subscription did not close");
        std::thread::sleep(Duration::from_millis(5));
    }

    // Second open: stored state is enabled and the service answers status,
    // so the loop starts on open without any command.
    let source2 = FakeSource::new();
    let engine2 = open_engine_with_push(&data_dir, sink.clone(), control.clone(), source2.clone());
    assert!(engine2.is_d_push_active(), "loop starts on open when D is enabled");
    source2.wait_for_open(1, WAIT);
    assert_eq!(source2.connect_calls(), 1);
    drop(engine2);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// 3. Source invariants
// ---------------------------------------------------------------------------

#[test]
fn push_path_contains_no_d_events_insert() {
    let d_push_src = include_str!("../src/d_push.rs");
    let service_client_src = include_str!("../../d_client/src/service_client.rs");
    assert!(!d_push_src.contains("INSERT INTO d_events"));
    assert!(!service_client_src.contains("INSERT INTO d_events"));
    // The push path only resolves rows through the read-only repository lookup.
    assert!(d_push_src.contains("get_event_by_uuid"));
    assert!(d_push_src.contains("event_item_for_conn"));
}

// ---------------------------------------------------------------------------
// 4. Real local IPC pipe/socket with the S1 d_agent server
// ---------------------------------------------------------------------------

mod real_ipc {
    use super::*;
    use duyarga_core::IpcPushSource;
    use duyarga_d_agent::ipc::{
        transport, IpcError, IpcServer, IpcService,
    };
    use duyarga_d_client::IpcServiceClient;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    struct TestService {
        period_id: String,
    }

    impl IpcService for TestService {
        fn status(&self) -> DIpcStatusResult {
            DIpcStatusResult {
                state: DServiceState::Enabled,
                running: true,
                service_version: "0.1.0".to_string(),
                active_period: Some(DMonitoringPeriod {
                    id: self.period_id.clone(),
                    started_at: NOW.to_string(),
                    ended_at: None,
                    stop_reason: None,
                    records_action: DRecordsAction::Pending,
                    event_count: 0,
                }),
                lost_events: 0,
                last_event_at: None,
            }
        }

        fn start_period(
            &self,
            period_id: &str,
            _agent_version: &str,
        ) -> Result<DIpcStartPeriodResult, IpcError> {
            Ok(DIpcStartPeriodResult {
                period_id: period_id.to_string(),
            })
        }

        fn stop(&self) -> Result<DIpcStopResult, IpcError> {
            Ok(DIpcStopResult {
                period_id: Some(self.period_id.clone()),
                ended_at: Some(NOW.to_string()),
                event_count: 0,
            })
        }

        fn set_config(&self, _days: u32, _max: u32) -> Result<(), IpcError> {
            Ok(())
        }

        fn ping(&self) -> Result<(), IpcError> {
            Ok(())
        }
    }

    /// End-to-end over the real local transport (Windows named pipe with a
    /// unique test name; Unix socket under the temp data dir): the engine's
    /// push loop authenticates to the S1 `d_agent` IPC server, receives real
    /// pushed frames and forwards them as `evt.d.events` / `evt.d.status`.
    #[test]
    fn real_ipc_server_pushes_reach_the_ui_events() {
        let dir = temp_dir("real-ipc");
        let data_dir = dir.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::write(data_dir.join(D_IPC_TOKEN_FILE), format!("{TOKEN}\n")).unwrap();

        #[cfg(windows)]
        let pipe_name = format!(
            r"\\.\pipe\duyarga-d-push-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        );
        #[cfg(windows)]
        let listener = transport::open_listener(Path::new("."), Some(&pipe_name))
            .expect("test named pipe listener opens");
        #[cfg(not(windows))]
        let listener = transport::open_listener(&data_dir, None).expect("test socket listener opens");

        let server_stop = Arc::new(AtomicBool::new(false));
        let service = Arc::new(TestService {
            period_id: "real-period".to_string(),
        });
        // S3-08: `Engine::open` rotates the token file, so the test server reads
        // the current token from the data directory per connection (like the
        // production `FileTokenSource`) instead of pinning the pre-seeded value.
        let (server, push) = IpcServer::new(
            listener,
            service,
            Arc::new(duyarga_d_agent::ipc::FileTokenSource::new(&data_dir)),
            "0.1.0",
            server_stop.clone(),
        );
        let server_join = std::thread::spawn(move || server.run());

        let sink = Arc::new(RecordingSink::default());
        let control = Arc::new(ControlState::new());
        control.set_server_stop(server_stop.clone());
        #[cfg(windows)]
        let client = IpcServiceClient::with_pipe_name(&data_dir, pipe_name, Duration::from_secs(3));
        #[cfg(not(windows))]
        let client = IpcServiceClient::with_timeout(&data_dir, Duration::from_secs(3));
        let source = Arc::new(IpcPushSource::from_client(client));
        let engine = open_engine_with_push(&data_dir, sink.clone(), control.clone(), source);

        // Activate D through the approval flow: this also starts the loop.
        let privacy = ok(engine.call(
            "consents.grant",
            json!({
                "kind": "privacy_onboarding",
                "text_id": "privacy.v1",
                "text_version": "1.0",
                "text_sha256": "a".repeat(64),
                "subject_label": "yerel kullanıcı"
            }),
        ));
        assert!(privacy["id"].is_string());
        let activation = ok(engine.call(
            "consents.grant",
            json!({
                "kind": "d_activation",
                "text_id": "d_disclosure.v1",
                "text_version": "1.0",
                "text_sha256": "a".repeat(64),
                "subject_label": "yerel kullanıcı"
            }),
        ))["id"]
            .as_str()
            .unwrap()
            .to_string();
        let statement = ok(engine.call(
            "consents.grant",
            json!({
                "kind": "d_institution_statement",
                "text_id": "d_institution.v1",
                "text_version": "1.0",
                "text_sha256": "a".repeat(64),
                "subject_label": "yerel kullanıcı"
            }),
        ))["id"]
            .as_str()
            .unwrap()
            .to_string();
        let prepared = ok(engine.call(
            "d.prepareActivate",
            json!({ "consent_ids": [activation, statement] }),
        ));
        let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
        ok(engine.call(
            "approvals.decide",
            json!({ "approval_id": approval_id, "decision": "approve" }),
        ));

        // Wait for the real subscriber to register on the IPC server.
        let deadline = Instant::now() + Duration::from_secs(5);
        while push.subscriber_count() == 0 {
            assert!(
                Instant::now() < deadline,
                "the core push loop did not subscribe to the real IPC server"
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        let period_id = ok(engine.call("d.status", json!({})))["active_period"]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let row = seed_event_row(&data_dir.join("duyarga.db"), "real-1", "2026-12-29T12:00:01.000Z", "r.example.com", Some(&period_id));
        push.events(
            &period_id,
            &[pushed_event("real-1", "2026-12-29T12:00:01.000Z", "r.example.com", 2048)],
            2,
        );
        let event = sink.wait_for("evt.d.events over real IPC", |e| devent_events_of(e).is_some(), WAIT);
        let payload = devent_events_of(&event).expect("DEvents");
        assert_eq!(payload.events.len(), 1);
        assert_eq!(payload.events[0].id, row.id);
        assert_eq!(payload.events[0].period_id.as_deref(), Some(period_id.as_str()));
        assert_eq!(payload.events[0].event.event_uuid, "real-1");
        assert_eq!(payload.dropped, 0);

        sink.take(); // drop the activation evt.d.status
        push.status(DIpcStatusPush {
            v: 1,
            kind: DMsgStatus::Tag,
            state: DServiceState::Enabled,
            lost_events: 5,
            last_event_at: Some("2026-12-29T12:00:02.000Z".to_string()),
        });
        let event = sink.wait_for("evt.d.status over real IPC", |e| matches!(e, Event::DStatus(_)), WAIT);
        match event {
            Event::DStatus(status) => {
                assert_eq!(status.state, DServiceState::Enabled);
                assert_eq!(status.lost_events, 5);
                assert_eq!(status.last_event_at.as_deref(), Some("2026-12-29T12:00:02.000Z"));
            }
            other => panic!("unexpected event {other:?}"),
        }

        // d.stop: the fake control flips the server stop flag (like the real
        // service stopping and closing the pipe); the loop thread must exit
        // before the command returns.
        let stopped = ok(engine.call("d.stop", json!({})));
        assert_eq!(stopped["state"], "disabled");
        assert!(!engine.is_d_push_active());
        let _ = server_join.join();
        let deadline = Instant::now() + WAIT;
        while push.subscriber_count() != 0 {
            assert!(Instant::now() < deadline, "subscriber was not released after stop");
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(engine);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
