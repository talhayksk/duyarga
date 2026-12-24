//! QA round 7 edge-case tests (#13/#15 existing test running, AI-free).
//!
//! Focuses on boundaries the build tests do not pin directly:
//!  - result paging (`limit`/cursor), outcome filters, invalid cursor/limit
//!    clamping, unknown-run typed errors, cancel on a finished run, history
//!    ordering across runs and framework filtering, filter pass-through;
//!  - the single-active-run lock across frameworks, cancel keeping the partial
//!    completed results with a single `cancelled` event, `runtime.stopAll`
//!    reporting `cancelled_test_run_ids` idempotently, sidecar runtime error
//!    mappings (`NODE_NOT_FOUND`, `NPM_DEPS_MISSING`, `RUNNER_ERROR`,
//!    `KARMA_UNSUPPORTED`) and Angular detail field pass-through
//!    (`remaining_steps` / `screenshot_path` / `output_excerpt`);
//!  - duplicate `test_key` results are disambiguated instead of failing the
//!    run, and no run ever modifies the workspace files.
//!
//! No real `dotnet`/`node`/`ng` process, AI call or network request is made.

mod support;

use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_contract::ErrorCode;
use duyarga_testkit::dotnet::{DotnetRunResult, DotnetRunStatus};
use duyarga_testkit::error::{TestkitError, TestkitErrorKind};
use duyarga_testkit::model::{RunTotals, TestResultData};
use duyarga_testkit::sidecar::{RunUnitOutcome, SidecarStatus};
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
const ANGULAR_JSON: &str = r#"{ "projects": { "siparis-app": { "root": "", "targets": { "test": { "builder": "@angular/build:unit-test" } } } } }"#;
const ANGULAR_PACKAGE_JSON: &str = r#"{ "name": "siparis-app", "dependencies": { "@angular/core": "^22.1.0" } }"#;

fn write_ws_file(env: &TestEnv, rel: &str, content: &str) {
    let path = env.workspace.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn setup(env: &TestEnv) {
    grant_privacy(&env.engine);
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));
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

fn workspace_snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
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

fn dotnet_result(key: &str, outcome: TestOutcome) -> TestResultData {
    let mut r = test_result(TestFramework::Dotnet, key, outcome);
    r.name = key.to_string();
    r.duration_ms = Some(5);
    r
}

fn angular_result(key: &str, name: &str, outcome: TestOutcome) -> TestResultData {
    let mut r = test_result(TestFramework::Angular, key, outcome);
    r.name = name.to_string();
    r.duration_ms = Some(7);
    r
}

