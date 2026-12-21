//! BE test for the Tauri shell wiring: the `ipc` path (handle_ipc) routes the
//! envelope through the real core and the ShellSink receives the core events.
//! No Tauri runtime / WebView is started here.

use duyarga_app::{handle_ipc, request_to_json, ShellSink, EVENT_CHANNEL};
use duyarga_contract::event::Event;
use duyarga_contract::{Request, Response};
use duyarga_core::Engine;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

static COUNTER: AtomicU32 = AtomicU32::new(0);
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
        .to_string_lossy()
        .to_string()
}

fn temp_data_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-app-test-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct Harness {
    engine: Arc<Engine>,
    sink: Arc<ShellSink>,
    dir: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn harness(name: &str) -> Harness {
    let dir = temp_data_dir(name);
    let sink = Arc::new(ShellSink::new());
    let engine = Arc::new(Engine::open(&dir, sink.clone()).expect("engine opens"));
    Harness { engine, sink, dir }
}

/// Sends one request envelope the way the Tauri command does and returns the
/// response envelope plus the events emitted during the call.
fn call(h: &Harness, id: &str, method: &str, params: Value) -> (Value, Vec<Event>) {
    let request = Request::new(id, method, params);
    let as_object = serde_json::to_value(&request).unwrap();
    handle_ipc(&h.engine, &h.sink, as_object)
}

fn expect_result<'a>(response: &'a Value, id: &str) -> &'a Value {
    assert_eq!(response["id"], id, "response: {response}");
    assert!(response.get("error").is_none(), "unexpected error envelope: {response}");
    &response["result"]
}

fn expect_error<'a>(response: &'a Value, id: &str) -> &'a Value {
    assert_eq!(response["id"], id, "response: {response}");
    assert!(response.get("result").is_none(), "unexpected success envelope: {response}");
    &response["error"]
}

#[test]
fn ipc_events_channel_name_is_tauri_safe() {
    // Tauri 2 event names may only contain alphanumerics, '-', '/', ':' and '_'.
    assert_eq!(EVENT_CHANNEL, "duyarga://event");
    assert!(EVENT_CHANNEL
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '/' | ':' | '_')));
}

