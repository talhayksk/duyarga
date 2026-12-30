//! #09 "apply my own proposal": AI-assisted own proposal (`fix.prepareAi`
//! mode `own_proposal` + user instruction) and the no-AI user-edited diff
//! (`fix.composeUserEdit`, `fix.prepareUserDiff`), with the same approval
//! gate, rescan verification and revert path as #08.

mod support;

use duyarga_contract::ErrorCode;
use duyarga_store::repos::fixes as fixes_repo;
use serde_json::{json, Value};
use std::fs;
use support::*;

const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const SERVICE_FIND: &str = "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);";
const SERVICE_REPLACE: &str = "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();";
const TEST_FILE: &str = "tests/OrderTests.cs";
const TEST_CONTENT: &str = "using Xunit;\nnamespace Siparis.Tests;\npublic class OrderTests\n{\n    [Fact]\n    public void Total_is_two()\n    {\n        Assert.Equal(2, 1 + 1);\n    }\n}\n";

fn original_service() -> String {
    fs::read_to_string(fixture_path("sample-dotnet").join(SERVICE_FILE)).unwrap()
}

fn write_file(env: &TestEnv, rel: &str, content: &str) {
    let path = env.workspace.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let conn = db.conn();
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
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

fn prepare_own(env: &TestEnv, finding_id: &str, instruction: &str, cid: Option<&str>) -> Value {
    let mut params = json!({
        "finding_id": finding_id,
        "mode": "own_proposal",
        "instruction": instruction,
    });
    if let Some(cid) = cid {
        params["client_request_id"] = json!(cid);
    }
    ok(env.engine.call("fix.prepareAi", params))
}

fn user_diff(env: &TestEnv, finding_id: &str, files: Value) -> Value {
    ok(env.engine.call(
        "fix.prepareUserDiff",
        json!({ "finding_id": finding_id, "files": files }),
    ))
}

#[test]
fn own_proposal_happy_path_records_instruction_and_runs_the_full_chain() {
    let env = TestEnv::new("own-happy", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();
    let instruction = "  BinaryFormatter yerine System.Text.Json kullanılsın  ";
    let trimmed = instruction.trim();

    // Context manifest: finding + user instruction + bounded file window + not_sent.
    env.sink.clear();
    let prepared = prepare_own(&env, &f1, instruction, Some("own-req-1"));
    assert_eq!(prepared["status"], "awaiting_approval");
    assert_eq!(prepared["finding_id"], f1.as_str());
    assert_eq!(prepared["provider"], "openai");
    assert_eq!(prepared["context_hash"].as_str().unwrap().len(), 64);
    let items = prepared["items"].as_array().unwrap();
    let keys: Vec<&str> = items.iter().map(|i| i["key"].as_str().unwrap()).collect();
    assert_eq!(keys, vec!["instruction", "finding", "own_instruction", "file"]);
    let own_item = items.iter().find(|i| i["key"] == "own_instruction").unwrap();
    assert!(own_item["preview"].as_str().unwrap().contains("BinaryFormatter yerine System.Text.Json"));
    assert!(own_item.get("content").is_none(), "public manifest never exposes content");
    let not_sent: Vec<&str> = prepared["not_sent"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(not_sent.contains(&"diğer dosyalar") && not_sent.contains(&"diğer bulgular"));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let call = env.ai_call(&call_id);
    assert_eq!(call.purpose, "own_proposal_to_diff");
    assert_eq!(call.linked_entity_type.as_deref(), Some("finding"));
    assert_eq!(call.linked_entity_id.as_deref(), Some(f1.as_str()));
    assert_eq!(call.status, "awaiting_approval");
    assert!(call.context_manifest_json.contains(trimmed), "instruction stored in the manifest");
    assert_eq!(env.transport.request_count(), 1, "prepare sends nothing (only keySet verified)");

    // Idempotent client_request_id while pending.
    let again = prepare_own(&env, &f1, instruction, Some("own-req-1"));
    assert_eq!(again["ai_call_id"], call_id.as_str());
    assert_eq!(count_rows(&env, "ai_calls"), 2, "key_verify + own_proposal_to_diff");

    // Approve → provider receives the approved manifest (incl. instruction) → proposed fix.
    env.transport.push_text(good_fix_text());
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(decided["guard_result"], "ok");
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();
    assert_eq!(env.transport.request_count(), 2);
    let body = String::from_utf8_lossy(&env.transport.last_request().body).to_string();
    assert!(body.contains(trimmed), "the sent body carries the approved user instruction");
    assert!(body.contains("Kullanıcının kendi önerisi"));
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original, "proposal never writes");

    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["state"], "proposed");
    assert_eq!(fix["origin"], "ai_own_proposal");
    assert_eq!(fix["own_proposal_text"], trimmed);
    assert_eq!(fix["ai_call_id"], call_id.as_str());
    assert_eq!(fix["files"][0]["path"], SERVICE_FILE);

    // composeUserEdit: read-only editable content (base + proposed).
    let compose = ok(env.engine.call("fix.composeUserEdit", json!({ "fix_id": fix_id })));
    assert_eq!(compose["fix_id"], fix_id.as_str());
    assert_eq!(compose["origin"], "ai_own_proposal");
    assert_eq!(compose["state"], "proposed");
    assert_eq!(compose["finding_id"], f1.as_str());
    assert_eq!(compose["files"][0]["path"], SERVICE_FILE);
    assert_eq!(compose["files"][0]["before"], original_service());
    assert!(compose["files"][0]["after"].as_str().unwrap().contains("System.Text.Json"));
    assert_eq!(compose["files"][0]["is_test_file"], false);
    assert_eq!(compose["base_manifest"][0]["path"], SERVICE_FILE);
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original, "composeUserEdit never writes");

    // prepareApply → approval → apply → rescan → verified.
    let prepared_apply = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = prepared_apply["approval_id"].as_str().unwrap().to_string();
    let applied = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(applied["approval"]["status"], "executed");
    assert_eq!(applied["approval"]["result"]["rescan_outcome"], "verified");
    assert_eq!(applied["approval"]["result"]["finding_status"], "verified");
    let after = fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap();
    assert!(!after.contains("BinaryFormatter"));
    assert!(after.contains("System.Text.Json"));

    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "verified");
    let history = detail["decision_history"].as_array().unwrap();
    let last = history.last().unwrap();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "verified");
    assert_eq!(last["own_proposal_text"], trimmed);
    assert_eq!(last["fix_id"], fix_id.as_str());
    assert_eq!(last["approval_id"], approval_id.as_str());
    assert_eq!(last["decided_by"], "yerel kullanıcı");
    assert!(last["decided_at"].as_str().unwrap().ends_with('Z'));
    assert_eq!(last["rescan_scan_id"].as_str().unwrap().len() > 10, true);
    let fix_event_payloads = env.sink.payloads("evt.fix.updated");
    let fix_events: Vec<&str> = fix_event_payloads
        .iter()
        .filter_map(|p| p["state"].as_str())
        .collect();
    assert!(fix_events.contains(&"proposed") && fix_events.contains(&"applied"), "events: {fix_events:?}");
    assert!(env.sink.payloads("evt.ai.updated").iter().any(|p| p["status"] == "awaiting_approval"));
    assert!(env.sink.payloads("evt.ai.updated").iter().any(|p| p["status"] == "succeeded"));

    // Revert: single step, restores bytes, finding open, instruction kept in history.
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open");
    let history = detail["decision_history"].as_array().unwrap();
    let last = history.last().unwrap();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "reverted");
    assert_eq!(last["own_proposal_text"], trimmed);
    assert_eq!(history.len(), 2);
}

