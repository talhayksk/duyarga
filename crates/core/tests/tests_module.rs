//! Core integration tests for #13/#15: running existing .NET/Angular tests
//! without AI. All process execution goes through the injected fakes
//! (`FakeDotnetRunner`, `FakeSidecar`): no real `dotnet`, `node` or `ng`
//! process, AI provider or network call is made in this file.

mod support;

use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_store::repos::tests as tests_repo;
use duyarga_store::rows::{NewTestResultRow, NewTestRunRow};
use duyarga_testkit::dotnet::{DotnetRunResult, DotnetRunStatus};
use duyarga_testkit::error::{TestkitError, TestkitErrorKind};
use duyarga_testkit::model::{RunTotals, TestResultData};
use duyarga_testkit::sidecar::{RunUnitOutcome, SidecarStatus};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use support::{
    completed_dotnet, completed_sidecar, err, grant_privacy, ok, test_result, FakeDotnetReply,
    FakeSidecarReply, TestEnv,
};

const ORDER_TESTS_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="17.11.0" />
    <PackageReference Include="xunit" Version="2.9.0" />
  </ItemGroup>
</Project>"#;

const VITEST_ANGULAR_JSON: &str = r#"{ "projects": { "siparis-app": { "root": "", "targets": { "test": { "builder": "@angular/build:unit-test" } } } } }"#;

