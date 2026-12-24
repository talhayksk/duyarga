//! QA round 8 cross-layer check (#14 + #16): replays the request envelopes the
//! UI sends (`fixtures/qa-contract/fe-r8-requests.json`, consumed on the FE side
//! by `packages/ui/src/r8-cross-layer.test.tsx`) against the real Rust core with
//! injected fake AI transport and fake `dotnet` runner (no real process, network
//! or secret store is touched).
//!
//! Proves the full round-8 chain end to end:
//!  - E-13 generation manifest is bounded (selection + env URL + project/test
//!    excerpts; unrelated workspace files are never sent) and `prepare`/`deny`
//!    paths send nothing;
//!  - the approved request body is the manifest-derived prompt, the proposal
//!    (`generated_tests`) is stored without touching files, `prepareWrite`
//!    returns the E-32 payload hash, and the `test_write` approval writes the
//!    generated files + snapshot and starts the `generated_tests` run whose
//!    results are marked `is_generated` (skipped stays separate);
//!  - `tests.fix.prepareAi` sends a bounded manifest around the failing test
//!    (message, location, stack, ≤120-line window), approval stores the
//!    `ai_test_fix` proposal with its root cause without editing files,
//!    `fix.prepareApply` exposes the test-fix payload, approving applies the
//!    edit and reruns ONLY the related test (`filter_exact` → single
//!    `FullyQualifiedName`), marking it `verified` only when it passed;
//!  - `fix.revert` restores the source bytes exactly and keeps the history;
//!  - the evidence report shows generated files, the test fix and the revert
//!    event, masks a secret in the root cause, and is deterministic; the raw AI
//!    key never lands in the data dir; no finding side effects exist.

mod support;

use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_testkit::model::TestResultData;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use support::*;

const FIXTURE_JSON: &str = include_str!("../../../fixtures/qa-contract/fe-r8-requests.json");

const CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="17.11.0" />
    <PackageReference Include="xunit" Version="2.9.0" />
  </ItemGroup>
</Project>"#;

const API_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#;

const TESTS_PATH: &str = "tests/Order.Tests/OrderTests.cs";
const SERVICE_PATH: &str = "src/OrderService.cs";
const GENERATED_PATH: &str = "tests/Order.Tests/GeneratedOrderApiTests.cs";
const TEST_KEY: &str = "Siparis.Tests.OrderTests.Import_Throws";
const UNRELATED_PATH: &str = "src/Unrelated.cs";
const UNRELATED_SENTINEL: &str = "QA-UNRELATED-FILE-SENTINEL-8f3c";
const AWS_SECRET: &str = "AKIAIOSFODNN7EXAMPLE";

const GENERATED_CONTENT: &str = "using System.Net.Http;\nusing Xunit;\n\nnamespace Siparis.Tests;\n\npublic class GeneratedOrderApiTests\n{\n    [Fact]\n    public async Task ListsOrders()\n    {\n        using var client = new HttpClient { BaseAddress = new Uri(\"http://localhost:5000\") };\n        var response = await client.GetAsync(\"/api/siparisler\");\n        Assert.True(response.IsSuccessStatusCode);\n    }\n}\n";

const SERVICE_ORIGINAL: &str = "namespace Siparis.Application;\n\npublic class OrderService\n{\n    public decimal ImportLimit()\n    {\n        return 1.0m;\n    }\n}\n";
const SERVICE_FIND: &str = "return 1.0m;";
const SERVICE_REPLACE: &str = "return 13.0m;";

fn order_tests_source() -> String {
    "using Xunit;\n\nnamespace Siparis.Tests;\n\npublic class OrderTests\n{\n    // mevcut test notu\n    [Fact]\n    public void Import_Throws()\n    {\n        Assert.Equal(13.0m, new Siparis.Application.OrderService().ImportLimit());\n    }\n\n    [Fact]\n    public void Creates()\n    {\n        Assert.Equal(1, 1);\n    }\n\n    [Fact(Skip = \"gecici\")]\n    public void Pending()\n    {\n        Assert.True(false);\n    }\n}\n"
        .to_string()
}

fn failing_line(source: &str) -> u32 {
    source
        .lines()
        .position(|line| line.contains("Assert.Equal(13.0m"))
        .expect("failing assertion line") as u32
        + 1
}