#[test]
fn own_proposal_params_no_key_deny_and_invalid_output() {
    let env = TestEnv::new("own-errors", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();

    // Parameter validation: missing / empty / too-long instruction.
    for (params, field) in [
        (json!({ "finding_id": f1, "mode": "own_proposal" }), "instruction"),
        (json!({ "finding_id": f1, "mode": "own_proposal", "instruction": "   " }), "instruction"),
        (
            json!({ "finding_id": f1, "mode": "own_proposal", "instruction": "a".repeat(4001) }),
            "instruction",
        ),
    ] {
        let e = err(env.engine.call("fix.prepareAi", params));
        assert_eq!(e.code, ErrorCode::InvalidParams, "{e:?}");
        assert_eq!(e.details.as_ref().unwrap()["field"], field);
    }
    // No AI key connected → own_proposal requires the key.
    let e = err(env.engine.call(
        "fix.prepareAi",
        json!({ "finding_id": f1, "mode": "own_proposal", "instruction": "Bir şey yap" }),
    ));
    assert_eq!(e.code, ErrorCode::AiKeyMissing);
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(count_rows(&env, "ai_calls"), 0);

    connect_openai(&env);
    env.transport.clear_requests();
    env.sink.clear();
    let instruction = "BinaryFormatter kullanımını kaldır";

    // Deny: nothing is sent, no fix, decision history records the text and rejection.
    let prepared = prepare_own(&env, &f1, instruction, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let denied = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "deny" }),
    ));
    assert_eq!(denied["status"], "denied");
    assert_eq!(denied["decision"], "deny");
    assert!(denied.get("fix_id").map(|v| v.is_null()).unwrap_or(true));
    assert_eq!(env.transport.request_count(), 0, "deny sends nothing to the provider");
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(env.ai_call(&call_id).status, "denied");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open");
    let history = detail["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["option"], "apply_own");
    assert_eq!(history[0]["outcome"], "not_applicable");
    assert_eq!(history[0]["own_proposal_text"], instruction);
    assert_eq!(history[0]["status_before"], "open");
    assert_eq!(history[0]["status_after"], "open");
    assert!(env.sink.payloads("evt.findings.updated").len() == 1);

    // Invalid AI output → typed error, call failed, no fix, no writes, raw reply not stored.
    env.transport.push_text("Üzgünüm, bunu yapamam.");
    let prepared = prepare_own(&env, &f1, "başka bir talimat", None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::FixBadResponse, "{e:?}");
    assert_eq!(e.details.as_ref().unwrap()["ai_call_id"], call_id.as_str());
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "failed");
    assert_eq!(call.error_code.as_deref(), Some("FIX_BAD_RESPONSE"));
    assert!(call.response_sha256.is_some());
    assert!(!call.context_manifest_json.contains("Üzgünüm"));
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open");
}

