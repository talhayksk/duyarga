//! QA round 3 edge-case tests (#06/#07/#08), added by the QA stage.
//!
//! Complements `decisions.rs`, `ai_byok.rs` and `fix_flow.rs` with the
//! documented edges that were not covered by the build tests:
//!  - revert after a `still_open` verification rescan (the superseding finding
//!    row stays as an audit trail, the file is restored byte-for-byte, the old
//!    finding returns to `open` and can be decided again);
//!  - bulk `findings.decide` containing a `verified` finding is all-or-nothing
//!    (no partial decision, no event) and `findings.clearDecision` refuses
//!    `verified` findings;
//!  - unknown ids / out-of-scope params for the round-3 commands fail with
//!    typed errors and leave no side effects (no files, no AI provider calls).

mod support;

use chrono::Utc;
use duyarga_ai::secret::MemorySecretStore;
use duyarga_contract::event::Event;
use duyarga_contract::{ErrorCode, EventSink};
use duyarga_core::{AiRuntime, Engine, EngineConfig};
use duyarga_knowledge::devtools::MemoryFetcher;
use duyarga_knowledge::feeds::RULE_PACK_CHANNEL_BASE_URL;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use support::*;

const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const SERVICE_FIND: &str = "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);";
const SERVICE_REPLACE: &str = "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();";

fn original_service() -> String {
    fs::read_to_string(fixture_path("sample-dotnet").join(SERVICE_FILE)).unwrap()
}

fn read_service(env: &TestEnv) -> String {
    fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap()
}

fn propose_and_approve(env: &TestEnv, finding_id: &str, fix_text: String) -> (String, String) {
    let prepared = prepare_solve(&env.engine, finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(fix_text);
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    let fix_id = decided["fix_id"].as_str().expect("fix_id").to_string();
    (call_id, fix_id)
}

fn approval_for(env: &TestEnv, fix_id: &str) -> String {
    let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    prepared["approval_id"].as_str().unwrap().to_string()
}

fn good_fix_text() -> String {
    openai_fix(
        "BinaryFormatter yerine System.Text.Json kullan",
        SERVICE_FILE,
        SERVICE_FIND,
        SERVICE_REPLACE,
    )
    .to_string()
}

#[test]
fn revert_after_still_open_keeps_the_superseding_finding_and_restores_the_file() {
    let env = TestEnv::new("qa-r3-revert-still-open", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();

    // A harmless edit that does NOT remove the vulnerable pattern: the rescan
    // finds the same rule again -> still_open + superseding finding row.
    let harmless = openai_fix(
        "Yalnızca not eklendi",
        SERVICE_FILE,
        "        // Fixture: unsafe deserialization of untrusted input (DUY-NET-001).",
        "        // Reviewed by the team.\n        // Fixture: unsafe deserialization of untrusted input (DUY-NET-001).",
    )
    .to_string();
    let (_, fix_id) = propose_and_approve(&env, &f1, harmless);
    let approval_id = approval_for(&env, &fix_id);
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["result"]["rescan_outcome"], "still_open");
    assert_ne!(read_service(&env), original, "approved edit is applied");

    // Superseding finding added by the verification rescan.
    let after_apply = findings_list(&env.engine, &session_id);
    assert_eq!(after_apply.len(), 7);
    let superseding_id = after_apply
        .iter()
        .find(|f| f["finding_id"] != f1.as_str() && f["rule_id"] == "DUY-NET-001")
        .expect("superseding finding")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let counts_before = ok(env.engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts_before["total"], 7);
    assert_eq!(counts_before["by_status"]["open"], 7);

    // Revert after still_open: the fix is rolled back, the file restored, the
    // old finding returns to open (status note cleared) and the decision history
    // gets the "solve / reverted" row.
    env.sink.clear();
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert!(reverted["reverted_at"].is_string());
    assert_eq!(reverted["rescan_outcome"], "still_open", "history keeps how the rescan ended");
    assert_eq!(read_service(&env), original, "file restored byte-for-byte");

    let old = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(old["status"], "open");
    assert_eq!(old["status_note"], Value::Null);
    assert!(old["verified_at"].is_null());
    assert!(old["fixed_at"].is_null());
    let history = old["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0]["option"], "solve");
    assert_eq!(history[0]["outcome"], "still_open");
    assert_eq!(history[1]["option"], "solve");
    assert_eq!(history[1]["outcome"], "reverted");
    assert_eq!(history[1]["status_before"], "open");
    assert_eq!(history[1]["status_after"], "open");
    assert_eq!(history[1]["fix_id"], fix_id.as_str());
    assert_eq!(history[1]["approval_id"], approval_id.as_str());
    assert!(history[1]["decided_at"].as_str().unwrap().ends_with('Z'));

    // The superseding finding produced by the verification rescan is an audit
    // trail: it stays, linked to the old finding, and both remain open.
    let after_revert = findings_list(&env.engine, &session_id);
    assert_eq!(after_revert.len(), 7, "superseding row is not deleted by revert");
    let new_row = after_revert
        .iter()
        .find(|f| f["finding_id"] == superseding_id.as_str())
        .expect("superseding finding still listed");
    assert_eq!(new_row["status"], "open");
    assert_eq!(new_row["rule_id"], "DUY-NET-001");
    let db = env.db();
    let conn = db.conn();
    let old_row = duyarga_store::repos::findings::get(&conn, &f1).unwrap().unwrap();
    assert_eq!(old_row.status.as_str(), "open");
    assert_eq!(old_row.status_note, None);
    let new_stored = duyarga_store::repos::findings::get(&conn, &superseding_id).unwrap().unwrap();
    assert_eq!(new_stored.supersedes_finding_id.as_deref(), Some(f1.as_str()));
    drop(conn);
    drop(db);
    let counts = ok(env.engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["total"], 7);
    assert_eq!(counts["by_status"]["open"], 7);

    // Events: fix -> reverted and findings refreshed.
    assert!(env.sink.payloads("evt.fix.updated").iter().any(|p| p["state"] == "reverted"));
    assert!(env.sink.payloads("evt.findings.updated").iter().any(|p| p["session_id"] == session_id.as_str()));

    // Revert is one-shot: a second revert is refused and changes nothing.
    let e = err(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(e.code, ErrorCode::FixInvalidState);
    assert_eq!(e.details.as_ref().unwrap()["state"], "reverted");
    assert_eq!(read_service(&env), original);

    // The finding is open again, so a file-non-changing decision is accepted.
    let decided_leave = ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f1], "option": "leave" }),
    ));
    assert_eq!(decided_leave["items"][0]["status"], "untouched_user_decision");
    assert_eq!(decided_leave["items"][0]["decision_history"].as_array().unwrap().len(), 3);
}