#[test]
fn result_paging_filters_unknown_ids_and_history_edges() {
    let env = TestEnv::new("qa-r7-paging", None);
    write_ws_file(&env, "tests/Order.Tests/Order.Tests.csproj", CSPROJ);
    setup(&env);

    let fw = TestFramework::Dotnet;
    // Deliberately inserted out of order to prove the failed -> skipped -> passed, name ASC order.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![
        dotnet_result("T.Pass_B", TestOutcome::Passed),
        dotnet_result("T.Fail_B", TestOutcome::Failed),
        dotnet_result("T.Skip", TestOutcome::Skipped),
        dotnet_result("T.Fail_A", TestOutcome::Failed),
        dotnet_result("T.Pass_A", TestOutcome::Passed),
    ])));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    let names: Vec<&str> = detail["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["test_key"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["T.Fail_A", "T.Fail_B", "T.Skip", "T.Pass_A", "T.Pass_B"]);

    // Cursor paging with limit 2 walks the full ordered list without gaps or duplicates.
    let page1 = ok(env.engine.call(
        "tests.results",
        json!({ "run_id": run_id, "limit": 2 }),
    ));
    let p1: Vec<String> = page1["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["test_key"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(p1, vec!["T.Fail_A", "T.Fail_B"]);
    let cursor1 = page1["next_cursor"].as_str().expect("next cursor after page 1").to_string();
    let page2 = ok(env.engine.call(
        "tests.results",
        json!({ "run_id": run_id, "limit": 2, "cursor": cursor1 }),
    ));
    let p2: Vec<String> = page2["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["test_key"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(p2, vec!["T.Skip", "T.Pass_A"]);
    let cursor2 = page2["next_cursor"].as_str().expect("next cursor after page 2").to_string();
    let page3 = ok(env.engine.call(
        "tests.results",
        json!({ "run_id": run_id, "limit": 2, "cursor": cursor2 }),
    ));
    let p3: Vec<String> = page3["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["test_key"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(p3, vec!["T.Pass_B"]);
    assert_eq!(page3["next_cursor"], Value::Null, "last page has no cursor");
    let mut walked = p1;
    walked.extend(p2);
    walked.extend(p3);
    assert_eq!(walked, names);

    // Outcome filters (with paging on the filtered set).
    let failed_only = ok(env.engine.call(
        "tests.results",
        json!({ "run_id": run_id, "filter": { "outcome": ["failed"] }, "limit": 50 }),
    ));
    let failed_items = failed_only["items"].as_array().unwrap();
    assert_eq!(failed_items.len(), 2);
    assert!(failed_items.iter().all(|r| r["status"] == "failed"));
    assert_eq!(failed_only["next_cursor"], Value::Null);
    let skipped_only = ok(env.engine.call(
        "tests.results",
        json!({ "run_id": run_id, "filter": { "outcome": ["skipped"] } }),
    ));
    assert_eq!(skipped_only["items"].as_array().unwrap().len(), 1);
    assert_eq!(skipped_only["items"][0]["test_key"], "T.Skip");
    let passed_page1 = ok(env.engine.call(
        "tests.results",
        json!({ "run_id": run_id, "filter": { "outcome": ["passed"] }, "limit": 1 }),
    ));
    assert_eq!(passed_page1["items"][0]["test_key"], "T.Pass_A");
    let pc = passed_page1["next_cursor"].as_str().expect("filtered paging cursor").to_string();
    let passed_page2 = ok(env.engine.call(
        "tests.results",
        json!({ "run_id": run_id, "filter": { "outcome": ["passed"] }, "limit": 1, "cursor": pc }),
    ));
    assert_eq!(passed_page2["items"][0]["test_key"], "T.Pass_B");
    assert_eq!(passed_page2["next_cursor"], Value::Null);

    // Invalid filter outcome and malformed cursor are typed INVALID_PARAMS.
    let e = err(env.engine.call(
        "tests.results",
        json!({ "run_id": run_id, "filter": { "outcome": ["bogus"] } }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let e = err(env.engine.call(
        "tests.results",
        json!({ "run_id": run_id, "cursor": "not-a-real-cursor" }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.unwrap()["field"], "cursor");

    // Limits are clamped to 1..=200 (documented behaviour), never unbounded.
    let zero_limit = ok(env.engine.call("tests.results", json!({ "run_id": run_id, "limit": 0 })));
    assert_eq!(zero_limit["items"].as_array().unwrap().len(), 1);
    assert_eq!(zero_limit["items"][0]["test_key"], "T.Fail_A");
    let big_limit = ok(env.engine.call("tests.results", json!({ "run_id": run_id, "limit": 5000 })));
    assert_eq!(big_limit["items"].as_array().unwrap().len(), 5);

    // Unknown run ids are typed; empty ids are INVALID_PARAMS.
    for method in ["tests.get", "tests.results", "tests.cancel"] {
        let e = err(env.engine.call(method, json!({ "run_id": "no-such-run" })));
        assert_eq!(e.code, ErrorCode::TestRunNotFound, "{method}");
        assert_eq!(e.details.unwrap()["run_id"], "no-such-run", "{method}");
        let e = err(env.engine.call(method, json!({ "run_id": "   " })));
        assert_eq!(e.code, ErrorCode::InvalidParams, "{method}");
        assert_eq!(e.details.unwrap()["field"], "run_id", "{method}");
    }

    // History: ordering, framework filter, clamped limit, filter pass-through to the runner.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![dotnet_result(
        "T.Only_Pass",
        TestOutcome::Passed,
    )])));
    let second = ok(env.engine.call(
        "tests.run",
        json!({ "framework": "dotnet", "filter": "Only_Pass" }),
    ));
    let run2 = second["run"]["id"].as_str().unwrap().to_string();
    let detail2 = wait_run(&env.engine, &run2);
    assert_eq!(detail2["run"]["status"], "completed");
    assert_eq!(detail2["run"]["filter"], "Only_Pass");
    let requests = env.dotnet.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].filter.as_deref(), Some("Only_Pass"));
    assert_eq!(requests[0].filter, None);

    let history = ok(env.engine.call("tests.history", json!({ "framework": "dotnet", "limit": 20 })));
    let items = history["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], run2.as_str(), "newest run first");
    assert_eq!(items[1]["id"], run_id.as_str());
    let only_dotnet = ok(env.engine.call("tests.history", json!({ "framework": "dotnet", "limit": 1 })));
    assert_eq!(only_dotnet["items"].as_array().unwrap().len(), 1);
    assert_eq!(only_dotnet["items"][0]["id"], run2.as_str());
    let no_angular = ok(env.engine.call("tests.history", json!({ "framework": "angular" })));
    assert_eq!(no_angular["items"], json!([]));
    let zero_history = ok(env.engine.call("tests.history", json!({ "limit": 0 })));
    assert_eq!(zero_history["items"].as_array().unwrap().len(), 1, "history limit is clamped to 1");

    // AI-free: no AI call, no AI/active transport request, no secret.
    assert_eq!(count_rows(&env, "ai_calls"), 0);
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(env.active_transport.count(), 0);
    assert_eq!(fw, TestFramework::Dotnet);
}

#[test]
fn blocked_run_refuses_second_cancel_keeps_partial_results_and_stop_all() {
    let env = TestEnv::new("qa-r7-concurrency", None);
    write_ws_file(&env, "tests/Order.Tests/Order.Tests.csproj", CSPROJ);
    write_ws_file(&env, "angular.json", ANGULAR_JSON);
    write_ws_file(&env, "package.json", ANGULAR_PACKAGE_JSON);
    setup(&env);
    let snapshot_before = workspace_snapshot(&env.workspace);
    env.sink.clear();

    // First .NET run blocks until cancelled, carrying two already finished tests.
    let mut failed = dotnet_result("T.Slow_Fail", TestOutcome::Failed);
    failed.failure_message = Some("Assert.Equal() Failure".into());
    failed.location_file = Some("tests/Order.Tests/SlowTests.cs".into());
    failed.location_line = Some(7);
    let partial = vec![failed, dotnet_result("T.Slow_Pass", TestOutcome::Passed)];
    env.dotnet.push(FakeDotnetReply::BlockUntilCancelled(partial.clone()));

    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let run1 = started["run"]["id"].as_str().unwrap().to_string();
    assert_ne!(started["run"]["status"], "completed", "blocked runner must still be running");

    // While a run is active, another run of either framework is refused and no row is added.
    for framework in ["dotnet", "angular"] {
        let e = err(env.engine.call("tests.run", json!({ "framework": framework })));
        assert_eq!(e.code, ErrorCode::TestRunAlreadyRunning, "{framework}");
        assert_eq!(e.details.unwrap()["active_run_id"], run1.as_str(), "{framework}");
    }
    assert_eq!(count_rows(&env, "test_runs"), 1, "refused runs never create a row");
    assert!(env.sidecar.requests().is_empty(), "refused angular run never reaches the sidecar");

    // Cancel: running -> cancelled immediately; the partial completed results are kept.
    let cancelled = ok(env.engine.call("tests.cancel", json!({ "run_id": run1 })));
    assert_eq!(cancelled["run_id"], run1.as_str());
    assert_eq!(cancelled["cancelled"], true);
    assert_eq!(cancelled["status"], "cancelled");
    let detail = wait_run(&env.engine, &run1);
    assert_eq!(detail["run"]["status"], "cancelled");
    assert_eq!(detail["run"]["error_code"], Value::Null);
    assert!(detail["run"]["duration_ms"].is_u64(), "cancelled run is finalised with a duration");
    assert_eq!(detail["run"]["totals_passed"], 1);
    assert_eq!(detail["run"]["totals_failed"], 1);
    assert_eq!(detail["run"]["totals_skipped"], 0);
    assert_eq!(detail["run"]["totals_total"], 2);
    let results = detail["results"].as_array().unwrap();
    assert_eq!(results.len(), 2, "partial results from the cancelled run are preserved");
    assert_eq!(results[0]["test_key"], "T.Slow_Fail");
    assert_eq!(results[0]["status"], "failed");
    assert_eq!(results[0]["location_file"], "tests/Order.Tests/SlowTests.cs");
    assert_eq!(results[0]["location_line"], 7);
    assert_eq!(results[1]["test_key"], "T.Slow_Pass");
    assert_eq!(results[1]["status"], "passed");

    // Exactly one cancelled update event (cancel emits it; the background task never repeats it).
    let updated: Vec<String> = env
        .sink
        .payloads("evt.tests.updated")
        .iter()
        .map(|p| p["status"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(updated.iter().filter(|s| *s == "cancelled").count(), 1, "updates: {updated:?}");
    assert_eq!(updated.first().map(String::as_str), Some("running"));

    // Cancelling again is idempotent and does not alter the finished run.
    let again = ok(env.engine.call("tests.cancel", json!({ "run_id": run1 })));
    assert_eq!(again["cancelled"], false);
    assert_eq!(again["status"], "cancelled");
    assert_eq!(count_rows(&env, "test_results"), 2);

    // runtime.stopAll cancels a live run and reports it once.
    env.dotnet.push(FakeDotnetReply::BlockUntilCancelled(Vec::new()));
    let started2 = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let run2 = started2["run"]["id"].as_str().unwrap().to_string();
    let stopped = ok(env.engine.call("runtime.stopAll", json!({})));
    assert_eq!(stopped["cancelled_test_run_ids"], json!([run2]));
    let detail2 = wait_run(&env.engine, &run2);
    assert_eq!(detail2["run"]["status"], "cancelled");
    let stopped_again = ok(env.engine.call("runtime.stopAll", json!({})));
    assert_eq!(stopped_again["cancelled_test_run_ids"], json!([]));

    // Angular detail pass-through: remaining_steps / screenshot_path / output_excerpt are preserved.
    let mut angular_failed = angular_result(
        "src/app/orders.spec.ts > OrdersComponent shows an error",
        "shows an error",
        TestOutcome::Failed,
    );
    angular_failed.failure_message = Some("AssertionError: expected 'Hata' to be 'Hata!'".into());
    angular_failed.location_file = Some("src/app/orders.spec.ts".into());
    angular_failed.location_line = Some(42);
    angular_failed.stack_trace = Some("AssertionError\n    at src/app/orders.spec.ts:42:17".into());
    angular_failed.remaining_steps = Some(vec!["Adım 4/7 kaldı: Sipariş listesi yüklenir".into()]);
    angular_failed.screenshot_path = Some("runs/qa/shots/siparis-listesi.png".into());
    angular_failed.output_excerpt = Some("Error: expected 'Hata' to be 'Hata!'".into());
    let angular_skipped = angular_result(
        "src/app/orders.spec.ts > OrdersComponent todo case",
        "todo case",
        TestOutcome::Skipped,
    );
    env.sidecar.push(FakeSidecarReply::Outcome(completed_sidecar(vec![
        angular_failed,
        angular_skipped,
    ])));
    let started3 = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let run3 = started3["run"]["id"].as_str().unwrap().to_string();
    let detail3 = wait_run(&env.engine, &run3);
    assert_eq!(detail3["run"]["status"], "completed");
    let angular_results = detail3["results"].as_array().unwrap();
    assert_eq!(angular_results.len(), 2);
    let passed_through = &angular_results[0];
    assert_eq!(passed_through["status"], "failed");
    assert_eq!(passed_through["remaining_steps"], json!(["Adım 4/7 kaldı: Sipariş listesi yüklenir"]));
    assert_eq!(passed_through["screenshot_path"], "runs/qa/shots/siparis-listesi.png");
    assert_eq!(passed_through["output_excerpt"], "Error: expected 'Hata' to be 'Hata!'");
    assert_eq!(passed_through["location_file"], "src/app/orders.spec.ts");
    assert_eq!(passed_through["location_line"], 42);
    assert_eq!(angular_results[1]["status"], "skipped");
    assert_eq!(detail3["run"]["totals_skipped"], 1);
    let sidecar_requests = env.sidecar.requests();
    assert_eq!(sidecar_requests.len(), 1);
    assert_eq!(sidecar_requests[0].project, "siparis-app");
    assert!(sidecar_requests[0].run_dir.ends_with(Path::new("runs").join(&run3)));

    // Sidecar runtime errors map to typed run status/error_code values.
    for (kind, expected_status, expected_code) in [
        (TestkitErrorKind::NodeNotFound, "runner_missing", "NODE_NOT_FOUND"),
        (TestkitErrorKind::RunnerMissing, "runner_missing", "RUNNER_MISSING"),
        (TestkitErrorKind::SidecarError, "failed", "RUNNER_ERROR"),
        (TestkitErrorKind::KarmaUnsupported, "unsupported", "KARMA_UNSUPPORTED"),
    ] {
        env.sidecar.push(FakeSidecarReply::Error(TestkitError::new(kind, "qa sidecar error")));
        let s = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
        let rid = s["run"]["id"].as_str().unwrap().to_string();
        let d = wait_run(&env.engine, &rid);
        assert_eq!(d["run"]["status"], expected_status, "{expected_code}");
        assert_eq!(d["run"]["error_code"], expected_code, "{expected_code}");
        assert_eq!(d["results"], json!([]), "{expected_code}");
        assert_eq!(d["run"]["totals_total"], 0, "{expected_code}");
    }
    // The real sidecar reports a missing Angular CLI as a JSON-RPC error which
    // becomes a `runner_missing` outcome with NPM_DEPS_MISSING.
    env.sidecar.push(FakeSidecarReply::Outcome(RunUnitOutcome {
        status: SidecarStatus::RunnerMissing,
        build_ok: false,
        totals: RunTotals::default(),
        results: Vec::new(),
        error_code: Some("NPM_DEPS_MISSING".into()),
        error_message: Some("The Angular CLI was not found under node_modules/@angular/cli.".into()),
    }));
    let s = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let rid = s["run"]["id"].as_str().unwrap().to_string();
    let d = wait_run(&env.engine, &rid);
    assert_eq!(d["run"]["status"], "runner_missing");
    assert_eq!(d["run"]["error_code"], "NPM_DEPS_MISSING");
    assert_eq!(d["results"], json!([]));

    assert_eq!(count_rows(&env, "ai_calls"), 0);
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(env.active_transport.count(), 0);
    assert_eq!(
        workspace_snapshot(&env.workspace),
        snapshot_before,
        "no test run may modify, add or delete workspace files"
    );
}

#[test]
fn duplicate_test_keys_are_disambiguated_and_run_statuses_stay_honest() {
    let env = TestEnv::new("qa-r7-duplicates", None);
    write_ws_file(&env, "tests/Order.Tests/Order.Tests.csproj", CSPROJ);
    setup(&env);
    let snapshot_before = workspace_snapshot(&env.workspace);

    // Two results sharing a test_key plus one other result: no UNIQUE failure, no lost result.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![
        dotnet_result("T.Dup", TestOutcome::Failed),
        dotnet_result("T.Dup", TestOutcome::Passed),
        dotnet_result("T.Other", TestOutcome::Passed),
    ])));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed", "duplicate keys must not fail the run");
    assert_eq!(detail["run"]["error_code"], Value::Null);
    assert_eq!(detail["run"]["totals_passed"], 2);
    assert_eq!(detail["run"]["totals_failed"], 1);
    assert_eq!(detail["run"]["totals_total"], 3);
    let keys: Vec<&str> = detail["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["test_key"].as_str().unwrap())
        .collect();
    assert_eq!(keys.len(), 3);
    assert!(keys.contains(&"T.Dup"), "original key kept: {keys:?}");
    assert!(keys.contains(&"T.Dup [2]"), "second duplicate disambiguated: {keys:?}");
    assert!(keys.contains(&"T.Other"));
    assert_eq!(count_rows(&env, "test_results"), 3);

    // A build failure result is persisted honestly with no results and the build error message.
    env.dotnet.push(FakeDotnetReply::Result(DotnetRunResult {
        status: DotnetRunStatus::BuildFailed,
        results: Vec::new(),
        totals: RunTotals::default(),
        duration_ms: 40,
        error_code: Some("BUILD_FAILED".into()),
        error_message: Some("error CS1002: ; expected [C:\\ws\\tests\\Order.Tests\\Order.Tests.csproj]".into()),
    }));
    let built = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let build_run = built["run"]["id"].as_str().unwrap().to_string();
    let build_detail = wait_run(&env.engine, &build_run);
    assert_eq!(build_detail["run"]["status"], "build_failed");
    assert_eq!(build_detail["run"]["error_code"], "BUILD_FAILED");
    assert!(build_detail["run"]["error_message"].as_str().unwrap().contains("error CS1002"));
    assert_eq!(build_detail["results"], json!([]));
    assert_eq!(build_detail["run"]["totals_total"], 0);

    // An all-skipped run reports zero passed tests.
    let skipped_only = vec![
        dotnet_result("T.Skip_1", TestOutcome::Skipped),
        dotnet_result("T.Skip_2", TestOutcome::Skipped),
    ];
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(skipped_only)));
    let all_skipped = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let skip_run = all_skipped["run"]["id"].as_str().unwrap().to_string();
    let skip_detail = wait_run(&env.engine, &skip_run);
    assert_eq!(skip_detail["run"]["status"], "completed");
    assert_eq!(skip_detail["run"]["totals_passed"], 0, "skipped tests are never counted as passed");
    assert_eq!(skip_detail["run"]["totals_skipped"], 2);
    assert_eq!(skip_detail["run"]["totals_total"], 2);

    assert_eq!(count_rows(&env, "ai_calls"), 0);
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(env.active_transport.count(), 0);
    assert_eq!(
        workspace_snapshot(&env.workspace),
        snapshot_before,
        "no run (including build failures) may modify workspace files"
    );
}