fn write_workspace_file(env: &TestEnv, rel: &str, content: &str) {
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

fn add_dotnet_test_project(env: &TestEnv, rel: &str) {
    write_workspace_file(env, rel, ORDER_TESTS_CSPROJ);
}

fn add_angular_workspace(env: &TestEnv, angular_json: &str) {
    write_workspace_file(env, "angular.json", angular_json);
    write_workspace_file(env, "package.json", r#"{ "name": "siparis-app", "dependencies": { "@angular/core": "^22.1.0" } }"#);
}

fn wait_run(engine: &duyarga_core::Engine, run_id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let detail = ok(engine.call("tests.get", json!({ "run_id": run_id })));
        let status = detail["run"]["status"].as_str().unwrap_or("");
        // A cancelled run is finalised by the background task after tests.cancel
        // returns: wait until duration_ms is filled in by that finalisation.
        let settled = status != "running" && (status != "cancelled" || detail["run"]["duration_ms"].is_u64());
        if settled {
            return detail;
        }
        assert!(Instant::now() < deadline, "test run {run_id} never finished: {detail}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn result_counts(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let conn = db.conn();
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

fn dotnet_results_sample() -> Vec<TestResultData> {
    let framework = TestFramework::Dotnet;
    let mut failed = test_result(framework, "Siparis.Tests.OrderTests.Import_Throws", TestOutcome::Failed);
    failed.name = "Siparis.Tests.OrderTests.Import_Throws".into();
    failed.duration_ms = Some(12);
    failed.failure_message = Some("Assert.Equal() Failure: expected 13.0.1 but got 12.0.3".into());
    failed.location_file = Some("tests/Siparis.Tests/OrderTests.cs".into());
    failed.location_line = Some(42);
    failed.stack_trace = Some("at Siparis.Tests.OrderTests.Import_Throws() in tests/Siparis.Tests/OrderTests.cs:line 42".into());
    let mut passed = test_result(framework, "Siparis.Tests.OrderTests.Creates", TestOutcome::Passed);
    passed.duration_ms = Some(5);
    let skipped = test_result(framework, "Siparis.Tests.OrderTests.Pending", TestOutcome::Skipped);
    vec![failed, skipped, passed]
}

// ---------------------------------------------------------------------------
// discovery + unsupported projects
// ---------------------------------------------------------------------------

#[test]
fn tests_discover_is_file_based_and_lists_supported_set_and_projects() {
    let env = TestEnv::new("tests-discover", None);
    add_dotnet_test_project(&env, "tests/Order.Tests/Order.Tests.csproj");
    write_workspace_file(
        &env,
        "src/Api/Api.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk.Web"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#,
    );
    add_angular_workspace(&env, VITEST_ANGULAR_JSON);
    setup_workspace(&env);

    let discovery = ok(env.engine.call("tests.discover", json!({})));
    assert_eq!(discovery["supported_frameworks"], json!(["dotnet", "angular"]));
    assert_eq!(discovery["workspace_kind"], "dotnet_angular");
    let projects = discovery["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 3, "dotnet + angular + angular_e2e entry: {projects:?}");
    let dotnet = projects.iter().find(|p| p["framework"] == "dotnet").unwrap();
    assert_eq!(dotnet["name"], "Order.Tests");
    assert_eq!(dotnet["path"], "tests/Order.Tests/Order.Tests.csproj");
    assert_eq!(dotnet["runner"], "xunit");
    assert_eq!(dotnet["supported"], true);
    assert!(dotnet.get("reason").is_none());
    let angular = projects.iter().find(|p| p["framework"] == "angular").unwrap();
    assert_eq!(angular["name"], "siparis-app");
    assert_eq!(angular["path"], "angular.json");
    assert_eq!(angular["runner"], "vitest");
    assert_eq!(angular["supported"], true);
    // #17: the e2e entry reports the Playwright runner and the sidecar's
    // file-based discovery reason (the fake sidecar defaults to NO_PLAYWRIGHT).
    let e2e = projects.iter().find(|p| p["framework"] == "angular_e2e").unwrap();
    assert_eq!(e2e["name"], "e2e");
    assert_eq!(e2e["path"], "playwright.config.ts");
    assert_eq!(e2e["runner"], "playwright");
    assert_eq!(e2e["supported"], false);
    assert_eq!(e2e["reason"], "NO_PLAYWRIGHT");
    assert!(env.sidecar.e2e_discovery_calls() >= 1);

    // Scripted supported discovery reports the config path.
    env.sidecar.set_e2e_discovery(duyarga_testkit::sidecar::E2eDiscovery {
        supported: true,
        config_path: Some("playwright.config.ts".into()),
        reason: None,
    });
    let supported = ok(env.engine.call("tests.discover", json!({ "framework": "angular_e2e" })));
    let supported_projects = supported["projects"].as_array().unwrap();
    assert_eq!(supported_projects.len(), 1);
    assert_eq!(supported_projects[0]["framework"], "angular_e2e");
    assert_eq!(supported_projects[0]["supported"], true);
    assert_eq!(supported_projects[0]["path"], "playwright.config.ts");
    assert_eq!(supported_projects[0]["runner"], "playwright");
    env.sidecar.set_e2e_discovery(duyarga_testkit::sidecar::E2eDiscovery {
        supported: false,
        config_path: None,
        reason: Some("NO_PLAYWRIGHT".into()),
    });

    // Filter by framework returns only that framework's projects.
    let only_angular = ok(env.engine.call("tests.discover", json!({ "framework": "angular" })));
    assert_eq!(only_angular["projects"].as_array().unwrap().len(), 1);
    assert_eq!(only_angular["projects"][0]["framework"], "angular");
    assert_eq!(only_angular["supported_frameworks"], json!(["dotnet", "angular"]));

    // Discovery never spawns a runner.
    assert!(env.dotnet.requests().is_empty());
    assert!(env.sidecar.requests().is_empty());
    assert_eq!(result_counts(&env, "test_runs"), 0);
}

#[test]
fn tests_discover_reports_karma_and_unconfigured_angular_projects_as_unsupported() {
    let env = TestEnv::new("tests-discover-karma", None);
    setup_workspace(&env);
    write_workspace_file(
        &env,
        "angular.json",
        r#"{ "projects": {
            "app": { "root": "", "targets": { "test": { "builder": "@angular-devkit/build-angular:karma" } } },
            "lib": { "root": "projects/lib", "targets": { "build": { "builder": "@angular/build:application" } } }
        } }"#,
    );
    let discovery = ok(env.engine.call("tests.discover", json!({ "framework": "angular" })));
    let projects = discovery["projects"].as_array().unwrap();
    let app = projects.iter().find(|p| p["name"] == "app").unwrap();
    assert_eq!(app["runner"], "karma");
    assert_eq!(app["supported"], false);
    assert_eq!(app["reason"], "KARMA_UNSUPPORTED");
    let lib = projects.iter().find(|p| p["name"] == "lib").unwrap();
    assert_eq!(lib["supported"], false);
    assert_eq!(lib["reason"], "NO_TEST_TARGET");
    assert!(lib.get("runner").is_none());

    // An unsupported workspace (no dotnet, no angular) still lists the supported set.
    let empty = TestEnv::new("tests-discover-empty", None);
    write_workspace_file(&empty, "scripts/etl.py", "print('hi')\n");
    setup_workspace(&empty);
    let discovery = ok(empty.engine.call("tests.discover", json!({})));
    assert_eq!(discovery["supported_frameworks"], json!(["dotnet", "angular"]));
    assert_eq!(discovery["projects"], json!([]));
}

#[test]
fn tests_run_refuses_unsupported_projects_with_a_typed_error_naming_the_supported_set() {
    let env = TestEnv::new("tests-unsupported", None);
    setup_workspace(&env);
    add_angular_workspace(&env, VITEST_ANGULAR_JSON);

    // .NET requested in an Angular-only workspace.
    let error = err(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestFrameworkUnsupported);
    let details = error.details.as_ref().unwrap();
    assert_eq!(details["supported_frameworks"], json!(["dotnet", "angular"]));
    assert_eq!(details["supported_label"], ".NET/C# + Angular/TypeScript");
    assert_eq!(details["framework"], "dotnet");
    assert_eq!(details["reason"], "not_detected");
    assert!(error.message.contains(".NET/C#"));

    // .NET workspace with a non-test project only.
    let env2 = TestEnv::new("tests-unsupported-dotnet", None);
    setup_workspace(&env2);
    write_workspace_file(
        &env2,
        "src/Api/Api.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk.Web"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#,
    );
    let error = err(env2.engine.call("tests.run", json!({ "framework": "dotnet" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestFrameworkUnsupported);
    let details = error.details.as_ref().unwrap();
    assert_eq!(details["reason"], "no_test_projects");
    assert_eq!(details["supported_frameworks"], json!(["dotnet", "angular"]));

    // Angular requested in a .NET-only workspace.
    let error = err(env2.engine.call("tests.run", json!({ "framework": "angular" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestFrameworkUnsupported);
    assert_eq!(error.details.as_ref().unwrap()["reason"], "not_angular");
    assert_eq!(error.details.as_ref().unwrap()["supported_frameworks"], json!(["dotnet", "angular"]));

    // Karma Angular project -> KARMA_UNSUPPORTED, no run row created.
    let env3 = TestEnv::new("tests-unsupported-karma", None);
    setup_workspace(&env3);
    add_angular_workspace(
        &env3,
        r#"{ "projects": { "app": { "root": "", "targets": { "test": { "builder": "@angular-devkit/build-angular:karma" } } } } }"#,
    );
    let error = err(env3.engine.call("tests.run", json!({ "framework": "angular" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::KarmaUnsupported);
    assert_eq!(error.details.as_ref().unwrap()["reason"], "KARMA_UNSUPPORTED");
    assert_eq!(error.details.as_ref().unwrap()["supported_frameworks"], json!(["dotnet", "angular"]));
    assert_eq!(result_counts(&env3, "test_runs"), 0);
    assert!(env3.sidecar.requests().is_empty(), "no run is started for an unsupported project");

    // Other builder -> UNSUPPORTED_RUNNER.
    let env4 = TestEnv::new("tests-unsupported-builder", None);
    setup_workspace(&env4);
    add_angular_workspace(
        &env4,
        r#"{ "projects": { "app": { "root": "", "targets": { "test": { "builder": "@angular-devkit/build-angular:jest" } } } } }"#,
    );
    let error = err(env4.engine.call("tests.run", json!({ "framework": "angular" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::UnsupportedRunner);
    assert_eq!(error.details.as_ref().unwrap()["reason"], "UNSUPPORTED_RUNNER");

    // A workspace with no projects at all: still the typed error with the supported set.
    let empty = TestEnv::new("tests-unsupported-empty", None);
    setup_workspace(&empty);
    let error = err(empty.engine.call("tests.run", json!({ "framework": "dotnet" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestFrameworkUnsupported);
    assert_eq!(error.details.as_ref().unwrap()["supported_frameworks"], json!(["dotnet", "angular"]));
}

// ---------------------------------------------------------------------------
// .NET run end-to-end (fake runner)
// ---------------------------------------------------------------------------

#[test]
fn dotnet_run_persists_results_totals_events_and_feeds_get_results_history() {
    let env = TestEnv::new("tests-dotnet-e2e", None);
    setup_workspace(&env);
    add_dotnet_test_project(&env, "tests/Order.Tests/Order.Tests.csproj");
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(dotnet_results_sample())));
    env.sink.clear();

    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet", "filter": "OrderTests" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let session_id = started["run"]["session_id"].as_str().unwrap().to_string();
    assert!(started["run"]["id"].as_str().unwrap().len() > 10);
    assert!(started["results"].as_array().unwrap().is_empty(), "run response carries no results yet");

    let detail = wait_run(&env.engine, &run_id);
    let run = &detail["run"];
    assert_eq!(run["id"], run_id.as_str());
    assert_eq!(run["session_id"], session_id.as_str());
    assert_eq!(run["framework"], "dotnet");
    assert_eq!(run["status"], "completed");
    assert_eq!(run["target"], "tests/Order.Tests/Order.Tests.csproj");
    assert_eq!(run["filter"], "OrderTests");
    // 2 passed? no: sample has 1 passed, 1 failed, 1 skipped.
    assert_eq!(run["totals_passed"], 1);
    assert_eq!(run["totals_failed"], 1);
    assert_eq!(run["totals_skipped"], 1, "skipped is counted separately, never as passed");
    assert_eq!(run["totals_total"], 3);
    assert!(run["started_at"].is_string());
    assert!(run["finished_at"].is_string());
    assert!(run["duration_ms"].is_u64());
    assert!(run.get("error_code").is_none());

    // Result ordering: failed -> skipped -> passed, then name.
    let results = detail["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    let statuses: Vec<&str> = results.iter().map(|r| r["status"].as_str().unwrap()).collect();
    assert_eq!(statuses, vec!["failed", "skipped", "passed"]);
    for result in results {
        assert_eq!(result["run_id"], run_id.as_str());
        assert_eq!(result["framework"], "dotnet");
        assert!(result["id"].as_str().unwrap().len() > 10);
    }
    // Failed test: name + message + location (file/line) without any AI key.
    let failed = &results[0];
    assert_eq!(failed["test_key"], "Siparis.Tests.OrderTests.Import_Throws");
    assert_eq!(failed["name"], "Siparis.Tests.OrderTests.Import_Throws");
    assert_eq!(failed["failure_message"], "Assert.Equal() Failure: expected 13.0.1 but got 12.0.3");
    assert_eq!(failed["location_file"], "tests/Siparis.Tests/OrderTests.cs");
    assert_eq!(failed["location_line"], 42);
    assert!(failed["stack_trace"].as_str().unwrap().contains("OrderTests.cs:line 42"));
    assert_eq!(failed["duration_ms"], 12);
    // Skipped test is its own status and carries no failure message.
    let skipped = &results[1];
    assert_eq!(skipped["status"], "skipped");
    assert!(skipped.get("failure_message").is_none());
    assert_eq!(results[2]["status"], "passed");

    // Events: running -> progress (final counts) -> completed.
    let events = env.sink.events();
    let names: Vec<&str> = events.iter().map(|e| e.name()).collect();
    assert_eq!(names.first(), Some(&"evt.tests.updated"));
    assert_eq!(events[0].payload(), json!({ "run_id": run_id, "status": "running" }));
    let progress: Vec<Value> = events
        .iter()
        .filter(|e| e.name() == "evt.tests.progress")
        .map(|e| e.payload())
        .collect();
    assert_eq!(progress.len(), 1);
    assert_eq!(
        progress[0],
        json!({ "run_id": run_id, "passed": 1, "failed": 1, "skipped": 1, "completed": 3, "total": 3 })
    );
    assert_eq!(
        events.last().unwrap().to_json(),
        json!({ "name": "evt.tests.updated", "payload": { "run_id": run_id, "status": "completed" } })
    );

    // The fake runner got the resolved target, the filter and a run dir under <data>/runs/<run_id>.
    let requests = env.dotnet.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].target, "tests/Order.Tests/Order.Tests.csproj");
    assert_eq!(requests[0].filter.as_deref(), Some("OrderTests"));
    assert_eq!(requests[0].run_id, run_id);
    assert!(requests[0].results_dir.ends_with(Path::new("runs").join(&run_id)));
    assert!(requests[0].results_dir.starts_with(&env.data_dir));

    // tests.get returns the same detail; tests.results pages and filters.
    assert_eq!(ok(env.engine.call("tests.get", json!({ "run_id": run_id }))), detail);
    let failed_only = ok(env.engine.call(
        "tests.results",
        json!({ "run_id": run_id, "filter": { "outcome": ["failed"] } }),
    ));
    assert_eq!(failed_only["items"].as_array().unwrap().len(), 1);
    assert_eq!(failed_only["items"][0]["status"], "failed");
    assert!(failed_only["next_cursor"].is_null());

    // Cursor pagination with limit 1 walks failed -> skipped -> passed.
    let mut collected: Vec<Value> = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let mut params = json!({ "run_id": run_id, "limit": 1 });
        if let Some(c) = &cursor {
            params["cursor"] = json!(c);
        }
        let page = ok(env.engine.call("tests.results", params));
        pages += 1;
        collected.extend(page["items"].as_array().unwrap().iter().cloned());
        match page["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
        assert!(pages < 10, "pagination must terminate");
    }
    assert_eq!(pages, 3);
    let keys: Vec<&str> = collected.iter().map(|r| r["test_key"].as_str().unwrap()).collect();
    assert_eq!(
        keys,
        vec![
            "Siparis.Tests.OrderTests.Import_Throws",
            "Siparis.Tests.OrderTests.Pending",
            "Siparis.Tests.OrderTests.Creates"
        ]
    );
    // Bad cursor and unknown run are typed errors.
    let bad_cursor = err(env.engine.call("tests.results", json!({ "run_id": run_id, "cursor": "!!!bad!!!" })));
    assert_eq!(bad_cursor.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(bad_cursor.details.as_ref().unwrap()["field"], "cursor");
    let missing = err(env.engine.call("tests.results", json!({ "run_id": "0193b7c4-0000-7000-8000-000000000000" })));
    assert_eq!(missing.code, duyarga_contract::ErrorCode::TestRunNotFound);
    let missing = err(env.engine.call("tests.get", json!({ "run_id": "0193b7c4-0000-7000-8000-000000000000" })));
    assert_eq!(missing.code, duyarga_contract::ErrorCode::TestRunNotFound);

    // History newest first; second run reuses the active session.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![])));
    let second = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let second_id = second["run"]["id"].as_str().unwrap().to_string();
    assert_eq!(second["run"]["session_id"], session_id.as_str(), "a second run reuses the open session");
    wait_run(&env.engine, &second_id);
    let history = ok(env.engine.call("tests.history", json!({})));
    let ids: Vec<&str> = history["items"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec![second_id.as_str(), run_id.as_str()]);
    let angular_history = ok(env.engine.call("tests.history", json!({ "framework": "angular" })));
    assert_eq!(angular_history["items"], json!([]));
    let limited = ok(env.engine.call("tests.history", json!({ "limit": 1 })));
    assert_eq!(limited["items"].as_array().unwrap().len(), 1);

    // No AI call or network path was touched.
    assert_eq!(result_counts(&env, "ai_calls"), 0);
    assert_eq!(env.transport.request_count(), 0);
}

#[test]
fn first_run_opens_a_test_session_and_dotnet_failures_map_to_run_status() {
    let env = TestEnv::new("tests-dotnet-failures", None);
    setup_workspace(&env);
    add_dotnet_test_project(&env, "tests/Order.Tests/Order.Tests.csproj");

    // First run opens "Test oturumu — YYYY-MM-DD".
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![])));
    let first = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let session_id = first["run"]["session_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, first["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "completed");
    let db = env.db();
    let title: String = db
        .conn()
        .query_row("SELECT title FROM sessions WHERE id = ?1", [&session_id], |r| r.get(0))
        .unwrap();
    assert!(title.starts_with("Test oturumu — "), "title was {title}");
    drop(db);

    // build_failed: build errors -> status build_failed with error_code BUILD_FAILED.
    env.dotnet.push(FakeDotnetReply::Result(DotnetRunResult {
        status: DotnetRunStatus::BuildFailed,
        results: vec![],
        totals: RunTotals::default(),
        duration_ms: 10,
        error_code: Some("BUILD_FAILED".into()),
        error_message: Some("tests/Order.Tests/Order.Tests.csproj(3): error CS1002: ; expected".into()),
    }));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "build_failed");
    assert_eq!(detail["run"]["error_code"], "BUILD_FAILED");
    assert!(detail["run"]["error_message"].as_str().unwrap().contains("CS1002"));
    assert_eq!(detail["results"], json!([]));

    // runner_missing / DOTNET_SDK_NOT_FOUND from the runner seam.
    env.dotnet.push(FakeDotnetReply::Error(TestkitError::new(
        TestkitErrorKind::DotnetSdkNotFound,
        "The dotnet executable was not found on PATH.",
    )));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "runner_missing");
    assert_eq!(detail["run"]["error_code"], "DOTNET_SDK_NOT_FOUND");

    // runner crash: crashed + error_code RUNNER_CRASHED, exit excerpt kept.
    env.dotnet.push(FakeDotnetReply::Result(DotnetRunResult {
        status: DotnetRunStatus::Crashed,
        results: vec![],
        totals: RunTotals::default(),
        duration_ms: 10,
        error_code: Some("RUNNER_CRASHED".into()),
        error_message: Some("The active test run was aborted. Reason: Test host process crashed".into()),
    }));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "crashed");
    assert_eq!(detail["run"]["error_code"], "RUNNER_CRASHED");
    assert!(detail["run"]["error_message"].as_str().unwrap().contains("Test host process crashed"));

    // timeout -> failed + TIMEOUT.
    env.dotnet.push(FakeDotnetReply::Result(DotnetRunResult {
        status: DotnetRunStatus::Failed,
        results: vec![],
        totals: RunTotals::default(),
        duration_ms: 600_000,
        error_code: Some("TIMEOUT".into()),
        error_message: Some("The .NET test run exceeded its 600000 ms time limit.".into()),
    }));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "failed");
    assert_eq!(detail["run"]["error_code"], "TIMEOUT");

    // A filtered run that returns no results is still completed with zero totals.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![])));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet", "filter": "NoSuchTest" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["run"]["totals_total"], 0);
}

// ---------------------------------------------------------------------------
// Angular run end-to-end (fake sidecar)
// ---------------------------------------------------------------------------

fn angular_results_sample() -> Vec<TestResultData> {
    let framework = TestFramework::Angular;
    let mut failed = test_result(framework, "src/app/orders.spec.ts > OrdersComponent shows an error", TestOutcome::Failed);
    failed.name = "shows an error".into();
    failed.duration_ms = Some(30);
    failed.failure_message = Some("AssertionError: expected 'Hata' to be 'Hata!'".into());
    failed.location_file = Some("src/app/orders.spec.ts".into());
    failed.location_line = Some(42);
    failed.stack_trace = Some("AssertionError: expected 'Hata' to be 'Hata!'\n    at src/app/orders.spec.ts:42:17".into());
    let mut passed = test_result(framework, "src/app/orders.spec.ts > OrdersComponent filters by status", TestOutcome::Passed);
    passed.name = "filters by status".into();
    passed.duration_ms = Some(12);
    let mut skipped = test_result(framework, "src/app/orders.spec.ts > OrdersComponent todo case", TestOutcome::Skipped);
    skipped.name = "todo case".into();
    skipped.duration_ms = None;
    vec![failed, skipped, passed]
}

#[test]
fn angular_run_streams_progress_events_persists_results_and_feeds_report() {
    let env = TestEnv::new("tests-angular-e2e", None);
    setup_workspace(&env);
    add_angular_workspace(&env, VITEST_ANGULAR_JSON);
    env.sidecar.push(FakeSidecarReply::ProgressThenOutcome {
        progress: vec![
            (0, 0, 0, 0, 0),
            (1, 0, 0, 1, 3),
            (1, 0, 0, 1, 3), // duplicate: deduplicated
            (1, 1, 1, 3, 3), // final
        ],
        outcome: completed_sidecar(angular_results_sample()),
    });
    env.sink.clear();

    let started = ok(env.engine.call(
        "tests.run",
        json!({ "framework": "angular", "target": "siparis-app", "filter": "OrdersComponent" }),
    ));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    let run = &detail["run"];
    assert_eq!(run["framework"], "angular");
    assert_eq!(run["status"], "completed");
    assert_eq!(run["target"], "siparis-app");
    assert_eq!(run["filter"], "OrdersComponent");
    assert_eq!((run["totals_passed"].as_u64(), run["totals_failed"].as_u64(), run["totals_skipped"].as_u64(), run["totals_total"].as_u64()), (Some(1), Some(1), Some(1), Some(3)));

    let results = detail["results"].as_array().unwrap();
    let failed = &results[0];
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["test_key"], "src/app/orders.spec.ts > OrdersComponent shows an error");
    assert_eq!(failed["name"], "shows an error");
    assert_eq!(failed["failure_message"], "AssertionError: expected 'Hata' to be 'Hata!'");
    assert_eq!(failed["location_file"], "src/app/orders.spec.ts");
    assert_eq!(failed["location_line"], 42);
    assert_eq!(failed["framework"], "angular");
    assert_eq!(results[1]["status"], "skipped");
    assert_eq!(results[2]["status"], "passed");

    // Progress events: deduplicated, initial + mid + final.
    let progress: Vec<Value> = env
        .sink
        .payloads("evt.tests.progress")
        .into_iter()
        .collect();
    assert_eq!(progress.len(), 3, "duplicate progress notification is not re-emitted");
    assert_eq!(progress[0], json!({ "run_id": run_id, "passed": 0, "failed": 0, "skipped": 0, "completed": 0, "total": 0 }));
    assert_eq!(progress[1], json!({ "run_id": run_id, "passed": 1, "failed": 0, "skipped": 0, "completed": 1, "total": 3 }));
    assert_eq!(progress[2], json!({ "run_id": run_id, "passed": 1, "failed": 1, "skipped": 1, "completed": 3, "total": 3 }));
    // Updated events: running -> completed; the final progress precedes the last updated.
    let names = env.sink.names();
    assert_eq!(names.first().map(String::as_str), Some("evt.tests.updated"));
    assert_eq!(names.last().map(String::as_str), Some("evt.tests.updated"));
    assert_eq!(env.sink.payloads("evt.tests.updated").last().unwrap()["status"], "completed");

    // Sidecar request carried project/filter/run_dir; no AI call was made.
    let requests = env.sidecar.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].project, "siparis-app");
    assert_eq!(requests[0].filter.as_deref(), Some("OrdersComponent"));
    assert!(requests[0].run_dir.ends_with(Path::new("runs").join(&run_id)));
    assert_eq!(result_counts(&env, "ai_calls"), 0);

    // The evidence report now contains the "Test sonuçları" section (HTML + Markdown).
    let session_id = run["session_id"].as_str().unwrap();
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "test_results")
        .expect("test_results section present");
    assert_eq!(section["title"], "Test sonuçları");
    assert!(preview["content"]["summary"]["included_sections"].as_array().unwrap().contains(&json!("test_results")));
    let tables = section["tables"].as_array().unwrap();
    let runs_table = tables.iter().find(|t| t["title"] == "Test çalıştırmaları").unwrap();
    let run_row = runs_table["rows"][0].as_array().unwrap();
    assert_eq!(run_row[1], "Angular/TypeScript");
    assert_eq!(run_row[3], "tamamlandı");
    let counts: Vec<&str> = run_row[4..8].iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(counts, vec!["1", "1", "1", "3"]);
    let failed_table = tables.iter().find(|t| t["title"] == "Başarısız testler").unwrap();
    assert_eq!(failed_table["rows"][0][1], "shows an error");
    assert!(failed_table["rows"][0][2].as_str().unwrap().contains("expected 'Hata' to be 'Hata!'"));
    assert_eq!(failed_table["rows"][0][3], "src/app/orders.spec.ts:42");
    assert!(section["items"].as_array().unwrap().iter().any(|i| i["title"] == "Atlanan testler"));

    let export_dir = env.root.join("exports");
    fs::create_dir_all(&export_dir).unwrap();
    let html_path = export_dir.join("rapor.html");
    let md_path = export_dir.join("rapor.md");
    ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": html_path.to_string_lossy() }),
    ));
    ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "markdown", "target_path": md_path.to_string_lossy() }),
    ));
    for (path, label) in [(&html_path, "html"), (&md_path, "markdown")] {
        let text = fs::read_to_string(path).unwrap();
        assert!(text.contains("Test sonuçları"), "{label}");
        assert!(text.contains("Test çalıştırmaları"), "{label}");
        assert!(text.contains("Başarısız testler"), "{label}");
        assert!(text.contains("src/app/orders.spec.ts:42"), "{label}");
        assert!(text.contains("Atlanan testler geçti sayılmaz."), "{label}");
    }
}

