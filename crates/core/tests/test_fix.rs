//! Core integration tests for #16: failed .NET test root-cause explanation,
//! approved AI fix, single-test rerun and revert. No real AI provider, CLI or
//! `dotnet` process is used: the harness injects the fake transport/runner.

mod support;

use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_store::repos::{fixes as fixes_repo, snapshots as snapshots_repo, tests as tests_repo};
use duyarga_store::rows::{NewTestResultRow, NewTestRunRow};
use duyarga_testkit::dotnet::{DotnetRunResult, DotnetRunStatus};
use duyarga_testkit::model::{RunTotals, TestResultData};
use serde_json::{json, Value};
use std::fs;
use std::time::{Duration, Instant};
use support::{completed_dotnet, connect_openai, err, ok, test_result, FakeDotnetReply, TestEnv};

const CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="17.11.0" />
    <PackageReference Include="xunit" Version="2.9.0" />
  </ItemGroup>
</Project>"#;

const TESTS_PATH: &str = "tests/Order.Tests/OrderTests.cs";
const SERVICE_PATH: &str = "src/OrderService.cs";
const SERVICE_ORIGINAL: &str = "namespace Siparis.Application;\n\npublic class OrderService\n{\n    public decimal ImportLimit()\n    {\n        return 1.0m;\n    }\n}\n";
const SERVICE_FIND: &str = "return 1.0m;";
const SERVICE_REPLACE: &str = "return 13.0m;";
const TEST_KEY: &str = "Siparis.Tests.OrderTests.Import_Throws";

fn write_ws_file(env: &TestEnv, rel: &str, content: &str) {
    let path = env.workspace.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn setup_workspace(env: &TestEnv) {
    ok(env.engine.call(
        "consents.grant",
        json!({
            "kind": "privacy_onboarding",
            "text_id": "privacy.v1",
            "text_version": "1.0",
            "text_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "subject_label": "yerel kullanıcı"
        }),
    ));
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));
}

fn connect_ai(env: &TestEnv) {
    connect_openai(env);
    env.transport.clear_requests();
}

/// Deterministic test file: 120 filler lines, then the failing test (so the
/// bounded source window must stay ≤120 lines and exclude the file header).
fn test_file_content() -> (String, u32) {
    let mut content = String::from("using Xunit;\n\nnamespace Siparis.Tests;\n\npublic class OrderTests\n{\n");
    for i in 0..120 {
        content.push_str(&format!("    // dolgu satırı {i}\n"));
    }
    content.push_str("    [Fact]\n    public void Import_Throws()\n    {\n");
    let line = content.lines().count() as u32 + 1;
    content.push_str("        Assert.Equal(13.0m, new Siparis.Application.OrderService().ImportLimit());\n");
    content.push_str("    }\n\n    [Fact]\n    public void Creates()\n    {\n        Assert.Equal(1, 1);\n    }\n}\n");
    (content, line)
}

struct Setup {
    fail_line: u32,
    tests_content: String,
}

fn dotnet_workspace(env: &TestEnv) -> Setup {
    let (tests_content, fail_line) = test_file_content();
    write_ws_file(env, "tests/Order.Tests/Order.Tests.csproj", CSPROJ);
    write_ws_file(env, TESTS_PATH, &tests_content);
    write_ws_file(env, SERVICE_PATH, SERVICE_ORIGINAL);
    setup_workspace(env);
    Setup {
        fail_line,
        tests_content,
    }
}

struct SeededRun {
    run_id: String,
    session_id: String,
    failed_result_id: String,
    passed_result_id: String,
    skipped_result_id: String,
}

fn wait_run(engine: &duyarga_core::Engine, run_id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let detail = ok(engine.call("tests.get", json!({ "run_id": run_id })));
        let status = detail["run"]["status"].as_str().unwrap_or("");
        let settled = status != "running" && (status != "cancelled" || detail["run"]["duration_ms"].is_u64());
        if settled {
            return detail;
        }
        assert!(Instant::now() < deadline, "test run {run_id} never finished: {detail}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn failed_result(fail_line: u32) -> TestResultData {
    let fw = TestFramework::Dotnet;
    let mut failed = test_result(fw, TEST_KEY, TestOutcome::Failed);
    failed.name = TEST_KEY.into();
    failed.duration_ms = Some(12);
    failed.failure_message = Some("Assert.Equal() Failure: expected 13.0m but got 1.0m".into());
    failed.location_file = Some(TESTS_PATH.into());
    failed.location_line = Some(fail_line);
    failed.stack_trace = Some(format!(
        "at Siparis.Tests.OrderTests.Import_Throws() in {TESTS_PATH}:line {fail_line}\nat Siparis.Tests.OrderTests.Import_Throws()"
    ));
    failed
}

fn seed_run(env: &TestEnv, fail_line: u32) -> SeededRun {
    let fw = TestFramework::Dotnet;
    let mut passed = test_result(fw, "Siparis.Tests.OrderTests.Creates", TestOutcome::Passed);
    passed.duration_ms = Some(4);
    let mut skipped = test_result(fw, "Siparis.Tests.OrderTests.Pending", TestOutcome::Skipped);
    skipped.duration_ms = Some(1);
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![
        failed_result(fail_line),
        skipped,
        passed,
    ])));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    let session_id = detail["run"]["session_id"].as_str().unwrap().to_string();
    let results = detail["results"].as_array().unwrap();
    let id_for = |key: &str| {
        results
            .iter()
            .find(|r| r["test_key"] == key)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    SeededRun {
        run_id,
        session_id,
        failed_result_id: id_for(TEST_KEY),
        passed_result_id: id_for("Siparis.Tests.OrderTests.Creates"),
        skipped_result_id: id_for("Siparis.Tests.OrderTests.Pending"),
    }
}

