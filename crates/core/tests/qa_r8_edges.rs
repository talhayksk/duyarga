//! QA round 8 edge-case tests (#14 AI .NET test generation + #16 failed-test fix).
//!
//! Complements `crates/core/tests/generation.rs` and `test_fix.rs` with the
//! boundaries they do not pin directly:
//!  - generation output limits at the exact edge (10 files accepted, 11
//!    rejected; exactly 128 KiB accepted, +1 byte rejected; per-file-legal but
//!    over the 512 KiB total; 2000-char summary accepted, 2001 rejected;
//!    backslash and drive-letter paths rejected) — all-or-nothing, no file,
//!    approval, run or proposal row on rejection;
//!  - a cancelled `test_write` approval cannot be approved or rejected later,
//!    keeps the proposal `proposed`, and a fresh `prepareWrite` (idempotent
//!    while pending) writes + runs exactly once; cancelling an executed
//!    approval is refused too;
//!  - `fix.revert` for an `ai_test_fix`: a conflicting user edit is kept and
//!    the snapshot stays available (`FIX_REVERT_CONFLICT`); once the applied
//!    bytes are restored the revert succeeds byte-identical, keeps the
//!    verified rerun history, and a second revert is `FIX_INVALID_STATE`.
//!
//! No real AI provider, network, CLI or `dotnet` process is used.

mod support;

use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_contract::{ErrorCode, Response};
use duyarga_testkit::model::TestResultData;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use support::*;

const CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="17.11.0" />
    <PackageReference Include="xunit" Version="2.9.0" />
  </ItemGroup>
</Project>"#;

const API_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#;

const EXISTING_TESTS: &str = "using Xunit;\n\nnamespace Siparis.Tests;\n\npublic class OrderTests\n{\n    // mevcut test notu\n    [Fact]\n    public void Creates()\n    {\n        Assert.Equal(1, 1);\n    }\n}\n";

const TESTS_PATH: &str = "tests/Order.Tests/OrderTests.cs";
const SERVICE_PATH: &str = "src/OrderService.cs";
const NEW_TESTS_PATH: &str = "tests/Order.Tests/NewFeatureTests.cs";
const NEW_TESTS_CONTENT: &str = "using Xunit;\n\nnamespace Siparis.Tests;\n\npublic class NewFeatureTests\n{\n    [Fact]\n    public void Works()\n    {\n        Assert.Equal(2, 1 + 1);\n    }\n}\n";
const TEST_KEY: &str = "Siparis.Tests.OrderTests.Import_Throws";

const SERVICE_ORIGINAL: &str = "namespace Siparis.Application;\n\npublic class OrderService\n{\n    public decimal ImportLimit()\n    {\n        return 1.0m;\n    }\n}\n";
const SERVICE_FIND: &str = "return 1.0m;";
const SERVICE_REPLACE: &str = "return 13.0m;";

fn write_ws_file(env: &TestEnv, rel: &str, content: &str) {
    let path = env.workspace.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn setup_workspace(env: &TestEnv) {
    grant_privacy(&env.engine);
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));
}

fn connect_ai(env: &TestEnv) {
    connect_openai(env);
    env.transport.clear_requests();
}

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let guard = db.conn();
    guard
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn snapshot_state(env: &TestEnv, snapshot_id: &str) -> String {
    let db = env.db();
    let guard = db.conn();
    guard
        .query_row("SELECT state FROM snapshots WHERE id = ?1", [snapshot_id], |r| r.get(0))
        .unwrap()
}

fn snapshot_workspace(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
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

// ---------------------------------------------------------------------------
// generation boundary edges
// ---------------------------------------------------------------------------

fn selection() -> Value {
    json!({
        "endpoints": [{ "method": "GET", "path": "/api/siparisler", "description": "Sipariş listesi" }],
        "test_env_url": "https://staging.example.com"
    })
}

fn prepare_and_decide(env: &TestEnv, output: &str) -> Response {
    let prepared = ok(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": selection() }),
    ));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(output);
    env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    )
}

fn accept_generation(env: &TestEnv, output: &str) -> String {
    let decided = ok(prepare_and_decide(env, output));
    assert_eq!(decided["status"], "succeeded");
    decided["generated_test_id"]
        .as_str()
        .expect("generated_test_id")
        .to_string()
}