#[test]
fn progress_notifications_are_capped_and_build_failure_and_errors_map_to_run_status() {
    let env = TestEnv::new("tests-angular-statuses", None);
    setup_workspace(&env);
    add_angular_workspace(&env, VITEST_ANGULAR_JSON);

    // 30 distinct non-final progress counters -> capped at MAX (20); the final
    // counter (completed == total) is always delivered on top of the cap.
    let mut progress: Vec<(u32, u32, u32, u32, u32)> = (0..30).map(|i| (i, 0, 0, i, 100)).collect();
    progress.push((95, 3, 2, 100, 100));
    let mut capped_results: Vec<TestResultData> = Vec::new();
    for i in 0..95 {
        capped_results.push(test_result(TestFramework::Angular, &format!("p{i}"), TestOutcome::Passed));
    }
    for i in 0..3 {
        capped_results.push(test_result(TestFramework::Angular, &format!("f{i}"), TestOutcome::Failed));
    }
    for i in 0..2 {
        capped_results.push(test_result(TestFramework::Angular, &format!("s{i}"), TestOutcome::Skipped));
    }
    env.sidecar.push(FakeSidecarReply::ProgressThenOutcome {
        progress,
        outcome: completed_sidecar(capped_results),
    });
    env.sink.clear();
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["run"]["totals_passed"], 95);
    assert_eq!(detail["run"]["totals_failed"], 3);
    assert_eq!(detail["run"]["totals_skipped"], 2);
    let emitted = env.sink.payloads("evt.tests.progress");
    assert_eq!(emitted.len(), 21, "20 capped progress events + 1 final");
    assert_eq!(emitted.last().unwrap()["completed"], 100);
    assert_eq!(emitted.last().unwrap()["total"], 100);
    assert_eq!(emitted.last().unwrap()["passed"], 95);

    // Build failure (build_ok false) -> build_failed.
    env.sidecar.push(FakeSidecarReply::Outcome(RunUnitOutcome {
        status: SidecarStatus::BuildFailed,
        build_ok: false,
        totals: RunTotals::default(),
        results: vec![],
        error_code: Some("BUILD_FAILED".into()),
        error_message: Some("error TS2322: Type 'number' is not assignable to type 'string'.".into()),
    }));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "build_failed");
    assert_eq!(detail["run"]["error_code"], "BUILD_FAILED");
    assert!(detail["run"]["error_message"].as_str().unwrap().contains("TS2322"));

    // Sidecar error reasons: NPM_DEPS_MISSING -> runner_missing; TIMEOUT -> failed; BROWSER_CRASH -> crashed.
    env.sidecar.push(FakeSidecarReply::Outcome(RunUnitOutcome {
        status: SidecarStatus::RunnerMissing,
        build_ok: false,
        totals: RunTotals::default(),
        results: vec![],
        error_code: Some("NPM_DEPS_MISSING".into()),
        error_message: Some("The Angular CLI was not found under node_modules/@angular/cli.".into()),
    }));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "runner_missing");
    assert_eq!(detail["run"]["error_code"], "NPM_DEPS_MISSING");

    env.sidecar.push(FakeSidecarReply::Outcome(RunUnitOutcome {
        status: SidecarStatus::Failed,
        build_ok: true,
        totals: RunTotals::default(),
        results: vec![],
        error_code: Some("TIMEOUT".into()),
        error_message: Some("The Angular test run exceeded its 600000 ms time limit.".into()),
    }));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "failed");
    assert_eq!(detail["run"]["error_code"], "TIMEOUT");

    env.sidecar.push(FakeSidecarReply::Outcome(RunUnitOutcome {
        status: SidecarStatus::Crashed,
        build_ok: false,
        totals: RunTotals::default(),
        results: vec![],
        error_code: Some("BROWSER_CRASH".into()),
        error_message: Some("ng test was terminated (SIGSEGV).".into()),
    }));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "crashed");
    assert_eq!(detail["run"]["error_code"], "BROWSER_CRASH");

    // node missing / runner.js missing -> runner_missing with typed error codes.
    env.sidecar.push(FakeSidecarReply::Error(TestkitError::new(
        TestkitErrorKind::NodeNotFound,
        "The node executable was not found on PATH.",
    )));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "runner_missing");
    assert_eq!(detail["run"]["error_code"], "NODE_NOT_FOUND");

    env.sidecar.push(FakeSidecarReply::Error(TestkitError::new(
        TestkitErrorKind::RunnerMissing,
        "The test runner sidecar entry was not found.",
    )));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "runner_missing");
    assert_eq!(detail["run"]["error_code"], "RUNNER_MISSING");
}