fn fix_output(edits: &[(&str, &str, &str)]) -> String {
    json!({
        "summary": "ImportLimit sınırını düzelt",
        "root_cause": "OrderService.ImportLimit eski sınırı (1.0m) döndürüyor; test 13.0m bekliyor.",
        "edits": edits
            .iter()
            .map(|(path, find, replace)| json!({ "path": path, "find": find, "replace": replace }))
            .collect::<Vec<_>>(),
    })
    .to_string()
}

fn source_fix_output() -> String {
    fix_output(&[(SERVICE_PATH, SERVICE_FIND, SERVICE_REPLACE)])
}

fn prepare_ai(env: &TestEnv, result_id: &str) -> Value {
    ok(env.engine.call(
        "tests.fix.prepareAi",
        json!({ "test_result_id": result_id }),
    ))
}

fn prepare_and_approve(env: &TestEnv, result_id: &str, output: &str) -> Value {
    let prepared = prepare_ai(env, result_id);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(output);
    ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ))
}

fn apply_fix(env: &TestEnv, fix_id: &str) -> Value {
    ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })))
}

fn rerun_passed(test_key: &str) -> TestResultData {
    let mut passed = test_result(TestFramework::Dotnet, test_key, TestOutcome::Passed);
    passed.duration_ms = Some(6);
    passed
}

fn rerun_failed(test_key: &str) -> TestResultData {
    let mut failed = test_result(TestFramework::Dotnet, test_key, TestOutcome::Failed);
    failed.duration_ms = Some(8);
    failed.failure_message = Some("Assert.Equal() Failure: expected 13.0m but got 1.0m".into());
    failed.location_file = Some(TESTS_PATH.into());
    failed.location_line = Some(130);
    failed
}

fn rerun_skipped(test_key: &str) -> TestResultData {
    let mut skipped = test_result(TestFramework::Dotnet, test_key, TestOutcome::Skipped);
    skipped.duration_ms = Some(1);
    skipped
}

fn test_results_section_text(env: &TestEnv, session_id: &str) -> String {
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let included: Vec<&str> = preview["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(included.contains(&"test_results"), "test_results included: {included:?}");
    preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "test_results")
        .expect("test_results section present")
        .to_string()
}

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let conn = db.conn();
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

// ---------------------------------------------------------------------------
// prepareAi validation + manifest + deny
// ---------------------------------------------------------------------------

