//! QA round 7 cross-layer contract check (#13/#15 existing tests, AI-free):
//! replays the request envelopes the UI sends
//! (`fixtures/qa-contract/fe-r7-requests.json`, consumed on the FE side by
//! `packages/ui/src/r7-cross-layer.test.tsx`) against the real Rust core with
//! injected fake test runners (no real `dotnet`, `node` or `ng` process is
//! started, no AI call and no network request is made).
//!
//! Proves:
//!  - every fixture step is accepted and returns the keys the UI reads;
//!  - the .NET run persists per-test single outcomes (passed / failed /
//!    skipped), failed-first ordering, failure message + `file:line` + stack
//!    trace, totals, `evt.tests.*` events and history;
//!  - a completed run is not altered by `tests.cancel` (idempotent);
//!  - the run never touches workspace files and never uses AI/network fakes;
//!  - the evidence report shows the "Test sonuçları" section only when a test
//!    run exists, masks secrets in failure messages, and omits it otherwise.

mod support;

use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_testkit::model::TestResultData;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use support::*;

const FIXTURE_JSON: &str = include_str!("../../../fixtures/qa-contract/fe-r7-requests.json");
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

/// Recursive snapshot of the workspace: relative path -> raw bytes.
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

fn dotnet_sample_with_secret(secret: &str) -> Vec<TestResultData> {
    let fw = TestFramework::Dotnet;
    let mut failed = test_result(fw, "Siparis.Tests.OrderTests.Import_Throws", TestOutcome::Failed);
    failed.name = "Siparis.Tests.OrderTests.Import_Throws".into();
    failed.duration_ms = Some(12);
    failed.failure_message = Some(format!(
        "Assert.Equal() Failure: expected 13.0.1 but got 12.0.3 (token {secret})"
    ));
    failed.location_file = Some("tests/Siparis.Tests/OrderTests.cs".into());
    failed.location_line = Some(42);
    failed.stack_trace = Some(
        "at Siparis.Tests.OrderTests.Import_Throws() in tests/Siparis.Tests/OrderTests.cs:line 42".into(),
    );
    let mut passed = test_result(fw, "Siparis.Tests.OrderTests.Creates", TestOutcome::Passed);
    passed.duration_ms = Some(5);
    let skipped = test_result(fw, "Siparis.Tests.OrderTests.Pending", TestOutcome::Skipped);
    vec![failed, skipped, passed]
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
fn core_accepts_every_round7_fe_request_shape_and_runs_the_dotnet_flow() {
    let fixture: Value = serde_json::from_str(FIXTURE_JSON).expect("fixture is valid JSON");
    let steps = fixture["steps"].as_array().expect("steps array");
    assert_eq!(steps.len(), 5, "fixture step count");

    let env = TestEnv::new("qa-r7-cross", None);
    write_ws_file(&env, "tests/Order.Tests/Order.Tests.csproj", CSPROJ);
    write_ws_file(&env, "src/Api/Api.csproj", r#"<Project Sdk="Microsoft.NET.Sdk.Web"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#);
    write_ws_file(&env, "angular.json", ANGULAR_JSON);
    write_ws_file(&env, "package.json", ANGULAR_PACKAGE_JSON);
    setup(&env);
    let snapshot_before = workspace_snapshot(&env.workspace);

    env.sink.clear();
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(
        dotnet_sample_with_secret("no-secret-here"),
    )));

    let mut bindings: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_methods: Vec<String> = Vec::new();
    let mut run_id = String::new();
    let mut history_ok = false;

    for step in steps {
        let name = step["step"].as_str().expect("step name");
        let method = step["method"].as_str().expect("step method");
        let params = substitute(&step["params"], &bindings);
        let result = ok(env.engine.call(method, params.clone()));
        for key in step["expectKeys"].as_array().expect("expectKeys array") {
            let key = key.as_str().unwrap();
            assert!(
                result.get(key).is_some(),
                "step {name} ({method}) result is missing key `{key}`: {result}"
            );
        }
        seen_methods.push(method.to_string());

        match name {
            "tests-discover" => {
                assert_eq!(result["supported_frameworks"], json!(["dotnet", "angular"]));
                assert_eq!(result["workspace_kind"], "dotnet_angular");
                let projects = result["projects"].as_array().unwrap();
                let dotnet = projects.iter().find(|p| p["framework"] == "dotnet").unwrap();
                assert_eq!(dotnet["name"], "Order.Tests");
                assert_eq!(dotnet["path"], "tests/Order.Tests/Order.Tests.csproj");
                assert_eq!(dotnet["runner"], "xunit");
                assert_eq!(dotnet["supported"], true);
                let angular = projects.iter().find(|p| p["framework"] == "angular").unwrap();
                assert_eq!(angular["name"], "siparis-app");
                assert_eq!(angular["runner"], "vitest");
                assert_eq!(angular["supported"], true);
                assert!(env.dotnet.requests().is_empty(), "discover never spawns dotnet");
                assert!(env.sidecar.requests().is_empty(), "discover never starts the sidecar");
            }
            "tests-run" => {
                assert_eq!(result["results"], json!([]), "run starts with no results yet");
                assert_eq!(result["run"]["framework"], "dotnet");
                assert_eq!(result["run"]["target"], "tests/Order.Tests/Order.Tests.csproj");
                run_id = result["run"]["id"].as_str().unwrap().to_string();
                assert!(!run_id.is_empty());
                bindings.insert("<RUN_ID>".into(), run_id.clone());
                assert_eq!(array_is_empty(&result["results"]), true);
            }
            "tests-get" => {
                let detail = wait_run(&env.engine, &run_id);
                let run = &detail["run"];
                assert_eq!(run["status"], "completed");
                assert_eq!(run["error_code"], Value::Null);
                assert_eq!(run["totals_passed"], 1);
                assert_eq!(run["totals_failed"], 1);
                assert_eq!(run["totals_skipped"], 1, "skipped is counted separately, never as passed");
                assert_eq!(run["totals_total"], 3);
                assert!(run["duration_ms"].is_u64());
                let results = detail["results"].as_array().unwrap();
                assert_eq!(results.len(), 3);
                // Ordering: failed -> skipped -> passed.
                let statuses: Vec<&str> = results.iter().map(|r| r["status"].as_str().unwrap()).collect();
                assert_eq!(statuses, vec!["failed", "skipped", "passed"]);
                let failed = &results[0];
                assert_eq!(failed["test_key"], "Siparis.Tests.OrderTests.Import_Throws");
                assert_eq!(failed["name"], "Siparis.Tests.OrderTests.Import_Throws");
                assert_eq!(failed["failure_message"].as_str().unwrap().contains("Assert.Equal"), true);
                assert_eq!(failed["location_file"], "tests/Siparis.Tests/OrderTests.cs");
                assert_eq!(failed["location_line"], 42);
                assert!(failed["stack_trace"].as_str().unwrap().contains("OrderTests.cs:line 42"));
                assert_eq!(results[1]["status"], "skipped");
                assert_eq!(results[2]["status"], "passed");

                // Events: running -> progress -> completed.
                let updated: Vec<String> = env
                    .sink
                    .payloads("evt.tests.updated")
                    .iter()
                    .map(|p| p["status"].as_str().unwrap().to_string())
                    .collect();
                assert_eq!(updated.first().map(String::as_str), Some("running"));
                assert_eq!(updated.last().map(String::as_str), Some("completed"));
                let progress = env.sink.payloads("evt.tests.progress");
                let last = progress.last().expect("a final progress event");
                assert_eq!(last["passed"], 1);
                assert_eq!(last["failed"], 1);
                assert_eq!(last["skipped"], 1);
                assert_eq!(last["total"], 3);
            }
            "tests-cancel" => {
                // Idempotent on an already finished run: nothing is altered.
                assert_eq!(result["run_id"], run_id.as_str());
                assert_eq!(result["cancelled"], false);
                assert_eq!(result["status"], "completed");
                let detail = ok(env.engine.call("tests.get", json!({ "run_id": run_id })));
                assert_eq!(detail["run"]["status"], "completed");
                assert_eq!(detail["results"].as_array().unwrap().len(), 3);
            }
            "tests-history" => {
                let items = result["items"].as_array().unwrap();
                assert_eq!(items.len(), 1);
                assert_eq!(items[0]["id"], run_id.as_str());
                assert_eq!(items[0]["status"], "completed");
                assert_eq!(items[0]["totals_passed"], 1);
                history_ok = true;
            }
            other => panic!("unhandled fixture step {other}"),
        }
    }

    assert_eq!(
        seen_methods,
        vec!["tests.discover", "tests.run", "tests.get", "tests.cancel", "tests.history"]
    );
    assert!(history_ok);

    // Exactly one fake dotnet invocation with the fixed target and a results dir
    // under the app data directory; no sidecar/AI/active call.
    let requests = env.dotnet.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].target, "tests/Order.Tests/Order.Tests.csproj");
    assert_eq!(requests[0].filter, None);
    assert_eq!(requests[0].workspace, env.workspace);
    assert!(requests[0].results_dir.ends_with(Path::new("runs").join(&run_id)));
    assert!(requests[0].results_dir.starts_with(&env.data_dir));
    assert!(env.sidecar.requests().is_empty());
    assert_eq!(env.transport.request_count(), 0, "no AI transport call");
    assert_eq!(env.active_transport.count(), 0, "no active-test request");
    assert_eq!(env.cli.run_count(), 0, "no CLI process");
    assert_eq!(count_rows(&env, "ai_calls"), 0, "AI-free: no ai_calls row");
    assert_eq!(count_rows(&env, "test_runs"), 1);
    assert_eq!(count_rows(&env, "test_results"), 3);

    // The run never writes to the workspace.
    assert_eq!(
        workspace_snapshot(&env.workspace),
        snapshot_before,
        "running existing tests must not modify, add or delete workspace files"
    );
}