#[test]
fn a_crashing_runner_keeps_completed_results_and_recovery_marks_running_runs_crashed() {
    let env = TestEnv::new("tests-crash-results", None);
    setup_workspace(&env);
    add_angular_workspace(&env, VITEST_ANGULAR_JSON);

    // The runner reports crashed but a test had already completed: the completed
    // result stays persisted and visible in tests.get / tests.results / report.
    let mut passed = test_result(
        TestFramework::Angular,
        "src/app/a.spec.ts > A > done before crash",
        TestOutcome::Passed,
    );
    passed.name = "done before crash".into();
    env.sidecar.push(FakeSidecarReply::Outcome(RunUnitOutcome {
        status: SidecarStatus::Crashed,
        build_ok: true,
        totals: RunTotals::from_results(std::slice::from_ref(&passed)),
        results: vec![passed],
        error_code: Some("RUNNER_CRASHED".into()),
        error_message: Some("The sidecar exited before answering.".into()),
    }));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "crashed");
    assert_eq!(detail["run"]["error_code"], "RUNNER_CRASHED");
    assert_eq!(detail["run"]["totals_passed"], 1);
    assert_eq!(detail["run"]["totals_total"], 1);
    assert_eq!(detail["results"].as_array().unwrap().len(), 1);
    assert_eq!(detail["results"][0]["name"], "done before crash");

    // Startup recovery: a run left `running` becomes `crashed`/APP_RESTARTED,
    // completed results stay and no new run is started automatically.
    let session_id = detail["run"]["session_id"].as_str().unwrap().to_string();
    {
        let db = env.db();
        let conn = db.conn();
        let workspace_id: String = conn
            .query_row("SELECT id FROM workspaces LIMIT 1", [], |r| r.get(0))
            .unwrap();
        tests_repo::insert_run(
            &conn,
            &NewTestRunRow {
                id: "0193b7c4-3333-7000-8000-000000000003",
                session_id: &session_id,
                workspace_id: &workspace_id,
                framework: "dotnet",
                target: Some("tests/Order.Tests/Order.Tests.csproj"),
                filter: None,
                trigger: "manual",
                started_at: "2026-12-23T10:00:00.000Z",
                created_at: "2026-12-23T10:00:00.000Z",
            },
        )
        .unwrap();
        tests_repo::insert_results(
            &conn,
            &[NewTestResultRow {
                id: "res-before-crash",
                run_id: "0193b7c4-3333-7000-8000-000000000003",
                test_key: "A.Done",
                name: "A.Done",
                framework: "dotnet",
                status: "passed",
                duration_ms: Some(1),
                failure_message: None,
                location_file: None,
                location_line: None,
                stack_trace: None,
                remaining_steps_json: None,
                screenshot_path: None,
                output_excerpt: None,
                is_generated: false,
                created_at: "2026-12-23T10:00:00.000Z",
            }],
        )
        .unwrap();
    }
    let reopened = env.reopen();
    let recovered = ok(reopened.call("tests.get", json!({ "run_id": "0193b7c4-3333-7000-8000-000000000003" })));
    assert_eq!(recovered["run"]["status"], "crashed");
    assert_eq!(recovered["run"]["error_code"], "APP_RESTARTED");
    assert_eq!(recovered["results"].as_array().unwrap().len(), 1, "completed results are preserved");
    assert_eq!(recovered["results"][0]["test_key"], "A.Done");
    assert_eq!(ok(reopened.call("tests.history", json!({})))["items"].as_array().unwrap().len(), 2);
    assert_eq!(env.sidecar.requests().len(), 1, "recovery never re-runs tests on its own");
}