fn reject_generation(env: &TestEnv, output: &str, label: &str) {
    let gen_before = count_rows(env, "generated_tests");
    let approvals_before = count_rows(env, "approvals");
    let runs_before = count_rows(env, "test_runs");
    let failed_calls_before = count_rows(env, "ai_calls WHERE status = 'failed'");
    let before = snapshot_workspace(&env.workspace);
    let error = err(prepare_and_decide(env, output));
    assert_eq!(error.code, ErrorCode::TestGenerationBadResponse, "{label}: {error:?}");
    assert_eq!(count_rows(env, "generated_tests"), gen_before, "{label}: no proposal row");
    assert_eq!(count_rows(env, "approvals"), approvals_before, "{label}: no approval row");
    assert_eq!(count_rows(env, "test_runs"), runs_before, "{label}: no run row");
    assert_eq!(
        count_rows(env, "ai_calls WHERE status = 'failed'"),
        failed_calls_before + 1,
        "{label}: the AI call is marked failed"
    );
    assert_eq!(
        count_rows(env, "ai_calls WHERE status = 'failed' AND error_code = 'TEST_GENERATION_BAD_RESPONSE'"),
        failed_calls_before + 1,
        "{label}: same error code on the AI call row"
    );
    assert_eq!(snapshot_workspace(&env.workspace), before, "{label}: workspace untouched");
}

fn valid_test(class: &str) -> String {
    format!(
        "using Xunit;\n\nnamespace Siparis.Tests;\n\npublic class {class}\n{{\n    [Fact]\n    public void Works()\n    {{\n        Assert.Equal(1, 1);\n    }}\n}}\n"
    )
}

/// A valid test file padded to an exact byte length with a trailing comment.
fn padded_test_exact(class: &str, target_bytes: usize) -> String {
    let mut s = valid_test(class);
    assert!(s.len() + 3 <= target_bytes, "base test is smaller than the target");
    let remaining = target_bytes - s.len();
    s.push_str("// ");
    s.push_str(&"a".repeat(remaining - 3));
    assert_eq!(s.len(), target_bytes);
    s
}

#[test]
fn generated_output_boundaries_and_path_rules_keep_all_or_nothing() {
    let env = TestEnv::new("qa-r8-boundaries", None);
    write_ws_file(&env, "tests/Order.Tests/Order.Tests.csproj", CSPROJ);
    write_ws_file(&env, TESTS_PATH, EXISTING_TESTS);
    write_ws_file(&env, "src/Api/Api.csproj", API_CSPROJ);
    setup_workspace(&env);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    // 1) Exactly the maximum number of files (10) is accepted as one proposal.
    let ten: Vec<Value> = (0..10)
        .map(|i| {
            json!({
                "path": format!("tests/Order.Tests/Gen{i}Tests.cs"),
                "content": valid_test(&format!("Gen{i}Tests")),
            })
        })
        .collect();
    let gen_id = accept_generation(&env, &json!({ "summary": "on dosya", "files": ten }).to_string());
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": gen_id })));
    let files = gen["files"].as_array().unwrap();
    assert_eq!(files.len(), 10);
    assert!(files.iter().all(|f| f["is_new"] == true && f["change_type"] == "add"));
    assert_eq!(snapshot_workspace(&env.workspace), before, "a proposal never writes files");
    assert_eq!(count_rows(&env, "approvals"), 0);

    // 2) One file more (11) is rejected all-or-nothing.
    let eleven: Vec<Value> = (0..11)
        .map(|i| {
            json!({
                "path": format!("tests/Order.Tests/Eleven{i}Tests.cs"),
                "content": valid_test(&format!("Eleven{i}Tests")),
            })
        })
        .collect();
    reject_generation(&env, &json!({ "files": eleven }).to_string(), "eleven files");

    // 3) Exactly 128 KiB is accepted; one byte more is rejected.
    let exact = padded_test_exact("ExactSizeTests", 128 * 1024);
    let gen_id = accept_generation(
        &env,
        &json!({ "files": [{ "path": "tests/Order.Tests/ExactSizeTests.cs", "content": exact }] }).to_string(),
    );
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": gen_id })));
    assert_eq!(
        gen["files"][0]["content"].as_str().unwrap().len(),
        128 * 1024,
        "the exact per-file limit is kept verbatim"
    );
    let over = padded_test_exact("OverSizeTests", 128 * 1024 + 1);
    reject_generation(
        &env,
        &json!({ "files": [{ "path": "tests/Order.Tests/OverSizeTests.cs", "content": over }] }).to_string(),
        "128 KiB + 1 byte",
    );

    // 4) Five per-file-legal files above the 512 KiB total limit are rejected.
    let five: Vec<Value> = (0..5)
        .map(|i| {
            json!({
                "path": format!("tests/Order.Tests/Big{i}Tests.cs"),
                "content": padded_test_exact(&format!("Big{i}Tests"), 110 * 1024),
            })
        })
        .collect();
    reject_generation(&env, &json!({ "files": five }).to_string(), "total over 512 KiB");

    // 5) Summary boundary: 2000 characters accepted, 2001 rejected.
    let summary_ok = "ö".repeat(2000);
    let gen_id = accept_generation(
        &env,
        &json!({
            "summary": summary_ok,
            "files": [{ "path": "tests/Order.Tests/SummaryOkTests.cs", "content": valid_test("SummaryOkTests") }],
        })
        .to_string(),
    );
    assert!(!gen_id.is_empty());
    let summary_bad = "ö".repeat(2001);
    reject_generation(
        &env,
        &json!({
            "summary": summary_bad,
            "files": [{ "path": "tests/Order.Tests/SummaryBadTests.cs", "content": valid_test("SummaryBadTests") }],
        })
        .to_string(),
        "summary over 2000 characters",
    );

    // 6) Windows-style separators and drive letters are rejected by the path rules.
    reject_generation(
        &env,
        &json!({ "files": [{ "path": "tests\\Order.Tests\\BackslashTests.cs", "content": valid_test("BackslashTests") }] }).to_string(),
        "backslash path",
    );
    reject_generation(
        &env,
        &json!({ "files": [{ "path": "C:/proj/DriveTests.cs", "content": valid_test("DriveTests") }] }).to_string(),
        "drive-letter path",
    );

    // Everything stayed all-or-nothing: 3 accepted proposals (all still just proposals),
    // 6 rejected outputs, 9 approved AI requests in total, nothing written or run.
    assert_eq!(snapshot_workspace(&env.workspace), before, "no boundary case wrote a file");
    assert_eq!(count_rows(&env, "generated_tests"), 3);
    assert_eq!(count_rows(&env, "generated_tests WHERE state = 'proposed'"), 3);
    assert_eq!(count_rows(&env, "approvals"), 0);
    assert_eq!(count_rows(&env, "test_runs"), 0);
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(
        count_rows(&env, "ai_calls WHERE status = 'failed' AND error_code = 'TEST_GENERATION_BAD_RESPONSE'"),
        6
    );
    assert_eq!(env.transport.request_count(), 9);
    assert!(env.dotnet.requests().is_empty());
}

