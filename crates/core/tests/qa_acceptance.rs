//! QA acceptance and edge-case tests for tickets #01 + #02 (added by the QA
//! stage). Independent of `e2e.rs`: every test opens its own data directory
//! and drives the public JSON envelope API of `duyarga_core::Engine`.
//!
//! Covers the mandatory edge-case table: malformed / oversized / mistyped
//! envelopes, unknown methods, validation of missing/invalid params, limit
//! clamping, invalid cursors, unreadable / invalid workspace paths, missing
//! ids, idempotency, a second `scan.start` while one is running (sequential,
//! hooked and truly concurrent), a corrupt database on startup and a
//! corrupted bundled seed KB.

use duyarga_contract::event::Event;
use duyarga_contract::{ApiError, ErrorCode, EventSink, Response};
use duyarga_core::Engine;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Barrier, Mutex};

static COUNTER: AtomicU32 = AtomicU32::new(0);

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

fn fixture(name: &str) -> String {
    fixture_path(name).to_string_lossy().to_string()
}

fn temp_data_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-qa-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

type HookFn = Arc<dyn Fn(&Event) + Send + Sync>;

/// Event sink that records every event and can run one hook after recording.
#[derive(Default)]
struct Sink {
    events: Mutex<Vec<Event>>,
    on_event: Mutex<Option<HookFn>>,
}

impl Sink {
    fn on_event(&self, hook: impl Fn(&Event) + Send + Sync + 'static) {
        *self.on_event.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(hook));
    }
}

impl EventSink for Sink {
    fn emit(&self, event: &Event) {
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(event.clone());
        let hook = self
            .on_event
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(hook) = hook {
            hook(event);
        }
    }
}

fn open_engine(name: &str) -> (Arc<Engine>, Arc<Sink>, PathBuf) {
    let dir = temp_data_dir(name);
    let sink = Arc::new(Sink::default());
    let engine = Arc::new(Engine::open(&dir, sink.clone()).expect("engine opens"));
    (engine, sink, dir)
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

fn grant_privacy(engine: &Engine) -> Value {
    ok(engine.call(
        "consents.grant",
        json!({
            "kind": "privacy_onboarding",
            "text_id": "privacy.v1",
            "text_version": "1.0",
            "text_sha256": SHA,
            "subject_label": "yerel kullanıcı"
        }),
    ))
}

/// Parses a raw response envelope returned by `Engine::handle_json`.
fn parse_response(engine: &Engine, raw_request: &str) -> Value {
    let raw = engine.handle_json(raw_request);
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("response is not JSON ({e}): {raw}"))
}

// ---------------------------------------------------------------------------
// Envelope and params edge cases (#01 + #02 transport surface)
// ---------------------------------------------------------------------------

