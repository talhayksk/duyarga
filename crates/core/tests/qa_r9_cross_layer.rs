//! QA round 9 cross-layer check (#17): replays the request envelopes the UI
//! sends (`fixtures/qa-contract/fe-r9-requests.json`, consumed on the FE side
//! by `packages/ui/src/r9-cross-layer.test.tsx`) against the real Rust core
//! with an injected fake AI transport and fake Node sidecar (no real AI
//! provider, network, Playwright, Chromium or Node process is used).
//!
//! Proves the full round-9 chain end to end:
//!  - `tests.discover` reports the `angular_e2e` project (`runner:"playwright"`)
//!    from the sidecar's file-based `runner.discoverE2e` (NO_PLAYWRIGHT first);
//!  - `tests.generate.prepare({target:"angular_e2e"})` builds the bounded E-13
//!    manifest (base URL + flows + Angular project context; an unrelated file's
//!    content never appears), `deny` sends nothing;
//!  - the approved proposal stores `e2e/<slug>.spec.ts` x2 + a generated
//!    `playwright.config.ts` without touching files; `prepareWrite` returns the
//!    E-32 payload/hash; approving writes the three files byte-for-byte with a
//!    `test_write` snapshot and auto-runs `angular_e2e` (`generated_tests`,
//!    `is_generated`) through `runner.runE2e`;
//!  - the auto run maps 1 passed / 2 failed (one flaky, with its proof note) /
//!    1 skipped (never passed), persists `remaining_steps`, `screenshot_path`
//!    and `output_excerpt` only on failed results;
//!  - `tests.screenshot` returns the stored PNG as a `data:image/png;base64,…`
//!    URL (and typed errors for missing/unknown results);
//!  - manual `tests.run({framework:"angular_e2e"})` + `tests.cancel` end as
//!    `cancelled` with zero results and `tests.history` lists both e2e runs;
//!  - the evidence report (preview + HTML/MD export) shows the generated e2e
//!    files, the Playwright run, remaining steps and the screenshot reference;
//!    the raw AI key and the unrelated sentinel never land in the data dir.

mod support;

use base64::Engine as _;
use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_testkit::model::TestResultData;
use duyarga_testkit::sidecar::E2eDiscovery;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use support::*;

const FIXTURE_JSON: &str = include_str!("../../../fixtures/qa-contract/fe-r9-requests.json");

const ANGULAR_JSON: &str = r#"{ "projects": { "siparis-app": { "root": "", "targets": { "test": { "builder": "@angular/build:unit-test" } } } } }"#;

const PACKAGE_JSON: &str =
    r#"{ "name": "siparis-app", "dependencies": { "@angular/core": "^22.1.0" } }"#;

const UNRELATED_PATH: &str = "src/app/unrelated.ts";
const UNRELATED_SENTINEL: &str = "QA-UNRELATED-R9-SENTINEL-4c9e";

const BASE_URL: &str = "http://localhost:4200";
const FLOW_1: &str = "Giriş yapıp sipariş listesini açar";
const FLOW_2: &str = "Sipariş formu doğrular";
const SPEC_LOGIN_PATH: &str = "e2e/giris-yapip-siparis-listesini-acar.spec.ts";
const SPEC_FORM_PATH: &str = "e2e/siparis-formu-dogrular.spec.ts";
const CONFIG_PATH: &str = "playwright.config.ts";

const SPEC_LOGIN: &str = r#"import { test, expect } from '@playwright/test';

test('Giriş yapıp sipariş listesini açar', async ({ page }) => {
  await test.step('Giriş yap', async () => {
    await page.goto('/');
    await expect(page.getByRole('heading', { name: 'Giriş' })).toBeVisible();
  });
  await test.step('Siparişler menüsüne git', async () => {
    await page.getByRole('link', { name: 'Siparişler' }).click();
  });
  await test.step('Liste yüklenir', async () => {
    await expect(page.getByText('Siparişler')).toBeVisible();
  });
});
"#;

const SPEC_FORM: &str = r#"import { test, expect } from '@playwright/test';