#[test]
fn own_proposal_guard_blocks_test_skip_edits() {
    let env = TestEnv::new("own-guard", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    write_file(&env, TEST_FILE, TEST_CONTENT);
    connect_openai(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original_service = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();

    let reply = openai_fix(
        "Testi atla",
        TEST_FILE,
        "    [Fact]",
        "    [Fact(Skip = \"geçici\")]",
    )
    .to_string();
    let prepared = prepare_own(&env, &f1, "testi atlayarak düzelt", None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(reply);
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::FixGuardBlocked, "{e:?}");
    let fix_id = e.details.as_ref().unwrap()["fix_id"].as_str().unwrap().to_string();
    assert_eq!(e.details.as_ref().unwrap()["guard_result"], "blocked_test_removal_or_skip");
    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["state"], "proposed");
    assert_eq!(fix["guard_result"], "blocked_test_removal_or_skip");
    assert_eq!(fix["touches_tests"], true);
    assert_eq!(fix["origin"], "ai_own_proposal");
    assert_eq!(fs::read_to_string(env.workspace.join(TEST_FILE)).unwrap(), TEST_CONTENT, "blocked edit never writes");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service);
    let e = err(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    assert_eq!(e.code, ErrorCode::FixGuardBlocked);
    // Rejecting the blocked proposal is recorded as an own-proposal rejection.
    let rejected = ok(env.engine.call("fix.reject", json!({ "fix_id": fix_id })));
    assert_eq!(rejected["state"], "rejected");
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    let history = detail["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["option"], "apply_own");
    assert_eq!(history[0]["outcome"], "not_applicable");
    assert_eq!(history[0]["own_proposal_text"], "testi atlayarak düzelt");
}

#[test]
fn user_diff_without_ai_runs_apply_rescan_verify_and_revert() {
    let env = TestEnv::new("user-diff-happy", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();
    let new_content = original.replace(SERVICE_FIND, SERVICE_REPLACE);
    assert_ne!(new_content, original);

    // No AI key at all: the user edits the diff themselves.
    env.sink.clear();
    let fix = user_diff(
        &env,
        &f1,
        json!([{ "path": SERVICE_FILE, "content_after": new_content }]),
    );
    let fix_id = fix["fix_id"].as_str().unwrap().to_string();
    assert_eq!(fix["state"], "proposed");
    assert_eq!(fix["origin"], "user_edited");
    assert!(fix["ai_call_id"].is_null());
    assert!(fix["approval_id"].is_null());
    assert_eq!(fix["guard_result"], "ok");
    assert_eq!(fix["touches_tests"], false);
    assert_eq!(fix["test_expectation_changed"], false);
    assert!(fix["own_proposal_text"].is_null());
    assert_eq!(fix["files"][0]["path"], SERVICE_FILE);
    assert_eq!(fix["files"][0]["added"], 1);
    assert_eq!(fix["files"][0]["removed"], 2);
    assert!(fix["files"][0]["diff"].as_str().unwrap().contains("--- a/"));
    assert_eq!(fix["base_manifest"][0]["path"], SERVICE_FILE);
    assert_eq!(fix["base_manifest"][0]["sha256"].as_str().unwrap().len(), 64);
    assert!(fix["summary"].as_str().unwrap().contains("Kullanıcı düzenlemesi"));
    assert_eq!(count_rows(&env, "ai_calls"), 0, "no ai_call for user edits");
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap(), original, "proposal never writes");
    assert!(env.sink.payloads("evt.fix.updated").iter().any(|p| p["state"] == "proposed"));

    // composeUserEdit returns the same editable content.
    let compose = ok(env.engine.call("fix.composeUserEdit", json!({ "fix_id": fix_id })));
    assert_eq!(compose["origin"], "user_edited");
    assert_eq!(compose["files"][0]["before"], original);
    assert_eq!(compose["files"][0]["after"], new_content);
    assert_eq!(compose["summary"], fix["summary"]);

    // Same approval gate → apply → rescan → verified.
    let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["requires_confirmations"], json!([]));
    let applied = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(applied["approval"]["status"], "executed");
    assert_eq!(applied["approval"]["result"]["rescan_outcome"], "verified");
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap(), new_content);
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "verified");
    let history = detail["decision_history"].as_array().unwrap();
    let last = history.last().unwrap();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "verified");
    assert!(last["own_proposal_text"].is_null());
    assert_eq!(last["fix_id"], fix_id.as_str());

    // Revert restores the exact bytes and reopens the finding.
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap(), original);
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open");
    let history = detail["decision_history"].as_array().unwrap();
    assert_eq!(history.last().unwrap()["option"], "apply_own");
    assert_eq!(history.last().unwrap()["outcome"], "reverted");

    // composeUserEdit only applies to proposed fixes.
    let e = err(env.engine.call("fix.composeUserEdit", json!({ "fix_id": fix_id })));
    assert_eq!(e.code, ErrorCode::FixInvalidState);
    let e = err(env.engine.call("fix.composeUserEdit", json!({ "fix_id": "missing" })));
    assert_eq!(e.code, ErrorCode::FixNotFound);
}

