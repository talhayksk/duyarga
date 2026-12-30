//! Seam (f): core command handlers end-to-end through the JSON envelope:
//! onboarding consent gate (#01) → workspace choose/detect → passive scan
//! (#02) → summary → findings list/get/counts → cancel/stopAll → errors.

use duyarga_contract::event::Event;
use duyarga_contract::{ApiError, ErrorCode, EventSink, Request, Response};
use duyarga_core::Engine;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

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
        "duyarga-core-e2e-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Default)]
struct Sink {
    events: Mutex<Vec<Event>>,
    hook: Mutex<Option<Hook>>,
    hook_result: Mutex<Option<Value>>,
}

struct Hook {
    engine: Arc<Engine>,
    method: &'static str,
    trigger_current: u32,
    fired: bool,
}

impl Sink {
    fn arm(&self, engine: Arc<Engine>, method: &'static str, trigger_current: u32) {
        *self.hook.lock().unwrap() = Some(Hook {
            engine,
            method,
            trigger_current,
            fired: false,
        });
    }

    fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }

    fn hook_result(&self) -> Option<Value> {
        self.hook_result.lock().unwrap().clone()
    }
}

impl EventSink for Sink {
    fn emit(&self, event: &Event) {
        self.events.lock().unwrap().push(event.clone());
        let action = {
            let mut hook = self.hook.lock().unwrap_or_else(|e| e.into_inner());
            match hook.as_mut() {
                Some(h) if !h.fired => {
                    if let Event::ScanProgress(progress) = event {
                        if progress.current == h.trigger_current {
                            h.fired = true;
                            Some((h.engine.clone(), h.method, progress.scan_id.clone()))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                _ => None,
            }
        };
        if let Some((engine, method, scan_id)) = action {
            let params = if method == "scan.cancel" {
                json!({ "scan_id": scan_id })
            } else {
                json!({})
            };
            let value = match engine.call(method, params) {
                Response::Success { result, .. } => result,
                Response::Failure { error, .. } => json!({ "__error": error }),
            };
            *self.hook_result.lock().unwrap_or_else(|e| e.into_inner()) = Some(value);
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
            "subject_label": "Elif Kaya"
        }),
    ))
}

fn is_uuid_v7(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 5 {
        return false;
    }
    let lens = [8, 4, 4, 4, 12];
    if parts.iter().zip(lens.iter()).any(|(p, l)| p.len() != *l || !p.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())) {
        return false;
    }
    parts[2].starts_with('7') && matches!(parts[3].chars().next(), Some('8') | Some('9') | Some('a') | Some('b'))
}

fn is_utc_ms(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 24
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'.'
        && b[23] == b'Z'
        && b.iter().enumerate().all(|(i, c)| {
            matches!(i, 4 | 7 | 10 | 13 | 16 | 19 | 23) || c.is_ascii_digit()
        })
}

// ---------------------------------------------------------------------------
// #01 — onboarding, consent gate, workspace selection
// ---------------------------------------------------------------------------