#[test]
fn prepare_ai_validates_state_framework_and_connection_then_builds_a_bounded_manifest() {
    let env = TestEnv::new("fix-prepare", None);
    let setup = dotnet_workspace(&env);
    let seeded = seed_run(&env, setup.fail_line);

    // Unknown test result.
    let error = err(env.engine.call("tests.fix.prepareAi", json!({ "test_result_id": "nope" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestResultNotFound);
    assert_eq!(error.details.unwrap()["test_result_id"], "nope");
    let error = err(env.engine.call("tests.fix.prepareAi", json!({ "test_result_id": "  " })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "test_result_id");

    // Passed / skipped results are not applicable.
    for (result_id, status) in [
        (&seeded.passed_result_id, "passed"),
        (&seeded.skipped_result_id, "skipped"),
    ] {
        let error = err(env.engine.call("tests.fix.prepareAi", json!({ "test_result_id": result_id })));
        assert_eq!(error.code, duyarga_contract::ErrorCode::FixNotApplicable);
        let details = error.details.unwrap();
        assert_eq!(details["reason"], "test_not_failed");
        assert_eq!(details["status"], status);
    }

    // A failed Angular result is out of scope for the .NET test fix flow.
    {
        let db = env.db();
        let conn = db.conn();
        let workspace_id: String = conn.query_row("SELECT id FROM workspaces LIMIT 1", [], |r| r.get(0)).unwrap();
        tests_repo::insert_run(
            &conn,
            &NewTestRunRow {
                id: "ang-run",
                session_id: &seeded.session_id,
                workspace_id: &workspace_id,
                framework: "angular",
                target: Some("siparis-app"),
                filter: None,
                trigger: "manual",
                started_at: "2026-12-24T09:00:00.000Z",
                created_at: "2026-12-24T09:00:00.000Z",
            },
        )
        .unwrap();
        tests_repo::insert_results(
            &conn,
            &[NewTestResultRow {
                id: "ang-res",
                run_id: "ang-run",
                test_key: "src/app/a.spec.ts > X > fails",
                name: "fails",
                framework: "angular",
                status: "failed",
                duration_ms: Some(10),
                failure_message: Some("boom"),
                location_file: None,
                location_line: None,
                stack_trace: None,
                remaining_steps_json: None,
                screenshot_path: None,
                output_excerpt: None,
                created_at: "2026-12-24T09:00:00.000Z",
                is_generated: false,
            }],
        )
        .unwrap();
        tests_repo::finish_run(
            &conn,
            "ang-run",
            "completed",
            (0, 1, 0, 1),
            "2026-12-24T09:00:01.000Z",
            Some(1000),
            None,
            None,
        )
        .unwrap();
    }
    let error = err(env.engine.call("tests.fix.prepareAi", json!({ "test_result_id": "ang-res" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::FixNotApplicable);
    assert_eq!(error.details.unwrap()["reason"], "framework_not_supported");

    // AI key missing: no proposal, no rows.
    let error = err(env.engine.call("tests.fix.prepareAi", json!({ "test_result_id": seeded.failed_result_id })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::AiKeyMissing);
    assert_eq!(count_rows(&env, "ai_calls"), 0);
    assert_eq!(count_rows(&env, "fixes"), 0);

    // Connect AI; prepare builds the bounded manifest.
    connect_ai(&env);
    let tests_before = fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap();
    let service_before = fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap();
    let prepared = prepare_ai(&env, &seeded.failed_result_id);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["test_result_id"], seeded.failed_result_id.as_str());
    assert_eq!(prepared["status"], "awaiting_approval");
    assert_eq!(prepared["connection_kind"], "byok");
    assert_eq!(prepared["provider"], "openai");
    assert_eq!(prepared["provider_label"], "OpenAI");
    assert_eq!(prepared["context_hash"].as_str().unwrap().len(), 64);
    let items = prepared["items"].as_array().unwrap();
    let keys: Vec<&str> = items.iter().map(|i| i["key"].as_str().unwrap()).collect();
    assert_eq!(keys, vec!["instruction", "test_result", "file"]);
    let file_item = items.iter().find(|i| i["key"] == "file").unwrap();
    let label = file_item["label"].as_str().unwrap();
    assert!(label.starts_with(&format!("Dosya bölümü: {TESTS_PATH} satır ")), "{label}");
    assert!(label.contains(&setup.fail_line.to_string()) || label.contains(&(setup.fail_line - 20).to_string()));
    assert!(prepared["not_sent"].as_array().unwrap().iter().any(|s| s.as_str().unwrap().contains("projenin geri kalanı")));

    // Stored manifest details: failure message + location + stack summary + bounded file window.
    let call = env.ai_call(&call_id);
    assert_eq!(call.purpose, "test_fix");
    assert_eq!(call.linked_entity_type.as_deref(), Some("test_result"));
    assert_eq!(call.linked_entity_id.as_deref(), Some(seeded.failed_result_id.as_str()));
    let stored: Value = serde_json::from_str(&call.context_manifest_json).unwrap();
    let stored_items = stored["items"].as_array().unwrap();
    let tr = stored_items.iter().find(|i| i["key"] == "test_result").unwrap();
    let tr_content = tr["content"].as_str().unwrap();
    assert!(tr_content.contains(TEST_KEY));
    assert!(tr_content.contains("Assert.Equal() Failure"));
    assert!(tr_content.contains(TESTS_PATH));
    assert!(tr_content.contains(&format!("\"location_line\": {}", setup.fail_line)));
    assert!(tr_content.contains("line "));
    assert!(tr_content.contains("stack_summary"));
    let file = stored_items.iter().find(|i| i["key"] == "file").unwrap();
    let file_content = file["content"].as_str().unwrap();
    let line_count = file_content.lines().count();
    assert!(line_count > 0 && line_count <= 120, "bounded window has {line_count} lines");
    assert!(file_content.contains("Assert.Equal(13.0m"), "window contains the failure location");
    assert!(!file_content.contains("using Xunit;"), "window excludes the distant file header");
    assert_eq!(prepared["items"][1]["truncated"], true, "long test_result item preview is truncated");

    // Nothing is sent before approval, no workspace change.
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap(), tests_before);
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(), service_before);
    assert_eq!(count_rows(&env, "fixes"), 0);

    // Idempotency: same pending call returned for the same test result.
    let again = prepare_ai(&env, &seeded.failed_result_id);
    assert_eq!(again["ai_call_id"], call_id.as_str());
    assert_eq!(count_rows(&env, "ai_calls"), 2, "key_verify + one test_fix call");

    // Deny: nothing sent, no fix row, test result still available.
    let denied = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "deny" }),
    ));
    assert_eq!(denied["status"], "denied");
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(env.ai_call(&call_id).status, "denied");
    // client_request_id idempotency: the same key returns the same pending call.
    let p1 = ok(env.engine.call(
        "tests.fix.prepareAi",
        json!({ "test_result_id": seeded.failed_result_id, "client_request_id": "fix-cid-1" }),
    ));
    let p2 = ok(env.engine.call(
        "tests.fix.prepareAi",
        json!({ "test_result_id": seeded.failed_result_id, "client_request_id": "fix-cid-1" }),
    ));
    assert_eq!(p1["ai_call_id"], p2["ai_call_id"]);
    ok(env.engine.call("ai.decide", json!({ "ai_call_id": p1["ai_call_id"], "decision": "deny" })));
    // The failed test's name, message and location stay available without AI.
    let detail = ok(env.engine.call("tests.get", json!({ "run_id": seeded.run_id })));
    let failed = detail["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["test_key"] == TEST_KEY)
        .unwrap();
    assert_eq!(failed["status"], "failed");
    assert!(failed["failure_message"].as_str().unwrap().contains("Assert.Equal() Failure"));
    assert_eq!(failed["location_file"], TESTS_PATH);
}

// ---------------------------------------------------------------------------
// approve → proposed fix (root cause, guard, no workspace write)
// ---------------------------------------------------------------------------

#[test]
fn approve_stores_root_cause_and_invalid_output_never_creates_a_fix() {
    let env = TestEnv::new("fix-approve", None);
    let setup = dotnet_workspace(&env);
    let seeded = seed_run(&env, setup.fail_line);
    connect_ai(&env);
    let service_before = fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap();
    let tests_before = fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap();

    // Invalid outputs: FIX_BAD_RESPONSE, failed ai_call, zero new fix rows.
    let mut bad_outputs: Vec<(String, &str)> = vec![
        ("not json".to_string(), "no json here"),
        ("no edits".to_string(), r#"{"summary":"x","root_cause":"y"}"#),
        (
            "find not found".to_string(),
            r#"{"summary":"x","edits":[{"path":"src/OrderService.cs","find":"return 999m;","replace":"return 13.0m;"}]}"#,
        ),
        (
            "path outside workspace".to_string(),
            r#"{"summary":"x","edits":[{"path":"../evil.cs","find":"a","replace":"b"}]}"#,
        ),
        (
            "root_cause not a string".to_string(),
            r#"{"summary":"x","root_cause":7,"edits":[{"path":"src/OrderService.cs","find":"return 1.0m;","replace":"return 13.0m;"}]}"#,
        ),
        (
            "test file removal via test fix".to_string(),
            r#"{"summary":"x","edits":[{"path":"tests/Order.Tests/OrderTests.cs","find":"    [Fact]\n    public void Creates()","replace":"    public void Creates()"}]}"#,
        ),
    ];
    for (label, output) in bad_outputs.drain(..) {
        let prepared = prepare_ai(&env, &seeded.failed_result_id);
        let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
        env.transport.push_text(output);
        let error = err(env.engine.call(
            "ai.decide",
            json!({ "ai_call_id": call_id, "decision": "approve" }),
        ));
        let expected = if label == "test file removal via test fix" {
            duyarga_contract::ErrorCode::FixGuardBlocked
        } else {
            duyarga_contract::ErrorCode::FixBadResponse
        };
        assert_eq!(error.code, expected, "{label}: {error:?}");
        // Guard-blocked proposals keep the ai_call succeeded and a blocked fix row
        // (same as the finding fix flow); other bad responses fail the ai_call.
        let expected_call_status = if expected == duyarga_contract::ErrorCode::FixGuardBlocked {
            "succeeded"
        } else {
            "failed"
        };
        assert_eq!(env.ai_call(&call_id).status, expected_call_status, "{label}");
        assert_eq!(error.details.as_ref().unwrap()["ai_call_id"], call_id.as_str());
    }
    // Only the guard-blocked proposal kept a fix row (consistent with the finding fix flow).
    assert_eq!(count_rows(&env, "fixes"), 1);
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(), service_before);
    assert_eq!(fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap(), tests_before);

    // Valid proposal: root cause stored, fix proposed, nothing written to the workspace.
    let approved = prepare_and_approve(&env, &seeded.failed_result_id, &source_fix_output());
    assert_eq!(approved["status"], "succeeded");
    assert_eq!(approved["guard_result"], "ok");
    let fix_id = approved["fix_id"].as_str().unwrap().to_string();
    assert_eq!(approved["generated_test_id"], Value::Null);
    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["origin"], "ai_test_fix");
    assert_eq!(fix["state"], "proposed");
    assert_eq!(fix["finding_id"], Value::Null);
    assert_eq!(fix["test_result_id"], seeded.failed_result_id.as_str());
    assert_eq!(fix["root_cause"], "OrderService.ImportLimit eski sınırı (1.0m) döndürüyor; test 13.0m bekliyor.");
    assert_eq!(fix["summary"], "ImportLimit sınırını düzelt");
    assert_eq!(fix["guard_result"], "ok");
    assert_eq!(fix["touches_tests"], false);
    assert_eq!(fix["test_expectation_changed"], false);
    assert!(fix["rerun_run_id"].is_null());
    assert!(fix["rerun_outcome"].is_null());
    let files = fix["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["path"], SERVICE_PATH);
    assert!(files[0]["diff"].as_str().unwrap().contains("+        return 13.0m;"));
    assert_eq!(fix["base_manifest"][0]["path"], SERVICE_PATH);
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(), service_before);
    assert_eq!(count_rows(&env, "approvals"), 0);
    assert_eq!(count_rows(&env, "finding_decisions"), 0);
    assert_eq!(count_rows(&env, "findings"), 0);
}

// ---------------------------------------------------------------------------
// guard + expectation confirmation
// ---------------------------------------------------------------------------

#[test]
fn guard_blocks_test_removal_skip_and_ignore_and_expectation_change_needs_confirmation() {
    let env = TestEnv::new("fix-guard", None);
    let setup = dotnet_workspace(&env);
    let seeded = seed_run(&env, setup.fail_line);
    connect_ai(&env);
    let tests_before = fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap();

    let blocked_edits: Vec<(&str, &str, &str)> = vec![
        (
            "delete test declaration",
            "    [Fact]\n    public void Creates()",
            "    public void Creates()",
        ),
        (
            "add Skip",
            "    [Fact]\n    public void Creates()",
            "    [Fact(Skip = \"geçici\")]\n    public void Creates()",
        ),
        (
            "add Ignore",
            "    [Fact]\n    public void Creates()",
            "    [Ignore]\n    [Fact]\n    public void Creates()",
        ),
        (
            "disable with if(false)",
            "        Assert.Equal(1, 1);",
            "        if (false) { Assert.Equal(1, 1); }",
        ),
    ];
    for (label, find, replace) in blocked_edits {
        let prepared = prepare_ai(&env, &seeded.failed_result_id);
        let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
        env.transport.push_text(&fix_output(&[(TESTS_PATH, find, replace)]));
        let error = err(env.engine.call(
            "ai.decide",
            json!({ "ai_call_id": call_id, "decision": "approve" }),
        ));
        assert_eq!(error.code, duyarga_contract::ErrorCode::FixGuardBlocked, "{label}: {error:?}");
        let details = error.details.as_ref().unwrap();
        assert_eq!(details["guard_result"], "blocked_test_removal_or_skip", "{label}");
        let fix_id = details["fix_id"].as_str().unwrap().to_string();
        let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
        assert_eq!(fix["state"], "proposed", "{label}");
        assert_eq!(fix["guard_result"], "blocked_test_removal_or_skip", "{label}");
        // prepareApply refuses the blocked fix; nothing is approved or applied.
        let error = err(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
        assert_eq!(error.code, duyarga_contract::ErrorCode::FixGuardBlocked, "{label}");
        assert_eq!(count_rows(&env, "approvals"), 0, "{label}");
        assert_eq!(fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap(), tests_before, "{label}");
    }

    // Expectation change: proposed with `expectation_requires_confirm`, requires confirmation at decide.
    let expectation_find = "        Assert.Equal(13.0m, new Siparis.Application.OrderService().ImportLimit());";
    let expectation_replace = "        Assert.Equal(12.0m, new Siparis.Application.OrderService().ImportLimit());";
    let approved = prepare_and_approve(
        &env,
        &seeded.failed_result_id,
        &fix_output(&[(TESTS_PATH, expectation_find, expectation_replace)]),
    );
    assert_eq!(approved["guard_result"], "expectation_requires_confirm");
    let fix_id = approved["fix_id"].as_str().unwrap().to_string();
    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["guard_result"], "expectation_requires_confirm");
    assert_eq!(fix["test_expectation_changed"], true);
    assert_eq!(fix["touches_tests"], true);
    let apply = apply_fix(&env, &fix_id);
    assert_eq!(apply["requires_confirmations"], json!(["test_expectation_change"]));
    let approval_id = apply["approval_id"].as_str().unwrap().to_string();
    let payload = &apply["payload"];
    assert_eq!(payload["test_fix"]["test_key"], TEST_KEY);
    assert_eq!(payload["test_fix"]["rerun"], "only_related_test");
    assert_eq!(payload["root_cause"], "OrderService.ImportLimit eski sınırı (1.0m) döndürüyor; test 13.0m bekliyor.");
    assert_eq!(payload["requires_confirmations"], json!(["test_expectation_change"]));
    assert_eq!(payload["test_expectation_changed"], true);
    assert_eq!(payload["guard_result"], "expectation_requires_confirm");

    // Without the confirmation flag the approval stays pending and nothing changes.
    let error = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::ApprovalConfirmationRequired);
    assert_eq!(error.details.unwrap()["required"], json!(["test_expectation_change"]));
    assert_eq!(env.approval(&approval_id).status, "pending");
    assert_eq!(fixes_repo::get(&env.db().conn(), &fix_id).unwrap().unwrap().state, "proposed");
    assert_eq!(fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap(), tests_before);

    // Confirmed: applies, reruns only the related test (passed), records expectation separately.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![rerun_passed(TEST_KEY)])));
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({
            "approval_id": approval_id,
            "decision": "approve",
            "confirmations": { "test_expectation_change": true }
        }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    let rerun_run_id = decided["test_run_id"].as_str().unwrap().to_string();
    let fix_after = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix_after["state"], "applied");
    assert_eq!(fix_after["rescan_outcome"], "verified");
    assert_eq!(fix_after["rerun_outcome"], "passed");
    assert_eq!(fix_after["rerun_run_id"], rerun_run_id.as_str());
    assert_eq!(fix_after["test_expectation_changed"], true);
    assert!(fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap().contains("Assert.Equal(12.0m,"));

    let report = test_results_section_text(&env, &seeded.session_id);
    for needle in [
        "Test düzeltmesi",
        "düzeltildi ve doğrulandı",
        "Test beklentisi değişikliği: tests/Order.Tests/OrderTests.cs",
        "kullanıcı onayıyla uygulandı",
    ] {
        assert!(report.contains(needle), "report missing {needle}: {report}");
    }

    // Revert restores the test file byte-identical.
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap(), tests_before);
    let report_after = test_results_section_text(&env, &seeded.session_id);
    assert!(report_after.contains(&format!("Geri alma — {fix_id}")));
    assert!(report_after.contains("kullanıcı onayıyla uygulandı (geri alındı)"));
}

