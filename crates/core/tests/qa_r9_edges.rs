//! QA round 9 edge-case tests (#17 Angular e2e generation / Playwright run /
//! failure screenshot).
//!
//! Complements `crates/core/tests/angular_e2e.rs` with the boundaries it does
//! not pin directly:
//!  - selection limits at the exact edge (20 flows accepted, 80-char name and
//!    2000-char description accepted, trimmed URL accepted) plus duplicate file
//!    slugs from names that only collide after the 40-character slug cut or
//!    after punctuation-only names collapse to `flow`;
//!  - generated-file path attempts (`e2e/../…`, `.git`, absolute/drive paths,
//!    invalid slugs) rejected all-or-nothing, case-insensitive skip/only/fixme
//!    directives blocked, an innocent `test.step('skip link', …)` accepted, and
//!    an existing Playwright config never overwritten;
//!  - the E-32 write still completes when Playwright is unavailable (or another
//!    test run is active): files written + snapshot + `approved_written`,
//!    approval `executed`, `result.run_start_error` recorded, no run row;
//!    `tests.run angular_e2e` then returns the typed `PLAYWRIGHT_UNAVAILABLE`
//!    error and works once Playwright resolves; `runtime.stopAll` cancels a
//!    live e2e run;
//!  - `tests.screenshot` reads only `<appdata>/runs/<run_id>/shots/` of the
//!    result's own run (a decoy in another run directory is never read) and
//!    accepts a file of exactly 5 MiB while 5 MiB + 1 byte is
//!    `TEST_SCREENSHOT_TOO_LARGE`.
//!
//! No real AI provider, network, Node, Playwright or browser runs here.

mod support;

use base64::Engine as _;
use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_testkit::sidecar::E2eDiscovery;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use support::*;

const ANGULAR_JSON: &str = r#"{ "projects": { "siparis-app": { "root": "", "targets": { "test": { "builder": "@angular/build:unit-test" } } } } }"#;
const BASE_URL: &str = "https://staging.example.com";

const SPEC: &str = r#"import { test, expect } from '@playwright/test';

test('Sipariş listesi', async ({ page }) => {
  await test.step('listeyi aç', async () => {
    await page.goto('/');
    await expect(page.getByText('Siparişler')).toBeVisible();
  });
});
"#;

const E2E_CONFIG: &str = r#"import { defineConfig, devices } from '@playwright/test';

export default defineConfig({
  testDir: './e2e',
  use: { baseURL: 'https://staging.example.com', trace: 'retain-on-failure' },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
});
"#;

const MAX_SCREENSHOT_BYTES: usize = 5 * 1024 * 1024;

fn write_ws_file(env: &TestEnv, rel: &str, content: &str) {
    let path = env.workspace.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn angular_workspace(env: &TestEnv) {
    write_ws_file(env, "angular.json", ANGULAR_JSON);
    write_ws_file(
        env,
        "package.json",
        r#"{ "name": "siparis-app", "dependencies": { "@angular/core": "^22.1.0" } }"#,
    );
    write_ws_file(env, "src/main.ts", "import { bootstrapApplication } from '@angular/platform-browser';\n");
    write_ws_file(env, "src/app/app.ts", "export class AppComponent { selector = 'app-root'; }\n");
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

fn one_flow(name: &str, description: &str) -> Value {
    json!([{ "name": name, "description": description }])
}

fn selection(flows: Value) -> Value {
    json!({ "base_url": BASE_URL, "flows": flows })
}

fn prepare(env: &TestEnv, selection: Value) -> Value {
    ok(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "angular_e2e", "selection": selection }),
    ))
}

fn prepare_error(env: &TestEnv, selection: Value) -> duyarga_contract::ApiError {
    err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "angular_e2e", "selection": selection }),
    ))
}

fn e2e_output(files: &[(&str, &str)]) -> String {
    json!({
        "summary": "Seçilen akış için Playwright testi üretildi",
        "files": files
            .iter()
            .map(|(path, content)| json!({ "path": path, "content": content }))
            .collect::<Vec<_>>(),
    })
    .to_string()
}