#[test]
fn bulk_decide_with_a_verified_finding_is_all_or_nothing_and_clear_refuses_it() {
    let env = TestEnv::new("qa-r3-verified-edges", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let items = findings_list(&env.engine, &session_id);
    let f1 = items[0]["finding_id"].as_str().unwrap().to_string();
    let f2 = items[1]["finding_id"].as_str().unwrap().to_string();
    assert_eq!(items[0]["rule_id"], "DUY-NET-001");

    // Happy path -> verified.
    let (_, fix_id) = propose_and_approve(&env, &f1, good_fix_text());
    let approval_id = approval_for(&env, &fix_id);
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["result"]["rescan_outcome"], "verified");
    let verified = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(verified["status"], "verified");

    // Bulk decide [open, verified] is all-or-nothing: the open finding f2 must
    // stay open with no new history row and no event is emitted.
    env.sink.clear();
    let e = err(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f2, f1], "option": "accept_risk", "note": "should not land" }),
    ));
    assert_eq!(e.code, ErrorCode::FindingNotDecidable);
    assert_eq!(e.details.as_ref().unwrap()["finding_id"], f1.as_str());
    let untouched = ok(env.engine.call("findings.get", json!({ "finding_id": f2 })));
    assert_eq!(untouched["status"], "open");
    assert_eq!(untouched["decision_history"], json!([]));
    assert!(
        env.sink.payloads("evt.findings.updated").is_empty(),
        "a rejected bulk decide must not emit findings.updated"
    );

    // Single decide, clearDecision and a bulk containing only open+untouched do
    // not bypass the confirmed status either.
    let e = err(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f1], "option": "leave" }),
    ));
    assert_eq!(e.code, ErrorCode::FindingNotDecidable);
    let e = err(env.engine.call("findings.clearDecision", json!({ "finding_id": f1 })));
    assert_eq!(e.code, ErrorCode::FindingNotDecidable);
    let still = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(still["status"], "verified");
    assert_eq!(still["decision_history"].as_array().unwrap().len(), 1, "no extra decision row");

    // Revert makes it open and decidable/clearable again.
    ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    let cleared = ok(env.engine.call("findings.clearDecision", json!({ "finding_id": f1 })));
    assert_eq!(cleared["status"], "open");
    assert_eq!(
        cleared["decision_history"].as_array().unwrap().len(),
        2,
        "idempotent clear on open adds no row"
    );
    let counts = ok(env.engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["total"], 6);
    assert_eq!(counts["by_status"]["verified"], 0);
    assert_eq!(counts["by_status"]["open"], 6);
}