// ---------------------------------------------------------------------------
// cancel / stopAll / single active run
// ---------------------------------------------------------------------------

#[test]
fn tests_cancel_mid_run_cancels_the_child_and_stops_further_results() {
    let env = TestEnv::new("tests-cancel-angular", None);
    setup_workspace(&env);
    add_angular_workspace(&env, VITEST_ANGULAR_JSON);
    env.sidecar.push(FakeSidecarReply::BlockUntilCancelled);
    env.sink.clear();

    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();

    // While the run is blocked: a second run is refused and the run is `running`.
    let busy = err(env.engine.call("tests.run", json!({ "framework": "angular" })));
    assert_eq!(busy.code, duyarga_contract::ErrorCode::TestRunAlreadyRunning);
    assert_eq!(busy.details.as_ref().unwrap()["active_run_id"], run_id.as_str());
    assert_eq!(ok(env.engine.call("tests.get", json!({ "run_id": run_id })))["run"]["status"], "running");

    let cancel = ok(env.engine.call("tests.cancel", json!({ "run_id": run_id })));
    assert_eq!(cancel["run_id"], run_id.as_str());
    assert_eq!(cancel["cancelled"], true);
    assert_eq!(cancel["status"], "cancelled");
    // The sidecar cancel hook was asked to stop the child.
    assert_eq!(env.sidecar.cancelled(), vec![run_id.clone()]);

    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "cancelled");
    assert_eq!(detail["results"], json!([]), "no further results after cancel");
    assert_eq!(detail["run"]["totals_total"], 0);
    assert!(detail["run"]["finished_at"].is_string());

    // Idempotent: a second cancel on the terminal run is a no-op.
    let again = ok(env.engine.call("tests.cancel", json!({ "run_id": run_id })));
    assert_eq!(again["cancelled"], false);
    assert_eq!(again["status"], "cancelled");
    // The single-run slot was released: a new run is accepted.
    env.sidecar.push(FakeSidecarReply::Outcome(completed_sidecar(vec![])));
    let next = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    wait_run(&env.engine, next["run"]["id"].as_str().unwrap());

    // Exactly one `cancelled` updated event (from tests.cancel), no duplicate from the task.
    let cancelled_events: Vec<Value> = env
        .sink
        .payloads("evt.tests.updated")
        .into_iter()
        .filter(|p| p["status"] == "cancelled")
        .collect();
    assert_eq!(cancelled_events.len(), 1);

    // Unknown run ids are typed errors; a completed run is never cancelled.
    let missing = err(env.engine.call("tests.cancel", json!({ "run_id": "0193b7c4-0000-7000-8000-000000000000" })));
    assert_eq!(missing.code, duyarga_contract::ErrorCode::TestRunNotFound);
    let completed = ok(env.engine.call("tests.cancel", json!({ "run_id": next["run"]["id"].as_str().unwrap() })));
    assert_eq!(completed["cancelled"], false);
    assert_eq!(completed["status"], "completed");
}