#[test]
fn malformed_oversized_and_mistyped_envelopes_are_controlled_errors() {
    let (engine, _sink, _dir) = open_engine("envelope-edges");

    // Malformed envelopes: INVALID_REQUEST with an empty correlation id, never a panic.
    for raw in [
        "",
        "null",
        "[]",
        "\"text\"",
        "42",
        "{",
        "{\"id\":\"a\"}",
        "{\"id\":\"a\",\"method\":7,\"params\":{}}",
        "{\"id\":123,\"method\":\"app.info\",\"params\":{}}",
        "{\"id\":\"a\",\"method\":\"app.info\",\"params\":{}",
    ] {
        let v = parse_response(&engine, raw);
        assert_eq!(v["id"], "", "raw request: {raw}");
        assert_eq!(v["error"]["code"], "INVALID_REQUEST", "raw request: {raw}");
        assert!(v["error"]["message"].is_string(), "raw request: {raw}");
        assert!(v.get("result").is_none(), "raw request: {raw}");
    }

    // 1 MiB of malformed input is rejected as a controlled INVALID_REQUEST.
    let giant_garbage = "x".repeat(1024 * 1024);
    let v = parse_response(&engine, &giant_garbage);
    assert_eq!(v["error"]["code"], "INVALID_REQUEST");
    assert!(v.get("result").is_none());

    // Oversized but well-formed envelope is still handled (no crash, no truncation).
    let oversized_params = format!(
        "{{\"id\":\"big\",\"method\":\"app.bootstrap\",\"params\":{{\"pad\":\"{}\"}}}}",
        "p".repeat(512 * 1024)
    );
    let v = parse_response(&engine, &oversized_params);
    assert_eq!(v["id"], "big");
    assert_eq!(v["result"]["consent_required"], true);
    assert!(v.get("error").is_none());

    // Correlation id is echoed; params may be omitted or null.
    let v = parse_response(&engine, r#"{"id":"req-no-params","method":"app.info"}"#);
    assert_eq!(v["id"], "req-no-params");
    assert_eq!(v["result"]["contract_version"], 1);
    let v = parse_response(&engine, r#"{"id":"req-null-params","method":"app.info","params":null}"#);
    assert_eq!(v["id"], "req-null-params");
    assert_eq!(v["result"]["contract_version"], 1);

    // Mistyped params containers are INVALID_PARAMS, not INVALID_REQUEST and not a crash.
    for raw in [
        r#"{"id":"a","method":"app.info","params":[]}"#,
        r#"{"id":"a","method":"app.info","params":"text"}"#,
        r#"{"id":"a","method":"app.info","params":7}"#,
        r#"{"id":"a","method":"runtime.stopAll","params":true}"#,
    ] {
        let v = parse_response(&engine, raw);
        assert_eq!(v["id"], "a", "raw request: {raw}");
        assert_eq!(v["error"]["code"], "INVALID_PARAMS", "raw request: {raw}");
        assert_eq!(v["error"]["details"]["field"], "params", "raw request: {raw}");
        assert!(v.get("result").is_none(), "raw request: {raw}");
    }

    // Unknown method keeps the id and reports UNKNOWN_METHOD with the method name.
    let v = parse_response(&engine, r#"{"id":"req-u","method":"findings.delete","params":{}}"#);
    assert_eq!(v["id"], "req-u");
    assert_eq!(v["error"]["code"], "UNKNOWN_METHOD");
    assert_eq!(v["error"]["details"]["method"], "findings.delete");

    // Unknown method names are rejected even before consent (no gate oracle leaks).
    let v = parse_response(&engine, r#"{"id":"req-u2","method":"scan.pause","params":{}}"#);
    assert_eq!(v["error"]["code"], "UNKNOWN_METHOD");
}

#[test]
fn null_params_are_accepted_for_empty_param_commands_after_consent() {
    let (engine, _sink, _dir) = open_engine("null-params");
    let v = parse_response(&engine, r#"{"id":"c1","method":"consents.grant","params":{"kind":"privacy_onboarding","text_id":"privacy.v1","text_version":"1.0","text_sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","subject_label":"Elif"}}"#);
    assert_eq!(v["id"], "c1");
    assert!(v.get("result").is_some(), "grant failed: {v}");

    for method in ["workspace.getActive", "consents.list", "kb.status", "settings.get", "scan.list", "runtime.stopAll"] {
        let raw = format!(r#"{{"id":"n-{method}","method":"{method}","params":null}}"#);
        let v = parse_response(&engine, &raw);
        assert_eq!(v["id"], format!("n-{method}"));
        assert!(v.get("result").is_some(), "{method} with null params: {v}");
    }

    // Processing command with null params fails validation (missing `path`), not the consent gate.
    let v = parse_response(&engine, r#"{"id":"n-detect","method":"workspace.detect","params":null}"#);
    assert_eq!(v["error"]["code"], "INVALID_PARAMS");
    assert_eq!(v["error"]["details"]["field"], "params");
}

// ---------------------------------------------------------------------------
// consents.* edge cases (#01)
// ---------------------------------------------------------------------------

#[test]
fn consents_grant_validates_boundaries_and_normalizes_the_digest() {
    let (engine, _sink, _dir) = open_engine("consent-edges");
    let base = |overrides: &[(&str, Value)]| -> Value {
        let mut params = json!({
            "kind": "privacy_onboarding",
            "text_id": "privacy.v1",
            "text_version": "1.0",
            "text_sha256": SHA,
            "subject_label": "Elif Kaya"
        });
        for (key, value) in overrides {
            params[*key] = value.clone();
        }
        params
    };
    let call = |overrides: &[(&str, Value)]| err(engine.call("consents.grant", base(overrides)));

    for (overrides, field) in [
        (vec![("text_id", json!("   "))], "text_id"),
        (vec![("text_version", json!("  "))], "text_version"),
        (vec![("text_sha256", json!("abc"))], "text_sha256"),
        (vec![("text_sha256", json!("g".repeat(64)))], "text_sha256"),
        (vec![("subject_label", json!(""))], "subject_label"),
        (vec![("subject_label", json!("a".repeat(201)))], "subject_label"),
        (vec![("kind", json!("d_activation_typo"))], "params"),
        (vec![("subject_label", json!(123))], "params"),
        (vec![("subject_label", json!(null))], "params"),
    ] {
        let e = call(&overrides);
        assert_eq!(e.code, ErrorCode::InvalidParams, "overrides: {overrides:?}");
        assert_eq!(
            e.details.as_ref().and_then(|d| d["field"].as_str()),
            Some(field),
            "overrides: {overrides:?} -> {e:?}"
        );
    }
    // `kind` missing, unknown field, and params omitted entirely are all INVALID_PARAMS.
    let mut no_kind = base(&[]);
    no_kind.as_object_mut().unwrap().remove("kind");
    assert_eq!(err(engine.call("consents.grant", no_kind)).code, ErrorCode::InvalidParams);
    assert_eq!(err(engine.call("consents.grant", base(&[("extra", json!(true))]))).code, ErrorCode::InvalidParams);
    assert_eq!(err(engine.call("consents.grant", json!({}))).code, ErrorCode::InvalidParams);
    // Nothing was persisted by the rejected calls.
    assert_eq!(ok(engine.call("consents.list", json!({})))["items"], json!([]));

    // The upper bound (200 chars) is accepted; an uppercase digest is normalized.
    let boundary = "ğ".repeat(200);
    let consent = ok(engine.call(
        "consents.grant",
        base(&[
            ("subject_label", json!(boundary)),
            ("text_sha256", json!(SHA.to_uppercase())),
        ]),
    ));
    assert_eq!(consent["subject_label"], boundary);
    assert_eq!(consent["text_sha256"], SHA, "digest stored lowercase");
    assert_eq!(consent["granted"], true);
    assert!(consent["revoked_at"].is_null());
}

#[test]
fn consent_revoke_is_idempotent_and_values_are_trimmed() {
    let (engine, _sink, _dir) = open_engine("consent-revoke");
    // Whitespace around text fields is trimmed before storage/validation.
    let consent = ok(engine.call(
        "consents.grant",
        json!({
            "kind": "privacy_onboarding",
            "text_id": "  privacy.v1  ",
            "text_version": " 1.0 ",
            "text_sha256": format!("  {SHA}  "),
            "subject_label": "  Elif Kaya  "
        }),
    ));
    assert_eq!(consent["text_id"], "privacy.v1");
    assert_eq!(consent["text_version"], "1.0");
    assert_eq!(consent["subject_label"], "Elif Kaya");
    let id = consent["id"].as_str().unwrap().to_string();

    let first = ok(engine.call("consents.revoke", json!({ "id": id })));
    assert_eq!(first["granted"], false);
    let revoked_at = first["revoked_at"].as_str().unwrap().to_string();

    // Revoking the same record twice is a no-op that returns the same record.
    let second = ok(engine.call("consents.revoke", json!({ "id": id })));
    assert_eq!(second["granted"], false);
    assert_eq!(second["revoked_at"], revoked_at);
    // Revoking with a missing id is validation, with an unknown id is CONSENT_NOT_FOUND.
    assert_eq!(err(engine.call("consents.revoke", json!({}))).code, ErrorCode::InvalidParams);
    assert_eq!(
        err(engine.call("consents.revoke", json!({ "id": "0193b7c4-0000-7000-8000-000000000000" }))).code,
        ErrorCode::ConsentNotFound
    );
    // Gate is re-armed after revoke; only one (revoked) record exists.
    assert_eq!(err(engine.call("scan.list", json!({}))).code, ErrorCode::ConsentRequired);
    let items = ok(engine.call("consents.list", json!({})));
    assert_eq!(items["items"].as_array().unwrap().len(), 1);
    assert_eq!(items["items"][0]["revoked_at"], revoked_at);
}

// ---------------------------------------------------------------------------
// workspace.* edge cases (#01)
// ---------------------------------------------------------------------------

#[test]
fn workspace_choose_rejects_bad_paths_without_side_effects() {
    let (engine, _sink, _dir) = open_engine("choose-edges");
    grant_privacy(&engine);
    let ghost = temp_data_dir("ghost-parent").join("does-not-exist");

    let missing = err(engine.call("workspace.choose", json!({ "path": ghost.to_string_lossy() })));
    assert_eq!(missing.code, ErrorCode::WorkspaceUnreadable);
    assert_eq!(missing.details.as_ref().unwrap()["reason"], "not_found");

    let file = err(engine.call("workspace.choose", json!({ "path": fixture("sample-dotnet/Siparis.sln") })));
    assert_eq!(file.code, ErrorCode::WorkspaceUnreadable);
    assert_eq!(file.details.as_ref().unwrap()["reason"], "not_a_directory");

    let empty = err(engine.call("workspace.choose", json!({ "path": "   " })));
    assert_eq!(empty.code, ErrorCode::InvalidParams);
    assert_eq!(empty.details.as_ref().unwrap()["field"], "path");

    let missing_param = err(engine.call("workspace.choose", json!({})));
    assert_eq!(missing_param.code, ErrorCode::InvalidParams);

    let extra = err(engine.call(
        "workspace.choose",
        json!({ "path": fixture("clean-dotnet"), "force": true }),
    ));
    assert_eq!(extra.code, ErrorCode::InvalidParams);

    // No workspace row and no active workspace were created by the rejected calls.
    assert!(ok(engine.call("workspace.getActive", json!({})))["workspace"].is_null());
    let boot = ok(engine.call("app.bootstrap", json!({})));
    assert!(boot["active_workspace"].is_null());
    assert_eq!(boot["consent_required"], false);

    // Same checks for workspace.detect: no side effects, no saved_workspace_id.
    assert_eq!(
        err(engine.call("workspace.detect", json!({ "path": ghost.to_string_lossy() }))).code,
        ErrorCode::WorkspaceUnreadable
    );
    assert!(ok(engine.call("workspace.getActive", json!({})))["workspace"].is_null());
}

// ---------------------------------------------------------------------------
// scan.* edge cases (#02)
// ---------------------------------------------------------------------------

#[test]
fn scan_start_defaults_to_passive_and_validates_params() {
    let (engine, _sink, dir) = open_engine("scan-params");
    grant_privacy(&engine);
    ok(engine.call("workspace.choose", json!({ "path": fixture("clean-dotnet") })));

    // `kind` omitted (and explicit `null`) defaults to passive and completes offline.
    let started = ok(engine.call("scan.start", json!({})));
    assert_eq!(started["status"], "completed");
    let dotnet_session = started["session_id"].as_str().unwrap().to_string();
    let explicit_null = ok(engine.call(
        "scan.start",
        json!({ "kind": null, "session_id": null, "parents": null }),
    ));
    assert_eq!(explicit_null["status"], "completed");
    assert_eq!(explicit_null["session_id"], dotnet_session);

    for (params, field) in [
        (json!({ "kind": "rescan" }), "kind"),
        (json!({ "kind": "active" }), "params"),
        (json!({ "kind": "passive", "parents": ["f-1"] }), "parents"),
        (json!({ "kind": "passive", "parents": "f-1" }), "params"),
        (json!({ "kind": "passive", "unknown": 1 }), "params"),
    ] {
        let e = err(engine.call("scan.start", params.clone()));
        assert_eq!(e.code, ErrorCode::InvalidParams, "params: {params}");
        assert_eq!(
            e.details.as_ref().and_then(|d| d["field"].as_str()),
            Some(field),
            "params: {params} -> {e:?}"
        );
    }

    // A session created in another workspace is rejected.
    ok(engine.call("workspace.choose", json!({ "path": fixture("clean-angular") })));
    let foreign = err(engine.call(
        "scan.start",
        json!({ "kind": "passive", "session_id": dotnet_session }),
    ));
    assert_eq!(foreign.code, ErrorCode::InvalidParams);
    assert_eq!(foreign.details.as_ref().unwrap()["field"], "session_id");

    // A session that is not active (completed) is rejected.
    ok(engine.call("scan.start", json!({ "kind": "passive" })));
    {
        let db = duyarga_store::Database::open(
            &dir.join("duyarga.db"),
            "2026-12-21T00:00:00.000Z",
        )
        .unwrap();
        let sid = dotnet_session.replace('\'', "");
        let changed = db
            .conn()
            .execute(
                &format!("UPDATE sessions SET status = 'completed', ended_at = '2026-12-21T00:00:00.000Z' WHERE id = '{sid}'"),
                [],
            )
            .unwrap();
        assert_eq!(changed, 1, "fixture update applied");
    }
    ok(engine.call("workspace.choose", json!({ "path": fixture("clean-dotnet") })));
    let inactive = err(engine.call(
        "scan.start",
        json!({ "kind": "passive", "session_id": dotnet_session }),
    ));
    assert_eq!(inactive.code, ErrorCode::InvalidParams);
    assert_eq!(inactive.details.as_ref().unwrap()["field"], "session_id");

    // Unknown session id is SESSION_NOT_FOUND.
    let unknown = err(engine.call(
        "scan.start",
        json!({ "kind": "passive", "session_id": "0193b7c4-0000-7000-8000-000000000000" }),
    ));
    assert_eq!(unknown.code, ErrorCode::SessionNotFound);
}

#[test]
fn scan_start_while_a_scan_is_running_is_rejected_with_scan_already_running() {
    let dir = temp_data_dir("already-running");
    let sink = Arc::new(Sink::default());
    let engine = Arc::new(Engine::open(&dir, sink.clone()).unwrap());
    grant_privacy(&engine);
    ok(engine.call("workspace.choose", json!({ "path": fixture("sample-dotnet") })));

    // Fire a second `scan.start` from inside the running scan's step-2 progress event.
    let hook_result: Arc<Mutex<Option<Response>>> = Arc::new(Mutex::new(None));
    {
        let engine_in_hook = engine.clone();
        let slot = hook_result.clone();
        sink.on_event(move |event| {
            if let Event::ScanProgress(progress) = event {
                if progress.current == 2 {
                    let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
                    if slot.is_none() {
                        *slot = Some(engine_in_hook.call("scan.start", json!({ "kind": "passive" })));
                    }
                }
            }
        });
    }

    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(started["status"], "completed");

    let hook_response = hook_result
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .expect("the hook fired at step 2");
    let rejected = err(hook_response);
    assert_eq!(rejected.code, ErrorCode::ScanAlreadyRunning);

    // The outer scan completed normally and is the only scan row; no findings were duplicated.
    let scans = ok(engine.call("scan.list", json!({ "limit": 200 })));
    let items = scans["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["scan_id"], started["scan_id"]);
    assert_eq!(items[0]["status"], "completed");
    assert_eq!(items[0]["findings_total"], 6);
    let findings = ok(engine.call("findings.list", json!({ "session_id": started["session_id"], "limit": 200 })));
    assert_eq!(findings["total"], 6);
}

#[test]
fn two_concurrent_scan_starts_cannot_both_run() {
    for attempt in 0..3 {
        let (engine, _sink, _dir) = open_engine(&format!("race-{attempt}"));
        grant_privacy(&engine);
        ok(engine.call("workspace.choose", json!({ "path": fixture("sample-dotnet") })));

        let barrier = Arc::new(Barrier::new(2));
        let mut handles = Vec::new();
        for _ in 0..2 {
            let engine = engine.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                engine.call("scan.start", json!({ "kind": "passive" }))
            }));
        }
        let results: Vec<Response> = handles
            .into_iter()
            .map(|handle| handle.join().expect("scan.start thread must not panic"))
            .collect();

        let completed = results
            .iter()
            .filter(|r| matches!(r, Response::Success { result, .. } if result["status"] == "completed"))
            .count();
        let rejected = results
            .iter()
            .filter(|r| matches!(r, Response::Failure { error, .. } if error.code == ErrorCode::ScanAlreadyRunning))
            .count();
        assert_eq!(
            completed, 1,
            "attempt {attempt}: exactly one scan may run; responses: {results:?}"
        );
        assert_eq!(
            rejected, 1,
            "attempt {attempt}: the other call must return SCAN_ALREADY_RUNNING; responses: {results:?}"
        );

        let scans = ok(engine.call("scan.list", json!({ "limit": 200 })));
        let items = scans["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "attempt {attempt}: only one scan row may exist");
        assert_eq!(items[0]["status"], "completed");
        assert_eq!(items[0]["findings_total"], 6, "attempt {attempt}: no duplicated findings");
    }
}

#[test]
fn scan_list_clamps_limit_and_rejects_invalid_params_and_cursors() {
    let (engine, _sink, _dir) = open_engine("scan-list-edges");
    grant_privacy(&engine);
    ok(engine.call("workspace.choose", json!({ "path": fixture("clean-angular") })));

    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.push(ok(engine.call("scan.start", json!({ "kind": "passive" })))["scan_id"].clone());
    }

    // limit 0 is clamped to 1 (one item + a cursor for the rest).
    let tiny = ok(engine.call("scan.list", json!({ "limit": 0 })));
    assert_eq!(tiny["items"].as_array().unwrap().len(), 1);
    assert!(tiny["next_cursor"].is_string());

    // Above the 200 cap is clamped to 200; all three scans come back in one page.
    for limit in [200u64, 201, 999, 100_000] {
        let page = ok(engine.call("scan.list", json!({ "limit": limit })));
        assert_eq!(page["items"].as_array().unwrap().len(), 3, "limit {limit}");
        assert!(page["next_cursor"].is_null(), "limit {limit}");
    }

    // Following the cursor from limit 1 walks every scan once, newest first.
    let mut seen: Vec<Value> = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..5 {
        let mut params = json!({ "limit": 1 });
        if let Some(c) = &cursor {
            params["cursor"] = json!(c);
        }
        let page = ok(engine.call("scan.list", params));
        seen.extend(page["items"].as_array().unwrap().iter().cloned());
        cursor = page["next_cursor"].as_str().map(|s| s.to_string());
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen.len(), 3);
    let seen_ids: Vec<&str> = seen.iter().map(|s| s["scan_id"].as_str().unwrap()).collect();
    let mut sorted_ids: Vec<&str> = ids.iter().map(|v| v.as_str().unwrap()).collect();
    sorted_ids.sort_unstable();
    let mut seen_sorted = seen_ids.clone();
    seen_sorted.sort_unstable();
    assert_eq!(seen_sorted, sorted_ids);

    // Invalid limit types / ranges and corrupt cursors are INVALID_PARAMS.
    for params in [
        json!({ "limit": -1 }),
        json!({ "limit": "50" }),
        json!({ "limit": 1.5 }),
        json!({ "limit": 4_294_967_296u64 }),
        json!({ "limit": null, "cursor": 5 }),
        json!({ "limit": 50, "extra": true }),
    ] {
        let e = err(engine.call("scan.list", params.clone()));
        assert_eq!(e.code, ErrorCode::InvalidParams, "params: {params} -> {e:?}");
    }
    for cursor in ["!!!bad!!!", "", "eyJub3QiOiJhIGN1cnNvciJ9"] {
        let e = err(engine.call("scan.list", json!({ "cursor": cursor })));
        assert_eq!(e.code, ErrorCode::InvalidParams, "cursor: {cursor} -> {e:?}");
        assert_eq!(e.details.as_ref().unwrap()["field"], "cursor", "cursor: {cursor}");
    }
}

#[test]
fn a_second_scan_in_the_same_session_appends_new_ids_without_touching_the_first() {
    let (engine, _sink, _dir) = open_engine("rescan-dupe");
    grant_privacy(&engine);
    ok(engine.call("workspace.choose", json!({ "path": fixture("sample-dotnet") })));

    let first = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    let second = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(first["session_id"], second["session_id"], "one open session per workspace");
    assert_ne!(first["scan_id"], second["scan_id"]);

    let first_summary = ok(engine.call("scan.summary", json!({ "scan_id": first["scan_id"] })));
    let second_summary = ok(engine.call("scan.summary", json!({ "scan_id": second["scan_id"] })));
    assert_eq!(first_summary["status"], "completed");
    assert_eq!(second_summary["status"], "completed");
    assert_eq!(first_summary["findings_total"], 6);
    assert_eq!(second_summary["findings_total"], 6, "each scan reports its own 6 findings");

    // This build does not dedupe/rescan yet (#08): both scans' findings are kept, all `open`,
    // every row with a distinct id and the session total is the sum (12).
    let list = ok(engine.call("findings.list", json!({ "session_id": first["session_id"], "limit": 200 })));
    assert_eq!(list["total"], 12);
    let items = list["items"].as_array().unwrap();
    assert!(items.iter().all(|i| i["status"] == "open"));
    let mut finding_ids: Vec<&str> = items.iter().map(|i| i["finding_id"].as_str().unwrap()).collect();
    finding_ids.sort_unstable();
    finding_ids.dedup();
    assert_eq!(finding_ids.len(), 12, "finding ids are unique");

    let counts = ok(engine.call("findings.counts", json!({ "session_id": first["session_id"] })));
    assert_eq!(counts["total"], 12);
    assert_eq!(counts["by_status"]["open"], 12);
    assert_eq!(counts["by_status"]["verified"], 0);
}

#[test]
fn zero_finding_and_unsupported_scans_keep_the_full_summary_vocabulary() {
    let (engine, _sink, _dir) = open_engine("zero-summary");
    grant_privacy(&engine);

    ok(engine.call("workspace.choose", json!({ "path": fixture("sample-unsupported") })));
    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(started["status"], "completed");
    let summary = ok(engine.call("scan.summary", json!({ "scan_id": started["scan_id"] })));
    assert_eq!(summary["findings_total"], 0);
    assert_eq!(summary["unsupported_files"], 1);
    assert_eq!(summary["by_class"], json!({ "active": 0, "code": 0, "dependency": 0, "secret": 0 }));
    assert_eq!(
        summary["by_severity"],
        json!({ "critical": 0, "high": 0, "medium": 0, "low": 0, "info": 0, "unknown": 0 })
    );
    // Zero-finding sessions still expose the fixed status/finding count shape.
    let counts = ok(engine.call("findings.counts", json!({ "session_id": started["session_id"] })));
    assert_eq!(counts["total"], 0);
    assert_eq!(
        counts["by_status"],
        json!({ "fixed_unverified": 0, "open": 0, "risk_accepted": 0, "untouched_user_decision": 0, "verified": 0 })
    );
    let list = ok(engine.call("findings.list", json!({ "session_id": started["session_id"] })));
    assert_eq!(list["items"], json!([]));
    assert_eq!(list["total"], 0);
    assert!(list["next_cursor"].is_null());

    // Clean fixture: zero findings, full summary, nothing unsupported.
    ok(engine.call("workspace.choose", json!({ "path": fixture("clean-dotnet") })));
    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    let summary = ok(engine.call("scan.summary", json!({ "scan_id": started["scan_id"] })));
    assert_eq!(summary["findings_total"], 0);
    assert_eq!(summary["unsupported_files"], 0);
    assert_eq!(summary["status"], "completed");
}

// ---------------------------------------------------------------------------
// startup robustness (#01 + #02 persistence)
// ---------------------------------------------------------------------------

#[test]
fn corrupt_or_unopenable_storage_fails_with_a_controlled_error() {
    // Data directory path is an existing file: Engine::open returns a DB error.
    let parent = temp_data_dir("data-dir-is-file");
    let file_path = parent.join("not-a-directory");
    fs::write(&file_path, b"x").unwrap();
    let sink = Arc::new(Sink::default());
    let err = match Engine::open(&file_path, sink.clone()) {
        Ok(_) => panic!("opening an engine on a file path must fail"),
        Err(e) => e,
    };
    assert_eq!(err.code, ErrorCode::DbError);

    // duyarga.db is corrupt bytes (not SQLite): controlled error, no panic.
    let dir = temp_data_dir("corrupt-db");
    fs::write(dir.join("duyarga.db"), b"this is definitely not a SQLite database file").unwrap();
    let err = match Engine::open(&dir, sink.clone()) {
        Ok(_) => panic!("opening a corrupt database must fail"),
        Err(e) => e,
    };
    assert!(
        matches!(err.code, ErrorCode::SchemaMigrationFailed | ErrorCode::DbError),
        "corrupt database must map to a canonical storage error, got: {err:?}"
    );
    assert!(!err.message.is_empty());

    // A valid database with a future schema is refused with SCHEMA_TOO_NEW (no downgrade).
    let dir = temp_data_dir("too-new-db");
    {
        let engine = Engine::open(&dir, sink.clone()).expect("fresh engine");
        let db_path = dir.join("duyarga.db");
        drop(engine);
        let db = duyarga_store::Database::open(&db_path, "2026-12-21T00:00:00.000Z").unwrap();
        db.conn()
            .execute("INSERT INTO schema_migrations (version, name, applied_at) VALUES (99, 'future', '2026-12-21T00:00:00.000Z')", [])
            .unwrap();
    }
    let err = match Engine::open(&dir, sink) {
        Ok(_) => panic!("a newer schema must not be opened"),
        Err(e) => e,
    };
    assert_eq!(err.code, ErrorCode::SchemaTooNew);
}

#[test]
fn corrupt_bundled_seed_kb_is_restored_on_next_open() {
    let (engine, _sink, dir) = open_engine("seed-heal");
    let kb_path = engine.kb_db_path().to_path_buf();
    drop(engine);
    fs::write(&kb_path, b"corrupted seed bytes").unwrap();

    let engine = Engine::open(&dir, Arc::new(Sink::default())).expect("seed KB is rewritten on open");
    let kb = ok(engine.call("kb.status", json!({})));
    assert_eq!(kb["active_version"], "2026.12.21");
    assert_eq!(kb["counts"], json!({ "advisories": 2, "kev": 0, "epss": 1 }));
    let bytes = fs::read(&kb_path).unwrap();
    assert!(bytes.starts_with(b"SQLite format 3\0"));
    // Audit events from the first engine are isolated per engine; this one starts clean.
    assert!(engine.kb_db_path().exists());
}
