//! QA tests for the Tauri shell wiring (`crates/app`), added by the QA stage.
//!
//! Scope: the `ShellSink` event path in desktop mode (forwarder attached) and
//! the unattached test seam, plus non-object `request` values arriving through
//! `handle_ipc`. No Tauri runtime / WebView is started here.

use duyarga_app::{handle_ipc, ShellSink};
use duyarga_contract::event::Event;
use duyarga_contract::Request;
use duyarga_core::Engine;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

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
        "duyarga-qa-shell-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn envelope_id(response: &Value) -> &str {
    response["id"].as_str().unwrap_or("")
}

fn call(engine: &Engine, sink: &ShellSink, id: &str, method: &str, params: Value) -> (Value, Vec<Event>) {
    handle_ipc(engine, sink, serde_json::to_value(Request::new(id, method, params)).unwrap())
}

fn setup_clean_angular(engine: &Engine, sink: &ShellSink) {
    let (resp, _) = call(
        engine,
        sink,
        "setup-1",
        "consents.grant",
        json!({
            "kind": "privacy_onboarding",
            "text_id": "privacy.v1",
            "text_version": "1.0",
            "text_sha256": SHA,
            "subject_label": "yerel kullanıcı"
        }),
    );
    assert!(resp.get("error").is_none(), "consent setup failed: {resp}");
    let (resp, _) = call(
        engine,
        sink,
        "setup-2",
        "workspace.choose",
        json!({ "path": fixture("clean-angular") }),
    );
    assert!(resp.get("error").is_none(), "workspace setup failed: {resp}");
}

#[test]
fn attached_sink_forwards_events_without_queueing_them_forever() {
    let dir = temp_data_dir("attached-forwarder");
    let sink = Arc::new(ShellSink::new());
    let engine = Arc::new(Engine::open(&dir, sink.clone()).unwrap());
    setup_clean_angular(&engine, &sink);

    // Before attach: events are queued and can be drained (test seam used by ipc.rs).
    let (resp, queued) = call(&engine, &sink, "pre-attach", "scan.start", json!({ "kind": "passive" }));
    assert_eq!(resp["result"]["status"], "completed", "response: {resp}");
    assert!(!queued.is_empty(), "unattached sink queues the scan events");
    let first_names: Vec<String> = queued.iter().map(|e| e.name().to_string()).collect();
    assert_eq!(first_names.first().map(String::as_str), Some("evt.scan.updated"));
    assert_eq!(first_names.last().map(String::as_str), Some("evt.scan.updated"));
    assert!(queued.iter().any(|e| matches!(e, Event::ScanUpdated(ev) if ev.status == duyarga_contract::vocab::ScanStatus::Completed)));
    assert!(sink.take_events().is_empty(), "draining clears the queue");

    // Desktop mode: a Tauri AppHandle is attached at startup, so every event is
    // forwarded to the WebView. Nothing may accumulate in the pending queue,
    // otherwise the queue grows without bound for the lifetime of the app.
    let forwarded: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let forwarded = forwarded.clone();
        sink.attach_forwarder(move |event| {
            forwarded.lock().unwrap_or_else(|e| e.into_inner()).push(event.to_json());
        });
    }

    let (resp, events_returned) = call(&engine, &sink, "attached", "scan.start", json!({ "kind": "passive" }));
    assert_eq!(resp["id"], "attached");
    assert_eq!(resp["result"]["status"], "completed", "response: {resp}");
    assert!(events_returned.is_empty(), "attached sink does not hand events back as call results");

    let wire = forwarded.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // 1 running + 6 progress + 1 findings.updated + 1 completed
    assert_eq!(wire.len(), 9, "all scan events were forwarded once each: {wire:?}");
    assert_eq!(wire[0]["name"], "evt.scan.updated");
    assert_eq!(wire[0]["payload"]["status"], "running");
    assert_eq!(wire.iter().filter(|e| e["name"] == "evt.scan.progress").count(), 6);
    assert!(wire.iter().all(|e| e["name"].is_string() && e["payload"].is_object()));
    assert_eq!(wire.last().unwrap()["name"], "evt.scan.updated");
    assert_eq!(wire.last().unwrap()["payload"]["status"], "completed");

    // The critical assertion: an attached sink did not also queue the events.
    assert!(
        sink.take_events().is_empty(),
        "events must not pile up in the pending queue while a forwarder is attached"
    );

    // A following call emits nothing and still leaves the queue empty.
    let (resp, none) = call(&engine, &sink, "after", "scan.list", json!({ "limit": 50 }));
    assert_eq!(resp["result"]["items"].as_array().unwrap().len(), 2);
    assert!(none.is_empty());
    assert!(sink.take_events().is_empty());
}

#[test]
fn handle_ipc_always_answers_with_a_response_envelope_object() {
    let dir = temp_data_dir("bad-request");
    let sink = Arc::new(ShellSink::new());
    let engine = Arc::new(Engine::open(&dir, sink.clone()).unwrap());

    // Non-object, non-string request values never reject: they resolve to an error envelope.
    for bad in [json!(42), json!(null), json!([1, 2]), json!(true), json!("{broken")] {
        let (resp, events) = handle_ipc(&engine, &sink, bad.clone());
        assert!(resp.is_object(), "response for {bad} must be an envelope object, got: {resp}");
        assert_eq!(envelope_id(&resp), "");
        assert_eq!(resp["error"]["code"], "INVALID_REQUEST", "request: {bad}");
        assert!(resp.get("result").is_none());
        assert!(resp["error"]["message"].is_string());
        assert!(events.is_empty());
    }

    // A JSON-string request that is valid is accepted the same as an object.
    let raw = serde_json::to_string(&Request::new("s-1", "app.info", json!({}))).unwrap();
    let (resp, _) = handle_ipc(&engine, &sink, Value::String(raw));
    assert_eq!(resp["id"], "s-1");
    assert_eq!(resp["result"]["contract_version"], 1);
}