#[test]
fn dotnet_cancel_mid_run_keeps_completed_trx_results_and_runtime_stop_all_cancels_test_runs() {
    let env = TestEnv::new("tests-cancel-dotnet", None);
    setup_workspace(&env);
    add_dotnet_test_project(&env, "tests/Order.Tests/Order.Tests.csproj");

    // A completed result was written before the cancel: it is preserved and counted.
    let done = test_result(TestFramework::Dotnet, "A.Done", TestOutcome::Passed);
    env.dotnet.push(FakeDotnetReply::BlockUntilCancelled(vec![done]));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let cancel = ok(env.engine.call("tests.cancel", json!({ "run_id": run_id })));
    assert_eq!(cancel["cancelled"], true);
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "cancelled");
    assert_eq!(detail["run"]["totals_passed"], 1, "completed TRX result preserved on cancel");
    assert_eq!(detail["results"].as_array().unwrap().len(), 1);
    assert_eq!(detail["results"][0]["test_key"], "A.Done");

    // runtime.stopAll cancels a running test run and reports it.
    env.sidecar.push(FakeSidecarReply::BlockUntilCancelled);
    add_angular_workspace(&env, VITEST_ANGULAR_JSON);
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular" })));
    let angular_run_id = started["run"]["id"].as_str().unwrap().to_string();
    let stop = ok(env.engine.call("runtime.stopAll", json!({})));
    assert_eq!(stop["cancelled_test_run_ids"], json!([angular_run_id]));
    let detail = wait_run(&env.engine, &angular_run_id);
    assert_eq!(detail["run"]["status"], "cancelled");
    assert_eq!(detail["results"], json!([]));
    assert_eq!(env.sidecar.cancelled(), vec![angular_run_id.clone()]);
}