// ---------------------------------------------------------------------------
// approve → snapshot → single rerun → verified → revert
// ---------------------------------------------------------------------------

#[test]
fn approved_test_fix_snapshots_applies_reruns_only_the_related_test_and_reverts() {
    let env = TestEnv::new("fix-approve-flow", None);
    let setup = dotnet_workspace(&env);
    let seeded = seed_run(&env, setup.fail_line);
    connect_ai(&env);
    let service_before = fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap();
    let initial_requests = env.dotnet.requests().len();

    let approved = prepare_and_approve(&env, &seeded.failed_result_id, &source_fix_output());
    let fix_id = approved["fix_id"].as_str().unwrap().to_string();
    let apply = apply_fix(&env, &fix_id);
    let approval_id = apply["approval_id"].as_str().unwrap().to_string();
    let payload = &apply["payload"];
    assert_eq!(payload["kind"], "fix_apply");
    assert_eq!(payload["fix_id"], fix_id.as_str());
    assert_eq!(payload["test_fix"]["test_result_id"], seeded.failed_result_id.as_str());
    assert_eq!(payload["test_fix"]["test_key"], TEST_KEY);
    assert_eq!(payload["test_fix"]["test_name"], TEST_KEY);
    assert_eq!(payload["test_fix"]["rerun"], "only_related_test");
    assert_eq!(payload["root_cause"], "OrderService.ImportLimit eski sınırı (1.0m) döndürüyor; test 13.0m bekliyor.");
    assert_eq!(payload["guard_result"], "ok");
    assert_eq!(payload["requires_confirmations"], json!([]));
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(), service_before);
    let approval_row = env.approval(&approval_id);
    assert_eq!(approval_row.kind, "fix_apply");
    assert_eq!(approval_row.subject_type, "fix");
    assert_eq!(approval_row.subject_id, fix_id);
    assert_eq!(approval_row.status, "pending");
    let approval_dto = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert!(approval_dto.get("generated_test_id").is_none());
    assert_eq!(env.dotnet.requests().len(), initial_requests, "no rerun before approval");

    // Approve → files applied, snapshot purpose test_fix_apply, single rerun passed ⇒ verified.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![rerun_passed(TEST_KEY)])));
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    let rerun_run_id = decided["test_run_id"].as_str().unwrap().to_string();
    assert!(decided.get("generated_test_id").is_none());
    assert_eq!(
        fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(),
        SERVICE_ORIGINAL.replace(SERVICE_FIND, SERVICE_REPLACE)
    );
    assert_eq!(fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap(), setup.tests_content);

    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["state"], "applied");
    assert_eq!(fix["rescan_outcome"], "verified");
    assert_eq!(fix["rerun_outcome"], "passed");
    assert_eq!(fix["rerun_run_id"], rerun_run_id.as_str());
    assert!(fix["rerun_note"].is_null());
    assert_eq!(fix["test_result_id"], seeded.failed_result_id.as_str());
    assert_eq!(fix["root_cause"], "OrderService.ImportLimit eski sınırı (1.0m) döndürüyor; test 13.0m bekliyor.");
    assert!(fix["snapshot_id"].is_string());
    let snapshot_id = fix["snapshot_id"].as_str().unwrap().to_string();

    // Snapshot row: test_fix_apply, ref = fix id, available.
    let db = env.db();
    let snapshot = snapshots_repo::get(&db.conn(), &snapshot_id).unwrap().unwrap();
    assert_eq!(snapshot.purpose, "test_fix_apply");
    assert_eq!(snapshot.ref_id, fix_id);
    assert_eq!(snapshot.state, "available");
    let manifest: Vec<Value> = serde_json::from_str(&snapshot.manifest_json).unwrap();
    assert_eq!(manifest[0]["path"], SERVICE_PATH);
    assert_eq!(manifest[0]["existed"], true);
    assert!(manifest[0]["sha256_before"].is_string());
    assert!(manifest[0]["sha256_after"].is_string());

    // Only the related failed test is rerun: exact FullyQualifiedName filter, trigger fix_rerun.
    let requests = env.dotnet.requests();
    assert_eq!(requests.len(), initial_requests + 1, "exactly one rerun request");
    let rerun_request = requests.last().unwrap();
    assert_eq!(rerun_request.run_id, rerun_run_id);
    assert_eq!(rerun_request.target, "tests/Order.Tests/Order.Tests.csproj");
    assert_eq!(rerun_request.filter.as_deref(), Some(TEST_KEY));
    assert!(rerun_request.filter_exact, "single-test rerun uses exact FullyQualifiedName");
    let rerun_row = tests_repo::get_run(&db.conn(), &rerun_run_id).unwrap().unwrap();
    assert_eq!(rerun_row.trigger, "fix_rerun");
    assert_eq!(rerun_row.framework, "dotnet");
    assert_eq!(rerun_row.session_id, seeded.session_id);
    assert_eq!(rerun_row.filter.as_deref(), Some(TEST_KEY));
    let rerun_results = tests_repo::results_for_run(&db.conn(), &rerun_run_id).unwrap();
    assert_eq!(rerun_results.len(), 1);
    assert_eq!(rerun_results[0].test_key, TEST_KEY);
    assert_eq!(rerun_results[0].status, "passed");
    assert!(!rerun_results[0].is_generated);
    let approval_after = env.approval(&approval_id);
    let result_json: Value = serde_json::from_str(approval_after.result_json.as_deref().unwrap()).unwrap();
    assert_eq!(result_json["test_run_id"], rerun_run_id.as_str());
    assert_eq!(result_json["rescan_outcome"], "verified");
    assert_eq!(result_json["rerun_outcome"], "passed");
    assert_eq!(result_json["test_expectation_changed"], false);
    let updated_events: Vec<Value> = env
        .sink
        .payloads("evt.fix.updated")
        .into_iter()
        .filter(|p| p["rescan_outcome"] == "verified")
        .collect();
    assert!(!updated_events.is_empty(), "evt.fix.updated verified emitted");

    // Report: test fix result, root cause and diff; no expectation item (unchanged).
    let report = test_results_section_text(&env, &seeded.session_id);
    for needle in [
        "Test düzeltmesi",
        "düzeltildi ve doğrulandı",
        "OrderService.ImportLimit eski sınırı",
        "src/OrderService.cs",
        "Yeniden çalıştırma sonucu",
        "geçti",
    ] {
        assert!(report.contains(needle), "report missing {needle}: {report}");
    }
    assert!(!report.contains("Test beklentisi değişikliği:"));

    // Second decide on the same approval is rejected; no additional run.
    let error = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::ApprovalAlreadyDecided);
    assert_eq!(env.dotnet.requests().len(), initial_requests + 1);

    // Revert restores the file byte-identical, keeps history and emits the event.
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(reverted["rescan_outcome"], "verified");
    assert_eq!(reverted["rerun_outcome"], "passed");
    assert_eq!(reverted["rerun_run_id"], rerun_run_id.as_str());
    assert!(reverted["reverted_at"].is_string());
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(), service_before);
    let snapshot_after = snapshots_repo::get(&db.conn(), &snapshot_id).unwrap().unwrap();
    assert_eq!(snapshot_after.state, "restored");
    assert!(snapshot_after.restored_at.is_some());
    assert_eq!(count_rows(&env, "findings"), 0, "test fixes have no finding side effects");
    assert_eq!(count_rows(&env, "finding_decisions"), 0);
    let report_reverted = test_results_section_text(&env, &seeded.session_id);
    assert!(report_reverted.contains(&format!("Geri alma — {fix_id}")));
    assert!(report_reverted.contains("Geri alma zamanı"));
    // Second revert is refused (state is no longer applied).
    let error = err(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::FixInvalidState);
}