fn propose_and_decide(env: &TestEnv, output: String) -> duyarga_contract::Response {
    let prepared = prepare(env, selection(one_flow("Sipariş listesi", "Kullanıcı sipariş listesini görür")));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(output);
    env.engine.call("ai.decide", json!({ "ai_call_id": call_id, "decision": "approve" }))
}

fn set_supported_e2e(env: &TestEnv) {
    env.sidecar.set_e2e_discovery(E2eDiscovery {
        supported: true,
        config_path: Some("playwright.config.ts".into()),
        reason: None,
    });
}

// ---------------------------------------------------------------------------
// 1. selection boundaries
// ---------------------------------------------------------------------------

#[test]
fn e2e_selection_limits_accept_the_edge_and_reject_slug_collisions() {
    let env = TestEnv::new("qa-r9-select", None);
    angular_workspace(&env);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    // 20 flows (the upper bound) are accepted and all of them reach the manifest.
    let flows20: Vec<Value> = (0..20)
        .map(|i| json!({ "name": format!("Akış {i:02}"), "description": format!("Açıklama {i:02}") }))
        .collect();
    let prepared = prepare(&env, selection(json!(flows20)));
    assert_eq!(prepared["status"], "awaiting_approval", "20 flows is within 1..=20");
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let manifest = env.ai_call(&call_id).context_manifest_json;
    for i in 0..20 {
        assert!(
            manifest.contains(&format!("Akış {i:02}")),
            "flow {i:02} missing from the manifest"
        );
    }
    assert!(!manifest.contains("Akış 20"), "no 21st flow in the manifest");
    ok(env.engine.call("ai.decide", json!({ "ai_call_id": call_id, "decision": "deny" })));
    assert_eq!(env.transport.request_count(), 0);

    // Exact character limits: name 80 chars, description 2000 chars (with \n and \t allowed).
    let name80 = "ş".repeat(80);
    let desc2000 = format!("{}\n\t{}", "d".repeat(1980), "e".repeat(18));
    assert_eq!(desc2000.chars().count(), 2000);
    let prepared = prepare(&env, selection(one_flow(&name80, &desc2000)));
    assert_eq!(prepared["status"], "awaiting_approval", "80-char name + 2000-char description accepted");
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    ok(env.engine.call("ai.decide", json!({ "ai_call_id": call_id, "decision": "deny" })));

    // One more character on either field is rejected with the field/index/reason.
    let error = prepare_error(&env, selection(one_flow(&"ş".repeat(81), "Açıklama")));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    let details = error.details.unwrap();
    assert_eq!(details["field"], "selection.flows");
    assert_eq!(details["reason"], "invalid_name");
    assert_eq!(details["index"], 0);
    let error = prepare_error(&env, selection(one_flow("Akış", &"d".repeat(2001))));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    let details = error.details.unwrap();
    assert_eq!(details["field"], "selection.flows");
    assert_eq!(details["reason"], "invalid_description");
    assert_eq!(details["index"], 0);

    // URL variants: http and https with a path/port are accepted; the stored
    // base_url is trimmed.
    let prepared = prepare(
        &env,
        json!({
            "base_url": "  http://localhost:4200  ",
            "flows": one_flow("Giriş", "Kullanıcı giriş yapar")
        }),
    );
    assert_eq!(prepared["status"], "awaiting_approval");
    let base_url_item = prepared["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["key"] == "base_url")
        .unwrap();
    assert_eq!(base_url_item["preview"], "http://localhost:4200", "base_url is trimmed");
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    ok(env.engine.call("ai.decide", json!({ "ai_call_id": call_id, "decision": "deny" })));

    let prepared = prepare(
        &env,
        json!({
            "base_url": "https://staging.example.com/siparis/liste?x=1",
            "flows": one_flow("Derin bağlantı", "Kullanıcı liste sayfasını açar")
        }),
    );
    assert_eq!(prepared["status"], "awaiting_approval", "https URL with path + query accepted");
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    ok(env.engine.call("ai.decide", json!({ "ai_call_id": call_id, "decision": "deny" })));

    for bad_url in ["http://", "//localhost:4200", "file:///C:/x", "javascript:alert(1)"] {
        let error = prepare_error(
            &env,
            json!({ "base_url": bad_url, "flows": one_flow("Giriş", "Kullanıcı giriş yapar") }),
        );
        assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams, "{bad_url}");
        let details = error.details.unwrap();
        assert_eq!(details["field"], "selection.base_url", "{bad_url}");
        assert_eq!(details["reason"], "invalid_url", "{bad_url}");
    }

    // Slug collision after the 40-character cut: both names share the same
    // first 40 characters, so the generated spec file name would be identical.
    let long_a = format!("{} bir", "a".repeat(40));
    let long_b = format!("{} iki", "a".repeat(40));
    let error = prepare_error(
        &env,
        selection(json!([
            { "name": long_a, "description": "İlk akış" },
            { "name": long_b, "description": "İkinci akış" }
        ])),
    );
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    let details = error.details.unwrap();
    assert_eq!(details["field"], "selection.flows");
    assert_eq!(details["reason"], "duplicate_flow");
    assert_eq!(details["index"], 1);

    // Punctuation-only names collapse to the fallback slug `flow`: one is fine,
    // two collide.
    let prepared = prepare(&env, selection(one_flow("!!!", "Sadece noktalama")));
    assert_eq!(prepared["status"], "awaiting_approval", "a punctuation-only name falls back to `flow`");
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    ok(env.engine.call("ai.decide", json!({ "ai_call_id": call_id, "decision": "deny" })));
    let error = prepare_error(
        &env,
        selection(json!([
            { "name": "!!!", "description": "Bir" },
            { "name": "???", "description": "İki" }
        ])),
    );
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    let details = error.details.unwrap();
    assert_eq!(details["reason"], "duplicate_flow");
    assert_eq!(details["index"], 1);

    // Nothing was written and no AI request was sent by any prepare/deny above.
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(count_rows(&env, "generated_tests"), 0);
    assert_eq!(count_rows(&env, "approvals"), 0);
    assert_eq!(snapshot_workspace(&env.workspace), before);
}