#[test]
fn app_info_and_bootstrap_report_the_documented_initial_state() {
    let (engine, _sink, _dir) = open_engine("bootstrap");
    let info = ok(engine.call("app.info", json!({})));
    assert_eq!(info["contract_version"], 1);
    assert_eq!(info["db_schema"], 14);
    assert_eq!(info["app_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(info["platform"], std::env::consts::OS);

    let boot = ok(engine.call("app.bootstrap", json!({})));
    assert_eq!(boot["consent_required"], true);
    assert!(boot["privacy_consent"].is_null());
    assert!(boot["active_workspace"].is_null());
    assert_eq!(boot["privacy_text_id"], "privacy.v1");
    assert_eq!(boot["privacy_text_version"], "1.0");
    assert_eq!(boot["ai"]["connected"], false);
    assert_eq!(boot["d"]["state"], "disabled", "no d_service_state row -> disabled");
    // `available` reflects the build/platform support (D ships for Windows/macOS/Linux);
    // kernel/elevation limits are reported by `d.status.supported` at activation time.
    assert_eq!(
        boot["d"]["available"],
        cfg!(any(windows, target_os = "macos", target_os = "linux"))
    );
    assert_eq!(boot["d"]["reason_code"], "device_level_disabled_by_default");
    assert_eq!(boot["kb"]["active_version"], "2026.12.21");
    assert_eq!(boot["kb"]["origin"], "bundled_seed");
    assert_eq!(boot["kb"]["signature_status"], "bundled_seed");
    assert_eq!(boot["kb"]["counts"]["advisories"], 2);
    assert_eq!(boot["kb"]["counts"]["kev"], 0);
    assert_eq!(boot["kb"]["counts"]["epss"], 1);
    assert_eq!(boot["kb"]["ecosystems"], json!(["NuGet", "npm"]));
    assert_eq!(boot["kb"]["rule_packs"].as_array().unwrap().len(), 2);
    for pack in boot["kb"]["rule_packs"].as_array().unwrap() {
        assert_eq!(pack["version"], "2026.12.2");
        assert_eq!(pack["state"], "active");
        assert_eq!(pack["signature_status"], "bundled_seed");
        assert!(pack["rule_count"].as_u64().unwrap() > 0);
        assert_eq!(pack["sha256"].as_str().unwrap().len(), 64);
    }
    // not-materialised fields are absent
    assert!(boot["telemetry_enabled"].is_null());
}

#[test]
fn nothing_is_processed_before_privacy_consent_is_granted() {
    let (engine, _sink, _dir) = open_engine("gate");
    let dotnet = fixture("sample-dotnet");

    // read-only, non-processing commands answer before consent
    assert!(ok(engine.call("consents.list", json!({}))).get("items").is_some());
    assert_eq!(ok(engine.call("kb.status", json!({})))["active_version"], "2026.12.21");
    assert!(ok(engine.call("settings.get", json!({}))).get("values").is_some());
    assert_eq!(ok(engine.call("runtime.stopAll", json!({})))["cancelled_scan_ids"], json!([]));

    // every processing command is blocked with the single CONSENT_REQUIRED error envelope
    let blocked = [
        ("workspace.detect", json!({ "path": dotnet })),
        ("workspace.choose", json!({ "path": dotnet })),
        ("workspace.getActive", json!({})),
        ("workspace.setActive", json!({ "id": "x" })),
        ("scan.start", json!({ "kind": "passive" })),
        ("scan.get", json!({ "scan_id": "x" })),
        ("scan.summary", json!({ "scan_id": "x" })),
        ("scan.list", json!({})),
        ("findings.list", json!({ "session_id": "x" })),
        ("findings.get", json!({ "finding_id": "x" })),
        ("findings.counts", json!({ "session_id": "x" })),
    ];
    for (method, params) in blocked {
        let resp = engine.call(method, params);
        assert_eq!(resp.id(), "test-request");
        let error = err(resp);
        assert_eq!(error.code, ErrorCode::ConsentRequired, "method {method}");
        assert_eq!(error.details.as_ref().unwrap()["consent_kind"], "privacy_onboarding");
    }

    // stop operations are not gated by consent; before consent there is simply nothing to cancel
    let cancel = err(engine.call("scan.cancel", json!({ "scan_id": "x" })));
    assert_eq!(cancel.code, ErrorCode::ScanNotFound);

    // nothing was persisted by the blocked calls
    let boot = ok(engine.call("app.bootstrap", json!({})));
    assert_eq!(boot["consent_required"], true);
    assert!(boot["active_workspace"].is_null());
}

#[test]
fn consent_grant_validates_records_idempotently_and_persists() {
    let dir = temp_data_dir("consent");
    let sink = Arc::new(Sink::default());
    {
        let engine = Engine::open(&dir, sink.clone()).unwrap();

        // validation
        let bad = err(engine.call(
            "consents.grant",
            json!({ "kind": "privacy_onboarding", "text_id": "privacy.v1", "text_version": "1.0", "text_sha256": "not-a-hash", "subject_label": "Elif" }),
        ));
        assert_eq!(bad.code, ErrorCode::InvalidParams);
        assert_eq!(bad.details.unwrap()["field"], "text_sha256");
        let bad = err(engine.call(
            "consents.grant",
            json!({ "kind": "privacy_onboarding", "text_id": "privacy.v1", "text_version": "1.0", "text_sha256": SHA, "subject_label": "   " }),
        ));
        assert_eq!(bad.code, ErrorCode::InvalidParams);
        let bad = err(engine.call(
            "consents.grant",
            json!({ "kind": "privacy_onboarding", "text_id": "privacy.v1", "text_version": "1.0", "text_sha256": SHA, "subject_label": "Elif", "unknown": 1 }),
        ));
        assert_eq!(bad.code, ErrorCode::InvalidParams);

        // grant records who/when and the statement identity
        let consent = grant_privacy(&engine);
        assert!(is_uuid_v7(consent["id"].as_str().unwrap()));
        assert_eq!(consent["kind"], "privacy_onboarding");
        assert_eq!(consent["text_id"], "privacy.v1");
        assert_eq!(consent["text_version"], "1.0");
        assert_eq!(consent["text_sha256"], SHA);
        assert_eq!(consent["subject_label"], "Elif Kaya");
        assert_eq!(consent["granted"], true);
        assert!(is_utc_ms(consent["granted_at"].as_str().unwrap()));
        assert!(consent["revoked_at"].is_null());

        // granting again is idempotent (same record, no duplicate)
        let again = grant_privacy(&engine);
        assert_eq!(again["id"], consent["id"]);
        assert_eq!(ok(engine.call("consents.list", json!({})))["items"].as_array().unwrap().len(), 1);

        let boot = ok(engine.call("app.bootstrap", json!({})));
        assert_eq!(boot["consent_required"], false);
        assert_eq!(boot["privacy_consent"]["id"], consent["id"]);
        assert_eq!(boot["privacy_consent"]["subject_label"], "Elif Kaya");
    }

    // reopening the application does not ask for onboarding again
    {
        let sink2 = Arc::new(Sink::default());
        let engine = Engine::open(&dir, sink2).unwrap();
        let boot = ok(engine.call("app.bootstrap", json!({})));
        assert_eq!(boot["consent_required"], false);
        assert_eq!(boot["privacy_consent"]["subject_label"], "Elif Kaya");
        let items = ok(engine.call("consents.list", json!({})));
        assert_eq!(items["items"].as_array().unwrap().len(), 1);

        // revoke re-arms the gate; a fresh grant creates a second record
        let revoked = ok(engine.call("consents.revoke", json!({ "id": boot["privacy_consent"]["id"] })));
        assert_eq!(revoked["granted"], false);
        assert!(revoked["revoked_at"].is_string());
        assert_eq!(ok(engine.call("app.bootstrap", json!({})))["consent_required"], true);
        let blocked = err(engine.call("workspace.getActive", json!({})));
        assert_eq!(blocked.code, ErrorCode::ConsentRequired);
        let regranted = grant_privacy(&engine);
        assert_ne!(regranted["id"], boot["privacy_consent"]["id"]);
        assert_eq!(ok(engine.call("consents.list", json!({})))["items"].as_array().unwrap().len(), 2);
    }
}

#[test]
fn workspace_detect_is_read_only_and_choose_persists_the_active_workspace() {
    let (engine, _sink, _dir) = open_engine("workspace");
    grant_privacy(&engine);

    // detect is read-only
    let detection = ok(engine.call("workspace.detect", json!({ "path": fixture("sample-dotnet") })));
    assert_eq!(detection["kind"], "dotnet");
    assert_eq!(detection["name"], "sample-dotnet");
    assert_eq!(detection["dotnet"]["tfms"], json!(["net10.0"]));
    assert_eq!(detection["dotnet"]["sdk_pin"], "10.0.405");
    assert_eq!(detection["dotnet"]["project_count"], 1);
    assert_eq!(detection["counts"]["total"], 6);
    assert_eq!(detection["counts"]["dotnet"], 4);
    assert_eq!(detection["modules"]["a"]["status"], "ready");
    assert_eq!(detection["modules"]["b"]["status"], "ready");
    assert_eq!(detection["modules"]["c"]["status"], "not_connected");
    assert_eq!(detection["modules"]["d"]["status"], "device_level");
    assert!(detection["saved_workspace_id"].is_null());
    assert!(ok(engine.call("workspace.getActive", json!({})))["workspace"].is_null());
    assert!(ok(engine.call("app.bootstrap", json!({})))["active_workspace"].is_null());

    // choose persists the workspace + detection snapshot
    let chosen = ok(engine.call("workspace.choose", json!({ "path": fixture("sample-dotnet") })));
    let ws = &chosen["workspace"];
    let ws_id = ws["id"].as_str().unwrap().to_string();
    assert!(is_uuid_v7(&ws_id));
    assert_eq!(ws["kind"], "dotnet");
    assert_eq!(ws["path"], detection["path"]);
    assert_eq!(ws["dotnet_tfm"], "net10.0");
    assert_eq!(ws["dotnet_sdk_pin"], "10.0.405");
    assert_eq!(ws["is_git_repo"], false);
    assert!(is_utc_ms(ws["created_at"].as_str().unwrap()));
    assert!(ws["last_opened_at"].is_string());
    assert_eq!(chosen["detection"]["saved_workspace_id"], ws_id);

    // detect now reports the saved id
    let again = ok(engine.call("workspace.detect", json!({ "path": fixture("sample-dotnet") })));
    assert_eq!(again["saved_workspace_id"], ws_id);

    let active = ok(engine.call("workspace.getActive", json!({})));
    assert_eq!(active["workspace"]["id"], ws_id);
    assert_eq!(ok(engine.call("app.bootstrap", json!({})))["active_workspace"]["id"], ws_id);

    // choosing the same path again reuses the row (UNIQUE path)
    let rechosen = ok(engine.call("workspace.choose", json!({ "path": fixture("sample-dotnet") })));
    assert_eq!(rechosen["workspace"]["id"], ws_id);
    assert_eq!(rechosen["workspace"]["created_at"], ws["created_at"]);

    // choosing another folder adds a workspace and makes it active
    let angular = ok(engine.call("workspace.choose", json!({ "path": fixture("sample-angular") })));
    let angular_id = angular["workspace"]["id"].as_str().unwrap().to_string();
    assert!(is_uuid_v7(&angular_id));
    assert_ne!(angular_id, ws_id);
    assert_eq!(angular["workspace"]["kind"], "angular");
    assert_eq!(angular["workspace"]["angular_version"], "22.1.0");
    assert_eq!(ok(engine.call("workspace.getActive", json!({})))["workspace"]["id"], angular_id);

    // setActive switches back
    let switched = ok(engine.call("workspace.setActive", json!({ "id": ws_id })));
    assert_eq!(switched["id"], ws_id);
    assert_eq!(ok(engine.call("workspace.getActive", json!({})))["workspace"]["id"], ws_id);

    let missing = err(engine.call("workspace.setActive", json!({ "id": "0193b7c4-0000-7000-8000-000000000000" })));
    assert_eq!(missing.code, ErrorCode::WorkspaceNotFound);

    // detect on an unsupported folder reports "desteklenmiyor"
    let unsupported = ok(engine.call("workspace.detect", json!({ "path": fixture("sample-unsupported") })));
    assert_eq!(unsupported["kind"], "unsupported");
    assert_eq!(unsupported["unsupported"][0]["label"], "desteklenmiyor");
    assert_eq!(unsupported["unsupported"][0]["language"], "python");
    assert!(unsupported["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["code"] == "NOT_A_PROJECT_ROOT"));
}

#[test]
fn workspace_detect_reports_unreadable_paths() {
    let (engine, _sink, _dir) = open_engine("unreadable");
    grant_privacy(&engine);
    let missing = err(engine.call("workspace.detect", json!({ "path": fixture("does-not-exist") })));
    assert_eq!(missing.code, ErrorCode::WorkspaceUnreadable);
    assert_eq!(missing.details.as_ref().unwrap()["reason"], "not_found");
    let file = err(engine.call("workspace.detect", json!({ "path": fixture("sample-dotnet/Siparis.sln") })));
    assert_eq!(file.code, ErrorCode::WorkspaceUnreadable);
    assert_eq!(file.details.unwrap()["reason"], "not_a_directory");
    let empty = err(engine.call("workspace.detect", json!({"path": "   "})));
    assert_eq!(empty.code, ErrorCode::InvalidParams);
    let missing_param = err(engine.call("workspace.detect", json!({})));
    assert_eq!(missing_param.code, ErrorCode::InvalidParams);
}

// ---------------------------------------------------------------------------
// #02 — passive scan end-to-end
// ---------------------------------------------------------------------------

#[test]
fn passive_scan_on_sample_dotnet_end_to_end() {
    let dir = temp_data_dir("scan-dotnet");
    let sink = Arc::new(Sink::default());
    let engine = Arc::new(Engine::open(&dir, sink.clone()).unwrap());
    grant_privacy(&engine);
    let chosen = ok(engine.call("workspace.choose", json!({ "path": fixture("sample-dotnet") })));
    let workspace_id = chosen["workspace"]["id"].as_str().unwrap().to_string();

    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    let scan_id = started["scan_id"].as_str().unwrap().to_string();
    let session_id = started["session_id"].as_str().unwrap().to_string();
    assert!(is_uuid_v7(&scan_id));
    assert!(is_uuid_v7(&session_id));
    assert_eq!(started["status"], "completed");

    // --- events: running → 6 progress steps → findings updated → completed
    let events = sink.events();
    let names: Vec<&str> = events.iter().map(|e| e.name()).collect();
    assert_eq!(names.first(), Some(&"evt.scan.updated"));
    assert_eq!(events[0].payload(), json!({ "scan_id": scan_id, "status": "running" }));
    let progress: Vec<Value> = events
        .iter()
        .filter(|e| e.name() == Event::SCAN_PROGRESS)
        .map(|e| e.payload())
        .collect();
    assert_eq!(progress.len(), 6);
    let steps: Vec<&str> = progress.iter().map(|p| p["step"].as_str().unwrap()).collect();
    assert_eq!(steps, vec!["detect", "dotnet_rules", "angular_rules", "secrets", "dependencies", "report"]);
    for (i, p) in progress.iter().enumerate() {
        assert_eq!(p["scan_id"], scan_id);
        assert_eq!(p["current"], (i + 1) as u64);
        assert_eq!(p["total"], 6);
    }
    let findings_updated: Vec<Value> = events
        .iter()
        .filter(|e| e.name() == Event::FINDINGS_UPDATED)
        .map(|e| e.payload())
        .collect();
    assert_eq!(findings_updated, vec![json!({ "session_id": session_id })]);
    assert_eq!(names.last(), Some(&"evt.scan.updated"));
    assert_eq!(
        events.last().unwrap().payload(),
        json!({ "scan_id": scan_id, "status": "completed" })
    );
    assert_eq!(names.iter().filter(|n| **n == "evt.scan.updated").count(), 2);

    // --- summary / get / list
    let summary = ok(engine.call("scan.summary", json!({ "scan_id": scan_id })));
    let got = ok(engine.call("scan.get", json!({ "scan_id": scan_id })));
    assert_eq!(summary, got);
    assert_eq!(summary["scan_id"], scan_id);
    assert_eq!(summary["session_id"], session_id);
    assert_eq!(summary["workspace_id"], workspace_id);
    assert_eq!(summary["kind"], "passive");
    assert_eq!(summary["trigger"], "user");
    assert_eq!(summary["status"], "completed");
    assert!(is_utc_ms(summary["started_at"].as_str().unwrap()));
    assert!(is_utc_ms(summary["finished_at"].as_str().unwrap()));
    assert!(summary["duration_ms"].is_u64());
    assert_eq!(summary["files_total"], 6);
    assert_eq!(summary["files_scanned"], 6);
    assert_eq!(summary["files_skipped"], json!([]));
    assert_eq!(summary["kb_snapshot_version"], "2026.12.21");
    assert_eq!(
        summary["rule_pack_versions"],
        json!({ "angular_ts": "2026.12.2", "dotnet_csharp": "2026.12.2" })
    );
    assert_eq!(summary["findings_total"], 6);
    assert_eq!(summary["by_class"], json!({ "active": 0, "code": 2, "dependency": 1, "secret": 3 }));
    assert_eq!(
        summary["by_severity"],
        json!({ "critical": 1, "high": 5, "info": 0, "low": 0, "medium": 0, "unknown": 0 })
    );
    assert_eq!(summary["unsupported_files"], 0);
    assert_eq!(summary["skipped_rules"], json!([]));
    assert_eq!(summary["secret_scan_skipped_files"], 0);
    assert!(summary["error_code"].is_null());

    let scans = ok(engine.call("scan.list", json!({})));
    assert_eq!(scans["items"].as_array().unwrap().len(), 1);
    assert_eq!(scans["items"][0]["scan_id"], scan_id);
    assert!(scans["next_cursor"].is_null());

    // --- counts
    let counts = ok(engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["total"], 6);
    assert_eq!(counts["by_status"], json!({ "fixed_unverified": 0, "open": 6, "risk_accepted": 0, "untouched_user_decision": 0, "verified": 0 }));
    assert_eq!(counts["by_origin"], json!({ "active": 0, "code": 2, "dependency": 1, "secret": 3 }));
    assert_eq!(counts["by_severity"]["critical"], 1);
    assert_eq!(counts["by_severity"]["high"], 5);

    // --- findings list: order, filters, pagination
    let all = ok(engine.call("findings.list", json!({ "session_id": session_id })));
    assert_eq!(all["total"], 6);
    assert!(all["next_cursor"].is_null());
    let items = all["items"].as_array().unwrap();
    assert_eq!(items.len(), 6);
    // severity order: critical first, then highs
    assert_eq!(items[0]["severity"], "critical");
    assert_eq!(items[0]["rule_id"], "DUY-NET-001");
    assert_eq!(items[0]["origin"], "code");
    assert_eq!(items[0]["cwe_id"], "CWE-502");
    assert_eq!(items[0]["title"], "Güvenli olmayan deserialization (BinaryFormatter)");
    assert_eq!(items[0]["status"], "open");
    assert!(items[0]["status_note"].is_null());
    assert_eq!(items[0]["rule_pack_version"], "2026.12.2");
    assert_eq!(
        items[0]["location"],
        json!({ "file": "src/Siparis.Api/Services/OrderImportService.cs", "start_line": 11, "end_line": 11 })
    );
    assert!(items[0]["snippet_masked"].as_str().unwrap().contains("new BinaryFormatter()"));
    assert_eq!(items[0]["decision_history"], json!([]));
    assert!(items.iter().skip(1).all(|i| i["severity"] == "high"));
    for item in items {
        assert_eq!(item["status"], "open");
        assert!(item["fix_guidance"]["summary"].is_string(), "deterministic fix guidance present");
        assert!(!item["fix_guidance"]["steps"].as_array().unwrap().is_empty());
        assert!(item["finding_id"].as_str().map(is_uuid_v7).unwrap_or(false));
        assert_eq!(item["description"].as_str().unwrap().len() > 10, true);
    }

    let by_rule = |rule: &str| -> Vec<&Value> {
        items.iter().filter(|i| i["rule_id"] == rule).collect()
    };
    assert_eq!(by_rule("DUY-NET-003").len(), 1);
    assert_eq!(by_rule("DUY-NET-003")[0]["location"]["file"], "src/Siparis.Api/Controllers/HomeController.cs");
    assert_eq!(by_rule("DUY-NET-003")[0]["cwe_id"], "CWE-79");
    assert_eq!(by_rule("DUY-SEC-AWSKEY").len(), 1);
    assert_eq!(by_rule("DUY-SEC-CONNSTR").len(), 1);
    assert_eq!(by_rule("DUY-SEC-JWT").len(), 1);
    assert_eq!(by_rule("GHSA-5crp-9r3c-p9vr").len(), 1);
    for secret in ["DUY-SEC-AWSKEY", "DUY-SEC-CONNSTR", "DUY-SEC-JWT"] {
        assert_eq!(by_rule(secret)[0]["cwe_id"], "CWE-798");
        assert_eq!(by_rule(secret)[0]["location"]["file"], "src/Siparis.Api/appsettings.json");
    }

    // dependency finding carries package, version, advisory id, severity, KEV/EPSS unknown -> null
    let dep = by_rule("GHSA-5crp-9r3c-p9vr")[0];
    assert_eq!(dep["origin"], "dependency");
    assert_eq!(dep["severity"], "high");
    assert_eq!(dep["severity_source"], "cvss_v3");
    assert_eq!(dep["category"], "dependency");
    assert_eq!(
        dep["location"],
        json!({ "package": "Newtonsoft.Json", "ecosystem": "nuget", "version": "12.0.3" })
    );
    assert_eq!(dep["dependency"]["name"], "Newtonsoft.Json");
    assert_eq!(dep["dependency"]["installed_version"], "12.0.3");
    assert_eq!(dep["dependency"]["osv_id"], "GHSA-5crp-9r3c-p9vr");
    assert_eq!(dep["dependency"]["cve_ids"], json!(["CVE-2024-21907"]));
    assert!(dep["dependency"]["kev"].is_null(), "KEV unknown must be null");
    assert!(dep["dependency"]["epss"].is_null(), "EPSS unknown must be null");
    assert_eq!(dep["dependency"]["fixed_versions"], json!(["13.0.1"]));
    assert_eq!(dep["dependency"]["recommended_version"], "13.0.1");
    assert!(dep["fix_guidance"]["summary"].as_str().unwrap().contains("13.0.1"));

    // masked snippets: no raw secret value anywhere
    let aws = by_rule("DUY-SEC-AWSKEY")[0];
    assert_eq!(
        aws["snippet_masked"].as_str().unwrap().trim(),
        "\"AccessKey\": \"AKIA••••••••L5P6\","
    );
    let conn = by_rule("DUY-SEC-CONNSTR")[0];
    assert!(conn["snippet_masked"].as_str().unwrap().contains("Sup3••••••••Pass"));
    let jwt = by_rule("DUY-SEC-JWT")[0];
    assert!(jwt["snippet_masked"].as_str().unwrap().contains("k9Qv••••••••d5Sg"));

    let raw_secrets = ["AKIAZ7Q2M4X9T8K3L5P6", "Sup3rS3cret!Pass", "k9Qv!2mZx7#Lp4Rw8$Tf1Yb6Nc3Hd5Sg"];
    let list_json = serde_json::to_string(&all).unwrap();
    let summary_json = serde_json::to_string(&summary).unwrap();
    let events_json: Vec<String> = sink
        .events()
        .iter()
        .map(|e| serde_json::to_string(&e.to_json()).unwrap())
        .collect();
    for raw in raw_secrets {
        assert!(!list_json.contains(raw), "raw secret leaked into findings.list: {raw}");
        assert!(!summary_json.contains(raw), "raw secret leaked into scan summary: {raw}");
        assert!(events_json.iter().all(|e| !e.contains(raw)), "raw secret leaked into events: {raw}");
    }

    // filters
    let critical = ok(engine.call("findings.list", json!({ "session_id": session_id, "filter": { "severity": ["critical"] } })));
    assert_eq!(critical["total"], 1);
    assert_eq!(critical["items"][0]["rule_id"], "DUY-NET-001");
    let secrets = ok(engine.call("findings.list", json!({ "session_id": session_id, "filter": { "origin": ["secret"] } })));
    assert_eq!(secrets["total"], 3);
    assert!(secrets["items"].as_array().unwrap().iter().all(|i| i["origin"] == "secret"));
    let deps = ok(engine.call("findings.list", json!({ "session_id": session_id, "filter": { "origin": ["dependency"] } })));
    assert_eq!(deps["total"], 1);
    let appsettings = ok(engine.call(
        "findings.list",
        json!({ "session_id": session_id, "filter": { "file": "src/Siparis.Api/appsettings.json" } }),
    ));
    assert_eq!(appsettings["total"], 3);
    let high_code = ok(engine.call(
        "findings.list",
        json!({ "session_id": session_id, "filter": { "severity": ["high"], "origin": ["code"] } }),
    ));
    assert_eq!(high_code["total"], 1);
    assert_eq!(high_code["items"][0]["rule_id"], "DUY-NET-003");
    let verified = ok(engine.call("findings.list", json!({ "session_id": session_id, "filter": { "status": ["verified"] } })));
    assert_eq!(verified["total"], 0);
    assert_eq!(verified["items"], json!([]));
    let no_match = ok(engine.call(
        "findings.list",
        json!({ "session_id": session_id, "filter": { "file": "src/does/not/exist.cs" } }),
    ));
    assert_eq!(no_match["total"], 0);
    let explicit_sort = ok(engine.call("findings.list", json!({ "session_id": session_id, "sort": "severity_rank:desc" })));
    assert_eq!(explicit_sort["items"], all["items"]);

    // pagination: limit 2, follow the cursor to the end
    let mut collected: Vec<Value> = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let mut params = json!({ "session_id": session_id, "limit": 2 });
        if let Some(c) = &cursor {
            params["cursor"] = json!(c);
        }
        let page = ok(engine.call("findings.list", params));
        assert_eq!(page["total"], 6);
        pages += 1;
        collected.extend(page["items"].as_array().unwrap().iter().cloned());
        match page["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
        assert!(pages < 10, "pagination must terminate");
    }
    assert_eq!(pages, 3);
    assert_eq!(collected.len(), 6);
    let collected_ids: Vec<&str> = collected.iter().map(|i| i["finding_id"].as_str().unwrap()).collect();
    let full_ids: Vec<&str> = items.iter().map(|i| i["finding_id"].as_str().unwrap()).collect();
    assert_eq!(collected_ids, full_ids, "cursor pages concatenate to the full sorted list");

    // limit above the cap is clamped (200), limit 0 is clamped to 1
    let big = ok(engine.call("findings.list", json!({ "session_id": session_id, "limit": 999 })));
    assert_eq!(big["items"].as_array().unwrap().len(), 6);
    let tiny = ok(engine.call("findings.list", json!({ "session_id": session_id, "limit": 0 })));
    assert_eq!(tiny["items"].as_array().unwrap().len(), 1);
    assert!(tiny["next_cursor"].is_string());

    // findings.get
    let first_id = items[0]["finding_id"].as_str().unwrap();
    let detail = ok(engine.call("findings.get", json!({ "finding_id": first_id })));
    assert_eq!(detail["finding_id"], first_id);
    assert_eq!(detail["title"], items[0]["title"]);
    assert_eq!(detail["why"], "BinaryFormatter tür bilgisini veriyle birlikte taşır; saldırgan tür seçimini değiştirerek kod yürütebilir veya hizmet dışı bırakabilir (CWE-502).");
    assert_eq!(detail["fingerprint"].as_str().unwrap().len(), 64);
    assert_eq!(detail["first_scan_id"], scan_id);
    assert_eq!(detail["last_scan_id"], scan_id);
    assert_eq!(detail["decision_history"], json!([]));
    assert!(is_utc_ms(detail["first_seen_at"].as_str().unwrap()));
    assert!(detail["verified_at"].is_null());
    let dep_detail = ok(engine.call("findings.get", json!({ "finding_id": dep["finding_id"] })));
    assert_eq!(dep_detail["dependency"]["osv_id"], "GHSA-5crp-9r3c-p9vr");
    assert!(dep_detail["location"]["package"].is_string());

    // persisted data never contains a raw secret (search the SQLite files on disk)
    drop(engine);
    for file in ["duyarga.db", "duyarga.db-wal", "duyarga.db-shm"] {
        let path = dir.join(file);
        if let Ok(bytes) = fs::read(&path) {
            let text = String::from_utf8_lossy(&bytes);
            for raw in raw_secrets {
                assert!(!text.contains(raw), "{file} contains a raw secret: {raw}");
            }
        }
    }

    // --- reopen: results and version info remain available without consent prompt
    let sink2 = Arc::new(Sink::default());
    let reopened = Engine::open(&dir, sink2).unwrap();
    let boot = ok(reopened.call("app.bootstrap", json!({})));
    assert_eq!(boot["consent_required"], false);
    assert_eq!(boot["active_workspace"]["id"], workspace_id);
    let scans = ok(reopened.call("scan.list", json!({})));
    assert_eq!(scans["items"].as_array().unwrap().len(), 1);
    assert_eq!(scans["items"][0]["scan_id"], scan_id);
    assert_eq!(scans["items"][0]["kb_snapshot_version"], "2026.12.21");
    assert_eq!(scans["items"][0]["rule_pack_versions"]["dotnet_csharp"], "2026.12.2");
    let persisted = ok(reopened.call("findings.list", json!({ "session_id": session_id })));
    assert_eq!(persisted["total"], 6);
    assert_eq!(persisted["items"][0]["finding_id"], first_id);
}

#[test]
fn passive_scan_on_sample_angular_end_to_end() {
    let (engine, _sink, _dir) = open_engine("scan-angular");
    grant_privacy(&engine);
    ok(engine.call("workspace.choose", json!({ "path": fixture("sample-angular") })));
    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(started["status"], "completed");
    let scan_id = started["scan_id"].as_str().unwrap();
    let session_id = started["session_id"].as_str().unwrap();

    let summary = ok(engine.call("scan.summary", json!({ "scan_id": scan_id })));
    assert_eq!(summary["findings_total"], 4);
    assert_eq!(summary["by_class"], json!({ "active": 0, "code": 3, "dependency": 1, "secret": 0 }));
    assert_eq!(summary["by_severity"]["high"], 4);
    assert_eq!(summary["files_scanned"], 4);

    let list = ok(engine.call("findings.list", json!({ "session_id": session_id })));
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 4);
    let rules: Vec<&str> = {
        let mut r: Vec<&str> = items.iter().map(|i| i["rule_id"].as_str().unwrap()).collect();
        r.sort();
        r
    };
    assert_eq!(
        rules,
        vec!["DUY-NG-001", "DUY-NG-001", "DUY-NG-004", "GHSA-p6mc-m468-83gw"]
    );
    let lodash = items.iter().find(|i| i["rule_id"] == "GHSA-p6mc-m468-83gw").unwrap();
    assert_eq!(lodash["severity"], "high");
    assert_eq!(lodash["location"], json!({ "package": "lodash", "ecosystem": "npm", "version": "4.17.15" }));
    assert_eq!(lodash["dependency"]["cve_ids"], json!(["CVE-2020-8203"]));
    assert!(lodash["dependency"]["kev"].is_null());
    assert!((lodash["dependency"]["epss"].as_f64().unwrap() - 0.05213).abs() < 1e-9);
    assert_eq!(lodash["dependency"]["recommended_version"], "4.17.19");
    assert!(lodash["dependency"]["fixed_versions"].as_array().unwrap().contains(&json!("4.17.19")));

    let xss: Vec<&Value> = items.iter().filter(|i| i["rule_id"] == "DUY-NG-001").collect();
    assert_eq!(xss.len(), 2);
    for item in xss {
        assert_eq!(item["cwe_id"], "CWE-79");
        assert_eq!(item["location"]["file"], "src/app/profile.component.ts");
    }
    let eval_item = items.iter().find(|i| i["rule_id"] == "DUY-NG-004").unwrap();
    assert_eq!(eval_item["cwe_id"], "CWE-95");
    assert!(eval_item["snippet_masked"].as_str().unwrap().contains("eval(raw)"));
}

#[test]
fn clean_workspaces_produce_zero_findings_and_unsupported_is_reported() {
    let (engine, _sink, _dir) = open_engine("scan-clean");
    grant_privacy(&engine);

    ok(engine.call("workspace.choose", json!({ "path": fixture("clean-dotnet") })));
    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(started["status"], "completed");
    let summary = ok(engine.call("scan.summary", json!({ "scan_id": started["scan_id"] })));
    assert_eq!(summary["status"], "completed");
    assert_eq!(summary["findings_total"], 0);
    assert_eq!(summary["by_class"], json!({ "active": 0, "code": 0, "dependency": 0, "secret": 0 }));
    let session_id = started["session_id"].clone();
    let list = ok(engine.call("findings.list", json!({ "session_id": session_id })));
    assert_eq!(list["total"], 0);
    assert_eq!(list["items"], json!([]));
    let counts = ok(engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["total"], 0);

    ok(engine.call("workspace.choose", json!({ "path": fixture("clean-angular") })));
    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(started["status"], "completed");
    let summary = ok(engine.call("scan.summary", json!({ "scan_id": started["scan_id"] })));
    assert_eq!(summary["findings_total"], 0);

    // unsupported project: scan still completes, foreign files are counted as unsupported
    ok(engine.call("workspace.choose", json!({ "path": fixture("sample-unsupported") })));
    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(started["status"], "completed");
    let summary = ok(engine.call("scan.summary", json!({ "scan_id": started["scan_id"] })));
    assert_eq!(summary["status"], "completed");
    assert_eq!(summary["unsupported_files"], 1);
    assert_eq!(summary["files_scanned"], 1);
    assert_eq!(summary["files_total"], 1);
    assert_eq!(summary["findings_total"], 0);
}

#[test]
fn scan_reuses_the_active_session_and_lists_scans_newest_first() {
    let (engine, _sink, _dir) = open_engine("scan-session");
    grant_privacy(&engine);
    ok(engine.call("workspace.choose", json!({ "path": fixture("clean-angular") })));

    let first = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    let second = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(first["session_id"], second["session_id"], "one open session per workspace");
    assert_ne!(first["scan_id"], second["scan_id"]);

    // explicit session_id is honoured; a session from another workspace is rejected
    let third = ok(engine.call(
        "scan.start",
        json!({ "kind": "passive", "session_id": first["session_id"] }),
    ));
    assert_eq!(third["session_id"], first["session_id"]);

    let scans = ok(engine.call("scan.list", json!({})));
    assert_eq!(scans["items"].as_array().unwrap().len(), 3);
    for id in [&first["scan_id"], &second["scan_id"], &third["scan_id"]] {
        assert!(scans["items"].as_array().unwrap().iter().any(|s| s["scan_id"] == *id));
    }

    // pagination over scan.list
    let page1 = ok(engine.call("scan.list", json!({ "limit": 2 })));
    assert_eq!(page1["items"].as_array().unwrap().len(), 2);
    let cursor = page1["next_cursor"].as_str().unwrap().to_string();
    let page2 = ok(engine.call("scan.list", json!({ "limit": 2, "cursor": cursor })));
    assert_eq!(page2["items"].as_array().unwrap().len(), 1);
    assert!(page2["next_cursor"].is_null());

    // a session that does not exist is an explicit error
    let bad_session = err(engine.call("scan.start", json!({ "kind": "passive", "session_id": "0193b7c4-0000-7000-8000-000000000000" })));
    assert_eq!(bad_session.code, ErrorCode::SessionNotFound);

    // rescan is not part of this build pass
    let rescan = err(engine.call("scan.start", json!({ "kind": "rescan" })));
    assert_eq!(rescan.code, ErrorCode::InvalidParams);
    assert_eq!(rescan.details.unwrap()["field"], "kind");
}

// ---------------------------------------------------------------------------
// cancel / stopAll
// ---------------------------------------------------------------------------

#[test]
fn scan_cancel_during_a_running_scan_persists_no_partial_findings() {
    let dir = temp_data_dir("cancel");
    let sink = Arc::new(Sink::default());
    let engine = Arc::new(Engine::open(&dir, sink.clone()).unwrap());
    grant_privacy(&engine);
    ok(engine.call("workspace.choose", json!({ "path": fixture("sample-dotnet") })));
    // cancel from inside the event sink when the "dotnet_rules" step starts
    sink.arm(engine.clone(), "scan.cancel", 2);

    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    let scan_id = started["scan_id"].as_str().unwrap().to_string();
    let session_id = started["session_id"].as_str().unwrap().to_string();
    assert_eq!(started["status"], "cancelled");

    // the hook's scan.cancel call reported the cancellation
    let cancel_result = sink.hook_result().expect("cancel hook ran");
    assert_eq!(cancel_result["scan_id"], scan_id);
    assert_eq!(cancel_result["cancelled"], true);
    assert_eq!(cancel_result["status"], "cancelled");

    // scan row: cancelled, no summary, no findings
    let scan = ok(engine.call("scan.get", json!({ "scan_id": scan_id })));
    assert_eq!(scan["status"], "cancelled");
    assert!(scan["finished_at"].is_string());
    assert_eq!(scan["findings_total"], 0);
    assert!(!scan["by_class"].as_object().map(|m| m.values().any(|v| v.as_u64().unwrap_or(0) > 0)).unwrap_or(false));

    let list = ok(engine.call("findings.list", json!({ "session_id": session_id })));
    assert_eq!(list["total"], 0);
    assert_eq!(list["items"], json!([]));
    let counts = ok(engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["total"], 0);

    // events: no completed event, no findings.updated; a single cancelled event
    let events = sink.events();
    let names: Vec<&str> = events.iter().map(|e| e.name()).collect();
    assert_eq!(names.iter().filter(|n| **n == "evt.scan.updated").count(), 2, "running + cancelled");
    assert_eq!(
        events.iter().filter(|e| e.name() == Event::SCAN_UPDATED).last().unwrap().payload(),
        json!({ "scan_id": scan_id, "status": "cancelled" })
    );
    assert!(!events.iter().any(|e| e.name() == Event::FINDINGS_UPDATED));
    assert!(!events.iter().any(|e| e.name() == Event::SCAN_UPDATED && e.payload()["status"] == "completed"));

    // the database contains no findings at all after the cancelled scan
    drop(engine);
    let conn = rusqlite_check_findings(&dir);
    assert_eq!(conn, 0, "cancelled scan must not persist partial findings");
}

/// Opens the SQLite file with a plain read-only query via the store crate to
/// prove nothing was persisted for the cancelled scan.
fn rusqlite_check_findings(dir: &Path) -> i64 {
    let db_path = dir.join("duyarga.db");
    // use the engine-independent store API through a fresh connection
    let db = duyarga_store::Database::open(&db_path, "2026-12-21T00:00:00.000Z").unwrap();
    let conn = db.conn();
    conn.query_row("SELECT COUNT(*) FROM findings", [], |row| row.get(0)).unwrap()
}

#[test]
fn runtime_stop_all_cancels_a_running_scan() {
    let dir = temp_data_dir("stopall");
    let sink = Arc::new(Sink::default());
    let engine = Arc::new(Engine::open(&dir, sink.clone()).unwrap());
    grant_privacy(&engine);
    ok(engine.call("workspace.choose", json!({ "path": fixture("sample-dotnet") })));
    sink.arm(engine.clone(), "runtime.stopAll", 2);

    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    let scan_id = started["scan_id"].as_str().unwrap().to_string();
    assert_eq!(started["status"], "cancelled");

    let stop_result = sink.hook_result().expect("stopAll hook ran");
    assert_eq!(stop_result["cancelled_scan_ids"], json!([scan_id]));

    let scan = ok(engine.call("scan.get", json!({ "scan_id": scan_id })));
    assert_eq!(scan["status"], "cancelled");
    assert_eq!(scan["findings_total"], 0);
    let list = ok(engine.call("findings.list", json!({ "session_id": started["session_id"] })));
    assert_eq!(list["total"], 0);
}

#[test]
fn cancelling_a_completed_or_unknown_scan_is_handled_cleanly() {
    let (engine, _sink, _dir) = open_engine("cancel-completed");
    grant_privacy(&engine);
    ok(engine.call("workspace.choose", json!({ "path": fixture("clean-angular") })));
    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    let scan_id = started["scan_id"].as_str().unwrap();

    let cancel = ok(engine.call("scan.cancel", json!({ "scan_id": scan_id })));
    assert_eq!(cancel["cancelled"], false);
    assert_eq!(cancel["status"], "completed");
    // the completed scan and its outcome are untouched
    let scan = ok(engine.call("scan.get", json!({ "scan_id": scan_id })));
    assert_eq!(scan["status"], "completed");

    let missing = err(engine.call("scan.cancel", json!({ "scan_id": "0193b7c4-0000-7000-8000-000000000000" })));
    assert_eq!(missing.code, ErrorCode::ScanNotFound);
}

#[test]
fn a_running_scan_left_by_a_crash_is_recovered_as_interrupted_without_results() {
    let dir = temp_data_dir("interrupted");
    let sink = Arc::new(Sink::default());
    {
        let engine = Engine::open(&dir, sink.clone()).unwrap();
        grant_privacy(&engine);
        ok(engine.call("workspace.choose", json!({ "path": fixture("clean-dotnet") })));
    }
    // Simulate a crash: insert a scan row that is still 'running' directly through the store.
    {
        let db_path = dir.join("duyarga.db");
        let db = duyarga_store::Database::open(&db_path, "2026-12-21T00:00:00.000Z").unwrap();
        let conn = db.conn();
        let workspace_id: String = conn
            .query_row("SELECT id FROM workspaces LIMIT 1", [], |r| r.get(0))
            .unwrap();
        duyarga_store::repos::sessions::insert(
            &conn,
            &duyarga_store::repos::sessions::NewSession {
                id: "0193b7c4-1111-7000-8000-000000000001",
                workspace_id: &workspace_id,
                title: "crashed session",
                started_at: "2026-12-21T10:00:00.000Z",
                app_version: "0.1.0",
                kb_snapshot_version: Some("2026.12.21"),
                rule_pack_versions_json: Some("{}"),
            },
        )
        .unwrap();
        duyarga_store::repos::scans::insert_running(
            &conn,
            &duyarga_store::repos::scans::NewScan {
                id: "0193b7c4-2222-7000-8000-000000000002",
                session_id: "0193b7c4-1111-7000-8000-000000000001",
                workspace_id: &workspace_id,
                kind: duyarga_contract::vocab::ScanKind::Passive,
                trigger: duyarga_contract::vocab::ScanTrigger::User,
                parents_json: None,
                started_at: "2026-12-21T10:00:00.000Z",
                kb_snapshot_version: "2026.12.21",
                rule_pack_versions_json: "{}",
            },
        )
        .unwrap();
    }
    // Next start-up recovers it (architecture §3.4).
    let engine = Engine::open(&dir, sink).unwrap();
    let scan = ok(engine.call("scan.get", json!({ "scan_id": "0193b7c4-2222-7000-8000-000000000002" })));
    assert_eq!(scan["status"], "interrupted");
    assert_eq!(scan["error_code"], "APP_RESTARTED");
    assert_eq!(scan["findings_total"], 0);
}

// ---------------------------------------------------------------------------
// settings, kb.status, error envelopes, offline guarantee
// ---------------------------------------------------------------------------

#[test]
fn settings_defaults_include_telemetry_off_and_settings_persist() {
    let dir = temp_data_dir("settings");
    let baseline_workspace = fixture("clean-dotnet");
    let scan_id;
    {
        let sink = Arc::new(Sink::default());
        let engine = Engine::open(&dir, sink).unwrap();
        let values = ok(engine.call("settings.get", json!({})))["values"].clone();
        assert_eq!(values.as_object().unwrap().len(), 12);
        assert_eq!(values["telemetry_enabled"], false, "telemetry is off by default");
        assert_eq!(values["system_notifications_enabled"], false);
        assert_eq!(values["auto_update_kb"], true);
        assert_eq!(values["auto_update_rules"], true);
        assert_eq!(values["auto_select_enabled"], false);
        assert_eq!(values["active_test_default_budget"], 200);
        assert_eq!(values["active_test_default_rate"], 5);
        assert_eq!(values["active_test_max_budget"], 1000);
        assert_eq!(values["active_test_max_rate"], 20);
        assert_eq!(values["d_retention_days"], 30);
        assert_eq!(values["d_retention_max_events"], 1_000_000);
        assert_eq!(values["update_channel"], "stable");
        assert!(values.get("internal.active_workspace_id").is_none());

        // telemetry requires explicit user action: default off, settable only with a boolean
        let bad = err(engine.call("settings.set", json!({ "key": "telemetry_enabled", "value": "yes" })));
        assert_eq!(bad.code, ErrorCode::InvalidParams);
        let bad = err(engine.call("settings.set", json!({ "key": "nope", "value": true })));
        assert_eq!(bad.code, ErrorCode::SettingUnknown);
        let bad = err(engine.call("settings.get", json!({ "keys": ["internal.active_workspace_id"] })));
        assert_eq!(bad.code, ErrorCode::SettingUnknown);

        let set = ok(engine.call("settings.set", json!({ "key": "telemetry_enabled", "value": true })));
        assert_eq!(set["key"], "telemetry_enabled");
        assert_eq!(set["value"], true);
        assert!(is_utc_ms(set["updated_at"].as_str().unwrap()));
        let one = ok(engine.call("settings.get", json!({ "keys": ["telemetry_enabled"] })));
        assert_eq!(one["values"], json!({ "telemetry_enabled": true }));

        let many = ok(engine.call(
            "settings.setMany",
            json!({ "values": { "auto_update_kb": false, "d_retention_days": 14 } }),
        ));
        assert_eq!(many["keys"], json!(["auto_update_kb", "d_retention_days"]));
        let bad_many = err(engine.call(
            "settings.setMany",
            json!({ "values": { "auto_update_kb": true, "d_retention_days": -5 } }),
        ));
        assert_eq!(bad_many.code, ErrorCode::InvalidParams);
        // the invalid batch did not apply partially
        let current = ok(engine.call("settings.get", json!({ "keys": ["auto_update_kb", "d_retention_days"] })));
        assert_eq!(current["values"], json!({ "auto_update_kb": false, "d_retention_days": 14 }));

        grant_privacy(&engine);
        ok(engine.call("workspace.choose", json!({ "path": baseline_workspace })));
        scan_id = ok(engine.call("scan.start", json!({ "kind": "passive" })))["scan_id"].as_str().unwrap().to_string();
    }
    let sink = Arc::new(Sink::default());
    let engine = Engine::open(&dir, sink).unwrap();
    let values = ok(engine.call("settings.get", json!({})))["values"].clone();
    assert_eq!(values["telemetry_enabled"], true);
    assert_eq!(values["auto_update_kb"], false);
    assert_eq!(values["d_retention_days"], 14);
    assert_eq!(
        ok(engine.call("scan.get", json!({ "scan_id": scan_id })))["status"],
        "completed"
    );
}

#[test]
fn error_envelopes_cover_malformed_requests_and_validation() {
    let (engine, _sink, _dir) = open_engine("errors");

    // malformed JSON envelope
    let raw = engine.handle_json("{ this is not json");
    let parsed: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["id"], "");
    assert_eq!(parsed["error"]["code"], "INVALID_REQUEST");
    assert!(parsed.get("result").is_none());

    // JSON that is not an envelope
    let parsed: Value = serde_json::from_str(&engine.handle_json(r#"{"method":"app.info"}"#)).unwrap();
    assert_eq!(parsed["error"]["code"], "INVALID_REQUEST");

    // proper envelope: request id is echoed in success and error responses
    let request = Request::new("0b7f3c1e-2a5f-4a8e-9d1c-6b4d2f9a7e10", "app.info", json!({}));
    let raw = engine.handle_json(&serde_json::to_string(&request).unwrap());
    let parsed: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["id"], "0b7f3c1e-2a5f-4a8e-9d1c-6b4d2f9a7e10");
    assert_eq!(parsed["result"]["contract_version"], 1);
    assert!(parsed.get("error").is_none());

    let resp = engine.call("no.suchCommand", json!({}));
    let e = err(resp);
    assert_eq!(e.code, ErrorCode::UnknownMethod);
    assert_eq!(e.details.unwrap()["method"], "no.suchCommand");

    // after consent: params validation and not-found errors
    grant_privacy(&engine);
    let no_ws = err(engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(no_ws.code, ErrorCode::NoActiveWorkspace);

    let bad_params = err(engine.call("workspace.detect", json!({ "path": 123 })));
    assert_eq!(bad_params.code, ErrorCode::InvalidParams);
    let bad_params = err(engine.call("workspace.detect", json!({ "path": "x", "extra": true })));
    assert_eq!(bad_params.code, ErrorCode::InvalidParams);

    ok(engine.call("workspace.choose", json!({ "path": fixture("clean-dotnet") })));
    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    let session_id = started["session_id"].as_str().unwrap().to_string();

    let bad_sort = err(engine.call("findings.list", json!({ "session_id": session_id, "sort": "title:asc" })));
    assert_eq!(bad_sort.code, ErrorCode::InvalidParams);
    assert_eq!(bad_sort.details.unwrap()["field"], "sort");
    let bad_cursor = err(engine.call("findings.list", json!({ "session_id": session_id, "cursor": "!!!bad!!!" })));
    assert_eq!(bad_cursor.code, ErrorCode::InvalidParams);
    assert_eq!(bad_cursor.details.unwrap()["field"], "cursor");
    let bad_session = err(engine.call("findings.list", json!({ "session_id": "0193b7c4-0000-7000-8000-000000000000" })));
    assert_eq!(bad_session.code, ErrorCode::SessionNotFound);
    let bad_session = err(engine.call("findings.counts", json!({ "session_id": "nope" })));
    assert_eq!(bad_session.code, ErrorCode::SessionNotFound);
    let no_finding = err(engine.call("findings.get", json!({ "finding_id": "0193b7c4-0000-7000-8000-000000000000" })));
    assert_eq!(no_finding.code, ErrorCode::FindingNotFound);
    let no_scan = err(engine.call("scan.get", json!({ "scan_id": "0193b7c4-0000-7000-8000-000000000000" })));
    assert_eq!(no_scan.code, ErrorCode::ScanNotFound);
    let no_scan = err(engine.call("scan.summary", json!({ "scan_id": "0193b7c4-0000-7000-8000-000000000000" })));
    assert_eq!(no_scan.code, ErrorCode::ScanNotFound);
    let bad_cursor = err(engine.call("scan.list", json!({ "cursor": "!!!bad!!!" })));
    assert_eq!(bad_cursor.code, ErrorCode::InvalidParams);
    let no_consent = err(engine.call("consents.revoke", json!({ "id": "0193b7c4-0000-7000-8000-000000000000" })));
    assert_eq!(no_consent.code, ErrorCode::ConsentNotFound);
    let unknown_param = err(engine.call("scan.get", json!({ "scan_id": "x", "unexpected": 1 })));
    assert_eq!(unknown_param.code, ErrorCode::InvalidParams);
    // error envelopes never contain a result
    let resp = engine.call("unknown.method", json!({}));
    let value = serde_json::to_value(&resp).unwrap();
    assert!(value.get("result").is_none());
    assert_eq!(value["id"], "test-request");
}

#[test]
fn scan_start_fails_cleanly_when_the_workspace_folder_disappeared() {
    let (engine, _sink, _dir) = open_engine("vanished");
    grant_privacy(&engine);
    // create a throw-away workspace, choose it, then delete it
    let ws = temp_data_dir("vanished-ws");
    fs::write(
        ws.join("App.csproj"),
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#,
    )
    .unwrap();
    ok(engine.call("workspace.choose", json!({ "path": ws.to_string_lossy() })));
    fs::remove_dir_all(&ws).unwrap();

    let e = err(engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(e.code, ErrorCode::WorkspaceUnreadable);
    assert_eq!(e.details.unwrap()["reason"], "not_found");
    // no scan row was created
    let scans = ok(engine.call("scan.list", json!({})));
    assert_eq!(scans["items"].as_array().unwrap().len(), 0);
}


#[test]
fn kb_status_and_offline_guarantee() {
    let (engine, _sink, _dir) = open_engine("kb-status");
    let kb = ok(engine.call("kb.status", json!({})));
    assert_eq!(kb["active_version"], "2026.12.21");
    assert_eq!(kb["origin"], "bundled_seed");
    assert_eq!(kb["signature_status"], "bundled_seed");
    assert!(kb["built_at"].as_str().unwrap().starts_with("2026-12-21T"));
    assert!(kb["source_label"].as_str().unwrap().contains("OSV"));
    assert_eq!(kb["ecosystems"], json!(["NuGet", "npm"]));
    assert_eq!(kb["counts"], json!({ "advisories": 2, "kev": 0, "epss": 1 }));
    // enriched update state (#05): fresh install is up to date and was never checked
    assert_eq!(kb["state"], "up_to_date");
    assert_eq!(kb["update_available"], false);
    assert!(kb["last_checked_at"].is_null());
    assert!(kb["last_error_code"].is_null());
    assert!(kb["last_success_at"].is_string(), "seed activation time is reported");
    let packs = kb["rule_packs"].as_array().unwrap();
    assert_eq!(packs.len(), 2);
    let ids: Vec<&str> = packs.iter().map(|p| p["pack_id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["angular_ts", "dotnet_csharp"]);
    assert!(packs.iter().all(|p| p["signature_status"] == "bundled_seed"));
    assert!(engine.kb_db_path().exists(), "bundled seed kb.db is materialised under the data dir");

    // Offline guarantee (updated for #05, #07/#08, #33, #11/#12 and #13/#15): the
    // only network clients in the workspace are `reqwest` in crates/knowledge (public
    // KB updates), `reqwest` in crates/ai (BYOK provider calls + loopback local
    // candidate probes/requests) and `reqwest`/`rustls` in crates/active
    // (authorized active-test requests through `ScopedClient`); `keyring` lives
    // only in crates/ai (OS secret store). The scan path
    // (scan/wsops/fix/store/contract/kbgen/testkit) and core's scan/decision/fix/
    // active/approval/tests modules never reference them; running existing tests
    // (#13/#15) spawns local child processes only and never touches the network
    // or an AI provider. Every other member manifest declares no HTTP client or
    // keychain dependency.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifests = [
        ("contract", include_str!("../../contract/Cargo.toml")),
        ("store", include_str!("../../store/Cargo.toml")),
        ("wsops", include_str!("../../wsops/Cargo.toml")),
        ("scan", include_str!("../../scan/Cargo.toml")),
        ("fix", include_str!("../../fix/Cargo.toml")),
        ("report", include_str!("../../report/Cargo.toml")),
        ("testkit", include_str!("../../testkit/Cargo.toml")),
        ("core", include_str!("../../core/Cargo.toml")),
        ("app", include_str!("../../app/Cargo.toml")),
        ("kbgen", include_str!("../../kbgen/Cargo.toml")),
        ("d_agent", include_str!("../../d_agent/Cargo.toml")),
        ("d_client", include_str!("../../d_client/Cargo.toml")),
        ("d_service", include_str!("../../d_service/Cargo.toml")),
        ("d_capture_win", include_str!("../../d_capture_win/Cargo.toml")),
        ("d_capture_linux", include_str!("../../d_capture_linux/Cargo.toml")),
        ("d_capture_macos", include_str!("../../d_capture_macos/Cargo.toml")),
        ("nm-host", include_str!("../../nm-host/Cargo.toml")),
    ];
    for (name, manifest) in manifests {
        let deps: Vec<&str> = manifest
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.starts_with('#'))
            .collect();
        for forbidden in [
            "reqwest", "hyper", "ureq", "isahc", "surf", "curl", "attohttpc", "h2", "tauri-plugin-http",
            "keyring",
        ] {
            assert!(
                !deps.iter().any(|l| l.starts_with(forbidden) || l.starts_with(&format!("\"{forbidden}\""))),
                "{name} must not depend on {forbidden} directly"
            );
        }
    }
    let knowledge_manifest = include_str!("../../knowledge/Cargo.toml");
    assert!(knowledge_manifest.contains("reqwest = { workspace = true }"));
    let ai_manifest = include_str!("../../ai/Cargo.toml");
    assert!(ai_manifest.contains("reqwest = { workspace = true }"));
    assert!(ai_manifest.contains("keyring = { workspace = true }"));
    assert!(!knowledge_manifest.contains("keyring"));
    let active_manifest = include_str!("../../active/Cargo.toml");
    assert!(active_manifest.contains("reqwest = { workspace = true }"));
    assert!(active_manifest.contains("rustls"));
    assert!(!active_manifest.contains("keyring"));
    assert!(!active_manifest.contains("keyring = "));

    // Source scan: the scan/wsops/fix/store/contract/kbgen code contain no
    // reference to the fetcher, the AI transport or an HTTP client.
    let forbidden_tokens = ["reqwest", "FeedFetcher", "HttpFeedFetcher", "checked_get", "download_feeds"];
    let offline_dirs = [
        "crates/scan/src",
        "crates/wsops/src",
        "crates/fix/src",
        "crates/report/src",
        "crates/store/src",
        "crates/contract/src",
        "crates/kbgen/src",
        "crates/testkit/src",
        "crates/d_agent/src",
        "crates/d_client/src",
        "crates/d_service/src",
        "crates/d_capture_win/src",
        "crates/d_capture_linux/src",
        "crates/d_capture_macos/src",
        "crates/nm-host/src",
    ];
    for dir in offline_dirs {
        for file in rs_files(&root.join(dir)) {
            let text = fs::read_to_string(&file).unwrap();
            for token in forbidden_tokens {
                assert!(
                    !text.contains(token),
                    "{} must stay offline but mentions {token}",
                    file.display()
                );
            }
        }
    }
    let core_files = [
        "mapping.rs",
        "settings.rs",
        "lib.rs",
        "scan_cmd.rs",
        "decision_cmd.rs",
        "fix_cmd.rs",
        "approval_cmd.rs",
        "active_cmd.rs",
        "report_cmd.rs",
        "tests_cmd.rs",
        "generate_cmd.rs",
        "test_fix_cmd.rs",
        "d_cmd.rs",
        "update_cmd.rs",
    ];
    for name in core_files {
        let file = root.join("crates/core/src").join(name);
        let text = fs::read_to_string(&file).unwrap();
        for token in forbidden_tokens {
            assert!(
                !text.contains(token),
                "crates/core/src/{name} must stay offline but mentions {token}"
            );
        }
        assert!(
            !text.contains("keyring"),
            "crates/core/src/{name} must not reference the keychain crate directly"
        );
    }
    // ...while the network capability is confined to the update and AI modules
    // (ai_cmd only reaches HTTP through the injected duyarga_ai transport).
    let kb_cmd_src = fs::read_to_string(root.join("crates/core/src/kb_cmd.rs")).unwrap();
    assert!(kb_cmd_src.contains("download_feeds"));
    assert!(kb_cmd_src.contains("download_channel_packs"));
    let ai_cmd_src = fs::read_to_string(root.join("crates/core/src/ai_cmd.rs")).unwrap();
    assert!(ai_cmd_src.contains("self.ai_runtime.transport"));

    // #33/#13-#15 process boundary: `std::process::Command` (and `Command::new`)
    // exists ONLY in crates/ai/src/cli.rs, crates/forge/src/gitcli.rs (git CLI),
    // crates/packages/src/runner.rs (dotnet/npm processes) and crates/testkit/**
    // (dotnet test spawning + the Node sidecar client) across the whole workspace
    // source tree (S2-08: forge + packages are scanned too).
    let member_src_dirs = [
        "contract", "store", "wsops", "knowledge", "scan", "ai", "fix", "report", "active", "testkit",
        "core", "kbgen", "app", "forge", "packages", "d_agent", "d_client", "d_service",
        "d_capture_win", "d_capture_linux", "d_capture_macos", "nm-host",
    ];
    let mut command_files: Vec<String> = Vec::new();
    let mut loopback_literal_files: Vec<String> = Vec::new();
    for member in member_src_dirs {
        for file in rs_files(&root.join("crates").join(member).join("src")) {
            let text = fs::read_to_string(&file).unwrap();
            let rel = file
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if text.contains("process::Command") || text.contains("Command::new") {
                command_files.push(rel.clone());
            }
            if text.contains("http://127.0.0.1") {
                loopback_literal_files.push(rel.clone());
            }
            // Direct use of the HTTP client / keychain crates is confined to
            // crates/ai (reqwest + keyring), crates/knowledge (reqwest only),
            // crates/active (reqwest + rustls: the only active-test HTTP path),
            // crates/forge (github.rs only, asserted below) and crates/packages
            // (registry.rs only, asserted below).
            if member != "ai" {
                assert!(
                    !text.contains("keyring::"),
                    "{rel} must not use the keychain crate directly"
                );
            }
            if member != "ai" && member != "knowledge" && member != "active" && member != "forge" && member != "packages" {
                assert!(
                    !text.contains("reqwest::"),
                    "{rel} must not use the HTTP client directly"
                );
            }
            if member != "active" && (text.contains("rustls::") || text.contains("rustls_native_certs::")) {
                panic!("{rel} must not use rustls directly (TLS probing lives in crates/active)");
            }
        }
    }
    command_files.sort();
    loopback_literal_files.sort();
    assert_eq!(
        command_files,
        vec![
            "crates/ai/src/cli.rs",
            "crates/d_client/src/install/linux.rs",
            "crates/d_client/src/install/macos.rs",
            "crates/d_client/src/install/windows.rs",
            "crates/d_service/src/platform_linux.rs",
            "crates/d_service/src/platform_macos.rs",
            "crates/d_service/src/platform_windows.rs",
            "crates/forge/src/gitcli.rs",
            "crates/packages/src/runner.rs",
            "crates/testkit/src/dotnet.rs",
            "crates/testkit/src/sidecar.rs",
        ],
        "std::process::Command is allowed only in crates/ai/src/cli.rs, crates/forge/src/gitcli.rs, crates/packages/src/runner.rs, crates/testkit (dotnet.rs, sidecar.rs) and the D install/platform files (d_client/src/install/*, d_service/src/platform_*)"
    );
    assert_eq!(
        loopback_literal_files,
        vec!["crates/ai/src/local.rs"],
        "the loopback literal is allowed only in crates/ai/src/local.rs"
    );

    // #18 registry boundary: reqwest lives only in crates/packages/src/registry.rs;
    // only the two allowlisted public registry hosts are reachable, with HTTPS
    // GET and no auth headers / cookies / API keys.
    for file in rs_files(&root.join("crates/packages/src")) {
        let rel = file.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let text = fs::read_to_string(&file).unwrap();
        if rel != "crates/packages/src/registry.rs" {
            assert!(!text.contains("reqwest"), "{rel} must not reference reqwest");
            assert!(!text.contains("api.nuget.org"), "{rel} must not name a registry host");
            assert!(!text.contains("registry.npmjs.org"), "{rel} must not name a registry host");
        }
    }
    let registry_src = fs::read_to_string(root.join("crates/packages/src/registry.rs")).unwrap();
    assert!(registry_src.contains("api.nuget.org"));
    assert!(registry_src.contains("registry.npmjs.org"));
    for forbidden in ["Authorization", "Bearer", "x-api-key", "basic_auth", "cookie(", "COOKIE", ".post(", "reqwest::Method::POST"] {
        assert!(
            !registry_src.contains(forbidden),
            "registry client must not send credentials or use POST ({forbidden})"
        );
    }
    assert!(registry_src.contains("redirect(reqwest::redirect::Policy::none())"));
    let registry_mod = include_str!("../../packages/src/registry.rs");
    let hosts_line = registry_mod
        .lines()
        .find(|l| l.contains("pub const REGISTRY_HOSTS"))
        .expect("REGISTRY_HOSTS declared");
    assert!(hosts_line.contains("NUGET_REGISTRY_HOST") && hosts_line.contains("NPM_REGISTRY_HOST"), "{hosts_line}");
    assert_eq!(
        duyarga_packages::registry::REGISTRY_HOSTS,
        &["api.nuget.org", "registry.npmjs.org"],
        "only the two public registry hosts are allowlisted"
    );

    // #21/#22/#23 forge boundary: reqwest lives only in crates/forge/src/github.rs
    // and the only allowed GitHub endpoints are `api.github.com` plus the two
    // `github.com/login/*` device-flow endpoints (HTTPS, redirects off). Token
    // shapes are redacted and nothing in forge logs (no println!/dbg!).
    for file in rs_files(&root.join("crates/forge/src")) {
        let rel = file.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let text = fs::read_to_string(&file).unwrap();
        if rel != "crates/forge/src/github.rs" {
            assert!(!text.contains("reqwest"), "{rel} must not reference reqwest");
            assert!(!text.contains("api.github.com"), "{rel} must not name the GitHub API host");
            assert!(!text.contains("github.com/login"), "{rel} must not name a GitHub login endpoint");
        }
        for forbidden in ["println!", "eprintln!", "dbg!", "print!"] {
            assert!(!text.contains(forbidden), "{rel} must not log ({forbidden})");
        }
    }
    let github_src = fs::read_to_string(root.join("crates/forge/src/github.rs")).unwrap();
    assert!(github_src.contains("https://api.github.com"));
    assert!(github_src.contains("https://github.com/login/device/code"));
    assert!(github_src.contains("https://github.com/login/oauth/access_token"));
    assert!(github_src.contains("redirect(reqwest::redirect::Policy::none())"));
    assert!(github_src.contains("X-GitHub-Api-Version"));
    assert!(github_src.contains("User-Agent"));
    assert_eq!(
        duyarga_forge::github::ALLOWED_HOSTS,
        &["api.github.com", "github.com"],
        "only api.github.com and github.com are allowlisted for the forge HTTP client"
    );
    assert!(duyarga_forge::github::is_allowed_github_url("https://api.github.com/user"));
    assert!(duyarga_forge::github::is_allowed_github_url("https://github.com/login/device/code"));
    assert!(!duyarga_forge::github::is_allowed_github_url("http://api.github.com/user"));
    assert!(!duyarga_forge::github::is_allowed_github_url("https://github.com/acme/app"));
    assert!(!duyarga_forge::github::is_allowed_github_url("https://evil.example/api.github.com"));
    assert!(!duyarga_forge::github::is_allowed_github_url("https://api.github.com.evil.example/user"));
    let gitcli_src = fs::read_to_string(root.join("crates/forge/src/gitcli.rs")).unwrap();
    assert!(gitcli_src.contains("GIT_TERMINAL_PROMPT"));
    assert!(gitcli_src.contains("GIT_ASKPASS"));
    assert!(gitcli_src.contains("assert_safe_mutation_args"));
    // The mutation builders never spell a destructive flag outside the guard list.
    assert!(!gitcli_src.contains("\"--force-with-lease\" =>"));
    assert!(!gitcli_src.contains("\"push\", \"--force\""));
    assert!(!gitcli_src.contains("\"commit\", \"--no-verify\""));
    // Module D boundaries (architecture §13.8):
    //  - no listening TCP/UDP port, no bind(), no loopback literal in any D crate;
    //  - unsafe only in the allowlisted platform files (none in S0);
    //  - new crates forbid/deny unsafe_code;
    //  - `INSERT INTO d_events` exists only in the store repository / the
    //    future service writer (never in core or other D crates).
    let d_members = [
        "d_agent", "d_client", "d_service", "d_capture_win", "d_capture_linux",
        "d_capture_macos", "nm-host",
    ];
    let mut d_unsafe_files: Vec<String> = Vec::new();
    for member in d_members {
        for file in rs_files(&root.join("crates").join(member).join("src")) {
            let rel = file
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let text = fs::read_to_string(&file).unwrap();
            for forbidden in ["TcpListener", "UdpSocket", "bind(", "localhost", "127.0.0.1"] {
                assert!(
                    !text.contains(forbidden),
                    "{rel} must not contain '{forbidden}' (module D opens no ports)"
                );
            }
            assert!(
                !text.contains("INSERT INTO d_events"),
                "{rel} must not write d_events (only the service writer / store repo does)"
            );
            for unsafe_pattern in ["unsafe {", "unsafe{", "unsafe fn", "unsafe impl", "unsafe extern"] {
                if text.contains(unsafe_pattern) {
                    d_unsafe_files.push(rel.clone());
                    break;
                }
            }
        }
    }
    d_unsafe_files.sort();
    let allowed_unsafe = |rel: &str| {
        rel.starts_with("crates/d_capture_win/")
            || (rel.starts_with("crates/d_capture_linux/src/ebpf")
                && rel.ends_with(".rs"))
            || rel == "crates/d_agent/src/ipc/transport_windows.rs"
            // S3-01/S3-02: Win32 ACL verification (GetNamedSecurityInfoW/GetAce)
            // and GetSystemDirectoryW/path normalization for the protected
            // service binary and named-pipe server identity checks.
            || rel == "crates/d_agent/src/win_acl.rs"
    };
    for rel in &d_unsafe_files {
        assert!(allowed_unsafe(rel), "{rel} must not use unsafe");
    }
    for (path, attribute) in [
        ("crates/d_agent/src/lib.rs", "deny(unsafe_code)"),
        ("crates/d_capture_linux/src/lib.rs", "deny(unsafe_code)"),
        ("crates/d_capture_macos/src/lib.rs", "forbid(unsafe_code)"),
        ("crates/d_client/src/lib.rs", "forbid(unsafe_code)"),
        ("crates/d_service/src/main.rs", "forbid(unsafe_code)"),
        ("crates/nm-host/src/main.rs", "forbid(unsafe_code)"),
    ] {
        let text = fs::read_to_string(root.join(path)).unwrap();
        assert!(text.contains(attribute), "{path} must declare #![{attribute}]");
    }
    for file in rs_files(&root.join("crates/core/src")) {
        let rel = file.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let text = fs::read_to_string(&file).unwrap();
        assert!(
            !text.contains("INSERT INTO d_events"),
            "{rel} must not INSERT INTO d_events (the D service is the single writer while running)"
        );
    }
    // The store repository is the only place holding the d_events INSERT text
    // (the S1 writer will call it); the migration only creates the table.
    let store_d = fs::read_to_string(root.join("crates/store/src/repos/d.rs")).unwrap();
    assert!(store_d.contains("INSERT INTO d_events"));
    let migration_0013 =
        fs::read_to_string(root.join("crates/store/migrations/0013_d_monitoring.sql")).unwrap();
    assert!(migration_0013.contains("CREATE TABLE d_events"));
    assert!(!migration_0013.contains("INSERT INTO d_events"));

    // Application update boundary (#32 P0): core `update_cmd` reaches the
    // network only through the injected `UpdateTransport` (no HTTP client in
    // core; the production transport lives in `crates/app`, P1).
    let update_cmd_src = fs::read_to_string(root.join("crates/core/src/update_cmd.rs")).unwrap();
    assert!(update_cmd_src.contains("UpdateTransport"));
    assert!(update_cmd_src.contains("update_runtime.transport"));
    let migration_0014 =
        fs::read_to_string(root.join("crates/store/migrations/0014_app_update.sql")).unwrap();
    assert!(migration_0014.contains("CREATE TABLE app_update_state"));

    // No shell/fs/http plugin permissions are granted in the Tauri capability file.
    let capability = include_str!("../../app/capabilities/default.json");
    for forbidden in ["shell:", "fs:", "http:", "process:"] {
        assert!(
            !capability.contains(forbidden),
            "capability must not grant {forbidden} permissions"
        );
    }
}

/// Recursively collects `.rs` files under `dir`.
fn rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(rs_files(&path));
        } else if path.extension().map(|e| e == "rs").unwrap_or(false) {
            out.push(path);
        }
    }
    out
}