// ---------------------------------------------------------------------------
// approval lifecycle edges
// ---------------------------------------------------------------------------

fn generated_passed() -> TestResultData {
    let mut passed = test_result(
        TestFramework::Dotnet,
        "Siparis.Tests.NewFeatureTests.Works",
        TestOutcome::Passed,
    );
    passed.name = "Works".into();
    passed.duration_ms = Some(5);
    passed
}

#[test]
fn cancelled_test_write_approval_cannot_be_approved_or_rejected_later() {
    let env = TestEnv::new("qa-r8-cancel-write", None);
    write_ws_file(&env, "tests/Order.Tests/Order.Tests.csproj", CSPROJ);
    write_ws_file(&env, TESTS_PATH, EXISTING_TESTS);
    write_ws_file(&env, "src/Api/Api.csproj", API_CSPROJ);
    setup_workspace(&env);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    let output = json!({ "files": [{ "path": NEW_TESTS_PATH, "content": NEW_TESTS_CONTENT }] }).to_string();
    let gen_id = accept_generation(&env, &output);
    let write = ok(env.engine.call("tests.generate.prepareWrite", json!({ "generated_test_id": gen_id })));
    let approval_id = write["approval_id"].as_str().unwrap().to_string();
    let cancelled = ok(env.engine.call("approvals.cancel", json!({ "approval_id": approval_id })));
    assert_eq!(cancelled["approval"]["status"], "cancelled");

    // Deciding on the cancelled approval is refused for both decisions: no write,
    // no snapshot, no run, and the proposal is untouched.
    for decision in ["approve", "reject"] {
        let error = err(env.engine.call(
            "approvals.decide",
            json!({ "approval_id": approval_id, "decision": decision }),
        ));
        assert_eq!(error.code, ErrorCode::ApprovalAlreadyDecided, "{decision}");
        let details = error.details.unwrap();
        assert_eq!(details["approval_id"], approval_id.as_str(), "{decision}");
        assert_eq!(details["status"], "cancelled", "{decision}");
    }
    assert_eq!(snapshot_workspace(&env.workspace), before, "a cancelled approval never writes");
    assert_eq!(count_rows(&env, "approvals"), 1);
    assert_eq!(count_rows(&env, "approvals WHERE status = 'cancelled'"), 1);
    assert_eq!(count_rows(&env, "snapshots"), 0);
    assert_eq!(count_rows(&env, "test_runs"), 0);
    assert!(env.dotnet.requests().is_empty());
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": gen_id })));
    assert_eq!(gen["state"], "proposed");

    // A fresh prepareWrite opens a new pending approval; retrying while pending is
    // idempotent; approving it writes the file and starts exactly one run.
    let write2 = ok(env.engine.call("tests.generate.prepareWrite", json!({ "generated_test_id": gen_id })));
    let approval2 = write2["approval_id"].as_str().unwrap().to_string();
    assert_ne!(approval2, approval_id);
    let retry = ok(env.engine.call("tests.generate.prepareWrite", json!({ "generated_test_id": gen_id })));
    assert_eq!(retry["approval_id"], approval2.as_str());
    assert_eq!(count_rows(&env, "approvals"), 2);

    env.dotnet
        .push(FakeDotnetReply::Result(completed_dotnet(vec![generated_passed()])));
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval2, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    let run_id = decided["test_run_id"].as_str().expect("auto-run id").to_string();
    assert_eq!(
        fs::read_to_string(env.workspace.join(NEW_TESTS_PATH)).unwrap(),
        NEW_TESTS_CONTENT
    );
    let run = wait_run(&env.engine, &run_id);
    assert_eq!(run["run"]["status"], "completed");
    assert_eq!(run["run"]["trigger"], "generated_tests");
    assert_eq!(run["results"][0]["is_generated"], true);
    assert_eq!(env.dotnet.requests().len(), 1);

    // Cancelling an executed approval is refused as well and changes nothing.
    let error = err(env.engine.call("approvals.cancel", json!({ "approval_id": approval2 })));
    assert_eq!(error.code, ErrorCode::ApprovalAlreadyDecided);
    assert_eq!(error.details.unwrap()["status"], "executed");
    assert_eq!(count_rows(&env, "approvals"), 2);
    assert_eq!(count_rows(&env, "approvals WHERE status = 'executed'"), 1);
    assert_eq!(count_rows(&env, "snapshots"), 1);
    assert_eq!(count_rows(&env, "test_runs"), 1);
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": gen_id })));
    assert_eq!(gen["state"], "approved_written");
}

