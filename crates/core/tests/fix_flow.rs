//! #08 end-to-end: approved AI fix ("Çöz") → approval gate → snapshot + atomic
//! write → automatic rescan verification → result / revert, with guard,
//! context-change, idempotency and bad-output cases.

mod support;

use duyarga_contract::ErrorCode;
use duyarga_store::repos::{findings as findings_repo, scans as scans_repo};
use serde_json::{json, Value};
use std::fs;
use support::*;

const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const SERVICE_FIND: &str = "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);";
const SERVICE_REPLACE: &str = "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();";
const TEST_FILE: &str = "tests/OrderTests.cs";
const TEST_CONTENT: &str = "using Xunit;\nnamespace Siparis.Tests;\npublic class OrderTests\n{\n    [Fact]\n    public void Total_is_two()\n    {\n        Assert.Equal(2, 1 + 1);\n    }\n}\n";

fn write(env: &TestEnv, rel: &str, content: &str) {
    let path = env.workspace.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn read(env: &TestEnv, rel: &str) -> String {
    fs::read_to_string(env.workspace.join(rel)).unwrap()
}

fn original_service() -> String {
    fs::read_to_string(fixture_path("sample-dotnet").join(SERVICE_FILE)).unwrap()
}

fn good_fix_text() -> String {
    openai_fix("BinaryFormatter yerine System.Text.Json kullan", SERVICE_FILE, SERVICE_FIND, SERVICE_REPLACE).to_string()
}

fn propose(env: &TestEnv, finding_id: &str, fix_text: String) -> (String, Value) {
    let prepared = prepare_solve(&env.engine, finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(fix_text);
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    (call_id, decided)
}

fn fix_id_of(decided: &Value) -> String {
    decided["fix_id"].as_str().expect("fix_id in ai.decide result").to_string()
}

fn prepare_apply(env: &TestEnv, fix_id: &str, client_request_id: Option<&str>) -> Value {
    let mut params = json!({ "fix_id": fix_id });
    if let Some(cid) = client_request_id {
        params["client_request_id"] = json!(cid);
    }
    ok(env.engine.call("fix.prepareApply", params))
}

#[test]
fn ai_fix_happy_path_apply_rescan_verified_then_revert() {
    let env = TestEnv::new("fix-happy", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let f1 = finding["finding_id"].as_str().unwrap().to_string();
    let original_bytes = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();

    let (call_id, decided) = propose(&env, &f1, good_fix_text());
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(decided["guard_result"], "ok");
    let fix_id = fix_id_of(&decided);

    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["state"], "proposed");
    assert_eq!(fix["files"][0]["path"], SERVICE_FILE);
    assert_eq!(fix["files"][0]["is_test_file"], false);
    assert_eq!(fix["files"][0]["removed"], 2);
    assert!(fix["files"][0]["diff"].as_str().unwrap().contains("-        var formatter = new BinaryFormatter();"));
    assert_eq!(read(&env, SERVICE_FILE), original_service(), "proposal must not write files");
    assert_eq!(env.fix(&fix_id).created_at.len() > 10, true);

    env.sink.clear();
    let prepared = prepare_apply(&env, &fix_id, Some("apply-req-1"));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["fix_id"], fix_id.as_str());
    assert_eq!(prepared["payload_hash"].as_str().unwrap().len(), 64);
    assert_eq!(prepared["requires_confirmations"], json!([]));
    let payload = &prepared["payload"];
    assert_eq!(payload["kind"], "fix_apply");
    assert_eq!(payload["fix_id"], fix_id.as_str());
    assert_eq!(payload["finding"]["finding_id"], f1.as_str());
    assert_eq!(payload["files"].as_array().unwrap().len(), 1);
    assert!(payload["reversibility"].as_str().unwrap().contains("Geri alınabilir"));
    assert_eq!(payload["touches_tests"], false);

    // Idempotent prepareApply: same client_request_id / any call while pending.
    let again = prepare_apply(&env, &fix_id, Some("apply-req-1"));
    assert_eq!(again["approval_id"], approval_id.as_str());
    let again_no_id = prepare_apply(&env, &fix_id, None);
    assert_eq!(again_no_id["approval_id"], approval_id.as_str());

    let approval = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(approval["status"], "pending");
    assert_eq!(approval["kind"], "fix_apply");
    assert_eq!(approval["subject_type"], "fix");
    assert_eq!(approval["subject_id"], fix_id.as_str());
    assert_eq!(approval["payload"]["files"][0]["path"], SERVICE_FILE);
    assert_eq!(approval["payload_hash"], prepared["payload_hash"]);
    assert_eq!(approval["client_request_id"], "apply-req-1");
    let listed = ok(env.engine.call(
        "approvals.list",
        json!({ "session_id": session_id, "status": "pending" }),
    ));
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["items"][0]["approval_id"], approval_id.as_str());

    // Approve → snapshot → atomic write → rescan → verified.
    let decided_approval = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let approval = &decided_approval["approval"];
    assert_eq!(approval["status"], "executed");
    assert_eq!(approval["decided_by"], "yerel kullanıcı");
    assert!(approval["executed_at"].is_string());
    assert_eq!(approval["result"]["rescan_outcome"], "verified");
    assert_eq!(approval["result"]["finding_status"], "verified");
    assert_eq!(approval["result"]["fix_id"], fix_id.as_str());
    let rescan_scan_id = approval["result"]["rescan_scan_id"].as_str().unwrap().to_string();
    assert!(approval["result"]["snapshot_id"].is_string());

    let after = read(&env, SERVICE_FILE);
    assert!(!after.contains("BinaryFormatter"));
    assert!(after.contains("System.Text.Json.JsonSerializer.Deserialize"));
    assert_ne!(after, original_service());

    // Verification result on the finding and its decision history.
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "verified");
    assert_eq!(detail["status_note"], Value::Null);
    assert!(detail["verified_at"].is_string());
    assert!(detail["fixed_at"].is_string());
    let history = detail["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["option"], "solve");
    assert_eq!(history[0]["status_before"], "open");
    assert_eq!(history[0]["status_after"], "verified");
    assert_eq!(history[0]["outcome"], "verified");
    assert_eq!(history[0]["fix_id"], fix_id.as_str());
    assert_eq!(history[0]["approval_id"], approval_id.as_str());
    assert_eq!(history[0]["rescan_scan_id"], rescan_scan_id.as_str());
    assert_eq!(history[0]["is_bulk"], false);
    assert_eq!(history[0]["decided_by"], "yerel kullanıcı");

    let counts = ok(env.engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["total"], 6);
    assert_eq!(counts["by_status"]["verified"], 1);
    assert_eq!(counts["by_status"]["open"], 5);

    // Rescan scan row + dedupe of the untouched findings.
    let scans = ok(env.engine.call("scan.list", json!({ "limit": 10 })));
    let latest = &scans["items"][0];
    assert_eq!(latest["scan_id"], rescan_scan_id.as_str());
    assert_eq!(latest["kind"], "rescan");
    assert_eq!(latest["trigger"], "verification");
    assert_eq!(latest["status"], "completed");
    assert_eq!(latest["findings_total"], 5, "the fixed finding is no longer produced");
    let listed_findings = findings_list(&env.engine, &session_id);
    assert_eq!(listed_findings.len(), 6, "other findings are deduplicated, no new rows");
    assert_eq!(
        listed_findings.iter().filter(|f| f["finding_id"] == f1.as_str()).count(),
        1
    );

    // Events: fix/ai/scan/findings invalidation events were emitted in order.
    let names = env.sink.names();
    for expected in [
        "evt.fix.updated",
        "evt.scan.updated",
        "evt.scan.progress",
        "evt.findings.updated",
    ] {
        assert!(names.iter().any(|n| n == expected), "missing event {expected} in {names:?}");
    }
    let fix_events = env.sink.payloads("evt.fix.updated");
    assert!(fix_events.iter().any(|p| p["state"] == "applied" && p["rescan_outcome"].is_null()));
    assert!(fix_events.iter().any(|p| p["state"] == "applied" && p["rescan_outcome"] == "verified"));
    assert!(env
        .sink
        .payloads("evt.scan.updated")
        .iter()
        .any(|p| p["scan_id"] == rescan_scan_id.as_str() && p["status"] == "running"));
    assert!(env
        .sink
        .payloads("evt.scan.updated")
        .iter()
        .any(|p| p["scan_id"] == rescan_scan_id.as_str() && p["status"] == "completed"));
    assert!(env.sink.payloads("evt.scan.progress").iter().any(|p| p["scan_id"] == rescan_scan_id.as_str()));

    // Persisted rows: fix applied + snapshot available, original bytes in the snapshot.
    let fix_row = env.fix(&fix_id);
    assert_eq!(fix_row.state, "applied");
    assert_eq!(fix_row.rescan_outcome.as_deref(), Some("verified"));
    assert_eq!(fix_row.rescan_scan_id.as_deref(), Some(rescan_scan_id.as_str()));
    assert_eq!(fix_row.test_expectation_changed, false);
    let snapshot_id = fix_row.snapshot_id.clone().expect("snapshot_id on applied fix");
    let snapshot = env.snapshot(&snapshot_id);
    assert_eq!(snapshot.state, "available");
    assert_eq!(snapshot.purpose, "fix_apply");
    assert_eq!(snapshot.ref_id, fix_id);
    assert_eq!(snapshot.file_count, 1);
    let copied = fs::read(env.data_dir.join(&snapshot.dir_path).join("files").join(SERVICE_FILE)).unwrap();
    assert_eq!(copied, original_bytes);
    let db = env.db();
    assert_eq!(
        scans_repo::get(&db.conn(), &rescan_scan_id).unwrap().unwrap().parents_json.as_deref(),
        Some(json!([f1]).to_string().as_str())
    );

    // Verified findings do not accept file-non-changing decisions.
    let e = err(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f1], "option": "leave" }),
    ));
    assert_eq!(e.code, ErrorCode::FindingNotDecidable);
    assert_eq!(e.details.unwrap()["status"], "verified");

    // A second decide on the same approval is rejected.
    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalAlreadyDecided);
    assert_eq!(e.details.unwrap()["status"], "executed");

    // Revert: restores bytes, finding back to open, records "reverted" history.
    env.sink.clear();
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert!(reverted["reverted_at"].is_string());
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_bytes);
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open");
    assert_eq!(detail["status_note"], Value::Null);
    assert_eq!(detail["verified_at"], Value::Null);
    assert_eq!(detail["fixed_at"], Value::Null);
    let history = detail["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1]["option"], "solve");
    assert_eq!(history[1]["outcome"], "reverted");
    assert_eq!(history[1]["status_before"], "verified");
    assert_eq!(history[1]["status_after"], "open");
    assert_eq!(env.snapshot(&snapshot_id).state, "restored");
    let counts = ok(env.engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["by_status"]["open"], 6);
    assert_eq!(counts["by_status"]["verified"], 0);
    assert!(env.sink.payloads("evt.fix.updated").last().unwrap()["state"] == "reverted");
    assert!(!env.sink.payloads("evt.findings.updated").is_empty());

    // Invalid transitions after revert.
    let e = err(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(e.code, ErrorCode::FixInvalidState);
    let e = err(env.engine.call("fix.reject", json!({ "fix_id": fix_id })));
    assert_eq!(e.code, ErrorCode::FixInvalidState);
    let e = err(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    assert_eq!(e.code, ErrorCode::FixInvalidState);
    let e = err(env.engine.call("fix.get", json!({ "fix_id": "00000000-0000-7000-8000-000000000000" })));
    assert_eq!(e.code, ErrorCode::FixNotFound);
    // Approving a new fix for the now-open finding is possible again (new call/fix).
    let fresh = prepare_solve(&env.engine, &f1, None);
    assert_eq!(fresh["status"], "awaiting_approval");
    let _ = call_id;
}

#[test]
fn still_open_rescan_keeps_the_finding_open_with_note_and_supersedes_link() {
    let env = TestEnv::new("fix-still-open", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let f1 = finding["finding_id"].as_str().unwrap().to_string();

    // An edit that does not remove the vulnerable pattern.
    let harmless = openai_fix(
        "Yalnızca not eklendi",
        SERVICE_FILE,
        "        // Fixture: unsafe deserialization of untrusted input (DUY-NET-001).",
        "        // Reviewed by the team.\n        // Fixture: unsafe deserialization of untrusted input (DUY-NET-001).",
    )
    .to_string();
    let (_, decided) = propose(&env, &f1, harmless);
    assert_eq!(decided["guard_result"], "ok");
    let fix_id = fix_id_of(&decided);
    let prepared = prepare_apply(&env, &fix_id, None);
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();

    let decided_approval = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let approval = &decided_approval["approval"];
    assert_eq!(approval["status"], "executed");
    assert_eq!(approval["result"]["rescan_outcome"], "still_open");
    assert_eq!(approval["result"]["finding_status"], "open");
    let rescan_scan_id = approval["result"]["rescan_scan_id"].as_str().unwrap().to_string();
    assert!(read(&env, SERVICE_FILE).contains("Reviewed by the team."));

    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open");
    assert_eq!(detail["status_note"], "hâlâ açık");
    assert_eq!(detail["verified_at"], Value::Null);
    let history = detail["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["outcome"], "still_open");
    assert_eq!(history[0]["status_before"], "open");
    assert_eq!(history[0]["status_after"], "open");
    assert_eq!(history[0]["rescan_scan_id"], rescan_scan_id.as_str());

    // The rescan produced the finding again: old stays open, new row supersedes it.
    let items = findings_list(&env.engine, &session_id);
    assert_eq!(items.len(), 7, "one superseding finding added; other findings deduplicated");
    let superseding: Vec<&Value> = items
        .iter()
        .filter(|f| f["finding_id"] != f1.as_str() && f["rule_id"] == "DUY-NET-001")
        .collect();
    assert_eq!(superseding.len(), 1);
    let new_id = superseding[0]["finding_id"].as_str().unwrap().to_string();
    let db = env.db();
    let conn = db.conn();
    let old_row = findings_repo::get(&conn, &f1).unwrap().unwrap();
    assert_eq!(old_row.status.as_str(), "open");
    assert_eq!(old_row.status_note.as_deref(), Some("hâlâ açık"));
    assert!(old_row.supersedes_finding_id.is_none());
    let new_row = findings_repo::get(&conn, &new_id).unwrap().unwrap();
    assert_eq!(new_row.supersedes_finding_id.as_deref(), Some(f1.as_str()));
    assert_eq!(new_row.last_scan_id.as_deref(), Some(rescan_scan_id.as_str()));
    drop(conn);
    let fix_row = env.fix(&fix_id);
    assert_eq!(fix_row.rescan_outcome.as_deref(), Some("still_open"));
    assert_eq!(fix_row.state, "applied");
    // The finding is still open, so a file-non-changing decision is accepted again.
    let decided_leave = ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f1], "option": "leave" }),
    ));
    assert_eq!(decided_leave["items"][0]["status"], "untouched_user_decision");
    assert_eq!(decided_leave["items"][0]["status_note"], Value::Null);
    let history = decided_leave["items"][0]["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1]["status_before"], "open");
}