#[test]
fn user_diff_validation_guard_all_or_nothing_and_expectation_confirmation() {
    let env = TestEnv::new("user-diff-guard", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();
    let new_content = original.replace(SERVICE_FIND, SERVICE_REPLACE);
    env.sink.clear();

    // Path / content validation (traversal, absolute, .git, missing, no-change, empty list).
    for (path, content, reason) in [
        ("../outside.cs", "x".to_string(), "invalid_path"),
        ("C:/temp/outside.cs", "x".to_string(), "invalid_path"),
        (".git/config", "x".to_string(), "invalid_path"),
        ("src/no/such/file.cs", "x".to_string(), "not_found"),
        (SERVICE_FILE, original.clone(), "no_change"),
    ] {
        let e = err(env.engine.call(
            "fix.prepareUserDiff",
            json!({ "finding_id": f1, "files": [{ "path": path, "content_after": content }] }),
        ));
        assert_eq!(e.code, ErrorCode::InvalidParams, "{path}: {e:?}");
        assert_eq!(e.details.as_ref().unwrap()["field"], "files");
        assert_eq!(e.details.as_ref().unwrap()["reason"], reason, "{path}");
    }
    let e = err(env.engine.call(
        "fix.prepareUserDiff",
        json!({ "finding_id": f1, "files": [] }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let e = err(env.engine.call(
        "fix.prepareUserDiff",
        json!({ "finding_id": f1, "files": [
            { "path": SERVICE_FILE, "content_after": new_content },
            { "path": SERVICE_FILE, "content_after": format!("{new_content}\n") }
        ] }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.as_ref().unwrap()["reason"], "duplicate_path");
    assert_eq!(count_rows(&env, "fixes"), 0, "no fix row for rejected input");
    assert!(env.sink.payloads("evt.fix.updated").is_empty());

    // Guard block on a test-skip edit; all-or-nothing across the file list.
    write_file(&env, TEST_FILE, TEST_CONTENT);
    let skip_content = TEST_CONTENT.replace("    [Fact]", "    [Fact(Skip = \"geçici\")]");
    let e = err(env.engine.call(
        "fix.prepareUserDiff",
        json!({ "finding_id": f1, "files": [
            { "path": SERVICE_FILE, "content_after": new_content },
            { "path": TEST_FILE, "content_after": skip_content }
        ] }),
    ));
    assert_eq!(e.code, ErrorCode::FixGuardBlocked, "{e:?}");
    assert_eq!(e.details.as_ref().unwrap()["guard_result"], "blocked_test_removal_or_skip");
    assert_eq!(count_rows(&env, "fixes"), 0, "all-or-nothing: no fix row was created");
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap(), original);
    assert_eq!(fs::read_to_string(env.workspace.join(TEST_FILE)).unwrap(), TEST_CONTENT);
    assert!(env.sink.payloads("evt.fix.updated").is_empty());

    // Emptied test file is blocked too.
    let e = err(env.engine.call(
        "fix.prepareUserDiff",
        json!({ "finding_id": f1, "files": [{ "path": TEST_FILE, "content_after": "" }] }),
    ));
    assert_eq!(e.code, ErrorCode::FixGuardBlocked);
    assert_eq!(count_rows(&env, "fixes"), 0);

    // Expectation change: allowed but requires the explicit confirmation at approval.
    let expectation_content = TEST_CONTENT.replace("Assert.Equal(2, 1 + 1)", "Assert.Equal(3, 1 + 1)");
    let fix = user_diff(
        &env,
        &f1,
        json!([{ "path": TEST_FILE, "content_after": expectation_content }]),
    );
    let fix_id = fix["fix_id"].as_str().unwrap().to_string();
    assert_eq!(fix["guard_result"], "expectation_requires_confirm");
    assert_eq!(fix["touches_tests"], true);
    assert_eq!(fix["test_expectation_changed"], true);
    assert_eq!(fs::read_to_string(env.workspace.join(TEST_FILE)).unwrap(), TEST_CONTENT);

    let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["requires_confirmations"], json!(["test_expectation_change"]));
    assert_eq!(prepared["payload"]["requires_confirmations"], json!(["test_expectation_change"]));

    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalConfirmationRequired, "{e:?}");
    assert_eq!(e.details.as_ref().unwrap()["required"], json!(["test_expectation_change"]));
    let approval = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(approval["status"], "pending");
    assert_eq!(fs::read_to_string(env.workspace.join(TEST_FILE)).unwrap(), TEST_CONTENT);
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open", "rescan did not run without the confirmation");

    let applied = ok(env.engine.call(
        "approvals.decide",
        json!({
            "approval_id": approval_id,
            "decision": "approve",
            "confirmations": { "test_expectation_change": true }
        }),
    ));
    assert_eq!(applied["approval"]["status"], "executed");
    assert_eq!(applied["approval"]["confirmations"]["test_expectation_change"], true);
    // The test file edit does not remove the vulnerable pattern in the finding's
    // own file, so the rescan honestly reports `still_open` (never "verified").
    assert_eq!(applied["approval"]["result"]["rescan_outcome"], "still_open");
    assert_eq!(applied["approval"]["result"]["finding_status"], "open");
    assert_eq!(
        fs::read_to_string(env.workspace.join(TEST_FILE)).unwrap(),
        expectation_content,
        "the confirmed expectation change is applied"
    );
    assert_eq!(env.fix(&fix_id).test_expectation_changed, true);
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open");
    assert_eq!(detail["status_note"], "hâlâ açık");
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(fs::read_to_string(env.workspace.join(TEST_FILE)).unwrap(), TEST_CONTENT);

    // A finding that is not open cannot take a user diff.
    let f2 = finding_by_rule(&env.engine, &session_id, "DUY-NET-003")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f2], "option": "leave" }),
    ));
    let e = err(env.engine.call(
        "fix.prepareUserDiff",
        json!({ "finding_id": f2, "files": [{ "path": SERVICE_FILE, "content_after": new_content }] }),
    ));
    assert_eq!(e.code, ErrorCode::FixNotApplicable);
    let e = err(env.engine.call(
        "fix.prepareUserDiff",
        json!({ "finding_id": "missing", "files": [{ "path": SERVICE_FILE, "content_after": new_content }] }),
    ));
    assert_eq!(e.code, ErrorCode::FindingNotFound);
}