#[test]
fn request_may_be_an_object_or_a_json_string() {
    assert_eq!(
        request_to_json(json!({ "id": "a", "method": "app.info", "params": {} })),
        r#"{"id":"a","method":"app.info","params":{}}"#
    );
    assert_eq!(
        request_to_json(Value::String(r#"{"id":"a","method":"app.info"}"#.into())),
        r#"{"id":"a","method":"app.info"}"#
    );
}

#[test]
fn scan_start_through_ipc_returns_the_envelope_and_emits_events() {
    let h = harness("scan");
    let (resp, events) = call(&h, "req-1", "app.info", json!({}));
    assert_eq!(expect_result(&resp, "req-1")["contract_version"], 1);
    assert!(events.is_empty());

    let (resp, _) = call(
        &h,
        "req-2",
        "consents.grant",
        json!({
            "kind": "privacy_onboarding",
            "text_id": "privacy.v1",
            "text_version": "1.0",
            "text_sha256": SHA,
            "subject_label": "Elif Kaya"
        }),
    );
    assert_eq!(expect_result(&resp, "req-2")["granted"], true);

    let (resp, _) = call(&h, "req-3", "workspace.choose", json!({ "path": fixture("sample-dotnet") }));
    expect_result(&resp, "req-3");

    let (resp, events) = call(&h, "req-4", "scan.start", json!({ "kind": "passive" }));
    let result = expect_result(&resp, "req-4");
    assert_eq!(result["status"], "completed", "result: {result}");
    let scan_id = result["scan_id"].as_str().unwrap().to_string();
    let session_id = result["session_id"].as_str().unwrap().to_string();

    // events received by the shell sink during the ipc call
    let names: Vec<&str> = events.iter().map(|e| e.name()).collect();
    assert_eq!(names.first(), Some(&Event::SCAN_UPDATED));
    assert_eq!(events.first().unwrap().payload(), json!({ "scan_id": scan_id, "status": "running" }));
    let progress: Vec<(&str, Value)> = events
        .iter()
        .filter(|e| e.name() == Event::SCAN_PROGRESS)
        .map(|e| (e.name(), e.payload()))
        .collect();
    assert_eq!(progress.len(), 6);
    let steps: Vec<&str> = progress.iter().map(|(_, p)| p["step"].as_str().unwrap()).collect();
    assert_eq!(steps, vec!["detect", "dotnet_rules", "angular_rules", "secrets", "dependencies", "report"]);
    assert!(progress.iter().all(|(_, p)| p["scan_id"] == scan_id.as_str() && p["total"] == 6));
    assert!(events
        .iter()
        .any(|e| e.name() == Event::FINDINGS_UPDATED && e.payload() == json!({ "session_id": session_id })));
    assert_eq!(names.last(), Some(&Event::SCAN_UPDATED));
    assert_eq!(
        events.last().unwrap().payload(),
        json!({ "scan_id": scan_id, "status": "completed" })
    );

    // the forwarded Tauri payload shape is { name, payload }
    let wire = events[0].to_json();
    assert_eq!(wire["name"], "evt.scan.updated");
    assert_eq!(wire["payload"]["status"], "running");

    // a following call only reports its own events (findings.list emits none)
    let (resp, next_events) = call(
        &h,
        "req-5",
        "findings.list",
        json!({ "session_id": session_id }),
    );
    let list = expect_result(&resp, "req-5");
    assert_eq!(list["total"], 6);
    assert!(next_events.is_empty(), "events are drained per ipc call");
    let (resp, next_events) = call(&h, "req-6", "scan.get", json!({ "scan_id": scan_id }));
    assert_eq!(expect_result(&resp, "req-6")["status"], "completed");
    assert!(next_events.is_empty());
}

#[test]
fn ipc_returns_error_envelopes_for_bad_requests_and_core_errors() {
    let h = harness("errors");

    // malformed request string
    let (resp, events) = handle_ipc(&h.engine, &h.sink, Value::String("{ not json".into()));
    assert_eq!(resp["id"], "");
    assert_eq!(resp["error"]["code"], "INVALID_REQUEST");
    assert!(events.is_empty());

    // unknown method keeps the request id
    let (resp, _) = call(&h, "req-u", "no.suchMethod", json!({}));
    assert_eq!(expect_error(&resp, "req-u")["code"], "UNKNOWN_METHOD");

    // core gate: processing before consent
    let (resp, _) = call(&h, "req-c", "workspace.detect", json!({ "path": fixture("sample-dotnet") }));
    assert_eq!(expect_error(&resp, "req-c")["code"], "CONSENT_REQUIRED");

    // response envelope round-trips into the contract Response type
    let (resp, _) = call(&h, "req-i", "app.info", json!({}));
    let parsed: Response = serde_json::from_value(resp.clone()).expect("envelope parses");
    assert!(parsed.is_ok());
    assert_eq!(parsed.id(), "req-i");

    // request as a serialized string is accepted too
    let raw = serde_json::to_string(&Request::new("req-s", "kb.status", json!({}))).unwrap();
    let (resp, _) = handle_ipc(&h.engine, &h.sink, Value::String(raw));
    assert_eq!(expect_result(&resp, "req-s")["active_version"], "2026.12.21");
}

#[test]
fn concurrent_cancel_through_a_second_ipc_path_is_observed() {
    // Proves the core can be reached while another call is inside scan.start:
    // the sink triggers scan.cancel on its own thread as soon as the dotnet step starts.
    let dir = temp_data_dir("cancel");
    let sink = Arc::new(ShellSink::new());
    let engine = Arc::new(Engine::open(&dir, sink.clone()).unwrap());

    // consent + workspace through handle_ipc
    let h = Harness { engine, sink, dir };
    call(
        &h,
        "c1",
        "consents.grant",
        json!({ "kind": "privacy_onboarding", "text_id": "privacy.v1", "text_version": "1.0", "text_sha256": SHA, "subject_label": "Elif" }),
    );
    call(&h, "c2", "workspace.choose", json!({ "path": fixture("sample-dotnet") }));
    let (resp, _) = call(&h, "c3", "scan.start", json!({ "kind": "passive" }));
    assert_eq!(expect_result(&resp, "c3")["status"], "completed");

    // Cross-thread IPC shape: drive scan.start on a worker thread and issue
    // scan.cancel from the main thread while the worker is blocked on the
    // per-call sink barrier. This mirrors two concurrent Tauri invokes.
    struct BlockingSink {
        inner: Arc<ShellSink>,
        entered: std::sync::mpsc::Sender<String>,
        release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    }
    impl duyarga_contract::EventSink for BlockingSink {
        fn emit(&self, event: &Event) {
            self.inner.emit(event);
            if let Event::ScanProgress(p) = event {
                if p.current == 2 {
                    let _ = self.entered.send(p.scan_id.clone());
                    let guard = self.release.lock().unwrap();
                    let _ = guard.recv_timeout(std::time::Duration::from_secs(5));
                }
            }
        }
    }
    let dir = temp_data_dir("cancel-threaded");
    let inner_sink = Arc::new(ShellSink::new());
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<String>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let blocking_sink = Arc::new(BlockingSink {
        inner: inner_sink.clone(),
        entered: entered_tx,
        release: std::sync::Mutex::new(release_rx),
    });
    let engine2 = Arc::new(Engine::open(&dir, blocking_sink).unwrap());
    {
        let req = Request::new("t1", "consents.grant", json!({ "kind": "privacy_onboarding", "text_id": "privacy.v1", "text_version": "1.0", "text_sha256": SHA, "subject_label": "Elif" }));
        engine2.handle_json(&serde_json::to_string(&req).unwrap());
        let req = Request::new("t2", "workspace.choose", json!({ "path": fixture("sample-dotnet") }));
        engine2.handle_json(&serde_json::to_string(&req).unwrap());
        let _ = inner_sink.take_events();
    }
    let worker_engine = engine2.clone();
    let worker = std::thread::spawn(move || {
        let req = Request::new("t3", "scan.start", json!({ "kind": "passive" }));
        worker_engine.handle_json(&serde_json::to_string(&req).unwrap())
    });
    let scan_id = entered_rx.recv_timeout(std::time::Duration::from_secs(10)).expect("scan reached step 2");
    let req = Request::new("t4", "scan.cancel", json!({ "scan_id": scan_id }));
    let cancel_resp = engine2.handle_json(&serde_json::to_string(&req).unwrap());
    let cancel_json: Value = serde_json::from_str(&cancel_resp).unwrap();
    assert_eq!(cancel_json["id"], "t4");
    assert_eq!(cancel_json["result"]["cancelled"], true);
    let _ = release_tx.send(());
    let start_json: Value = serde_json::from_str(&worker.join().unwrap()).unwrap();
    assert_eq!(start_json["id"], "t3");
    assert_eq!(start_json["result"]["status"], "cancelled");
    let events = inner_sink.take_events();
    assert!(events.iter().any(|e| e.name() == Event::SCAN_UPDATED && e.payload()["status"] == "cancelled"));
    assert!(!events.iter().any(|e| e.name() == Event::FINDINGS_UPDATED));
    let _ = fs::remove_dir_all(&dir);
}