#[test]
fn unknown_ids_and_out_of_scope_modes_fail_cleanly_without_side_effects() {
    let env = TestEnv::new("qa-r3-unknown-ids", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();
    env.transport.clear_requests();
    env.sink.clear();
    let missing = "00000000-0000-7000-8000-000000000000";

    // #08/#07 unknown ids -> typed not-found errors (no AI requests, no events).
    for (method, params, expected) in [
        ("ai.decide", json!({ "ai_call_id": missing, "decision": "approve" }), ErrorCode::AiCallNotFound),
        ("fix.get", json!({ "fix_id": missing }), ErrorCode::FixNotFound),
        ("fix.prepareApply", json!({ "fix_id": missing }), ErrorCode::FixNotFound),
        ("fix.reject", json!({ "fix_id": missing }), ErrorCode::FixNotFound),
        ("fix.revert", json!({ "fix_id": missing }), ErrorCode::FixNotFound),
        ("fix.prepareAi", json!({ "finding_id": missing, "mode": "solve" }), ErrorCode::FindingNotFound),
        ("approvals.get", json!({ "approval_id": missing }), ErrorCode::ApprovalNotFound),
        ("approvals.cancel", json!({ "approval_id": missing }), ErrorCode::ApprovalNotFound),
        ("approvals.decide", json!({ "approval_id": missing, "decision": "approve" }), ErrorCode::ApprovalNotFound),
        ("findings.decide", json!({ "finding_ids": [missing], "option": "leave" }), ErrorCode::FindingNotFound),
    ] {
        let e = err(env.engine.call(method, params));
        assert_eq!(e.code, expected, "method {method}: {e:?}");
    }

    // #09 is implemented: own_proposal without an instruction is a param error
    // (before any AI connection / provider request).
    let e = err(env.engine.call(
        "fix.prepareAi",
        json!({ "finding_id": f1, "mode": "own_proposal" }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.as_ref().unwrap()["field"], "instruction");

    // A scan.start rescan request from outside is still rejected.
    let e = err(env.engine.call("scan.start", json!({ "kind": "rescan" })));
    assert_eq!(e.code, ErrorCode::InvalidParams);

    // No provider request was sent by any rejected call, no workspace file
    // changed, no decision/fix/approval row was created.
    assert_eq!(env.transport.request_count(), 0, "rejected calls never reach the AI provider");
    assert_eq!(read_service(&env), original);
    assert!(env.sink.payloads("evt.fix.updated").is_empty());
    assert!(env
        .sink
        .payloads("evt.findings.updated")
        .iter()
        .all(|_| false));
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open");
    assert_eq!(detail["decision_history"], json!([]));
    let approvals = ok(env.engine.call("approvals.list", json!({ "session_id": session_id })));
    assert_eq!(approvals["total"], 0);
    let history = ok(env.engine.call("kb.history", json!({ "limit": 5 })));
    assert_eq!(history["items"], json!([]));
}

// ---------------------------------------------------------------------------
// Verification rescan failure (tool/scan error, not cancellation) -> unverified
// ---------------------------------------------------------------------------

fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_all(&from, &to);
        } else {
            fs::copy(&from, &to).unwrap();
        }
    }
}

/// Sink that temporarily moves the workspace away the moment the fix is
/// marked `applied` (right before the automatic verification rescan starts),
/// simulating a scan failure that is not a user cancellation.
struct MoveWorkspaceOnAppliedSink {
    workspace: PathBuf,
    backup: PathBuf,
    armed: Mutex<bool>,
    events: Mutex<Vec<Event>>,
}

impl EventSink for MoveWorkspaceOnAppliedSink {
    fn emit(&self, event: &Event) {
        self.events.lock().unwrap_or_else(|e| e.into_inner()).push(event.clone());
        if let Event::FixUpdated(ev) = event {
            if ev.state == "applied" {
                let mut armed = self.armed.lock().unwrap_or_else(|e| e.into_inner());
                if *armed {
                    *armed = false;
                    fs::rename(&self.workspace, &self.backup).unwrap();
                }
            }
        }
    }
}