#[test]
fn cancelled_rescan_marks_the_fix_fixed_unverified_never_verified() {
    let env = TestEnv::new("fix-rescan-cancel", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let f1 = finding["finding_id"].as_str().unwrap().to_string();
    let (_, decided) = propose(&env, &f1, good_fix_text());
    let fix_id = fix_id_of(&decided);
    let prepared = prepare_apply(&env, &fix_id, None);
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();

    // The sink cancels the verification rescan as soon as it starts running.
    env.sink.clear();
    env.sink.arm_cancel_rescan(env.engine.clone());
    let decided_approval = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let approval = &decided_approval["approval"];
    assert_eq!(approval["status"], "executed");
    assert_eq!(approval["result"]["rescan_outcome"], "unverified");
    assert_eq!(approval["result"]["finding_status"], "fixed_unverified");
    let rescan_scan_id = approval["result"]["rescan_scan_id"].as_str().unwrap().to_string();

    // The change stays applied, the finding is fixed but unverified.
    assert!(!read(&env, SERVICE_FILE).contains("new BinaryFormatter()"));
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "fixed_unverified");
    assert_eq!(detail["status_note"], Value::Null);
    assert_eq!(detail["verified_at"], Value::Null);
    assert!(detail["fixed_at"].is_string());
    let history = detail["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["outcome"], "unverified");
    assert_eq!(history[0]["status_after"], "fixed_unverified");
    assert_eq!(history[0]["rescan_scan_id"], rescan_scan_id.as_str());
    let fix_row = env.fix(&fix_id);
    assert_eq!(fix_row.state, "applied");
    assert_eq!(fix_row.rescan_outcome.as_deref(), Some("unverified"));
    let db = env.db();
    let scan_row = scans_repo::get(&db.conn(), &rescan_scan_id).unwrap().unwrap();
    assert_eq!(scan_row.status.as_str(), "cancelled");
    drop(db);
    let scan_events = env.sink.payloads("evt.scan.updated");
    assert!(scan_events
        .iter()
        .any(|p| p["scan_id"] == rescan_scan_id.as_str() && p["status"] == "cancelled"));
    assert!(!scan_events
        .iter()
        .any(|p| p["scan_id"] == rescan_scan_id.as_str() && p["status"] == "completed"));
    assert!(env
        .sink
        .payloads("evt.fix.updated")
        .iter()
        .any(|p| p["state"] == "applied" && p["rescan_outcome"] == "unverified"));

    // fixed_unverified does not accept file-non-changing decisions, but revert works.
    let e = err(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f1], "option": "leave" }),
    ));
    assert_eq!(e.code, ErrorCode::FindingNotDecidable);
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open");
    assert_eq!(detail["decision_history"].as_array().unwrap().len(), 2);
    assert_eq!(detail["decision_history"][1]["outcome"], "reverted");
}