#[test]
fn approval_rejection_of_an_own_proposal_is_recorded_and_changes_nothing() {
    let env = TestEnv::new("own-approval-reject", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();
    let instruction = "BinaryFormatter yerine güvenli serileştirici kullan";

    let prepared = prepare_own(&env, &f1, instruction, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(good_fix_text());
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();
    let prepared_apply = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = prepared_apply["approval_id"].as_str().unwrap().to_string();
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);

    env.sink.clear();
    let rejected = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "reject" }),
    ));
    assert_eq!(rejected["approval"]["status"], "rejected");
    assert_eq!(rejected["approval"]["decided_by"], "yerel kullanıcı");
    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["state"], "rejected");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original, "reject never writes");
    assert_eq!(count_rows(&env, "snapshots"), 0, "no rollback point is created on reject");

    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "open");
    let history = detail["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    let last = &history[0];
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "not_applicable");
    assert_eq!(last["own_proposal_text"], instruction);
    assert_eq!(last["fix_id"], fix_id.as_str());
    assert_eq!(last["approval_id"], approval_id.as_str());
    assert_eq!(last["decided_by"], "yerel kullanıcı");
    assert_eq!(
        env.sink.payloads("evt.fix.updated").last().unwrap()["state"],
        "rejected"
    );
    assert_eq!(env.sink.payloads("evt.findings.updated").len(), 1);
}