test('Sipariş formu doğrular', async ({ page }) => {
  await test.step('Formu doldur', async () => {
    await page.goto('/');
    await page.getByLabel('Ürün').fill('Kalem');
  });
  await test.step('Gönder', async () => {
    await page.getByRole('button', { name: 'Gönder' }).click();
  });
  await test.step('Doğrulama görünür', async () => {
    await expect(page.getByText('Zorunlu alan')).toBeVisible();
  });
});
"#;

const E2E_CONFIG: &str = r#"import { defineConfig, devices } from '@playwright/test';

export default defineConfig({
  testDir: './e2e',
  use: { baseURL: 'http://localhost:4200', trace: 'retain-on-failure' },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
});
"#;

/// 1x1 transparent PNG used as the stored failure screenshot.
const PNG_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const SCREENSHOT_REL: &str = "shots/aaaabbbbccccdddd.png";

const KEY_LOGIN: &str = "e2e/giris-yapip-siparis-listesini-acar.spec.ts > Giriş yapıp sipariş listesini açar";
const KEY_FLOW: &str = "e2e/siparis-formu-dogrular.spec.ts > Sipariş formu doğrular";
const FLAKY_PROOF: &str = "Kanıt: ilk denemede kaldı (son denemede geçti; flaky).";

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

fn e2e_result(
    key: &str,
    name: &str,
    outcome: TestOutcome,
    duration_ms: Option<u64>,
) -> TestResultData {
    let mut result = test_result(TestFramework::AngularE2e, key, outcome);
    result.name = name.to_string();
    result.duration_ms = duration_ms;
    result
}

fn generation_output() -> String {
    json!({
        "summary": "İki kullanıcı akışı için Playwright testleri üretildi",
        "files": [
            { "path": SPEC_LOGIN_PATH, "content": SPEC_LOGIN },
            { "path": SPEC_FORM_PATH, "content": SPEC_FORM },
            { "path": CONFIG_PATH, "content": E2E_CONFIG },
        ]
    })
    .to_string()
}

fn auto_run_results() -> Vec<TestResultData> {
    let mut passed = e2e_result(KEY_LOGIN, FLOW_1, TestOutcome::Passed, Some(1240));
    passed.stack_trace = None;

    let mut failed = e2e_result(KEY_FLOW, "Sipariş formu doğrular", TestOutcome::Failed, Some(880));
    failed.failure_message = Some(
        "expect(locator).toBeVisible() failed\nLocator: getByText('Zorunlu alan')".into(),
    );
    failed.location_file = Some(SPEC_FORM_PATH.into());
    failed.location_line = Some(14);
    failed.stack_trace = Some(
        "Error: expect(locator).toBeVisible() failed\n    at e2e/siparis-formu-dogrular.spec.ts:14:20".into(),
    );
    failed.remaining_steps = Some(vec!["Gönder".into(), "Doğrulama görünür".into()]);
    failed.screenshot_path = Some(SCREENSHOT_REL.into());
    failed.output_excerpt = Some("stderr: son çalıştırma çıktısı".into());

    let mut flaky = e2e_result(
        "e2e/giris-yapip-siparis-listesini-acar.spec.ts > Yavaş giriş",
        "Yavaş giriş",
        TestOutcome::Failed,
        Some(2100),
    );
    flaky.failure_message = Some(format!("Test timeout of 30000ms exceeded.\n{FLAKY_PROOF}"));
    flaky.location_file = Some(SPEC_LOGIN_PATH.into());
    flaky.location_line = Some(4);
    flaky.remaining_steps = Some(vec!["Giriş yap".into()]);
    flaky.output_excerpt = Some("stderr: son çalıştırma çıktısı".into());

    let skipped = e2e_result(
        "e2e/siparis-formu-dogrular.spec.ts > Gelecek akış",
        "Gelecek akış",
        TestOutcome::Skipped,
        None,
    );
    vec![passed, failed, flaky, skipped]
}