#[test]
fn approval_reject_and_cancel_leave_the_workspace_untouched() {
    let env = TestEnv::new("fix-reject-cancel", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let f1 = finding["finding_id"].as_str().unwrap().to_string();
    let original_bytes = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();

    // Reject a pending approval.
    let (_, decided) = propose(&env, &f1, good_fix_text());
    let fix_id = fix_id_of(&decided);
    let prepared = prepare_apply(&env, &fix_id, Some("rej-1"));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    env.sink.clear();
    let rejected = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "reject" }),
    ));
    assert_eq!(rejected["approval"]["status"], "rejected");
    assert_eq!(rejected["approval"]["decided_by"], "yerel kullanıcı");
    assert_eq!(rejected["approval"]["executed_at"], Value::Null);
    assert_eq!(rejected["approval"]["result"], Value::Null);
    assert_eq!(env.fix(&fix_id).state, "rejected");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_bytes);
    assert_eq!(env.sink.payloads("evt.fix.updated").last().unwrap()["state"], "rejected");
    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalAlreadyDecided);
    assert_eq!(e.details.unwrap()["status"], "rejected");
    let e = err(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    assert_eq!(e.code, ErrorCode::FixInvalidState);

    // Cancel a pending approval, then reject the fix and prepare a fresh fix.
    let (_, decided2) = propose(&env, &f1, good_fix_text());
    let fix2 = fix_id_of(&decided2);
    let approval2 = prepare_apply(&env, &fix2, Some("c1"))["approval_id"].as_str().unwrap().to_string();
    let cancelled = ok(env.engine.call("approvals.cancel", json!({ "approval_id": approval2 })));
    assert_eq!(cancelled["approval"]["status"], "cancelled");
    assert_eq!(cancelled["approval"]["invalidated_reason"], "cancelled_by_user");
    assert_eq!(env.fix(&fix2).state, "proposed");
    let e = err(env.engine.call(
        "approvals.cancel",
        json!({ "approval_id": approval2 }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalAlreadyDecided);
    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval2, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalAlreadyDecided);

    // A cancelled approval allows preparing again (new approval row).
    let approval3 = prepare_apply(&env, &fix2, Some("c2"))["approval_id"].as_str().unwrap().to_string();
    assert_ne!(approval3, approval2);
    let rejected_fix = ok(env.engine.call("fix.reject", json!({ "fix_id": fix2 })));
    assert_eq!(rejected_fix["state"], "rejected");
    // Rejecting the fix invalidates the pending approval opened for it.
    let approval3_row = env.approval(&approval3);
    assert_eq!(approval3_row.status, "invalidated");
    assert_eq!(approval3_row.invalidated_reason.as_deref(), Some("fix_rejected"));
    // Rejecting again is idempotent.
    let again = ok(env.engine.call("fix.reject", json!({ "fix_id": fix2 })));
    assert_eq!(again["state"], "rejected");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_bytes);

    // Unknown ids & params.
    let e = err(env.engine.call("approvals.get", json!({ "approval_id": "nope" })));
    assert_eq!(e.code, ErrorCode::ApprovalNotFound);
    let e = err(env.engine.call("approvals.cancel", json!({ "approval_id": "nope" })));
    assert_eq!(e.code, ErrorCode::ApprovalNotFound);
    let e = err(env.engine.call("approvals.decide", json!({ "approval_id": "nope", "decision": "approve" })));
    assert_eq!(e.code, ErrorCode::ApprovalNotFound);
    let e = err(env.engine.call(
        "approvals.list",
        json!({ "session_id": session_id, "status": "weird" }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.unwrap()["field"], "status");
    let e = err(env.engine.call("approvals.list", json!({ "session_id": "missing" })));
    assert_eq!(e.code, ErrorCode::SessionNotFound);
}

#[test]
fn workspace_change_after_prepare_invalidates_the_approval_and_never_overwrites() {
    let env = TestEnv::new("fix-context-changed", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let f1 = finding["finding_id"].as_str().unwrap().to_string();
    let (_, decided) = propose(&env, &f1, good_fix_text());
    let fix_id = fix_id_of(&decided);
    let approval_id = prepare_apply(&env, &fix_id, None)["approval_id"].as_str().unwrap().to_string();

    // Someone edits the target file after the approval was prepared.
    let mut edited = original_service();
    edited.push_str("\n// external edit\n");
    fs::write(env.workspace.join(SERVICE_FILE), &edited).unwrap();
    env.sink.clear();
    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalContextChanged);
    let details = e.details.unwrap();
    assert_eq!(details["reason"], "file_hash_changed");
    assert_eq!(details["retryable"], true);
    assert_eq!(details["files"], json!([SERVICE_FILE]));
    let approval = env.approval(&approval_id);
    assert_eq!(approval.status, "invalidated");
    assert_eq!(approval.invalidated_reason.as_deref(), Some("context_changed"));
    let fix = env.fix(&fix_id);
    assert_eq!(fix.state, "invalidated");
    assert_eq!(fix.invalidated_reason.as_deref(), Some("context_changed"));
    assert_eq!(read(&env, SERVICE_FILE), edited, "the external edit is never overwritten");
    assert!(env
        .sink
        .payloads("evt.fix.updated")
        .iter()
        .any(|p| p["state"] == "invalidated"));
    // No rescan was started.
    let scans = ok(env.engine.call("scan.list", json!({ "limit": 10 })));
    assert_eq!(scans["items"].as_array().unwrap().len(), 1);
}

#[test]
fn workspace_change_before_prepare_apply_invalidates_the_fix() {
    let env = TestEnv::new("fix-base-changed", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let f1 = finding["finding_id"].as_str().unwrap().to_string();
    let (_, decided) = propose(&env, &f1, good_fix_text());
    let fix_id = fix_id_of(&decided);

    fs::write(env.workspace.join(SERVICE_FILE), "// rewritten by hand\n").unwrap();
    let e = err(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    assert_eq!(e.code, ErrorCode::ApprovalContextChanged);
    let details = e.details.unwrap();
    assert_eq!(details["fix_id"], fix_id.as_str());
    assert_eq!(details["reason"], "file_hash_changed");
    assert_eq!(details["files"], json!([SERVICE_FILE]));
    assert_eq!(env.fix(&fix_id).state, "invalidated");
    assert_eq!(read(&env, SERVICE_FILE), "// rewritten by hand\n");
    let listed = ok(env.engine.call("approvals.list", json!({ "session_id": session_id })));
    assert_eq!(listed["total"], 0, "no approval row was opened for a stale fix");
}

#[test]
fn bad_model_output_and_unsafe_paths_are_rejected_without_writes() {
    let env = TestEnv::new("fix-bad-output", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let f1 = finding["finding_id"].as_str().unwrap().to_string();
    let original_bytes = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();

    let marker = "MODEL_OUTPUT_MARKER_9F3";
    let bad_texts: Vec<String> = vec![
        format!("{marker} I cannot help with that."),
        openai_fix("escape", "../outside.cs", "a", "b").to_string(),
        openai_fix("absolute", "C:/Windows/win.ini", "a", "b").to_string(),
        openai_fix("git", ".git/config", "a", "b").to_string(),
        openai_fix("missing file", "src/NoSuchFile.cs", "a", "b").to_string(),
        openai_fix("not found", SERVICE_FILE, "this text does not exist", "x").to_string(),
        openai_fix("no-op", SERVICE_FILE, "namespace Siparis.Api.Services;", "namespace Siparis.Api.Services;").to_string(),
    ];
    for text in bad_texts {
        let prepared = prepare_solve(&env.engine, &f1, None);
        let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
        env.transport.push_text(text.clone());
        let e = err(env.engine.call(
            "ai.decide",
            json!({ "ai_call_id": call_id, "decision": "approve" }),
        ));
        assert_eq!(e.code, ErrorCode::FixBadResponse, "text: {text}");
        assert_eq!(e.details.unwrap()["ai_call_id"], call_id.as_str());
        let call = env.ai_call(&call_id);
        assert_eq!(call.status, "failed");
        assert_eq!(call.error_code.as_deref(), Some("FIX_BAD_RESPONSE"));
        assert!(call.response_sha256.as_deref().unwrap().len() == 64);
        assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_bytes);
    }
    // The raw model responses are never persisted as text.
    assert!(!data_dir_contains(&env.data_dir, marker));
    let listed = ok(env.engine.call("approvals.list", json!({ "session_id": session_id })));
    assert_eq!(listed["total"], 0);
    assert_eq!(findings_list(&env.engine, &session_id).len(), 6);

    // Transport failures on approval surface as typed AI errors, no fix created.
    let prepared = prepare_solve(&env.engine, &f1, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push(Reply::Fail(duyarga_ai::transport::AiTransportErrorKind::Offline, "offline".into()));
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiOffline);
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "failed");
    assert_eq!(call.error_code.as_deref(), Some("AI_OFFLINE"));
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_bytes);
}

#[test]
fn test_guard_blocks_skip_and_requires_confirmation_for_expectation_changes() {
    let env = TestEnv::new("fix-guard", Some("sample-dotnet"));
    write(&env, TEST_FILE, TEST_CONTENT);
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let f1 = finding["finding_id"].as_str().unwrap().to_string();
    let original_test = fs::read(env.workspace.join(TEST_FILE)).unwrap();
    let original_service = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();

    // (A) A patch that skips a test alongside a production fix is blocked.
    let blocked_text = json!({
        "summary": "testi atla",
        "edits": [
            { "path": SERVICE_FILE, "find": SERVICE_FIND, "replace": SERVICE_REPLACE },
            { "path": TEST_FILE, "find": "    [Fact]\n    public void Total_is_two()", "replace": "    [Fact(Skip = \"geçici\")]\n    public void Total_is_two()" }
        ]
    })
    .to_string();
    let prepared = prepare_solve(&env.engine, &f1, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(blocked_text);
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::FixGuardBlocked);
    let details = e.details.unwrap();
    assert_eq!(details["guard_result"], "blocked_test_removal_or_skip");
    let blocked_fix = details["fix_id"].as_str().unwrap().to_string();
    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": blocked_fix })));
    assert_eq!(fix["state"], "proposed");
    assert_eq!(fix["guard_result"], "blocked_test_removal_or_skip");
    assert_eq!(fix["touches_tests"], true);
    assert_eq!(fs::read(env.workspace.join(TEST_FILE)).unwrap(), original_test);
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service);
    let e = err(env.engine.call("fix.prepareApply", json!({ "fix_id": blocked_fix })));
    assert_eq!(e.code, ErrorCode::FixGuardBlocked);
    let rejected = ok(env.engine.call("fix.reject", json!({ "fix_id": blocked_fix })));
    assert_eq!(rejected["state"], "rejected");

    // (B) Changing a test expectation needs the explicit confirmation flag.
    let expectation_text = openai_fix(
        "beklentiyi güncelle",
        TEST_FILE,
        "Assert.Equal(2, 1 + 1);",
        "Assert.Equal(3, 1 + 1);",
    )
    .to_string();
    let (_, decided) = propose(&env, &f1, expectation_text);
    assert_eq!(decided["guard_result"], "expectation_requires_confirm");
    let fix_id = fix_id_of(&decided);
    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["guard_result"], "expectation_requires_confirm");
    assert_eq!(fix["touches_tests"], true);
    assert_eq!(fix["test_expectation_changed"], true);
    assert_eq!(fix["files"][0]["is_test_file"], true);

    let prepared_apply = prepare_apply(&env, &fix_id, None);
    assert_eq!(prepared_apply["requires_confirmations"], json!(["test_expectation_change"]));
    assert_eq!(
        prepared_apply["payload"]["requires_confirmations"],
        json!(["test_expectation_change"])
    );
    let approval_id = prepared_apply["approval_id"].as_str().unwrap().to_string();
    env.sink.clear();

    // Without confirmation the approval stays pending and nothing is applied.
    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalConfirmationRequired);
    assert_eq!(e.details.unwrap()["required"], json!(["test_expectation_change"]));
    assert_eq!(env.approval(&approval_id).status, "pending");
    assert_eq!(fs::read(env.workspace.join(TEST_FILE)).unwrap(), original_test);
    assert!(env.sink.payloads("evt.scan.updated").is_empty(), "no rescan started");

    // A wrong confirmation value is not enough either.
    let e = err(env.engine.call(
        "approvals.decide",
        json!({
            "approval_id": approval_id,
            "decision": "approve",
            "confirmations": { "major_risk": true }
        }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalConfirmationRequired);

    // With test_expectation_change=true the fix is applied and recorded.
    let decided_approval = ok(env.engine.call(
        "approvals.decide",
        json!({
            "approval_id": approval_id,
            "decision": "approve",
            "confirmations": { "test_expectation_change": true }
        }),
    ));
    let approval = &decided_approval["approval"];
    assert_eq!(approval["status"], "executed");
    assert_eq!(approval["confirmations"]["test_expectation_change"], true);
    // Changing an assertion does not remove the vulnerability: still open.
    assert_eq!(approval["result"]["rescan_outcome"], "still_open");
    assert!(read(&env, TEST_FILE).contains("Assert.Equal(3, 1 + 1);"));
    assert_eq!(env.fix(&fix_id).test_expectation_changed, true);
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open");
    assert_eq!(detail["status_note"], "hâlâ açık");

    // Revert restores the original test expectation.
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(fs::read(env.workspace.join(TEST_FILE)).unwrap(), original_test);
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service);
}