// ---------------------------------------------------------------------------
// test-fix revert conflict edge
// ---------------------------------------------------------------------------

fn tests_file() -> (String, u32) {
    let content = "using Xunit;\n\nnamespace Siparis.Tests;\n\npublic class OrderTests\n{\n    [Fact]\n    public void Import_Throws()\n    {\n        Assert.Equal(13.0m, new Siparis.Application.OrderService().ImportLimit());\n    }\n}\n";
    let line = content
        .lines()
        .position(|l| l.contains("Assert.Equal(13.0m"))
        .expect("failing line") as u32
        + 1;
    (content.to_string(), line)
}

fn failed_result(fail_line: u32) -> TestResultData {
    let mut failed = test_result(TestFramework::Dotnet, TEST_KEY, TestOutcome::Failed);
    failed.name = TEST_KEY.into();
    failed.duration_ms = Some(12);
    failed.failure_message = Some("Assert.Equal() Failure: expected 13.0m but got 1.0m".into());
    failed.location_file = Some(TESTS_PATH.into());
    failed.location_line = Some(fail_line);
    failed.stack_trace = Some(format!(
        "at Siparis.Tests.OrderTests.Import_Throws() in {TESTS_PATH}:line {fail_line}"
    ));
    failed
}

fn rerun_passed() -> TestResultData {
    let mut passed = test_result(TestFramework::Dotnet, TEST_KEY, TestOutcome::Passed);
    passed.duration_ms = Some(6);
    passed
}

fn source_fix_output() -> String {
    json!({
        "summary": "ImportLimit sınırını 13.0m'e güncelle",
        "root_cause": "OrderService.ImportLimit eski sınırı (1.0m) döndürüyor; test 13.0m bekliyor.",
        "edits": [{ "path": SERVICE_PATH, "find": SERVICE_FIND, "replace": SERVICE_REPLACE }]
    })
    .to_string()
}