#[test]
fn fe_round9_requests_replay_generates_e2e_runs_auto_and_manual_and_returns_screenshot() {
    let fixture: Value = serde_json::from_str(FIXTURE_JSON).expect("fixture is valid JSON");
    let steps = fixture["steps"].as_array().expect("steps array");
    assert_eq!(steps.len(), 11, "fixture step count");

    let env = TestEnv::new("qa-r9-cross", None);
    write_ws_file(&env, "angular.json", ANGULAR_JSON);
    write_ws_file(&env, "package.json", PACKAGE_JSON);
    write_ws_file(
        &env,
        "src/main.ts",
        "import { bootstrapApplication } from '@angular/platform-browser';\n",
    );
    write_ws_file(
        &env,
        "src/app/app.ts",
        "export class AppComponent { selector = 'app-root'; }\n",
    );
    write_ws_file(
        &env,
        UNRELATED_PATH,
        &format!("export const note = '{UNRELATED_SENTINEL}';\n"),
    );
    setup_workspace(&env);
    connect_ai(&env);

    let png = base64::engine::general_purpose::STANDARD
        .decode(PNG_BASE64)
        .expect("png fixture decodes");
    let workspace_before = snapshot_workspace(&env.workspace);
    env.sink.clear();

    let mut bindings: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_methods: Vec<String> = Vec::new();
    let mut generated_id = String::new();
    let mut session_id = String::new();
    let mut auto_run_id = String::new();
    let mut manual_run_id = String::new();
    let mut failed_result_id = String::new();

    for step in steps {
        let name = step["step"].as_str().expect("step name");
        let method = step["method"].as_str().expect("step method");

        // Queue the scripted runner/AI replies for the next call.
        match name {
            "generate-decide" => env.transport.push_text(generation_output()),
            "approvals-test-write" => {
                // The E-32 approval writes the files, then auto-runs the e2e
                // suite through `runner.runE2e` (Playwright is now resolvable).
                env.sidecar.set_e2e_discovery(E2eDiscovery {
                    supported: true,
                    config_path: Some(CONFIG_PATH.into()),
                    reason: None,
                });
                let outcome = completed_sidecar(auto_run_results());
                env.sidecar.push_e2e(FakeSidecarReply::Outcome(outcome));
                let approval = bindings.get("<APPROVAL_ID>").expect("approval id bound").clone();
                bindings.insert("<CLIENT_REQUEST_ID>".into(), format!("test-write-{approval}"));
            }
            "tests-run-e2e" => env.sidecar.push_e2e(FakeSidecarReply::BlockUntilCancelled),
            _ => {}
        }

        // The generated run finishes asynchronously; wait before reading it.
        if name == "tests-get" {
            let run_id = bindings.get("<RUN_ID>").expect("generated run id bound").clone();
            let _ = wait_run(&env.engine, &run_id);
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
            "tests-discover" => {
                assert_eq!(result["supported_frameworks"], json!(["dotnet", "angular"]));
                assert_eq!(result["workspace_kind"], "angular");
                let projects = result["projects"].as_array().unwrap();
                let e2e = projects
                    .iter()
                    .find(|p| p["framework"] == "angular_e2e")
                    .unwrap_or_else(|| panic!("no angular_e2e project in discovery: {projects:?}"));
                assert_eq!(e2e["name"], "e2e");
                assert_eq!(e2e["path"], CONFIG_PATH);
                assert_eq!(e2e["runner"], "playwright");
                // No Playwright/config/specs exist yet in this workspace.
                assert_eq!(e2e["supported"], false);
                assert_eq!(e2e["reason"], "NO_PLAYWRIGHT");
                assert!(env.sidecar.e2e_discovery_calls() >= 1, "discoverE2e is asked, never spawned");
            }
            "tests-generate-prepare-e2e" => {
                assert_eq!(result["status"], "awaiting_approval");
                assert_eq!(result["connection_kind"], "byok");
                let items = result["items"].as_array().unwrap();
                let by_key: BTreeMap<&str, &Value> =
                    items.iter().map(|i| (i["key"].as_str().unwrap(), i)).collect();
                for key in [
                    "instruction",
                    "target_kind",
                    "target",
                    "base_url",
                    "flows",
                    "angular_json",
                    "package_json",
                    "src_files",
                    "e2e_existing",
                ] {
                    assert!(by_key.contains_key(key), "E-13 manifest missing item {key}: {items:?}");
                }
                assert_eq!(by_key["target_kind"]["preview"], "angular_e2e");
                assert_eq!(by_key["base_url"]["preview"], BASE_URL);
                let flows_preview = by_key["flows"]["preview"].as_str().unwrap();
                assert!(flows_preview.contains(FLOW_1), "flows preview: {flows_preview}");
                assert!(flows_preview.contains(FLOW_2), "flows preview: {flows_preview}");
                let e2e_existing = by_key["e2e_existing"]["preview"].as_str().unwrap();
                assert!(e2e_existing.contains("Playwright yapılandırması: yok"), "{e2e_existing}");
                // The manifest lists file names, never the unrelated file's content.
                let whole = result.to_string();
                assert!(
                    !whole.contains(UNRELATED_SENTINEL),
                    "unrelated workspace content leaked into the E-13 manifest"
                );
                for item in items {
                    assert!(item.get("content").is_none(), "public manifest item exposes no content: {item}");
                    let preview = item["preview"].as_str().unwrap();
                    assert!(preview.chars().count() <= 401, "preview of {} is bounded", item["key"]);
                }
                assert!(!result["not_sent"].as_array().unwrap().is_empty());
                assert_eq!(env.transport.request_count(), 0, "prepare sends nothing before approval");
                let call = env.ai_call(result["ai_call_id"].as_str().unwrap());
                assert_eq!(call.status, "awaiting_approval");
                assert!(!call.context_manifest_json.contains(UNRELATED_SENTINEL));
                assert_eq!(count_rows(&env, "generated_tests"), 0);
                assert_eq!(snapshot_workspace(&env.workspace), workspace_before);
            }
            "generate-decide" => {
                assert_eq!(result["status"], "succeeded");
                generated_id = result["generated_test_id"]
                    .as_str()
                    .expect("generated_test_id")
                    .to_string();
                assert_eq!(env.transport.request_count(), 1, "exactly one approved generation request");
                let body = String::from_utf8_lossy(&env.transport.last_request().body).to_string();
                for needle in [BASE_URL, FLOW_1, FLOW_2, "Siparişler menüsüne gider"] {
                    assert!(body.contains(needle), "approved generation body is missing `{needle}`");
                }
                assert!(
                    !body.contains(UNRELATED_SENTINEL),
                    "an unrelated workspace file was sent to the model"
                );
                // Approving the AI call stores the proposal only; no file is written.
                assert_eq!(snapshot_workspace(&env.workspace), workspace_before);
                assert_eq!(count_rows(&env, "generated_tests"), 1);
                let gen = ok(env.engine.call(
                    "tests.generate.get",
                    json!({ "generated_test_id": generated_id }),
                ));
                assert_eq!(gen["state"], "proposed");
                assert_eq!(gen["target"], "angular_e2e");
                assert_eq!(gen["session_id"].as_str().unwrap().len() > 0, true);
                session_id = gen["session_id"].as_str().unwrap().to_string();
            }
            "tests-generate-get" => {
                assert_eq!(result["state"], "proposed");
                assert!(result["approval_id"].is_null());
                assert!(result["run_id"].is_null());
                assert_eq!(result["selection"]["base_url"], BASE_URL);
                assert_eq!(result["selection"]["flows"].as_array().unwrap().len(), 2);
                let files = result["files"].as_array().unwrap();
                assert_eq!(files.len(), 3);
                let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();
                assert_eq!(paths, vec![SPEC_LOGIN_PATH, SPEC_FORM_PATH, CONFIG_PATH]);
                for file in files {
                    assert_eq!(file["is_new"], true);
                    assert_eq!(file["change_type"], "add");
                    assert_eq!(file["content_sha256"].as_str().unwrap().len(), 64);
                    assert!(
                        file["diff"].as_str().unwrap().starts_with(&format!("--- a/{}", file["path"].as_str().unwrap())),
                        "diff header for {}",
                        file["path"]
                    );
                }
                assert_eq!(files[0]["content"], SPEC_LOGIN);
                assert_eq!(files[1]["content"], SPEC_FORM);
                assert_eq!(files[2]["content"], E2E_CONFIG);
                assert_eq!(snapshot_workspace(&env.workspace), workspace_before);
            }
            "tests-generate-prepare-write" => {
                let approval_id = result["approval_id"].as_str().expect("approval_id");
                assert!(!approval_id.is_empty());
                assert_eq!(result["payload_hash"].as_str().unwrap().len(), 64);
                let payload = &result["payload"];
                assert_eq!(payload["kind"], "test_write");
                assert_eq!(payload["generated_test_id"], generated_id.as_str());
                assert_eq!(payload["target"], "angular_e2e");
                assert_eq!(payload["test_env_url"], BASE_URL);
                assert_eq!(payload["test_project"], CONFIG_PATH);
                assert_eq!(payload["run_after_approval"], true);
                assert_eq!(payload["test_expectation_changed"], false);
                assert_eq!(payload["requires_confirmations"], json!([]));
                let files = payload["files"].as_array().unwrap();
                assert_eq!(files.len(), 3);
                let statements: Vec<&str> = payload["statements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| s.as_str().unwrap())
                    .collect();
                assert!(statements.contains(&"3 yeni dosya yazılacak; 0 mevcut dosya değiştirilecek."), "{statements:?}");
                assert!(
                    statements
                        .iter()
                        .any(|s| s.contains("Playwright (Chromium)") && s.contains(BASE_URL)),
                    "{statements:?}"
                );
                assert!(
                    statements
                        .iter()
                        .any(|s| s.contains("playwright.config.ts yeni dosya") && s.contains("retain-on-failure")),
                    "{statements:?}"
                );
                assert_eq!(snapshot_workspace(&env.workspace), workspace_before, "prepareWrite writes nothing");
            }
            "approvals-test-write" => {
                assert_eq!(result["approval"]["status"], "executed");
                assert_eq!(result["generated_test_id"], generated_id.as_str());
                auto_run_id = result["test_run_id"]
                    .as_str()
                    .expect("the E-32 approval auto-runs the generated e2e tests")
                    .to_string();
                assert_eq!(env.sidecar.e2e_requests().len(), 1, "one automatic e2e run");
                // Files are on disk byte-for-byte.
                assert_eq!(fs::read_to_string(env.workspace.join(SPEC_LOGIN_PATH)).unwrap(), SPEC_LOGIN);
                assert_eq!(fs::read_to_string(env.workspace.join(SPEC_FORM_PATH)).unwrap(), SPEC_FORM);
                assert_eq!(fs::read_to_string(env.workspace.join(CONFIG_PATH)).unwrap(), E2E_CONFIG);
                let gen = ok(env.engine.call(
                    "tests.generate.get",
                    json!({ "generated_test_id": generated_id }),
                ));
                assert_eq!(gen["state"], "approved_written");
                assert_eq!(gen["run_id"], auto_run_id.as_str());
                assert!(gen["written_at"].is_string());
                assert_eq!(count_rows(&env, "snapshots"), 1);
                let snapshot_purpose: String = {
                    let db = env.db();
                    let conn = db.conn();
                    conn.query_row("SELECT purpose FROM snapshots LIMIT 1", [], |r| r.get(0)).unwrap()
                };
                assert_eq!(snapshot_purpose, "test_write");
            }
            "tests-get" => {
                assert_eq!(result["run"]["id"], auto_run_id.as_str());
                assert_eq!(result["run"]["framework"], "angular_e2e");
                assert_eq!(result["run"]["trigger"], "generated_tests");
                assert_eq!(result["run"]["status"], "completed");
                assert_eq!(result["run"]["target"], CONFIG_PATH);
                assert_eq!(result["run"]["session_id"], session_id.as_str());
                assert_eq!(result["run"]["totals_passed"], 1);
                assert_eq!(result["run"]["totals_failed"], 2, "unexpected + flaky are both failed");
                assert_eq!(result["run"]["totals_skipped"], 1);
                assert_eq!(result["run"]["totals_total"], 4);
                let results = result["results"].as_array().unwrap();
                assert_eq!(results.len(), 4);
                for row in results {
                    assert_eq!(row["framework"], "angular_e2e", "result framework: {row}");
                    assert_eq!(row["is_generated"], true, "generated run marks every result: {row}");
                }
                let passed = results.iter().find(|r| r["test_key"] == KEY_LOGIN).expect("passed row");
                assert_eq!(passed["status"], "passed");
                assert_eq!(passed["duration_ms"], 1240);
                assert!(
                    passed.get("screenshot_path").map_or(true, Value::is_null),
                    "a passed test has no screenshot: {passed}"
                );
                let failed = results
                    .iter()
                    .find(|r| r["test_key"] == KEY_FLOW)
                    .expect("failed row");
                assert_eq!(failed["status"], "failed");
                assert_eq!(failed["duration_ms"], 880);
                assert_eq!(failed["location_file"], SPEC_FORM_PATH);
                assert_eq!(failed["location_line"], 14);
                assert!(failed["failure_message"].as_str().unwrap().contains("getByText('Zorunlu alan')"));
                assert!(failed["stack_trace"].as_str().unwrap().contains("e2e/siparis-formu-dogrular.spec.ts:14:20"));
                assert_eq!(failed["remaining_steps"], json!(["Gönder", "Doğrulama görünür"]));
                assert_eq!(failed["screenshot_path"], SCREENSHOT_REL);
                assert_eq!(failed["output_excerpt"], "stderr: son çalıştırma çıktısı");
                failed_result_id = failed["id"].as_str().unwrap().to_string();
                let flaky = results
                    .iter()
                    .find(|r| r["test_key"] == "e2e/giris-yapip-siparis-listesini-acar.spec.ts > Yavaş giriş")
                    .expect("flaky row");
                assert_eq!(flaky["status"], "failed", "a flaky test is always failed");
                assert!(
                    flaky["failure_message"].as_str().unwrap().contains(FLAKY_PROOF),
                    "flaky carries the first-attempt-failed proof"
                );
                assert_eq!(flaky["remaining_steps"], json!(["Giriş yap"]));
                let skipped = results
                    .iter()
                    .find(|r| r["test_key"] == "e2e/siparis-formu-dogrular.spec.ts > Gelecek akış")
                    .expect("skipped row");
                assert_eq!(skipped["status"], "skipped", "a skipped test is never passed");
                assert!(skipped.get("duration_ms").map_or(true, Value::is_null));
                assert!(skipped.get("screenshot_path").map_or(true, Value::is_null));

                // The sidecar's screenshot path is written where the sidecar says:
                // `<appdata>/runs/<run_id>/shots/<name>.png`.
                let shots_dir = env.data_dir.join("runs").join(&auto_run_id).join("shots");
                fs::create_dir_all(&shots_dir).unwrap();
                fs::write(shots_dir.join("aaaabbbbccccdddd.png"), &png).unwrap();
                bindings.insert("<TEST_RESULT_ID>".into(), failed_result_id.clone());
            }
            "tests-screenshot" => {
                assert_eq!(result["test_result_id"], failed_result_id.as_str());
                assert_eq!(result["mime"], "image/png");
                assert_eq!(result["bytes"], png.len() as u64);
                let expected_url = format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&png)
                );
                assert_eq!(result["data_url"], expected_url.as_str());
                let encoded = result["data_url"].as_str().unwrap().strip_prefix("data:image/png;base64,").unwrap();
                assert_eq!(base64::engine::general_purpose::STANDARD.decode(encoded).unwrap(), png);

                // Unknown result -> TEST_RESULT_NOT_FOUND; a passed/skipped result
                // without a screenshot -> TEST_SCREENSHOT_NOT_FOUND (typed errors).
                let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": "res-unknown" })));
                assert_eq!(error.code, duyarga_contract::ErrorCode::TestResultNotFound);
                let passed_id = {
                    let detail = ok(env.engine.call("tests.get", json!({ "run_id": auto_run_id })));
                    detail["results"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|r| r["status"] == "passed")
                        .unwrap()["id"]
                        .as_str()
                        .unwrap()
                        .to_string()
                };
                let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": passed_id })));
                assert_eq!(error.code, duyarga_contract::ErrorCode::TestScreenshotNotFound);
                assert_eq!(error.details.unwrap()["reason"], "no_screenshot");
            }
            "tests-run-e2e" => {
                assert_eq!(result["run"]["framework"], "angular_e2e");
                assert_eq!(result["run"]["trigger"], "manual");
                assert_eq!(result["run"]["target"], CONFIG_PATH);
                assert_eq!(result["run"]["status"], "running");
                manual_run_id = result["run"]["id"].as_str().unwrap().to_string();
                assert_eq!(result["results"], json!([]));
                bindings.insert("<RUN_ID>".into(), manual_run_id.clone());
            }
            "tests-cancel" => {
                assert_eq!(result["run_id"], manual_run_id.as_str());
                assert_eq!(result["cancelled"], true);
                let detail = wait_run(&env.engine, &manual_run_id);
                assert_eq!(detail["run"]["status"], "cancelled");
                assert_eq!(detail["results"], json!([]), "a cancelled e2e run has no results");
                assert!(env.sidecar.cancelled().contains(&manual_run_id), "runner.cancel is sent");
            }
            "tests-history-e2e" => {
                let items = result["items"].as_array().unwrap();
                assert_eq!(items.len(), 2, "auto + manual e2e runs: {items:?}");
                for item in items {
                    assert_eq!(item["framework"], "angular_e2e");
                }
                let ids: Vec<&str> = items.iter().map(|i| i["id"].as_str().unwrap()).collect();
                assert!(ids.contains(&auto_run_id.as_str()));
                assert!(ids.contains(&manual_run_id.as_str()));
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
    }

    assert_eq!(
        seen_methods,
        vec![
            "tests.discover",
            "tests.generate.prepare",
            "ai.decide",
            "tests.generate.get",
            "tests.generate.prepareWrite",
            "approvals.decide",
            "tests.get",
            "tests.screenshot",
            "tests.run",
            "tests.cancel",
            "tests.history",
        ]
    );
    assert!(!generated_id.is_empty() && !auto_run_id.is_empty() && !manual_run_id.is_empty());

    // Sidecar e2e requests: the auto run and the cancelled manual run, fixed shape.
    let requests = env.sidecar.e2e_requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_eq!(request.workspace, env.workspace);
        assert_eq!(request.config_path, CONFIG_PATH);
        assert_eq!(request.timeout_ms, 600_000);
        assert!(request.filter.is_none(), "the UI sends no grep filter");
        assert!(request.base_url.is_none(), "the config baseURL is authoritative");
        assert_eq!(request.run_dir, env.data_dir.join("runs").join(&request.run_id));
    }
    assert_eq!(requests[0].run_id, auto_run_id);
    assert_eq!(requests[1].run_id, manual_run_id);
    assert!(env.sidecar.requests().is_empty(), "no Angular unit run was started");
    assert_eq!(env.dotnet.requests().len(), 0);

    // DB totals and boundaries that must never change.
    assert_eq!(count_rows(&env, "test_runs"), 2);
    assert_eq!(count_rows(&env, "generated_tests"), 1);
    assert_eq!(count_rows(&env, "approvals"), 1);
    assert_eq!(count_rows(&env, "snapshots"), 1);
    assert_eq!(count_rows(&env, "findings"), 0);
    assert_eq!(
        count_rows(&env, "ai_calls WHERE status IN ('awaiting_approval', 'approved')"),
        0,
        "no AI call is left undecided"
    );
    assert_eq!(
        count_rows(&env, "ai_calls WHERE purpose = 'generate_tests' AND status = 'succeeded'"),
        1
    );
    assert_eq!(env.transport.request_count(), 1, "exactly one approved AI request");
    assert_eq!(env.active_transport.count(), 0);
    assert_eq!(env.cli.run_count(), 0);
    assert!(!data_dir_contains(&env.data_dir, OPENAI_KEY), "the raw AI key never lands in the data dir");
    assert!(
        !data_dir_contains(&env.data_dir, UNRELATED_SENTINEL),
        "unrelated workspace content never reached the data dir"
    );

    // Final workspace: only the three approved generated files were added.
    let mut expected = workspace_before.clone();
    expected.insert(SPEC_LOGIN_PATH.to_string(), SPEC_LOGIN.as_bytes().to_vec());
    expected.insert(SPEC_FORM_PATH.to_string(), SPEC_FORM.as_bytes().to_vec());
    expected.insert(CONFIG_PATH.to_string(), E2E_CONFIG.as_bytes().to_vec());
    assert_eq!(snapshot_workspace(&env.workspace), expected);

    // Evidence report preview: e2e generated files, Playwright run, failed test
    // details (message, remaining steps, screenshot path, output) and the
    // skipped note; deterministic across two previews.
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
    for needle in [
        "Test sonuçları",
        "Angular e2e (Playwright)",
        "Üretilen test dosyaları",
        SPEC_LOGIN_PATH,
        SPEC_FORM_PATH,
        CONFIG_PATH,
        "Kalan adımlar",
        "Gönder → Doğrulama görünür",
        "Ekran görüntüsü",
        SCREENSHOT_REL,
        "Çıktı",
        "geçti 1, kaldı 2, atlandı 1, toplam 4",
    ] {
        assert!(text.contains(needle), "report section is missing `{needle}`: {text}");
    }
    let whole_report = preview["content"].to_string();
    for needle in ["Test üretimi (Angular e2e)", "Test dosyası yazma"] {
        assert!(
            whole_report.contains(needle),
            "report preview is missing `{needle}`: {whole_report}"
        );
    }
    let preview2 = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let section2 = preview2["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "test_results")
        .unwrap()
        .clone();
    assert_eq!(section, section2, "the report section is deterministic");

    // Real HTML and Markdown exports carry the same e2e evidence.
    let html_path = env.root.join("qa-r9-report.html");
    let md_path = env.root.join("qa-r9-report.md");
    ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": html_path.to_string_lossy() }),
    ));
    ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "markdown", "target_path": md_path.to_string_lossy() }),
    ));
    let html = fs::read_to_string(&html_path).unwrap();
    let md = fs::read_to_string(&md_path).unwrap();
    for (label, doc) in [("html", &html), ("markdown", &md)] {
        for needle in [
            "Angular e2e (Playwright)",
            SPEC_LOGIN_PATH,
            SPEC_FORM_PATH,
            SCREENSHOT_REL,
            "Gönder → Doğrulama görünür",
        ] {
            assert!(doc.contains(needle), "{label} export is missing `{needle}`");
            // (the "Üretilen test dosyaları" heading is identical in both formats)
        }
        assert!(doc.contains("Üretilen test dosyaları"), "{label} export is missing generated files");
        assert!(!doc.contains(OPENAI_KEY), "{label} export leaks the raw AI key");
        assert!(!doc.contains(UNRELATED_SENTINEL), "{label} export leaks unrelated workspace content");
    }
    assert!(html.to_lowercase().contains("<!doctype html") || html.to_lowercase().contains("<html"));
    assert!(!md.trim().is_empty());

    // Events: both e2e runs reached a terminal state and reported results.
    let updated = env.sink.payloads("evt.tests.updated");
    assert!(updated.iter().any(|p| p["run_id"] == auto_run_id.as_str() && p["status"] == "completed"));
    assert!(updated.iter().any(|p| p["run_id"] == manual_run_id.as_str() && p["status"] == "cancelled"));
    assert!(!env.sink.payloads("evt.tests.progress").is_empty(), "progress events were emitted");
}