#[test]
fn revert_is_refused_when_the_workspace_changed_after_apply() {
    let env = TestEnv::new("fix-revert-conflict", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let f1 = finding["finding_id"].as_str().unwrap().to_string();
    let (_, decided) = propose(&env, &f1, good_fix_text());
    let fix_id = fix_id_of(&decided);
    let approval_id = prepare_apply(&env, &fix_id, None)["approval_id"].as_str().unwrap().to_string();
    ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let applied_content = read(&env, SERVICE_FILE);
    let later = format!("{applied_content}\n// later manual edit\n");
    fs::write(env.workspace.join(SERVICE_FILE), &later).unwrap();

    let e = err(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(e.code, ErrorCode::FixRevertConflict);
    assert_eq!(e.details.unwrap()["files"], json!([SERVICE_FILE]));
    assert_eq!(read(&env, SERVICE_FILE), later, "conflicting revert must not overwrite");
    assert_eq!(env.fix(&fix_id).state, "applied");
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "verified");
}

#[test]
fn prepare_ai_and_prepare_apply_are_idempotent_and_respect_fix_state() {
    let env = TestEnv::new("fix-idempotency", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let f1 = finding["finding_id"].as_str().unwrap().to_string();

    // prepareAi with a client_request_id returns the same call while pending.
    let first = prepare_solve(&env.engine, &f1, Some("prep-1"));
    let call1 = first["ai_call_id"].as_str().unwrap().to_string();
    let second = prepare_solve(&env.engine, &f1, Some("prep-1"));
    assert_eq!(second["ai_call_id"], call1.as_str());
    assert_eq!(second["context_hash"], first["context_hash"]);
    let third = prepare_solve(&env.engine, &f1, None);
    assert_eq!(third["ai_call_id"], call1.as_str(), "an existing pending call is reused");
    assert_eq!(env.transport.request_count(), 1, "only the key verification call was sent");

    env.transport.push_text(good_fix_text());
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call1, "decision": "approve" }),
    ));
    let fix_id = fix_id_of(&decided);
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call1, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiCallAlreadyDecided);
    // Reusing the consumed client_request_id reports the decided call.
    let e = err(env.engine.call(
        "fix.prepareAi",
        json!({ "finding_id": f1, "mode": "solve", "client_request_id": "prep-1" }),
    ));
    assert_eq!(e.code, ErrorCode::AiCallAlreadyDecided);

    let prepared = prepare_apply(&env, &fix_id, Some("apply-1"));
    let approval1 = prepared["approval_id"].as_str().unwrap().to_string();
    let again = prepare_apply(&env, &fix_id, Some("apply-1"));
    assert_eq!(again["approval_id"], approval1.as_str());
    let third_apply = prepare_apply(&env, &fix_id, None);
    assert_eq!(third_apply["approval_id"], approval1.as_str());

    ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval1, "decision": "approve" }),
    ));
    // Reusing the client_request_id after execution reports already decided.
    let e = err(env.engine.call(
        "fix.prepareApply",
        json!({ "fix_id": fix_id, "client_request_id": "apply-1" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalAlreadyDecided);
    // The verified finding cannot be fixed again.
    let e = err(env.engine.call(
        "fix.prepareAi",
        json!({ "finding_id": f1, "mode": "solve" }),
    ));
    assert_eq!(e.code, ErrorCode::FixNotApplicable);
    assert_eq!(e.details.unwrap()["reason"], "finding_not_open");

    let _ = session_id;
}