// ---------------------------------------------------------------------------
// 2. proposal paths, directives and existing config
// ---------------------------------------------------------------------------

#[test]
fn e2e_proposal_paths_and_directives_are_guarded_all_or_nothing() {
    let env = TestEnv::new("qa-r9-proposal", None);
    angular_workspace(&env);
    // An existing project config is never overwritten; spec-only proposals are fine.
    write_ws_file(&env, "playwright.config.ts", "// mevcut proje yapılandırması\nexport default {};\n");
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    // (a) Replacing the existing config is guard-blocked.
    let error = err(propose_and_decide(
        &env,
        e2e_output(&[
            ("e2e/siparis-listesi.spec.ts", SPEC),
            ("playwright.config.ts", E2E_CONFIG),
        ]),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::FixGuardBlocked, "{error:?}");
    let details = error.details.unwrap();
    assert_eq!(details["reason"], "test_guard_blocked");
    assert_eq!(details["guard_result"], "blocked_test_removal_or_skip");
    assert_eq!(details["files"], json!(["playwright.config.ts"]));
    assert_eq!(count_rows(&env, "generated_tests"), 0);
    assert_eq!(snapshot_workspace(&env.workspace), before);

    // (b) Unsafe or invalid spec paths are bad responses (never written).
    let long_slug = format!("e2e/{}.spec.ts", "a".repeat(65));
    let mut bad_paths = vec![
        "e2e/../escape.spec.ts".to_string(),
        "e2e/.git/x.spec.ts".to_string(),
        "/e2e/x.spec.ts".to_string(),
        "C:/e2e/x.spec.ts".to_string(),
        "e2e/Abc.spec.ts".to_string(),
        "e2e/a--b.spec.ts".to_string(),
        "e2e/-a.spec.ts".to_string(),
        "e2e/a-.spec.ts".to_string(),
        long_slug,
    ];
    bad_paths.push("e2e/x.spec.js".to_string());
    for path in &bad_paths {
        let error = err(propose_and_decide(&env, e2e_output(&[(path.as_str(), SPEC)])));
        assert_eq!(
            error.code,
            duyarga_contract::ErrorCode::TestGenerationBadResponse,
            "path {path}: {error:?}"
        );
        assert_eq!(count_rows(&env, "generated_tests"), 0, "path {path} created no proposal");
        assert_eq!(snapshot_workspace(&env.workspace), before, "path {path} wrote nothing");
    }

    // (c) Skip/only/fixme directives are blocked case-insensitively, also with
    // spaces around the dot and on describe blocks.
    for extra in [
        "test.skip('atlanan', async () => {});",
        "TEST.SKIP('atlanan', async () => {});",
        "test . only ('tek', async () => {});",
        "test.describe.skip('grup', () => {});",
        "test.describe.only('grup', () => {});",
        "test.fixme('bozuk', async () => {});",
    ] {
        let content = format!("{SPEC}\n{extra}\n");
        let error = err(propose_and_decide(&env, e2e_output(&[("e2e/akis.spec.ts", &content)])));
        assert_eq!(error.code, duyarga_contract::ErrorCode::FixGuardBlocked, "{extra}");
        let details = error.details.unwrap();
        assert_eq!(details["reason"], "test_guard_blocked", "{extra}");
        assert_eq!(details["guard_result"], "blocked_test_removal_or_skip", "{extra}");
        assert_eq!(details["files"], json!(["e2e/akis.spec.ts"]), "{extra}");
        assert_eq!(count_rows(&env, "generated_tests"), 0, "{extra}");
        assert_eq!(snapshot_workspace(&env.workspace), before, "{extra}");
    }

    // (d) The word "skip" in an ordinary step title/comment is not a directive.
    let innocent = SPEC.replace("await page.goto('/');", "// skip link yok\n    await page.goto('/');\n  });\n  await test.step('skip link yok', async () => {\n    await page.goto('/#kayit');");
    let approved = ok(propose_and_decide(&env, e2e_output(&[("e2e/siparis-listesi.spec.ts", &innocent)])));
    assert_eq!(approved["status"], "succeeded", "{approved:?}");
    assert_eq!(approved["guard_result"], "ok");
    let generated_id = approved["generated_test_id"].as_str().unwrap().to_string();
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen["state"], "proposed");
    assert_eq!(gen["files"].as_array().unwrap().len(), 1, "no config proposed when one already exists");
    assert_eq!(gen["files"][0]["path"], "e2e/siparis-listesi.spec.ts");
    assert_eq!(snapshot_workspace(&env.workspace), before, "approving a proposal still writes nothing");
}