// ---------------------------------------------------------------------------
// validation, consent gate and params
// ---------------------------------------------------------------------------

#[test]
fn tests_commands_validate_params_and_respect_the_consent_gate() {
    let env = TestEnv::new("tests-validation", None);

    // Before consent: processing/read commands are blocked with CONSENT_REQUIRED.
    for (method, params) in [
        ("tests.discover", json!({})),
        ("tests.run", json!({ "framework": "dotnet" })),
        ("tests.get", json!({ "run_id": "x" })),
        ("tests.results", json!({ "run_id": "x" })),
        ("tests.history", json!({})),
    ] {
        let e = err(env.engine.call(method, params));
        assert_eq!(e.code, duyarga_contract::ErrorCode::ConsentRequired, "{method}");
    }
    // tests.cancel is a stop operation: not gated by consent (unknown run -> typed error).
    let cancel = err(env.engine.call("tests.cancel", json!({ "run_id": "x" })));
    assert_eq!(cancel.code, duyarga_contract::ErrorCode::TestRunNotFound);
    assert_eq!(ok(env.engine.call("runtime.stopAll", json!({})))["cancelled_test_run_ids"], json!([]));

    grant_privacy(&env.engine);
    // Consent granted but no active workspace.
    let no_ws = err(env.engine.call("tests.discover", json!({})));
    assert_eq!(no_ws.code, duyarga_contract::ErrorCode::NoActiveWorkspace);
    let no_ws = err(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    assert_eq!(no_ws.code, duyarga_contract::ErrorCode::NoActiveWorkspace);
    assert_eq!(ok(env.engine.call("tests.history", json!({}))), json!({ "items": [] }));

    setup_workspace(&env);
    add_dotnet_test_project(&env, "tests/Order.Tests/Order.Tests.csproj");

    // Params: framework required, unknown fields rejected, filter bounded and control-free.
    let missing_framework = err(env.engine.call("tests.run", json!({})));
    assert_eq!(missing_framework.code, duyarga_contract::ErrorCode::InvalidParams);
    let unknown_framework = err(env.engine.call("tests.run", json!({ "framework": "rust" })));
    assert_eq!(unknown_framework.code, duyarga_contract::ErrorCode::InvalidParams);
    let extra = err(env.engine.call("tests.run", json!({ "framework": "dotnet", "extra": true })));
    assert_eq!(extra.code, duyarga_contract::ErrorCode::InvalidParams);
    let long_filter = err(env.engine.call("tests.run", json!({ "framework": "dotnet", "filter": "x".repeat(201) })));
    assert_eq!(long_filter.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(long_filter.details.as_ref().unwrap()["field"], "filter");
    let ctrl_filter = err(env.engine.call("tests.run", json!({ "framework": "dotnet", "filter": "a\u{7}b" })));
    assert_eq!(ctrl_filter.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(ctrl_filter.details.as_ref().unwrap()["field"], "filter");
    let bad_target = err(env.engine.call("tests.run", json!({ "framework": "dotnet", "target": "../escape/Evil.csproj" })));
    assert_eq!(bad_target.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(bad_target.details.as_ref().unwrap()["field"], "target");
    let bad_target = err(env.engine.call("tests.run", json!({ "framework": "dotnet", "target": "tests/Missing.csproj" })));
    assert_eq!(bad_target.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(bad_target.details.as_ref().unwrap()["field"], "target");
    let bad_params = err(env.engine.call("tests.discover", json!({ "framework": 5 })));
    assert_eq!(bad_params.code, duyarga_contract::ErrorCode::InvalidParams);
    let bad_params = err(env.engine.call("tests.get", json!({ "run_id": "   " })));
    assert_eq!(bad_params.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(bad_params.details.as_ref().unwrap()["field"], "run_id");
    let bad_params = err(env.engine.call("tests.results", json!({ "run_id": "   " })));
    assert_eq!(bad_params.code, duyarga_contract::ErrorCode::InvalidParams);
    let bad_params = err(env.engine.call("tests.cancel", json!({ "run_id": "   " })));
    assert_eq!(bad_params.code, duyarga_contract::ErrorCode::InvalidParams);
    let bad_params = err(env.engine.call("tests.history", json!({ "framework": "e2e" })));
    assert_eq!(bad_params.code, duyarga_contract::ErrorCode::InvalidParams);

    // None of the rejected calls created a run row or spawned a runner.
    assert_eq!(result_counts(&env, "test_runs"), 0);
    assert!(env.dotnet.requests().is_empty());
    assert!(env.sidecar.requests().is_empty());
    let result_cursor = err(env.engine.call("tests.history", json!({ "limit": "many" })));
    assert_eq!(result_cursor.code, duyarga_contract::ErrorCode::InvalidParams);
}