fn array_is_empty(value: &Value) -> bool {
    value.as_array().map(|a| a.is_empty()).unwrap_or(false)
}

#[test]
fn test_results_report_section_masks_secrets_and_is_omitted_without_runs() {
    let secret = "AKIAIOSFODNN7EXAMPLE";
    let env = TestEnv::new("qa-r7-report", Some("sample-dotnet"));
    write_ws_file(&env, "tests/Siparis.Tests/Siparis.Tests.csproj", CSPROJ);
    let (passive_session, _scan_id) = setup_scanned(&env);
    assert!(env.dotnet.requests().is_empty(), "passive scan never launches a test runner");

    // No test run yet: the report omits the section and lists it as omitted.
    let before = ok(env.engine.call("reports.preview", json!({ "session_id": passive_session })));
    let before_included: Vec<&str> = before["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let before_omitted: Vec<&str> = before["content"]["summary"]["omitted_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(!before_included.contains(&"test_results"), "no test section before any run");
    assert!(before_omitted.contains(&"test_results"), "test_results is listed as omitted");

    // Run once with a failing test whose message contains a raw secret.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(
        dotnet_sample_with_secret(secret),
    )));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    let session_id = detail["run"]["session_id"].as_str().unwrap().to_string();

    // Preview: section present, contains run table, failed test + location, skipped note.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let included: Vec<&str> = preview["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let omitted: Vec<&str> = preview["content"]["summary"]["omitted_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(included.contains(&"test_results"));
    assert!(!omitted.contains(&"test_results"));
    let section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "test_results")
        .expect("test_results section present");
    assert_eq!(section["title"], "Test sonuçları");
    let section_text = section.to_string();
    for needle in [
        "Test çalıştırmaları",
        "Başarısız testler",
        "Atlanan testler",
        "geçti sayılmaz",
        "Siparis.Tests.OrderTests.Import_Throws",
        "tests/Siparis.Tests/OrderTests.cs:42",
        "Assert.Equal",
    ] {
        assert!(section_text.contains(needle), "report section missing {needle}: {section_text}");
    }
    assert!(
        !section_text.contains(secret),
        "raw secret from the failure message leaked into the report preview"
    );
    // Deterministic section content across previews.
    let preview2 = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let section2 = preview2["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "test_results")
        .unwrap();
    assert_eq!(section, section2, "test results report section must be deterministic");

    // HTML + Markdown exports carry the section, mask the secret and show location.
    let html_path: PathBuf = env.root.join("qa-r7-rapor.html");
    let exported = ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": html_path.to_string_lossy() }),
    ));
    assert!(exported["bytes"].as_u64().unwrap() > 0);
    let html = fs::read_to_string(&html_path).unwrap();
    for needle in [
        "Test sonuçları",
        "Başarısız testler",
        "tests/Siparis.Tests/OrderTests.cs:42",
        "Siparis.Tests.OrderTests.Import_Throws",
        "geçti sayılmaz",
    ] {
        assert!(html.contains(needle), "HTML report missing {needle}");
    }
    assert!(!html.contains(secret), "raw secret leaked into the HTML report");

    let md_path: PathBuf = env.root.join("qa-r7-rapor.md");
    ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "markdown", "target_path": md_path.to_string_lossy() }),
    ));
    let md = fs::read_to_string(&md_path).unwrap();
    for needle in ["Test sonuçları", "Başarısız testler", "tests/Siparis.Tests/OrderTests.cs:42"] {
        assert!(md.contains(needle), "Markdown report missing {needle}");
    }
    assert!(!md.contains(secret), "raw secret leaked into the Markdown report");
}