#[test]
fn test_fix_revert_conflict_keeps_the_user_edit_and_a_retry_after_restoring_applied_bytes() {
    let env = TestEnv::new("qa-r8-revert-conflict", None);
    write_ws_file(&env, "tests/Order.Tests/Order.Tests.csproj", CSPROJ);
    let (tests_content, fail_line) = tests_file();
    write_ws_file(&env, TESTS_PATH, &tests_content);
    write_ws_file(&env, SERVICE_PATH, SERVICE_ORIGINAL);
    setup_workspace(&env);
    connect_ai(&env);

    // Seed the failed run + result (the UI runs the existing tests first).
    env.dotnet
        .push(FakeDotnetReply::Result(completed_dotnet(vec![failed_result(fail_line)])));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let seeded_run = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &seeded_run);
    assert_eq!(detail["run"]["status"], "completed");
    let session_id = detail["run"]["session_id"].as_str().unwrap().to_string();
    let result_id = detail["results"][0]["id"].as_str().unwrap().to_string();

    // prepareAi → E-13 → approve stores the fix; prepareApply → approve applies and
    // reruns only the related failed test; a pass marks it verified.
    let prepared = ok(env.engine.call("tests.fix.prepareAi", json!({ "test_result_id": result_id })));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(source_fix_output());
    let approved = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    let fix_id = approved["fix_id"].as_str().unwrap().to_string();
    let apply = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = apply["approval_id"].as_str().unwrap().to_string();
    env.dotnet
        .push(FakeDotnetReply::Result(completed_dotnet(vec![rerun_passed()])));
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    let applied_content = SERVICE_ORIGINAL.replace(SERVICE_FIND, SERVICE_REPLACE);
    assert_eq!(
        fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(),
        applied_content
    );
    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["state"], "applied");
    assert_eq!(fix["rescan_outcome"], "verified");
    let snapshot_id = fix["snapshot_id"].as_str().unwrap().to_string();
    assert_eq!(snapshot_state(&env, &snapshot_id), "available");

    // The user edits the fixed file afterwards: revert refuses and keeps the edit.
    let user_edit = format!("{applied_content}\n// kullanıcı sonradan düzenledi\n");
    fs::write(env.workspace.join(SERVICE_PATH), &user_edit).unwrap();
    let error = err(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(error.code, ErrorCode::FixRevertConflict, "{error:?}");
    assert_eq!(
        fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(),
        user_edit,
        "a conflicting user edit is never overwritten"
    );
    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["state"], "applied");
    assert!(fix["reverted_at"].is_null());
    assert_eq!(fix["rescan_outcome"], "verified");
    assert_eq!(snapshot_state(&env, &snapshot_id), "available", "the snapshot stays usable");
    let fix_events = env.sink.payloads("evt.fix.updated");
    assert!(
        fix_events.iter().all(|p| p["state"] != "reverted"),
        "no reverted event is emitted when revert is refused"
    );

    // Restoring the applied bytes resolves the conflict; revert then restores the
    // original source exactly and keeps the verified rerun history.
    fs::write(env.workspace.join(SERVICE_PATH), &applied_content).unwrap();
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert!(reverted["reverted_at"].is_string());
    assert_eq!(reverted["rescan_outcome"], "verified");
    assert_eq!(reverted["rerun_outcome"], "passed");
    assert_eq!(
        fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(),
        SERVICE_ORIGINAL,
        "revert restores the exact source bytes"
    );
    assert_eq!(
        fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap(),
        tests_content,
        "the test file is untouched throughout"
    );
    assert_eq!(snapshot_state(&env, &snapshot_id), "restored");
    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["state"], "reverted");
    assert_eq!(fix["rescan_outcome"], "verified");
    assert_eq!(fix["rerun_outcome"], "passed");
    assert!(fix["rerun_run_id"].is_string());
    assert!(fix["rerun_note"].is_null());
    let fix_events = env.sink.payloads("evt.fix.updated");
    assert_eq!(fix_events.last().unwrap()["state"], "reverted");

    // A second revert is refused and changes nothing; no finding side effects.
    let error = err(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(error.code, ErrorCode::FixInvalidState);
    assert_eq!(
        fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(),
        SERVICE_ORIGINAL
    );
    assert_eq!(count_rows(&env, "findings"), 0);
    assert_eq!(count_rows(&env, "finding_decisions"), 0);
    assert_eq!(count_rows(&env, "fixes"), 1);
    assert_eq!(count_rows(&env, "test_runs"), 2, "seeded run + single fix rerun");

    // The rerun really targeted only the related test with the exact filter.
    let requests = env.dotnet.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].filter.as_deref(), Some(TEST_KEY));
    assert!(requests[1].filter_exact);

    // Report: verified outcome, the revert item, and no trace of the conflicting edit.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let text = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "test_results")
        .expect("test_results section")
        .to_string();
    assert!(text.contains("Test düzeltmesi"), "{text}");
    assert!(text.contains("düzeltildi ve doğrulandı"), "{text}");
    assert!(text.contains(&format!("Geri alma — {fix_id}")), "{text}");
    assert!(!text.contains("kullanıcı sonradan düzenledi"));
    assert!(!text.contains("Test beklentisi değişikliği:"));
}