// ---------------------------------------------------------------------------
// honest rerun outcomes
// ---------------------------------------------------------------------------

fn run_fix_scenario(env: &TestEnv, seeded: &SeededRun, rerun_reply: FakeDotnetReply) -> (String, String, Value) {
    let approved = prepare_and_approve(env, &seeded.failed_result_id, &source_fix_output());
    let fix_id = approved["fix_id"].as_str().unwrap().to_string();
    let apply = apply_fix(env, &fix_id);
    let approval_id = apply["approval_id"].as_str().unwrap().to_string();
    env.dotnet.push(rerun_reply);
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    (fix_id, approval_id, fix)
}

#[test]
fn rerun_failed_skipped_and_unavailable_outcomes_are_never_verified() {
    let env = TestEnv::new("fix-outcomes", None);
    let setup = dotnet_workspace(&env);
    let seeded = seed_run(&env, setup.fail_line);
    connect_ai(&env);

    // 1) Rerun failed ⇒ still_open, rerun_outcome failed, report "hâlâ başarısız".
    let (fix_failed, _approval_failed, fix) =
        run_fix_scenario(&env, &seeded, FakeDotnetReply::Result(completed_dotnet(vec![rerun_failed(TEST_KEY)])));
    assert_eq!(fix["state"], "applied");
    assert_eq!(fix["rescan_outcome"], "still_open");
    assert_eq!(fix["rerun_outcome"], "failed");
    assert_eq!(fix["rerun_note"], "Test hâlâ başarısız.");
    assert!(fix["rerun_run_id"].is_string());
    let report = test_results_section_text(&env, &seeded.session_id);
    assert!(report.contains("hâlâ başarısız"), "{report}");
    assert!(!report.contains(&format!("Test düzeltmesi {fix_failed} — düzeltildi")));
    ok(env.engine.call("fix.revert", json!({ "fix_id": fix_failed })));

    // 2) Rerun skipped ⇒ still_open (skipped is never verified), note explains it.
    let (fix_skipped, _approval_skipped, fix) =
        run_fix_scenario(&env, &seeded, FakeDotnetReply::Result(completed_dotnet(vec![rerun_skipped(TEST_KEY)])));
    assert_eq!(fix["rescan_outcome"], "still_open");
    assert_eq!(fix["rerun_outcome"], "skipped");
    assert!(fix["rerun_note"].as_str().unwrap().contains("atlandı"));
    assert!(fix["rerun_note"].as_str().unwrap().contains("doğrulanmış sayılmaz"));
    let report = test_results_section_text(&env, &seeded.session_id);
    assert!(report.contains("hâlâ başarısız (test atlandı; doğrulanmış sayılmaz)"), "{report}");
    assert!(report.contains("Test atlandı"), "{report}");
    ok(env.engine.call("fix.revert", json!({ "fix_id": fix_skipped })));

    // 3) Rerun cannot complete (build_failed) ⇒ unverified, no rerun outcome.
    let (fix_build, _approval_build, fix) = run_fix_scenario(
        &env,
        &seeded,
        FakeDotnetReply::Result(DotnetRunResult {
            status: DotnetRunStatus::BuildFailed,
            results: Vec::new(),
            totals: RunTotals::default(),
            duration_ms: 9,
            error_code: Some("BUILD_FAILED".into()),
            error_message: Some("error CS1002: ; expected".into()),
        }),
    );
    assert_eq!(fix["state"], "applied");
    assert_eq!(fix["rescan_outcome"], "unverified");
    assert!(fix["rerun_outcome"].is_null());
    assert!(fix["rerun_run_id"].is_string());
    assert!(fix["rerun_note"].as_str().unwrap().contains("tamamlanamadı (build_failed)"));
    let report = test_results_section_text(&env, &seeded.session_id);
    assert!(report.contains("doğrulanamadı"), "{report}");
    ok(env.engine.call("fix.revert", json!({ "fix_id": fix_build })));

    // 4) Rerun cannot start because another test run occupies the slot ⇒ unverified.
    env.dotnet.push(FakeDotnetReply::BlockUntilCancelled(Vec::new()));
    let blocking = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let blocking_id = blocking["run"]["id"].as_str().unwrap().to_string();
    std::thread::sleep(Duration::from_millis(20));
    let (fix_blocked, _approval_blocked, fix) =
        run_fix_scenario(&env, &seeded, FakeDotnetReply::Result(completed_dotnet(vec![rerun_passed(TEST_KEY)])));
    assert_eq!(fix["state"], "applied");
    assert_eq!(fix["rescan_outcome"], "unverified");
    assert!(fix["rerun_outcome"].is_null());
    assert!(fix["rerun_run_id"].is_null());
    assert!(fix["rerun_note"].as_str().unwrap().contains("başlatılamadı"));
    assert!(fix["rerun_note"].as_str().unwrap().contains("TEST_RUN_ALREADY_RUNNING"));
    ok(env.engine.call("tests.cancel", json!({ "run_id": blocking_id })));
    wait_run(&env.engine, &blocking_id);
    ok(env.engine.call("fix.revert", json!({ "fix_id": fix_blocked })));
    assert_eq!(
        fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(),
        SERVICE_ORIGINAL
    );
}