#[test]
fn rescan_tool_error_marks_the_fix_fixed_unverified_never_verified_and_revert_still_works() {
    let root = std::env::temp_dir().join(format!("duyarga-qa-r3-rescan-error-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data_dir = root.join("data");
    let workspace = root.join("ws");
    let backup = root.join("ws-moved");
    fs::create_dir_all(&data_dir).unwrap();
    copy_dir_all(&fixture_path("sample-dotnet"), &workspace);

    let sink = Arc::new(MoveWorkspaceOnAppliedSink {
        workspace: workspace.clone(),
        backup: backup.clone(),
        armed: Mutex::new(false),
        events: Mutex::new(Vec::new()),
    });
    let transport = Arc::new(FakeTransport::new());
    let secrets = Arc::new(MemorySecretStore::new());
    let engine = Engine::open_with_ai_config(
        &data_dir,
        sink.clone(),
        EngineConfig {
            fetcher: Arc::new(MemoryFetcher::new()),
            rule_keys: vec![],
            channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
            started_at: Utc::now(),
        },
        AiRuntime {
            secrets: secrets.clone(),
            transport: transport.clone(),
            ..AiRuntime::production()
        },
    )
    .expect("engine opens");

    grant_privacy(&engine);
    ok(engine.call("workspace.choose", json!({ "path": workspace.to_string_lossy() })));
    let scan = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    let session_id = scan["session_id"].as_str().unwrap().to_string();
    ok(engine.call(
        "ai.keySet",
        json!({ "provider": "openai", "api_key": "qa-dummy-not-real-key-7kQ2", "model": "gpt-4o-mini" }),
    ));
    let f1 = finding_by_rule(&engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();

    let prepared = prepare_solve(&engine, &f1, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    transport.push_text(good_fix_text());
    let decided = ok(engine.call("ai.decide", json!({ "ai_call_id": call_id, "decision": "approve" })));
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();
    let approval_id = ok(engine.call("fix.prepareApply", json!({ "fix_id": fix_id })))["approval_id"]
        .as_str()
        .unwrap()
        .to_string();

    // Right after the approved write is marked `applied`, the workspace root
    // disappears so the automatic verification rescan fails with a scan error.
    *sink.armed.lock().unwrap() = true;
    let decided_approval = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let approval = &decided_approval["approval"];
    assert_eq!(approval["status"], "executed");
    assert_eq!(approval["result"]["rescan_outcome"], "unverified");
    assert_eq!(approval["result"]["finding_status"], "fixed_unverified");
    let rescan_scan_id = approval["result"]["rescan_scan_id"].as_str().unwrap().to_string();
    assert!(backup.exists(), "the sink moved the workspace before the rescan");

    // The change stays applied; the finding is fixed but unverified (never verified).
    let detail = ok(engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "fixed_unverified");
    assert!(detail["verified_at"].is_null(), "a failed rescan never verifies");
    assert!(detail["fixed_at"].is_string());
    let history = detail["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["outcome"], "unverified");
    assert_eq!(history[0]["status_after"], "fixed_unverified");
    assert_eq!(history[0]["rescan_scan_id"], rescan_scan_id.as_str());

    let fix = ok(engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["state"], "applied");
    assert_eq!(fix["rescan_outcome"], "unverified");
    let failed_scan = ok(engine.call("scan.get", json!({ "scan_id": rescan_scan_id })));
    assert_eq!(failed_scan["status"], "failed");
    assert_eq!(failed_scan["kind"], "rescan");
    assert_eq!(failed_scan["trigger"], "verification");
    assert!(failed_scan["error_code"].is_string());

    // Events: rescan reached `failed` (never `completed`) and the fix is unverified.
    let events = sink.events.lock().unwrap().clone();
    let rescan_statuses: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            Event::ScanUpdated(ev) if ev.scan_id == rescan_scan_id => Some(ev.status.as_str()),
            _ => None,
        })
        .collect();
    assert!(rescan_statuses.contains(&"failed"), "rescan failed event: {rescan_statuses:?}");
    assert!(!rescan_statuses.contains(&"completed"), "no completed event on failed rescan");
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::FixUpdated(ev) if ev.state == "applied" && ev.rescan_outcome.as_deref() == Some("unverified"))));

    // Put the workspace back: the applied edit is on disk and revert works.
    // Windows can briefly keep a handle on the moved directory (indexer/AV), so
    // the rename back retries with bounded backoff; the assertions are unchanged.
    move_workspace_back(&backup, &workspace);
    let applied = read_service_from(&workspace);
    assert!(applied.contains("System.Text.Json.JsonSerializer.Deserialize"));
    assert!(!applied.contains("new BinaryFormatter()"));
    let reverted = ok(engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(read_service_from(&workspace), original_service());
    let after_revert = ok(engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(after_revert["status"], "open");
    assert_eq!(after_revert["decision_history"].as_array().unwrap().len(), 2);
    assert_eq!(after_revert["decision_history"][1]["outcome"], "reverted");

    drop(engine);
    let _ = fs::remove_dir_all(&root);
}

fn read_service_from(workspace: &Path) -> String {
    fs::read_to_string(workspace.join(SERVICE_FILE)).unwrap()
}

/// Bounded retry for moving the workspace back after the sink moved it away.
/// Only a transient sharing violation is retried; the panic message keeps the
/// last OS error when the deadline passes.
fn move_workspace_back(from: &Path, to: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut attempt: u32 = 0;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return,
            Err(err) => {
                attempt += 1;
                if Instant::now() >= deadline {
                    panic!(
                        "could not move {} back to {} after {attempt} attempts: {err}",
                        from.display(),
                        to.display()
                    );
                }
                let delay = u64::from(20 * attempt.min(13));
                std::thread::sleep(Duration::from_millis(delay));
            }
        }
    }
}