// ---------------------------------------------------------------------------
// 3. auto run without Playwright / during an active run; stopAll on e2e
// ---------------------------------------------------------------------------

#[test]
fn e2e_write_completes_when_playwright_or_the_run_slot_is_unavailable_and_stopall_cancels_e2e() {
    let env = TestEnv::new("qa-r9-run-slot", None);
    angular_workspace(&env);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    // First proposal: 1 spec + generated config (no existing config).
    let prepared = prepare(&env, selection(one_flow("Sipariş listesi", "Kullanıcı sipariş listesini görür")));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(e2e_output(&[
        ("e2e/siparis-listesi.spec.ts", SPEC),
        ("playwright.config.ts", E2E_CONFIG),
    ]));
    let decided = ok(env.engine.call("ai.decide", json!({ "ai_call_id": call_id, "decision": "approve" })));
    let generated_id = decided["generated_test_id"].as_str().unwrap().to_string();
    let write = ok(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id, "client_request_id": "qa-r9-write-1" }),
    ));
    let approval_id = write["approval_id"].as_str().unwrap().to_string();

    // Playwright is not resolvable (fake sidecar default: NO_PLAYWRIGHT). The
    // write still completes; the automatic run start failure is recorded.
    let outcome = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(outcome["approval"]["status"], "executed");
    assert_eq!(outcome["generated_test_id"], generated_id.as_str());
    assert!(outcome["test_run_id"].is_null(), "no run row when Playwright is unavailable");
    let approval = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(approval["status"], "executed");
    let result = &approval["result"];
    assert_eq!(result["run_start_error"], "PLAYWRIGHT_UNAVAILABLE", "recorded start error: {result}");
    assert!(result["test_run_id"].is_null());
    assert_eq!(result["test_project"], "playwright.config.ts");
    assert_eq!(result["files_written"], 2);
    assert!(!result["snapshot_id"].as_str().unwrap().is_empty());

    // Files, snapshot and proposal state are all complete; no run/result rows.
    assert_eq!(fs::read_to_string(env.workspace.join("e2e/siparis-listesi.spec.ts")).unwrap(), SPEC);
    assert_eq!(fs::read_to_string(env.workspace.join("playwright.config.ts")).unwrap(), E2E_CONFIG);
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen["state"], "approved_written");
    assert!(gen["run_id"].is_null());
    let snapshot_id = gen["snapshot_id"].as_str().unwrap().to_string();
    let snapshot_purpose: String = {
        let db = env.db();
        let conn = db.conn();
        conn.query_row("SELECT purpose FROM snapshots WHERE id = ?1", [&snapshot_id], |r| r.get(0)).unwrap()
    };
    assert_eq!(snapshot_purpose, "test_write");
    assert_eq!(count_rows(&env, "test_runs"), 0);
    assert_eq!(count_rows(&env, "test_results"), 0);
    assert_eq!(env.sidecar.e2e_requests().len(), 0);
    let mut after_write = before.clone();
    after_write.insert("e2e/siparis-listesi.spec.ts".into(), SPEC.as_bytes().to_vec());
    after_write.insert("playwright.config.ts".into(), E2E_CONFIG.as_bytes().to_vec());
    assert_eq!(snapshot_workspace(&env.workspace), after_write);

    // Manual run is refused with the typed PLAYWRIGHT_UNAVAILABLE error (no row).
    let error = err(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::PlaywrightUnavailable);
    let details = error.details.clone().unwrap();
    assert_eq!(details["framework"], "angular_e2e");
    assert_eq!(details["reason"], "NO_PLAYWRIGHT");
    assert_eq!(details["supported_frameworks"], json!(["dotnet", "angular"]));
    assert_eq!(details["supported_label"], ".NET/C# + Angular/TypeScript");
    assert!(error.message.contains(".NET/C# + Angular/TypeScript"));
    assert_eq!(count_rows(&env, "test_runs"), 0);

    // A second approval attempt cannot write or run again.
    let error = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::ApprovalAlreadyDecided);

    // Playwright now resolves: a manual e2e run starts and persists its results.
    set_supported_e2e(&env);
    let mut passed = test_result(TestFramework::AngularE2e, "e2e/siparis-listesi.spec.ts > Sipariş listesi", TestOutcome::Passed);
    passed.name = "Sipariş listesi".into();
    let mut failed = test_result(
        TestFramework::AngularE2e,
        "e2e/siparis-listesi.spec.ts > Sepet adımı",
        TestOutcome::Failed,
    );
    failed.name = "Sepet adımı".into();
    failed.failure_message = Some("expect(locator).toBeVisible() failed".into());
    failed.location_file = Some("e2e/siparis-listesi.spec.ts".into());
    failed.location_line = Some(9);
    failed.remaining_steps = Some(vec!["Sepeti aç".into(), "Sepet adımı".into()]);
    env.sidecar.push_e2e(FakeSidecarReply::Outcome(completed_sidecar(vec![passed, failed])));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    let manual_run = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &manual_run);
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["run"]["framework"], "angular_e2e");
    assert_eq!(detail["run"]["trigger"], "manual");
    assert_eq!(detail["run"]["target"], "playwright.config.ts");
    assert_eq!(detail["run"]["totals_total"], 2);
    assert_eq!(detail["run"]["totals_passed"], 1);
    assert_eq!(detail["run"]["totals_failed"], 1);
    let rows = detail["results"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert!(row.get("is_generated").map_or(true, Value::is_null), "manual run is not generated: {row}");
    }
    let failed_row = rows.iter().find(|r| r["status"] == "failed").unwrap();
    assert_eq!(failed_row["remaining_steps"], json!(["Sepeti aç", "Sepet adımı"]));

    // While that e2e run slot is free, start a live manual run (blocks until
    // cancelled). During it, a second E-32 approval writes its file but records
    // TEST_RUN_ALREADY_RUNNING as the run start error; stopAll then cancels the
    // live e2e run.
    env.sidecar.push_e2e(FakeSidecarReply::BlockUntilCancelled);
    let live = ok(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    let live_run = live["run"]["id"].as_str().unwrap().to_string();
    assert_eq!(live["run"]["status"], "running");

    let prepared = prepare(&env, selection(one_flow("Sepet akışı", "Kullanıcı sepeti açar")));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let second_spec = SPEC.replace("Sipariş listesi", "Sepet akışı");
    env.transport.push_text(e2e_output(&[("e2e/sepet-akisi.spec.ts", &second_spec)]));
    let decided = ok(env.engine.call("ai.decide", json!({ "ai_call_id": call_id, "decision": "approve" })));
    let second_generated = decided["generated_test_id"].as_str().unwrap().to_string();
    let write = ok(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": second_generated, "client_request_id": "qa-r9-write-2" }),
    ));
    let second_approval = write["approval_id"].as_str().unwrap().to_string();
    let outcome = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": second_approval, "decision": "approve" }),
    ));
    assert_eq!(outcome["approval"]["status"], "executed");
    assert!(outcome["test_run_id"].is_null(), "an active run blocks the automatic e2e run");
    let approval2 = ok(env.engine.call("approvals.get", json!({ "approval_id": second_approval })));
    assert_eq!(
        approval2["result"]["run_start_error"], "TEST_RUN_ALREADY_RUNNING",
        "the busy slot is recorded honestly: {}",
        approval2["result"]
    );
    assert_eq!(approval2["result"]["files_written"], 1);
    assert_eq!(fs::read_to_string(env.workspace.join("e2e/sepet-akisi.spec.ts")).unwrap(), second_spec);
    let gen2 = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": second_generated })));
    assert_eq!(gen2["state"], "approved_written");
    assert!(gen2["run_id"].is_null());

    let stop = ok(env.engine.call("runtime.stopAll", json!({})));
    assert_eq!(stop["cancelled_test_run_ids"], json!([live_run.as_str()]));
    assert!(env.sidecar.cancelled().contains(&live_run), "runner.cancel is sent by stopAll");
    let stopped = wait_run(&env.engine, &live_run);
    assert_eq!(stopped["run"]["status"], "cancelled");
    assert_eq!(stopped["results"], json!([]));
    assert_eq!(count_rows(&env, "test_runs"), 2, "only the two manual runs exist");
    assert_eq!(
        env.sidecar.e2e_requests().len(),
        2,
        "only the two started manual runs reached runner.runE2e; blocked approvals never spawn a run"
    );
    assert_eq!(env.transport.request_count(), 2, "two approved generation requests");
}