// ---------------------------------------------------------------------------
// reject flows
// ---------------------------------------------------------------------------

#[test]
fn approving_a_test_fix_whose_base_file_changed_is_refused_and_invalidated() {
    let env = TestEnv::new("fix-context-changed", None);
    let setup = dotnet_workspace(&env);
    let seeded = seed_run(&env, setup.fail_line);
    connect_ai(&env);
    let initial_requests = env.dotnet.requests().len();
    let approved = prepare_and_approve(&env, &seeded.failed_result_id, &source_fix_output());
    let fix_id = approved["fix_id"].as_str().unwrap().to_string();
    let apply = apply_fix(&env, &fix_id);
    let approval_id = apply["approval_id"].as_str().unwrap().to_string();

    // The user edits the source file after the fix was prepared.
    let user_edit = SERVICE_ORIGINAL.replace("// yok", "");
    let user_edit = format!("{user_edit}\n// kullanıcı sonradan düzenledi\n");
    fs::write(env.workspace.join(SERVICE_PATH), &user_edit).unwrap();
    let error = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::ApprovalContextChanged);
    assert_eq!(error.details.as_ref().unwrap()["reason"], "file_hash_changed");
    assert_eq!(env.approval(&approval_id).status, "invalidated");
    let fix = env.fix(&fix_id);
    assert_eq!(fix.state, "invalidated");
    assert_eq!(fix.invalidated_reason.as_deref(), Some("context_changed"));
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(), user_edit);
    assert_eq!(env.dotnet.requests().len(), initial_requests, "no rerun happened");
    assert_eq!(count_rows(&env, "snapshots"), 0);
}