#[test]
fn compose_user_edit_works_for_ai_solve_fixes() {
    let env = TestEnv::new("compose-ai-solve", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let prepared = prepare_solve(&env.engine, &f1, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(good_fix_text());
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();

    let compose = ok(env.engine.call("fix.composeUserEdit", json!({ "fix_id": fix_id })));
    assert_eq!(compose["origin"], "ai_solve");
    assert_eq!(compose["state"], "proposed");
    assert_eq!(compose["files"][0]["path"], SERVICE_FILE);
    assert_eq!(compose["files"][0]["before"], original_service());
    let after = compose["files"][0]["after"].as_str().unwrap();
    assert!(!after.contains("BinaryFormatter"));
    assert!(after.contains("System.Text.Json"));
    let db = env.db();
    let conn = db.conn();
    assert_eq!(fixes_repo::get(&conn, &fix_id).unwrap().unwrap().state, "proposed");
}

#[test]
fn user_diff_instruction_is_stored_in_fix_payload_history_and_report() {
    let env = TestEnv::new("user-diff-instruction", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();
    let new_content = original.replace(SERVICE_FIND, SERVICE_REPLACE);
    let raw = "  BinaryFormatter yerine System.Text.Json kullan  ";
    let trimmed = raw.trim();

    // The no-AI user edit carries an optional instruction; it is trimmed and stored.
    let fix = ok(env.engine.call(
        "fix.prepareUserDiff",
        json!({
            "finding_id": f1,
            "files": [{ "path": SERVICE_FILE, "content_after": new_content }],
            "instruction": raw,
        }),
    ));
    let fix_id = fix["fix_id"].as_str().unwrap().to_string();
    assert_eq!(fix["origin"], "user_edited");
    assert_eq!(fix["state"], "proposed");
    assert_eq!(fix["own_proposal_text"], trimmed);
    assert!(fix["ai_call_id"].is_null());
    let diff: Value = serde_json::from_str(&env.fix(&fix_id).diff_json).unwrap();
    assert_eq!(diff["own_proposal_text"], trimmed, "stored in fixes.diff_json.own_proposal_text");
    assert_eq!(
        fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap(),
        original,
        "nothing written before approval"
    );

    // composeUserEdit stays read-only.
    let compose = ok(env.engine.call("fix.composeUserEdit", json!({ "fix_id": fix_id })));
    assert_eq!(compose["files"][0]["before"], original);
    assert_eq!(compose["files"][0]["after"], new_content);

    // prepareApply payload / E-20 data carries the instruction (additive, hashed).
    let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["payload"]["own_proposal_text"], trimmed);
    let approval = env.approval(&approval_id);
    let payload: Value = serde_json::from_str(&approval.payload_json).unwrap();
    assert_eq!(payload["own_proposal_text"], trimmed);

    // Approve → apply → rescan verified: the history row carries the instruction.
    let applied = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(applied["approval"]["status"], "executed");
    assert_eq!(applied["approval"]["result"]["rescan_outcome"], "verified");
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap(), new_content);
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    let history = detail["decision_history"].as_array().unwrap();
    let last = history.last().unwrap();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "verified");
    assert_eq!(last["own_proposal_text"], trimmed);
    assert_eq!(last["fix_id"], fix_id.as_str());
    assert_eq!(last["approval_id"], approval_id.as_str());
    assert_eq!(last["decided_by"], "yerel kullanıcı");

    // The report shows the instruction in the decision table and the approvals item.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let sections = preview["content"]["sections"].as_array().unwrap();
    let fd = sections
        .iter()
        .find(|s| s["key"] == "findings_decisions")
        .expect("findings_decisions section");
    let decisions = fd["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "Kararlar")
        .expect("Kararlar table");
    let row = decisions["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r[5] == trimmed)
        .unwrap_or_else(|| panic!("decision table row with the instruction: {decisions:?}"));
    assert_eq!(row[4], "Kendi önerimi uygula");
    assert!(row[3].as_str().unwrap().contains("CWE-502"));
    assert_eq!(row[6], "doğrulandı");
    let ac = sections
        .iter()
        .find(|s| s["key"] == "approvals_changes")
        .expect("approvals_changes section");
    let own_field = ac["items"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|i| i["fields"].as_array().unwrap().iter())
        .find(|f| f["label"] == "Kendi öneri metni")
        .expect("own proposal text field in the approvals item");
    assert_eq!(own_field["value"], trimmed);

    // Revert keeps the instruction in the history.
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    let history = detail["decision_history"].as_array().unwrap();
    let last = history.last().unwrap();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "reverted");
    assert_eq!(last["own_proposal_text"], trimmed);
    assert_eq!(history.len(), 2);
}

#[test]
fn user_diff_instruction_validation_boundaries_and_reject_history() {
    let env = TestEnv::new("user-diff-instruction-edges", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let f1 = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();
    let new_content = original.replace(SERVICE_FIND, SERVICE_REPLACE);

    // Empty, whitespace-only and 4001-char instructions are rejected as params.
    for bad in [json!(""), json!("   \n\t "), json!("a".repeat(4001))] {
        let e = err(env.engine.call(
            "fix.prepareUserDiff",
            json!({
                "finding_id": f1,
                "files": [{ "path": SERVICE_FILE, "content_after": new_content }],
                "instruction": bad,
            }),
        ));
        assert_eq!(e.code, ErrorCode::InvalidParams, "{e:?}");
        assert_eq!(e.details.as_ref().unwrap()["field"], "instruction");
    }
    assert_eq!(count_rows(&env, "fixes"), 0, "no fix row for an invalid instruction");

    // Boundary: 4000 chars after trim is accepted; rejecting the fix records the text.
    let long = format!("  {}  ", "a".repeat(4000));
    let fix = ok(env.engine.call(
        "fix.prepareUserDiff",
        json!({
            "finding_id": f1,
            "files": [{ "path": SERVICE_FILE, "content_after": new_content }],
            "instruction": long,
        }),
    ));
    let fix_id = fix["fix_id"].as_str().unwrap().to_string();
    assert_eq!(fix["own_proposal_text"].as_str().unwrap().chars().count(), 4000);
    let rejected = ok(env.engine.call("fix.reject", json!({ "fix_id": fix_id })));
    assert_eq!(rejected["state"], "rejected");
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    let history = detail["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["option"], "apply_own");
    assert_eq!(history[0]["outcome"], "not_applicable");
    assert_eq!(history[0]["own_proposal_text"].as_str().unwrap().chars().count(), 4000);

    // Absent instruction keeps the previous behaviour (no own-proposal text anywhere).
    let fix2 = user_diff(&env, &f1, json!([{ "path": SERVICE_FILE, "content_after": new_content }]));
    let fix2_id = fix2["fix_id"].as_str().unwrap().to_string();
    assert!(fix2["own_proposal_text"].is_null());
    let prepared = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix2_id })));
    assert!(
        prepared["payload"].get("own_proposal_text").is_none(),
        "absent instruction adds no payload field"
    );
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let rejected2 = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "reject" }),
    ));
    assert_eq!(rejected2["approval"]["status"], "rejected");
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f1 })));
    let history = detail["decision_history"].as_array().unwrap();
    let last = history.last().unwrap();
    assert_eq!(last["option"], "apply_own");
    assert_eq!(last["outcome"], "not_applicable");
    assert!(last["own_proposal_text"].is_null());
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap(), original);
}