fn modified_tests_source(tests_source: &str) -> String {
    tests_source.replace("// mevcut test notu", "// mevcut test notu (üretim)")
}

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

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let guard = db.conn();
    guard
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn snapshot_purpose(env: &TestEnv, snapshot_id: &str) -> String {
    let db = env.db();
    let guard = db.conn();
    guard
        .query_row("SELECT purpose FROM snapshots WHERE id = ?1", [snapshot_id], |r| r.get(0))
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

fn seeded_results(fail_line: u32) -> Vec<TestResultData> {
    let fw = TestFramework::Dotnet;
    let mut failed = test_result(fw, TEST_KEY, TestOutcome::Failed);
    failed.name = "Siparis.Tests.OrderTests.Import_Throws".into();
    failed.duration_ms = Some(12);
    failed.failure_message = Some("Assert.Equal() Failure: expected 13.0m but got 1.0m".into());
    failed.location_file = Some(TESTS_PATH.into());
    failed.location_line = Some(fail_line);
    failed.stack_trace = Some(format!(
        "at Siparis.Tests.OrderTests.Import_Throws() in {TESTS_PATH}:line {fail_line}\nat Siparis.Tests.OrderTests.Import_Throws()"
    ));
    let mut passed = test_result(fw, "Siparis.Tests.OrderTests.Creates", TestOutcome::Passed);
    passed.duration_ms = Some(4);
    let mut skipped = test_result(fw, "Siparis.Tests.OrderTests.Pending", TestOutcome::Skipped);
    skipped.duration_ms = Some(1);
    vec![failed, skipped, passed]
}

fn generated_run_results() -> Vec<TestResultData> {
    let fw = TestFramework::Dotnet;
    let mut passed = test_result(
        fw,
        "Siparis.Tests.GeneratedOrderApiTests.ListsOrders",
        TestOutcome::Passed,
    );
    passed.name = "ListsOrders".into();
    passed.duration_ms = Some(9);
    let mut skipped = test_result(
        fw,
        "Siparis.Tests.GeneratedOrderApiTests.PendingApi",
        TestOutcome::Skipped,
    );
    skipped.name = "PendingApi".into();
    skipped.duration_ms = Some(1);
    vec![passed, skipped]
}

fn rerun_passed() -> TestResultData {
    let mut passed = test_result(TestFramework::Dotnet, TEST_KEY, TestOutcome::Passed);
    passed.duration_ms = Some(6);
    passed
}

fn generation_output(tests_source: &str) -> String {
    json!({
        "summary": "Seçilen uç nokta için API testi üretildi",
        "files": [
            { "path": GENERATED_PATH, "content": GENERATED_CONTENT },
            { "path": TESTS_PATH, "content": modified_tests_source(tests_source) },
        ]
    })
    .to_string()
}

fn expected_root_cause() -> String {
    format!(
        "OrderService.ImportLimit eski sınırı (1.0m) döndürüyor; test 13.0m bekliyor. (örnek belirteç {AWS_SECRET})"
    )
}

fn test_fix_output() -> String {
    json!({
        "summary": "ImportLimit sınırını 13.0m'e güncelle",
        "root_cause": expected_root_cause(),
        "edits": [{ "path": SERVICE_PATH, "find": SERVICE_FIND, "replace": SERVICE_REPLACE }]
    })
    .to_string()
}

fn substitute(value: &Value, bindings: &BTreeMap<String, String>) -> Value {
    match value {
        Value::String(text) => {
            let mut out = text.clone();
            for (placeholder, bound) in bindings {
                out = out.replace(placeholder.as_str(), bound.as_str());
            }
            Value::String(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| substitute(v, bindings)).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), substitute(v, bindings)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[test]
fn fe_round8_requests_replay_writes_runs_fixes_verifies_and_reverts() {
    let fixture: Value = serde_json::from_str(FIXTURE_JSON).expect("fixture is valid JSON");
    let steps = fixture["steps"].as_array().expect("steps array");
    assert_eq!(steps.len(), 12, "fixture step count");

    let env = TestEnv::new("qa-r8-cross", None);
    write_ws_file(&env, "tests/Order.Tests/Order.Tests.csproj", CSPROJ);
    write_ws_file(&env, "src/Api/Api.csproj", API_CSPROJ);
    write_ws_file(
        &env,
        UNRELATED_PATH,
        &format!("namespace Siparis.Unrelated;\n\n// {UNRELATED_SENTINEL}\npublic class Unrelated {{}}\n"),
    );
    let tests_source = order_tests_source();
    let fail_line = failing_line(&tests_source);
    write_ws_file(&env, TESTS_PATH, &tests_source);
    write_ws_file(&env, SERVICE_PATH, SERVICE_ORIGINAL);
    setup_workspace(&env);
    connect_ai(&env);

    // One manual run first, as the UI does before E-33 offers the AI explanation:
    // it provides the failed .NET test result for step 7 and opens the session
    // the generated tests and the fix will belong to.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(seeded_results(fail_line))));
    let seeded = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let seeded_run = seeded["run"]["id"].as_str().unwrap().to_string();
    let seeded_detail = wait_run(&env.engine, &seeded_run);
    assert_eq!(seeded_detail["run"]["status"], "completed");
    let session_id = seeded_detail["run"]["session_id"].as_str().unwrap().to_string();
    let failed_result_id = seeded_detail["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["test_key"] == TEST_KEY)
        .expect("the failed seeded result")
        ["id"]
        .as_str()
        .unwrap()
        .to_string();

    let snapshot_before = snapshot_workspace(&env.workspace);
    env.sink.clear();

    let mut bindings: BTreeMap<String, String> = BTreeMap::new();
    bindings.insert("<TEST_RESULT_ID>".into(), failed_result_id.clone());
    let mut seen_methods: Vec<String> = Vec::new();
    let mut generated_id = String::new();
    let mut run_id = String::new();
    let mut fix_id = String::new();
    let mut rerun_id = String::new();

    for step in steps {
        let name = step["step"].as_str().expect("step name");
        let method = step["method"].as_str().expect("step method");

        // Queue the scripted runner/AI replies for the next call.
        match name {
            "generate-decide" => env.transport.push_text(generation_output(&tests_source)),
            "approvals-test-write" => {
                env.dotnet
                    .push(FakeDotnetReply::Result(completed_dotnet(generated_run_results())));
                let approval = bindings.get("<APPROVAL_ID>").expect("approval id bound").clone();
                bindings.insert("<CLIENT_REQUEST_ID>".into(), format!("test-write-{approval}"));
            }
            "test-fix-decide" => env.transport.push_text(test_fix_output()),
            "approvals-test-fix" => {
                env.dotnet
                    .push(FakeDotnetReply::Result(completed_dotnet(vec![rerun_passed()])));
                let approval = bindings.get("<APPROVAL_ID>").expect("approval id bound").clone();
                bindings.insert("<CLIENT_REQUEST_ID>".into(), format!("test-fix-{approval}"));
            }
            _ => {}
        }

        let params = substitute(&step["params"], &bindings);
        let result = ok(env.engine.call(method, params));
        for key in step["expectKeys"].as_array().expect("expectKeys") {
            let key = key.as_str().unwrap();
            assert!(
                result.get(key).is_some(),
                "step {name} ({method}) result is missing key `{key}`: {result}"
            );
        }
        seen_methods.push(method.to_string());

        match name {
            "tests-generate-prepare" => {
                assert_eq!(result["status"], "awaiting_approval");
                let items = result["items"].to_string();
                for needle in ["/api/siparisler", "POST", "http://localhost:5000", "Order.Tests.csproj"] {
                    assert!(
                        items.contains(needle),
                        "generation manifest is missing `{needle}`: {items}"
                    );
                }
                assert!(
                    !items.contains(UNRELATED_SENTINEL),
                    "an unrelated workspace file leaked into the generation manifest"
                );
                assert!(
                    !result["not_sent"].as_array().unwrap().is_empty(),
                    "not_sent lists what is not sent"
                );
                assert_eq!(env.transport.request_count(), 0, "prepare sends nothing before approval");
                let call = env.ai_call(result["ai_call_id"].as_str().unwrap());
                assert_eq!(call.status, "awaiting_approval");
                assert_eq!(count_rows(&env, "generated_tests"), 0);
            }
            "generate-decide" => {
                assert_eq!(result["status"], "succeeded");
                generated_id = result["generated_test_id"]
                    .as_str()
                    .expect("generated_test_id")
                    .to_string();
                assert_eq!(env.transport.request_count(), 1, "exactly one approved generation request");
                let body = String::from_utf8_lossy(&env.transport.last_request().body).to_string();
                for needle in ["/api/siparisler", "http://localhost:5000", "Order.Tests.csproj", "mevcut test notu"] {
                    assert!(body.contains(needle), "approved generation body is missing `{needle}`");
                }
                assert!(
                    !body.contains(UNRELATED_SENTINEL),
                    "an unrelated workspace file was sent to the model"
                );
                assert_eq!(
                    snapshot_workspace(&env.workspace),
                    snapshot_before,
                    "approving the AI call writes no file"
                );
                assert_eq!(count_rows(&env, "generated_tests"), 1);
                let row = ok(env.engine.call(
                    "tests.generate.get",
                    json!({ "generated_test_id": generated_id }),
                ));
                assert_eq!(row["state"], "proposed");
            }
            "tests-generate-get" => {
                assert_eq!(result["state"], "proposed");
                let files = result["files"].as_array().unwrap();
                assert_eq!(files.len(), 2);
                let new_file = files.iter().find(|f| f["path"] == GENERATED_PATH).expect("new file");
                assert_eq!(new_file["is_new"], true);
                assert_eq!(new_file["change_type"], "add");
                assert_eq!(new_file["content_sha256"].as_str().unwrap().len(), 64);
                assert_eq!(new_file["content"], GENERATED_CONTENT);
                assert!(new_file["diff"].as_str().unwrap().contains("+using System.Net.Http;"));
                let modified = files.iter().find(|f| f["path"] == TESTS_PATH).expect("modified file");
                assert_eq!(modified["is_new"], false);
                assert_eq!(modified["change_type"], "modify");
                assert!(modified["diff"]
                    .as_str()
                    .unwrap()
                    .contains("+    // mevcut test notu (üretim)"));
                assert_eq!(result["test_expectation_changed"], false);
                assert_eq!(snapshot_workspace(&env.workspace), snapshot_before);
            }
            "tests-generate-prepare-write" => {
                let payload = &result["payload"];
                assert_eq!(payload["kind"], "test_write");
                assert_eq!(payload["run_after_approval"], true);
                assert_eq!(payload["target"], "dotnet");
                assert_eq!(payload["test_project"], "tests/Order.Tests/Order.Tests.csproj");
                assert_eq!(payload["test_env_url"], "http://localhost:5000");
                assert_eq!(payload["test_expectation_changed"], false);
                assert!(payload["requires_confirmations"].as_array().unwrap().is_empty());
                let files = payload["files"].as_array().unwrap();
                assert_eq!(files.len(), 2);
                assert!(files.iter().any(|f| f["path"] == GENERATED_PATH
                    && f["is_new"] == true
                    && f["content"] == GENERATED_CONTENT));
                let statements = payload["statements"].to_string();
                assert!(
                    statements.contains("1 yeni dosya yazılacak; 1 mevcut dosya değiştirilecek."),
                    "E-32 statements: {statements}"
                );
                assert_eq!(result["payload_hash"].as_str().unwrap().len(), 64);
                let approval = ok(env.engine.call(
                    "approvals.get",
                    json!({ "approval_id": result["approval_id"] }),
                ));
                assert_eq!(approval["kind"], "test_write");
                assert_eq!(approval["status"], "pending");
                assert_eq!(approval["generated_test_id"], generated_id.as_str());
                assert_eq!(
                    snapshot_workspace(&env.workspace),
                    snapshot_before,
                    "prepareWrite writes nothing"
                );
                assert_eq!(env.dotnet.requests().len(), 1, "the manual run is the only runner call so far");
            }
            "approvals-test-write" => {
                assert_eq!(result["approval"]["status"], "executed");
                assert_eq!(result["generated_test_id"], generated_id.as_str());
                run_id = result["test_run_id"].as_str().expect("auto-run id").to_string();
                assert_eq!(
                    fs::read_to_string(env.workspace.join(GENERATED_PATH)).unwrap(),
                    GENERATED_CONTENT
                );
                assert_eq!(
                    fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap(),
                    modified_tests_source(&tests_source)
                );
                let gen_after = ok(env.engine.call(
                    "tests.generate.get",
                    json!({ "generated_test_id": generated_id }),
                ));
                assert_eq!(gen_after["state"], "approved_written");
                assert_eq!(gen_after["run_id"], run_id.as_str());
                let snapshot_id = gen_after["snapshot_id"].as_str().expect("snapshot id");
                assert_eq!(snapshot_purpose(&env, snapshot_id), "test_write");
                assert_eq!(snapshot_state(&env, snapshot_id), "available");
                // Only the approved files changed: one new file plus the modified test file.
                let mut expected = snapshot_before.clone();
                expected.insert(GENERATED_PATH.to_string(), GENERATED_CONTENT.as_bytes().to_vec());
                expected.insert(
                    TESTS_PATH.to_string(),
                    modified_tests_source(&tests_source).into_bytes(),
                );
                assert_eq!(snapshot_workspace(&env.workspace), expected);
            }
            "tests-get" => {
                let detail = wait_run(&env.engine, &run_id);
                assert_eq!(detail["run"]["status"], "completed");
                assert_eq!(detail["run"]["trigger"], "generated_tests");
                assert_eq!(detail["run"]["framework"], "dotnet");
                assert_eq!(detail["run"]["target"], "tests/Order.Tests/Order.Tests.csproj");
                assert_eq!(detail["run"]["session_id"], session_id.as_str());
                assert_eq!(detail["run"]["totals_passed"], 1);
                assert_eq!(detail["run"]["totals_failed"], 0);
                assert_eq!(detail["run"]["totals_skipped"], 1, "a skipped test is counted separately");
                assert_eq!(detail["run"]["totals_total"], 2);
                let results = detail["results"].as_array().unwrap();
                assert_eq!(results.len(), 2);
                let passed = results.iter().find(|r| r["status"] == "passed").unwrap();
                assert_eq!(passed["test_key"], "Siparis.Tests.GeneratedOrderApiTests.ListsOrders");
                assert_eq!(passed["is_generated"], true);
                let skipped = results.iter().find(|r| r["status"] == "skipped").unwrap();
                assert_eq!(skipped["test_key"], "Siparis.Tests.GeneratedOrderApiTests.PendingApi");
                assert_eq!(
                    skipped["is_generated"], true,
                    "a skipped generated test is still marked generated, never passed"
                );
            }
            "tests-fix-prepare-ai" => {
                assert_eq!(result["status"], "awaiting_approval");
                assert_eq!(result["test_result_id"], failed_result_id.as_str());
                assert_eq!(env.transport.request_count(), 1, "prepareAi sends nothing before approval");
                let items = result["items"].to_string();
                for needle in [
                    TEST_KEY,
                    "Assert.Equal() Failure: expected 13.0m but got 1.0m",
                    "Dosya bölümü: tests/Order.Tests/OrderTests.cs satır",
                    "Assert.Equal(13.0m, new Siparis.Application.OrderService().ImportLimit());",
                    &format!(":line {fail_line}"),
                ] {
                    assert!(items.contains(needle), "fix manifest is missing `{needle}`: {items}");
                }
                assert!(
                    !items.contains(UNRELATED_SENTINEL),
                    "an unrelated workspace file leaked into the fix manifest"
                );
                assert!(
                    !result["not_sent"].as_array().unwrap().is_empty(),
                    "not_sent lists what is not sent"
                );
                assert_eq!(count_rows(&env, "fixes"), 0);
            }
            "test-fix-decide" => {
                assert_eq!(result["status"], "succeeded");
                fix_id = result["fix_id"].as_str().expect("fix_id").to_string();
                assert_eq!(result["guard_result"], "ok");
                assert_eq!(env.transport.request_count(), 2, "one generation + one fix request");
                let body = String::from_utf8_lossy(&env.transport.last_request().body).to_string();
                for needle in [
                    TEST_KEY,
                    "Assert.Equal() Failure",
                    TESTS_PATH,
                    "Assert.Equal(13.0m, new Siparis.Application.OrderService().ImportLimit());",
                ] {
                    assert!(body.contains(needle), "approved fix body is missing `{needle}`");
                }
                assert!(
                    !body.contains(UNRELATED_SENTINEL),
                    "the fix manifest is bounded to the failing test window"
                );
                assert_eq!(
                    fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(),
                    SERVICE_ORIGINAL,
                    "approving stores the proposal and never edits files"
                );
                let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
                assert_eq!(fix["origin"], "ai_test_fix");
                assert_eq!(fix["state"], "proposed");
                assert_eq!(fix["test_result_id"], failed_result_id.as_str());
                assert_eq!(fix["root_cause"], expected_root_cause().as_str());
                assert!(fix["rerun_run_id"].is_null());
                assert!(fix["rerun_outcome"].is_null());
                assert_eq!(count_rows(&env, "fixes"), 1);
                assert_eq!(count_rows(&env, "findings"), 0);
                assert_eq!(count_rows(&env, "finding_decisions"), 0);
            }
            "fix-get" => {
                assert_eq!(result["fix_id"], fix_id.as_str());
                assert_eq!(result["origin"], "ai_test_fix");
                assert_eq!(result["state"], "proposed");
                assert_eq!(result["test_result_id"], failed_result_id.as_str());
                assert_eq!(result["root_cause"], expected_root_cause().as_str());
                let files = result["files"].as_array().unwrap();
                assert_eq!(files.len(), 1);
                assert!(files[0].to_string().contains(SERVICE_PATH));
                assert_eq!(result["guard_result"], "ok");
                assert!(result["rerun_run_id"].is_null());
                assert!(result["rerun_outcome"].is_null());
            }
            "fix-prepare-apply" => {
                let payload = &result["payload"];
                assert_eq!(payload["kind"], "fix_apply");
                assert_eq!(payload["fix_id"], fix_id.as_str());
                assert_eq!(payload["origin"], "ai_test_fix");
                assert_eq!(payload["root_cause"], expected_root_cause().as_str());
                let test_fix = &payload["test_fix"];
                assert_eq!(test_fix["test_result_id"], failed_result_id.as_str());
                assert_eq!(test_fix["test_key"], TEST_KEY);
                assert_eq!(test_fix["test_name"], TEST_KEY);
                assert_eq!(test_fix["rerun"], "only_related_test");
                assert!(test_fix["failure_message"]
                    .as_str()
                    .unwrap()
                    .contains("Assert.Equal() Failure"));
                assert_eq!(test_fix["location_file"], TESTS_PATH);
                assert_eq!(test_fix["location_line"], fail_line);
                assert!(
                    payload.get("finding").map_or(true, Value::is_null),
                    "a test fix never carries a finding"
                );
                assert_eq!(payload["guard_result"], "ok");
                assert!(payload["requires_confirmations"].as_array().unwrap().is_empty());
                assert_eq!(
                    env.dotnet.requests().len(),
                    2,
                    "no rerun happens before the approval (manual + generated run only)"
                );
                assert_eq!(
                    fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(),
                    SERVICE_ORIGINAL
                );
                let approval = ok(env.engine.call(
                    "approvals.get",
                    json!({ "approval_id": result["approval_id"] }),
                ));
                assert_eq!(approval["kind"], "fix_apply");
                assert_eq!(approval["status"], "pending");
            }
            "approvals-test-fix" => {
                assert_eq!(result["approval"]["status"], "executed");
                rerun_id = result["test_run_id"].as_str().expect("rerun run id").to_string();
                assert_eq!(
                    fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(),
                    SERVICE_ORIGINAL.replace(SERVICE_FIND, SERVICE_REPLACE)
                );
                assert_eq!(
                    fs::read_to_string(env.workspace.join(TESTS_PATH)).unwrap(),
                    modified_tests_source(&tests_source),
                    "the fix edits the source file, never the test file"
                );
                let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
                assert_eq!(fix["state"], "applied");
                assert_eq!(fix["rescan_outcome"], "verified");
                assert_eq!(fix["rerun_outcome"], "passed");
                assert_eq!(fix["rerun_run_id"], rerun_id.as_str());
                assert!(fix["rerun_note"].is_null());
                assert!(fix["reverted_at"].is_null());
                let snapshot_id = fix["snapshot_id"].as_str().expect("fix snapshot id");
                assert_eq!(snapshot_purpose(&env, snapshot_id), "test_fix_apply");
                assert_eq!(snapshot_state(&env, snapshot_id), "available");

                let rerun = wait_run(&env.engine, &rerun_id);
                assert_eq!(rerun["run"]["status"], "completed");
                assert_eq!(rerun["run"]["trigger"], "fix_rerun");
                assert_eq!(rerun["run"]["target"], "tests/Order.Tests/Order.Tests.csproj");
                assert_eq!(rerun["run"]["session_id"], session_id.as_str());
                let rerun_results = rerun["results"].as_array().unwrap();
                assert_eq!(rerun_results.len(), 1, "only the related failed test is rerun");
                assert_eq!(rerun_results[0]["test_key"], TEST_KEY);
                assert_eq!(rerun_results[0]["status"], "passed");
                assert!(
                    rerun_results[0]["is_generated"].is_null(),
                    "the rerun is not a generated-test result"
                );
                let requests = env.dotnet.requests();
                assert_eq!(requests.len(), 3, "manual + generated run + single fix rerun");
                assert_eq!(requests[2].filter.as_deref(), Some(TEST_KEY));
                assert!(
                    requests[2].filter_exact,
                    "the single-test rerun uses the exact FullyQualifiedName filter"
                );
                assert_eq!(requests[2].run_id, rerun_id);
                assert_eq!(requests[2].target, "tests/Order.Tests/Order.Tests.csproj");
            }
            "fix-revert" => {
                assert_eq!(result["fix_id"], fix_id.as_str());
                assert_eq!(result["state"], "reverted");
                assert!(result["reverted_at"].is_string());
                assert_eq!(result["rescan_outcome"], "verified");
                assert_eq!(result["rerun_outcome"], "passed");
                assert_eq!(
                    fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(),
                    SERVICE_ORIGINAL,
                    "revert restores the exact source bytes"
                );
                let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
                assert_eq!(fix["state"], "reverted");
                assert_eq!(fix["reverted_at"], result["reverted_at"]);
                assert_eq!(fix["rescan_outcome"], "verified");
                assert_eq!(fix["rerun_outcome"], "passed");
                assert_eq!(fix["rerun_run_id"], rerun_id.as_str());
                let snapshot_id = fix["snapshot_id"].as_str().unwrap();
                assert_eq!(snapshot_state(&env, snapshot_id), "restored");
                assert_eq!(count_rows(&env, "findings"), 0);
                assert_eq!(count_rows(&env, "finding_decisions"), 0);
            }
            other => panic!("unhandled fixture step {other}"),
        }

        // Bind runtime ids for the following steps.
        if let Some(v) = result.get("ai_call_id").and_then(Value::as_str) {
            if !v.is_empty() {
                bindings.insert("<AI_CALL_ID>".into(), v.to_string());
            }
        }
        if let Some(v) = result.get("approval_id").and_then(Value::as_str) {
            bindings.insert("<APPROVAL_ID>".into(), v.to_string());
        }
        if let Some(v) = result.get("generated_test_id").and_then(Value::as_str) {
            bindings.insert("<GENERATED_TEST_ID>".into(), v.to_string());
        }
        if let Some(v) = result.get("test_run_id").and_then(Value::as_str) {
            bindings.insert("<RUN_ID>".into(), v.to_string());
        }
        if let Some(v) = result.get("fix_id").and_then(Value::as_str) {
            bindings.insert("<FIX_ID>".into(), v.to_string());
        }
    }

    assert_eq!(
        seen_methods,
        vec![
            "tests.generate.prepare",
            "ai.decide",
            "tests.generate.get",
            "tests.generate.prepareWrite",
            "approvals.decide",
            "tests.get",
            "tests.fix.prepareAi",
            "ai.decide",
            "fix.get",
            "fix.prepareApply",
            "approvals.decide",
            "fix.revert",
        ]
    );
    assert!(!generated_id.is_empty() && !run_id.is_empty() && !fix_id.is_empty() && !rerun_id.is_empty());

    // DB totals and the boundaries that must never change.
    assert_eq!(count_rows(&env, "test_runs"), 3);
    assert_eq!(count_rows(&env, "generated_tests"), 1);
    assert_eq!(count_rows(&env, "fixes"), 1);
    assert_eq!(count_rows(&env, "findings"), 0);
    assert_eq!(count_rows(&env, "finding_decisions"), 0);
    assert_eq!(count_rows(&env, "approvals"), 2);
    assert_eq!(count_rows(&env, "snapshots"), 2);
    assert_eq!(
        count_rows(&env, "ai_calls WHERE status IN ('awaiting_approval', 'approved')"),
        0,
        "no AI call is left undecided"
    );
    assert_eq!(
        count_rows(&env, "ai_calls WHERE purpose = 'generate_tests' AND status = 'succeeded'"),
        1
    );
    assert_eq!(
        count_rows(&env, "ai_calls WHERE purpose = 'test_fix' AND status = 'succeeded'"),
        1
    );
    assert_eq!(env.transport.request_count(), 2, "exactly the two approved AI requests");
    assert_eq!(env.dotnet.requests().len(), 3);
    assert!(env.sidecar.requests().is_empty());
    assert_eq!(env.active_transport.count(), 0);
    assert_eq!(env.cli.run_count(), 0);
    assert!(!data_dir_contains(&env.data_dir, OPENAI_KEY), "the raw AI key never lands in the data dir");
    assert!(
        !data_dir_contains(&env.data_dir, UNRELATED_SENTINEL),
        "unrelated workspace content never reached the data dir"
    );

    // Final workspace: only the approved generated files differ from the start;
    // the source file is back to its original bytes after revert.
    let mut expected = snapshot_before.clone();
    expected.insert(GENERATED_PATH.to_string(), GENERATED_CONTENT.as_bytes().to_vec());
    expected.insert(
        TESTS_PATH.to_string(),
        modified_tests_source(&tests_source).into_bytes(),
    );
    assert_eq!(snapshot_workspace(&env.workspace), expected);

    // Events: the fix was applied and reverted; both test runs reached `completed`.
    let fix_events = env.sink.payloads("evt.fix.updated");
    let fix_states: Vec<&str> = fix_events
        .iter()
        .filter_map(|p| p["state"].as_str())
        .collect();
    assert!(fix_states.contains(&"applied"), "fix applied event: {fix_states:?}");
    assert!(fix_states.contains(&"reverted"), "fix reverted event: {fix_states:?}");
    assert!(
        env.sink.payloads("evt.tests.updated").iter().any(|p| p["status"] == "completed"),
        "test run completed events are emitted"
    );

    // Evidence report: generated files, the fix, its verified rerun and the revert.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let included: Vec<&str> = preview["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(included.contains(&"test_results"), "test_results included: {included:?}");
    let section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "test_results")
        .expect("test_results section present")
        .clone();
    let text = section.to_string();
    let revert_needle = format!("Geri alma — {fix_id}");
    for needle in [
        "Test sonuçları",
        "Üretilen test dosyaları",
        GENERATED_PATH,
        "Test düzeltmesi",
        "düzeltildi ve doğrulandı",
        "OrderService.ImportLimit eski sınırı",
        SERVICE_PATH,
        revert_needle.as_str(),
        "Yeniden çalıştırma sonucu",
        "geçti",
    ] {
        assert!(text.contains(needle), "report section is missing `{needle}`: {text}");
    }
    assert!(
        !text.contains("Test beklentisi değişikliği:"),
        "no expectation-change item is created when neither the generation nor the fix changed test expectations"
    );
    assert!(
        !text.contains(AWS_SECRET),
        "the raw secret in the root cause must be masked in the report preview"
    );
    let preview2 = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let section2 = preview2["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "test_results")
        .unwrap()
        .clone();
    assert_eq!(section, section2, "the test results report section is deterministic");

    let html_path = env.root.join("qa-r8-rapor.html");
    ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": html_path.to_string_lossy() }),
    ));
    let html = fs::read_to_string(&html_path).unwrap();
    for needle in [
        "Üretilen test dosyaları",
        GENERATED_PATH,
        "Test düzeltmesi",
        "düzeltildi ve doğrulandı",
        SERVICE_PATH,
        revert_needle.as_str(),
    ] {
        assert!(html.contains(needle), "HTML report is missing `{needle}`");
    }
    assert!(!html.contains(AWS_SECRET), "the raw secret leaked into the HTML report");

    let md_path = env.root.join("qa-r8-rapor.md");
    ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "markdown", "target_path": md_path.to_string_lossy() }),
    ));
    let md = fs::read_to_string(&md_path).unwrap();
    for needle in [
        "Üretilen test dosyaları",
        GENERATED_PATH,
        "Test düzeltmesi",
        "düzeltildi ve doğrulandı",
        "Geri alma",
        SERVICE_PATH,
    ] {
        assert!(md.contains(needle), "Markdown report is missing `{needle}`");
    }
    assert!(!md.contains(AWS_SECRET), "the raw secret leaked into the Markdown report");
}