#[test]
fn startup_recovery_cancels_a_pending_test_fix_call() {
    let env = TestEnv::new("fix-restart", None);
    let setup = dotnet_workspace(&env);
    let seeded = seed_run(&env, setup.fail_line);
    connect_ai(&env);
    let prepared = prepare_ai(&env, &seeded.failed_result_id);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let _reopened = env.reopen();
    let call = env.ai_call(&call_id);
    assert_eq!(call.purpose, "test_fix");
    assert_eq!(call.status, "cancelled");
    assert_eq!(call.error_code.as_deref(), Some("APP_RESTARTED"));
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(env.transport.request_count(), 0);
}

#[test]
fn rejecting_a_test_fix_or_its_approval_never_changes_files() {
    let env = TestEnv::new("fix-reject", None);
    let setup = dotnet_workspace(&env);
    let seeded = seed_run(&env, setup.fail_line);
    connect_ai(&env);
    let service_before = fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap();
    let initial_requests = env.dotnet.requests().len();

    // fix.reject on a proposed test fix.
    let approved = prepare_and_approve(&env, &seeded.failed_result_id, &source_fix_output());
    let fix_id = approved["fix_id"].as_str().unwrap().to_string();
    let rejected = ok(env.engine.call("fix.reject", json!({ "fix_id": fix_id })));
    assert_eq!(rejected["state"], "rejected");
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(), service_before);
    assert_eq!(count_rows(&env, "finding_decisions"), 0);
    assert_eq!(count_rows(&env, "snapshots"), 0);

    // approvals.decide reject on a pending fix_apply of a test fix.
    let approved2 = prepare_and_approve(&env, &seeded.failed_result_id, &source_fix_output());
    let fix2 = approved2["fix_id"].as_str().unwrap().to_string();
    let apply2 = apply_fix(&env, &fix2);
    let approval_id = apply2["approval_id"].as_str().unwrap().to_string();
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "reject" }),
    ));
    assert_eq!(decided["approval"]["status"], "rejected");
    assert!(decided.get("generated_test_id").is_none());
    let fix2_after = ok(env.engine.call("fix.get", json!({ "fix_id": fix2 })));
    assert_eq!(fix2_after["state"], "rejected");
    assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(), service_before);
    assert_eq!(count_rows(&env, "snapshots"), 0);
    assert_eq!(env.dotnet.requests().len(), initial_requests, "no rerun for a rejected fix");

    // Approving the rejected approval is already decided.
    let error = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::ApprovalAlreadyDecided);
    assert_eq!(
        fixes_repo::get(&env.db().conn(), &fix2).unwrap().unwrap().state,
        "rejected"
    );
}