// ---------------------------------------------------------------------------
// 4. screenshot path boundary + exact 5 MiB
// ---------------------------------------------------------------------------

#[test]
fn e2e_screenshot_reads_only_the_results_own_run_and_accepts_exactly_five_mib() {
    let env = TestEnv::new("qa-r9-shot", None);
    angular_workspace(&env);
    set_supported_e2e(&env);

    let mut failed = test_result(
        TestFramework::AngularE2e,
        "e2e/a.spec.ts > A kalır",
        TestOutcome::Failed,
    );
    failed.name = "A kalır".into();
    failed.failure_message = Some("boom".into());
    failed.screenshot_path = Some("shots/exact.png".into());
    let mut skipped = test_result(
        TestFramework::AngularE2e,
        "e2e/a.spec.ts > B atlanır",
        TestOutcome::Skipped,
    );
    skipped.name = "B atlanır".into();
    env.sidecar.push_e2e(FakeSidecarReply::Outcome(completed_sidecar(vec![failed, skipped])));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    let results = detail["results"].as_array().unwrap();
    let failed_id = results.iter().find(|r| r["status"] == "failed").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let skipped_id = results.iter().find(|r| r["status"] == "skipped").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // A decoy file with the same relative path in ANOTHER run's directory is
    // never read: the lookup is rooted at `<appdata>/runs/<result.run_id>/`.
    let decoy_dir = env.data_dir.join("runs").join("other-run").join("shots");
    fs::create_dir_all(&decoy_dir).unwrap();
    fs::write(decoy_dir.join("exact.png"), b"decoy-not-the-screenshot").unwrap();
    let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": failed_id })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestScreenshotNotFound);
    assert_eq!(error.details.unwrap()["reason"], "missing");
    assert_eq!(fs::read(decoy_dir.join("exact.png")).unwrap(), b"decoy-not-the-screenshot");

    // The skipped result has no screenshot path at all.
    let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": skipped_id })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestScreenshotNotFound);
    assert_eq!(error.details.unwrap()["reason"], "no_screenshot");

    // Exactly 5 MiB is accepted (the limit is inclusive).
    let shots_dir = env.data_dir.join("runs").join(&run_id).join("shots");
    fs::create_dir_all(&shots_dir).unwrap();
    let exact_path = shots_dir.join("exact.png");
    let exact = vec![0x5Au8; MAX_SCREENSHOT_BYTES];
    fs::write(&exact_path, &exact).unwrap();
    let shot = ok(env.engine.call("tests.screenshot", json!({ "test_result_id": failed_id })));
    assert_eq!(shot["test_result_id"], failed_id.as_str());
    assert_eq!(shot["mime"], "image/png");
    assert_eq!(shot["bytes"], MAX_SCREENSHOT_BYTES as u64);
    let data_url = shot["data_url"].as_str().unwrap();
    let encoded = data_url.strip_prefix("data:image/png;base64,").expect("png data URL prefix");
    assert_eq!(encoded.len(), (MAX_SCREENSHOT_BYTES + 2) / 3 * 4, "standard padded base64 length");
    let decoded = base64::engine::general_purpose::STANDARD.decode(encoded).unwrap();
    assert_eq!(decoded.len(), MAX_SCREENSHOT_BYTES);
    assert!(decoded.iter().all(|b| *b == 0x5A), "the exact stored bytes are returned");
    assert_eq!(fs::read(&exact_path).unwrap(), exact, "the stored file is never modified");

    // One byte more is TEST_SCREENSHOT_TOO_LARGE with the size details.
    let too_big_len = MAX_SCREENSHOT_BYTES + 1;
    fs::write(&exact_path, vec![0x5Au8; too_big_len]).unwrap();
    let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": failed_id })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestScreenshotTooLarge);
    let details = error.details.unwrap();
    assert_eq!(details["test_result_id"], failed_id.as_str());
    assert_eq!(details["bytes"], too_big_len as u64);
    assert_eq!(details["max_bytes"], MAX_SCREENSHOT_BYTES as u64);

    // Back to exactly 5 MiB: readable again.
    fs::write(&exact_path, &exact).unwrap();
    let again = ok(env.engine.call("tests.screenshot", json!({ "test_result_id": failed_id })));
    assert_eq!(again["bytes"], MAX_SCREENSHOT_BYTES as u64);
    assert_eq!(again["data_url"], data_url);
}
