//! Core integration tests for #17: Angular UI/e2e (Playwright) test generation,
//! the generated-files approval (`test_write` + automatic `angular_e2e` run),
//! manual e2e runs, the failure-screenshot command and the report evidence.
//! No real AI provider, network, CLI, `dotnet`, `node`, Playwright or browser
//! process is used: the harness injects the fake transport/CLI/probe/runners
//! and the fake sidecar (including `runner.discoverE2e` / `runner.runE2e`).

mod support;

use base64::Engine as _;
use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_store::repos::{generated as generated_repo, snapshots as snapshots_repo};
use duyarga_testkit::model::{RunTotals, TestResultData};
use duyarga_testkit::sidecar::{E2eDiscovery, RunUnitOutcome, SidecarStatus};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use support::{
    completed_sidecar, connect_openai, err, grant_privacy, ok, test_result, FakeSidecarReply, TestEnv,
};

const ANGULAR_JSON: &str = r#"{ "projects": { "siparis-app": { "root": "", "targets": { "test": { "builder": "@angular/build:unit-test" } } } } }"#;

const SPEC_LIST: &str = r#"import { test, expect } from '@playwright/test';

test('Sipariş listesi', async ({ page }) => {
  await test.step('listeyi aç', async () => {
    await page.goto('/');
    await expect(page.getByText('Siparişler')).toBeVisible();
  });
});
"#;

const SPEC_DETAIL: &str = r#"import { test, expect } from '@playwright/test';

test('Sipariş detayı', async ({ page }) => {
  await test.step('detayı aç', async () => {
    await page.goto('/');
    await page.getByText('Siparişler').first().click();
    await expect(page.getByRole('heading', { name: 'Sipariş detayı' })).toBeVisible();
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

fn e2e_workspace(env: &TestEnv) {
    write_ws_file(env, "angular.json", ANGULAR_JSON);
    write_ws_file(
        env,
        "package.json",
        r#"{ "name": "siparis-app", "dependencies": { "@angular/core": "^22.1.0" } }"#,
    );
    write_ws_file(env, "src/main.ts", "import { bootstrapApplication } from '@angular/platform-browser';\n");
    write_ws_file(
        env,
        "src/app/app.ts",
        "export class AppComponent { selector = 'app-root'; }\n",
    );
    setup_workspace(env);
}

fn connect_ai(env: &TestEnv) {
    connect_openai(env);
    env.transport.clear_requests();
}

fn e2e_selection() -> Value {
    json!({
        "base_url": "https://staging.example.com",
        "flows": [
            { "name": "Sipariş listesi", "description": "Giriş yapan kullanıcı sipariş listesini görür" },
            { "name": "Sipariş detayı", "description": "Siparişe tıklayınca detay açılır" }
        ]
    })
}

fn e2e_output(files: &[(&str, &str)]) -> String {
    json!({
        "summary": "Seçilen akışlar için Playwright testleri üretildi",
        "files": files
            .iter()
            .map(|(path, content)| json!({ "path": path, "content": content }))
            .collect::<Vec<_>>(),
    })
    .to_string()
}

fn full_e2e_output() -> String {
    e2e_output(&[
        ("e2e/siparis-listesi.spec.ts", SPEC_LIST),
        ("e2e/siparis-detayi.spec.ts", SPEC_DETAIL),
        ("playwright.config.ts", E2E_CONFIG),
    ])
}

fn prepare_e2e(env: &TestEnv, selection: Value) -> Value {
    ok(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "angular_e2e", "selection": selection }),
    ))
}

fn decide_ai(env: &TestEnv, ai_call_id: &str) -> Value {
    ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": ai_call_id, "decision": "approve" }),
    ))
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

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let conn = db.conn();
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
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

fn e2e_result(key: &str, name: &str, outcome: TestOutcome) -> TestResultData {
    let mut result = test_result(TestFramework::AngularE2e, key, outcome);
    result.name = name.to_string();
    result
}

fn e2e_outcome(results: Vec<TestResultData>) -> RunUnitOutcome {
    completed_sidecar(results)
}

fn set_supported_e2e(env: &TestEnv) {
    env.sidecar.set_e2e_discovery(E2eDiscovery {
        supported: true,
        config_path: Some("playwright.config.ts".into()),
        reason: None,
    });
}

// ---------------------------------------------------------------------------
// prepare: validation, workspace kind, AI connection, E-13 manifest
// ---------------------------------------------------------------------------

#[test]
fn generate_prepare_validates_e2e_selection_and_requires_an_angular_workspace() {
    let env = TestEnv::new("e2e-validate", None);
    grant_privacy(&env.engine);
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));

    // A workspace without angular.json is rejected as unsupported (not Angular),
    // naming the supported first set; nothing is recorded or sent.
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "angular_e2e", "selection": e2e_selection() }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestFrameworkUnsupported);
    let details = error.details.unwrap();
    assert_eq!(details["framework"], "angular_e2e");
    assert_eq!(details["target"], "angular_e2e");
    assert_eq!(details["reason"], "not_angular");
    assert_eq!(details["supported_frameworks"], json!(["dotnet", "angular"]));
    assert_eq!(details["supported_label"], ".NET/C# + Angular/TypeScript");
    assert!(error.message.contains(".NET/C# + Angular/TypeScript"));
    assert_eq!(count_rows(&env, "ai_calls"), 0);
    assert_eq!(count_rows(&env, "generated_tests"), 0);

    // Now an Angular workspace, but no AI connection: AI key missing, no rows.
    e2e_workspace(&env);
    let before = snapshot_workspace(&env.workspace);
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "angular_e2e", "selection": e2e_selection() }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::AiKeyMissing);
    let details = error.details.unwrap();
    assert!(details.get("provider").map(|v| v.is_null()).unwrap_or(true));
    assert_eq!(count_rows(&env, "ai_calls"), 0);
    assert_eq!(count_rows(&env, "generated_tests"), 0);
    assert_eq!(snapshot_workspace(&env.workspace), before);

    // Invalid selections are rejected field-by-field before any AI call.
    connect_ai(&env);
    let ai_calls_before = count_rows(&env, "ai_calls");

    let mut s = e2e_selection();
    s.as_object_mut().unwrap().remove("base_url");
    expect_invalid(&env, "angular_e2e", s, "selection.base_url", "required");

    let mut s = e2e_selection();
    s["base_url"] = json!("   ");
    expect_invalid(&env, "angular_e2e", s, "selection.base_url", "required");

    for bad_url in [
        "/relative",
        "ftp://example.com",
        "https://",
        "https://user:pw@example.com",
        "https://example.com:99999",
        "https://exa mple.com",
    ] {
        let mut s = e2e_selection();
        s["base_url"] = json!(bad_url);
        expect_invalid(&env, "angular_e2e", s, "selection.base_url", "invalid_url");
    }

    let mut s = e2e_selection();
    s.as_object_mut().unwrap().remove("flows");
    expect_invalid(&env, "angular_e2e", s, "selection.flows", "empty_flows");

    let mut s = e2e_selection();
    s["flows"] = json!([]);
    expect_invalid(&env, "angular_e2e", s, "selection.flows", "empty_flows");

    let many: Vec<Value> = (0..21)
        .map(|i| json!({ "name": format!("Akış {i}"), "description": "Açıklama" }))
        .collect();
    let mut s = e2e_selection();
    s["flows"] = json!(many);
    expect_invalid(&env, "angular_e2e", s, "selection.flows", "too_many_flows");

    for bad_name in ["   ".to_string(), "a".repeat(81), "iki\nsatır".to_string()] {
        let mut s = e2e_selection();
        s["flows"][0]["name"] = json!(bad_name);
        expect_invalid(&env, "angular_e2e", s, "selection.flows", "invalid_name");
    }
    for bad_description in ["   ".to_string(), "b".repeat(2001), "kontrol\u{0007}karakteri".to_string()] {
        let mut s = e2e_selection();
        s["flows"][0]["description"] = json!(bad_description);
        expect_invalid(&env, "angular_e2e", s, "selection.flows", "invalid_description");
    }

    // Duplicate slugs: "Sipariş listesi" and "Siparis listesi" both map to siparis-listesi.
    let mut s = e2e_selection();
    s["flows"] = json!([
        { "name": "Sipariş listesi", "description": "İlk akış" },
        { "name": "Siparis listesi", "description": "İkinci akış" }
    ]);
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "angular_e2e", "selection": s }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    let details = error.details.unwrap();
    assert_eq!(details["field"], "selection.flows");
    assert_eq!(details["reason"], "duplicate_flow");
    assert_eq!(details["index"], 1);

    // .NET-only fields are rejected for angular_e2e (with their field names).
    for (field, value) in [
        ("endpoints", json!([{ "method": "GET", "path": "/api/orders" }])),
        ("modules", json!([{ "name": "Orders" }])),
        ("project", json!("tests/T/T.csproj")),
        ("test_env_url", json!("https://staging.example.com")),
    ] {
        let mut s = e2e_selection();
        s[field] = value;
        expect_invalid(&env, "angular_e2e", s, &format!("selection.{field}"), "not_supported_for_target");
    }

    // e2e-only fields are rejected for the dotnet target.
    let mut s = e2e_selection();
    s["modules"] = json!([{ "name": "Orders" }]);
    expect_invalid(&env, "dotnet", s, "selection.base_url", "not_supported_for_target");
    let mut s = e2e_selection();
    s["modules"] = json!([{ "name": "Orders" }]);
    s.as_object_mut().unwrap().remove("base_url");
    expect_invalid(&env, "dotnet", s, "selection.flows", "not_supported_for_target");

    // No AI call row, no provider request and no workspace change from any invalid attempt.
    assert_eq!(count_rows(&env, "ai_calls"), ai_calls_before);
    assert_eq!(count_rows(&env, "generated_tests"), 0);
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(snapshot_workspace(&env.workspace), before);
}

fn expect_invalid(env: &TestEnv, target: &str, selection: Value, field: &str, reason: &str) {
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": target, "selection": selection }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams, "{field}/{reason}: {error:?}");
    let details = error.details.expect("error details");
    assert_eq!(details["field"], field, "{reason}: {details}");
    assert_eq!(details["reason"], reason, "{field}: {details}");
}

#[test]
fn prepare_builds_the_e13_manifest_for_angular_e2e_flows_and_stays_idempotent() {
    let env = TestEnv::new("e2e-manifest", None);
    e2e_workspace(&env);
    write_ws_file(&env, "e2e/existing.spec.ts", SPEC_LIST);
    // A mixed workspace (also a .NET test project) lets the cross-target
    // client_request_id check run past the .NET workspace detection.
    write_ws_file(
        &env,
        "tests/T/T.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup><ItemGroup><PackageReference Include="xunit" Version="2.9.0" /></ItemGroup></Project>"#,
    );
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    let sel = e2e_selection();
    let prepared = ok(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "angular_e2e", "selection": sel, "client_request_id": "e2e-req-1" }),
    ));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["status"], "awaiting_approval");
    assert_eq!(prepared["connection_kind"], "byok");
    assert_eq!(prepared["provider"], "openai");
    assert_eq!(prepared["provider_label"], "OpenAI");
    assert_eq!(prepared["context_hash"].as_str().unwrap().len(), 64);
    assert!(prepared["context_bytes"].as_u64().unwrap() > 0);

    let items = prepared["items"].as_array().unwrap();
    let by_key: BTreeMap<&str, &Value> = items.iter().map(|i| (i["key"].as_str().unwrap(), i)).collect();
    for key in [
        "instruction",
        "target_kind",
        "target",
        "base_url",
        "flows",
        "angular_json",
        "package_json",
        "src_files",
        "app_file_1",
        "e2e_existing",
    ] {
        assert!(by_key.contains_key(key), "manifest missing item {key}: {items:?}");
    }
    for item in items {
        assert!(item.get("content").is_none(), "public manifest item must not expose content");
        let preview = item["preview"].as_str().unwrap();
        assert!(preview.chars().count() <= 401, "preview of {} is bounded", item["key"]);
        assert_eq!(item["sha256"].as_str().unwrap().len(), 64);
        assert!(item["bytes"].as_u64().unwrap() > 0);
    }
    assert_eq!(by_key["target_kind"]["preview"], "angular_e2e");
    assert_eq!(by_key["target_kind"]["kind"], "target");
    assert!(by_key["target"]["preview"].as_str().unwrap().contains("Angular/TypeScript e2e"));
    assert!(by_key["target"]["preview"].as_str().unwrap().contains("Playwright"));
    assert_eq!(by_key["base_url"]["preview"], "https://staging.example.com");
    assert_eq!(by_key["base_url"]["label"], "Uygulama başlangıç adresi");
    let flows_preview = by_key["flows"]["preview"].as_str().unwrap();
    assert!(flows_preview.contains("Sipariş listesi"), "flows preview: {flows_preview}");
    assert!(flows_preview.contains("Sipariş detayı"), "flows preview: {flows_preview}");
    assert!(by_key["instruction"]["preview"].as_str().unwrap().contains("Angular/TypeScript e2e"));
    assert!(by_key["instruction"]["preview"].as_str().unwrap().contains("Playwright"));
    assert!(by_key["angular_json"]["preview"].as_str().unwrap().contains("@angular/build:unit-test"));
    let e2e_existing = by_key["e2e_existing"]["preview"].as_str().unwrap();
    assert!(e2e_existing.contains("Playwright yapılandırması: yok"), "{e2e_existing}");
    assert!(e2e_existing.contains("e2e/existing.spec.ts"), "{e2e_existing}");
    assert_eq!(by_key["e2e_existing"]["kind"], "project");
    let not_sent: Vec<&str> = prepared["not_sent"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(not_sent.iter().any(|s| s.contains("seçilmeyen uç noktalar, modüller ve akışlar")));

    // The stored manifest carries the flow names/descriptions, base URL and
    // bounded project context; no request was sent before approval.
    let call = env.ai_call(&call_id);
    assert_eq!(call.purpose, "generate_tests");
    assert_eq!(call.status, "awaiting_approval");
    assert_eq!(call.linked_entity_type.as_deref(), Some("test_generation"));
    let manifest = &call.context_manifest_json;
    assert!(manifest.contains("angular_e2e"));
    assert!(manifest.contains("https://staging.example.com"));
    assert!(manifest.contains("Sipariş listesi"));
    assert!(manifest.contains("Giriş yapan kullanıcı sipariş listesini görür"));
    assert!(manifest.contains("Sipariş detayı"));
    assert!(manifest.contains("e2e/existing.spec.ts"));
    assert!(manifest.contains("selector = 'app-root'"));
    assert!(manifest.contains("test.step"));
    assert!(!manifest.contains("AGENTS.md"));
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(snapshot_workspace(&env.workspace), before);

    // Idempotency: same key + selection returns the same pending call.
    let again = ok(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "angular_e2e", "selection": sel, "client_request_id": "e2e-req-1" }),
    ));
    assert_eq!(again["ai_call_id"], call_id.as_str());
    assert_eq!(count_rows(&env, "ai_calls"), 2, "key_verify + one generate_tests call");

    // Same key with another selection or another target is rejected.
    let mut changed = sel.clone();
    changed["flows"][0]["description"] = json!("Başka bir açıklama");
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "angular_e2e", "selection": changed, "client_request_id": "e2e-req-1" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "client_request_id");
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({
            "target": "dotnet",
            "selection": { "modules": [{ "name": "Orders" }], "test_env_url": "https://staging.example.com" },
            "client_request_id": "e2e-req-1"
        }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "client_request_id");
    assert_eq!(count_rows(&env, "ai_calls"), 2);
    assert_eq!(count_rows(&env, "generated_tests"), 0);

    // Deny: nothing sent, no proposal, no file changes.
    let denied = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "deny" }),
    ));
    assert_eq!(denied["status"], "denied");
    assert_eq!(env.transport.request_count(), 0, "deny sends nothing to the provider");
    assert_eq!(count_rows(&env, "generated_tests"), 0);
    assert_eq!(count_rows(&env, "approvals"), 0);
    assert_eq!(snapshot_workspace(&env.workspace), before);
    assert_eq!(env.ai_call(&call_id).status, "denied");
    let error = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::AiCallAlreadyDecided);
}

// ---------------------------------------------------------------------------
// approve: proposed e2e specs + config (nothing written yet)
// ---------------------------------------------------------------------------

#[test]
fn approve_stores_proposed_e2e_specs_and_config_without_writing_files() {
    let env = TestEnv::new("e2e-propose", None);
    e2e_workspace(&env);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    let prepared = prepare_e2e(&env, e2e_selection());
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(full_e2e_output());
    let approved = decide_ai(&env, &call_id);
    assert_eq!(approved["status"], "succeeded");
    assert_eq!(approved["decision"], "approve");
    assert_eq!(approved["guard_result"], "ok");
    assert_eq!(approved["summary"], "Seçilen akışlar için Playwright testleri üretildi");
    assert!(approved["fix_id"].is_null());
    let generated_id = approved["generated_test_id"].as_str().unwrap().to_string();

    // One provider request after approval; the body carries the approved manifest.
    assert_eq!(env.transport.request_count(), 1);
    let request = env.transport.last_request();
    assert!(request.url.contains("api.openai.com"));
    let body = String::from_utf8_lossy(&request.body).to_string();
    assert!(body.contains("https://staging.example.com"));
    assert!(body.contains("Sipariş detayı"));
    assert!(body.contains("Siparişe tıklayınca detay açılır"));
    assert!(body.contains("test.step"));

    // The proposal row holds the exact files, sorted by path, none of them written.
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen["target"], "angular_e2e");
    assert_eq!(gen["state"], "proposed");
    assert_eq!(gen["selection"]["base_url"], "https://staging.example.com");
    assert_eq!(gen["selection"]["flows"].as_array().unwrap().len(), 2);
    assert_eq!(gen["ai_call_id"], call_id.as_str());
    assert!(gen["approval_id"].is_null());
    assert!(gen["run_id"].is_null());
    assert_eq!(gen["test_expectation_changed"], false);
    let files = gen["files"].as_array().unwrap();
    let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(
        paths,
        vec![
            "e2e/siparis-detayi.spec.ts",
            "e2e/siparis-listesi.spec.ts",
            "playwright.config.ts"
        ]
    );
    for file in files {
        assert_eq!(file["is_new"], true);
        assert_eq!(file["change_type"], "add");
        assert_eq!(file["expectation_changed"], false);
        assert_eq!(file["content_sha256"].as_str().unwrap().len(), 64);
        assert!(
            file["diff"].as_str().unwrap().starts_with(&format!("--- a/{}", file["path"].as_str().unwrap())),
            "diff header for {}",
            file["path"]
        );
    }
    assert_eq!(files[0]["content"].as_str().unwrap(), SPEC_DETAIL);
    assert_eq!(files[1]["content"].as_str().unwrap(), SPEC_LIST);
    assert_eq!(files[2]["content"].as_str().unwrap(), E2E_CONFIG);

    // AI call settled as succeeded with one generated-test link; nothing else happened.
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "succeeded");
    assert_eq!(call.purpose, "generate_tests");
    assert_eq!(count_rows(&env, "generated_tests"), 1);
    assert_eq!(count_rows(&env, "approvals"), 0);
    assert_eq!(count_rows(&env, "test_runs"), 0);
    assert!(env.sidecar.e2e_requests().is_empty(), "no Playwright run before approval");
    assert_eq!(snapshot_workspace(&env.workspace), before, "approval of the proposal writes no file");
    let db = env.db();
    let row = {
        let conn = db.conn();
        generated_repo::get(&conn, &generated_id).unwrap().unwrap()
    };
    assert_eq!(row.target, "angular_e2e");
    assert_eq!(row.state, "proposed");
    assert_eq!(row.guard_result, "ok");
    let stored: Vec<Value> = serde_json::from_str(&row.files_json).unwrap();
    assert_eq!(stored.len(), 3);
    assert!(stored.iter().all(|f| f["is_new"] == true && f.get("base_sha256").is_none()));
}

// ---------------------------------------------------------------------------
// invalid model output / unsafe e2e files (all-or-nothing)
// ---------------------------------------------------------------------------

#[test]
fn e2e_generation_rejects_invalid_outputs_and_skip_directives_without_rows_or_files() {
    let env = TestEnv::new("e2e-invalid", None);
    e2e_workspace(&env);
    write_ws_file(&env, "e2e/taken.spec.ts", SPEC_LIST);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    let oversized = format!("{}{}", SPEC_LIST, " ".repeat(129 * 1024));
    let eleven: Vec<Value> = (0..11)
        .map(|i| json!({ "path": format!("e2e/akis-{i}.spec.ts"), "content": SPEC_LIST }))
        .collect();
    let bad_config = E2E_CONFIG.replace("https://staging.example.com", "https://evil.example.com");
    let no_testdir = E2E_CONFIG.replace("testDir: './e2e',", "");
    let no_trace = E2E_CONFIG.replace(", trace: 'retain-on-failure'", "");

    // (label, model output, expected error code)
    let variants: Vec<(&str, String, duyarga_contract::ErrorCode)> = vec![
        ("plain text, no JSON", "not json at all".into(), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("cs file for angular_e2e", e2e_output(&[("e2e/Orders.spec.cs", SPEC_LIST)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("path outside e2e/ and config", e2e_output(&[("src/app/orders.spec.ts", SPEC_LIST), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("uppercase slug", e2e_output(&[("e2e/Siparis.spec.ts", SPEC_LIST), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("nested spec dir", e2e_output(&[("e2e/sub/orders.spec.ts", SPEC_LIST), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("spec without playwright import", e2e_output(&[("e2e/siparis.spec.ts", "test('x', async ({ page }) => {});"), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("spec without a test call", e2e_output(&[("e2e/siparis.spec.ts", "import { test } from '@playwright/test';\nexport const x = 1;"), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("only config, no spec", e2e_output(&[("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("missing config on a project without one", e2e_output(&[("e2e/siparis.spec.ts", SPEC_LIST)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("config without the selected base URL", e2e_output(&[("e2e/siparis.spec.ts", SPEC_LIST), ("playwright.config.ts", &bad_config)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("config without testDir", e2e_output(&[("e2e/siparis.spec.ts", SPEC_LIST), ("playwright.config.ts", &no_testdir)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("config without trace", e2e_output(&[("e2e/siparis.spec.ts", SPEC_LIST), ("playwright.config.ts", &no_trace)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("too many files", json!({ "files": eleven }).to_string(), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("oversize file", e2e_output(&[("e2e/siparis.spec.ts", &oversized), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("overwrite existing spec", e2e_output(&[("e2e/taken.spec.ts", SPEC_DETAIL), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::FixGuardBlocked),
        ("duplicate path", e2e_output(&[("e2e/siparis.spec.ts", SPEC_LIST), ("e2e/siparis.spec.ts", SPEC_DETAIL), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("spec with test.skip", e2e_output(&[("e2e/siparis.spec.ts", &format!("{SPEC_LIST}\ntest.skip('atlanan', async () => {{}});\n")), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::FixGuardBlocked),
        ("spec with test.only", e2e_output(&[("e2e/siparis.spec.ts", &format!("{SPEC_LIST}\ntest.only('tek', async () => {{}});\n")), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::FixGuardBlocked),
        ("spec with test.fixme", e2e_output(&[("e2e/siparis.spec.ts", &format!("{SPEC_LIST}\ntest.fixme('bozuk', async () => {{}});\n")), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::FixGuardBlocked),
        ("spec with test.describe.only", e2e_output(&[("e2e/siparis.spec.ts", &format!("{SPEC_LIST}\ntest.describe.only('grup', () => {{}});\n")), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::FixGuardBlocked),
        ("spec with xit", e2e_output(&[("e2e/siparis.spec.ts", &format!("{SPEC_LIST}\nxit('kapalı', () => {{}});\n")), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::FixGuardBlocked),
        ("spec with fit", e2e_output(&[("e2e/siparis.spec.ts", &format!("{SPEC_LIST}\nfit('tek', () => {{}});\n")), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::FixGuardBlocked),
        ("spec with fdescribe", e2e_output(&[("e2e/siparis.spec.ts", &format!("{SPEC_LIST}\nfdescribe('grup', () => {{}});\n")), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::FixGuardBlocked),
        ("config with test.skip", e2e_output(&[("e2e/siparis.spec.ts", SPEC_LIST), ("playwright.config.ts", &format!("{E2E_CONFIG}\ntest.skip('x', () => {{}});\n"))]), duyarga_contract::ErrorCode::TestGenerationBadResponse),
        ("all-or-nothing: one good spec + one skipped spec", e2e_output(&[("e2e/siparis.spec.ts", SPEC_LIST), ("e2e/kotu.spec.ts", &format!("{SPEC_LIST}\ntest.skip('atlanan', async () => {{}});\n")), ("playwright.config.ts", E2E_CONFIG)]), duyarga_contract::ErrorCode::FixGuardBlocked),
    ];

    for (label, output, expected) in variants {
        let prepared = prepare_e2e(&env, e2e_selection());
        let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
        env.transport.push_text(output);
        let error = err(env.engine.call(
            "ai.decide",
            json!({ "ai_call_id": call_id, "decision": "approve" }),
        ));
        assert_eq!(error.code, expected, "{label}: {error:?}");
        let details = error.details.clone().unwrap_or(Value::Null);
        if expected == duyarga_contract::ErrorCode::FixGuardBlocked {
            assert_eq!(details["reason"], "test_guard_blocked", "{label}");
            assert_eq!(details["guard_result"], "blocked_test_removal_or_skip", "{label}");
            assert!(!details["files"].as_array().unwrap().is_empty(), "{label}: blocking files named");
        }
        let call = env.ai_call(&call_id);
        assert_eq!(call.status, "failed", "{label}");
        assert_eq!(
            call.error_code.as_deref(),
            Some(expected.code_str()),
            "{label}: recorded error code"
        );
        assert_eq!(count_rows(&env, "generated_tests"), 0, "{label}: zero proposal rows");
        assert_eq!(count_rows(&env, "approvals"), 0, "{label}: zero approvals");
        assert_eq!(snapshot_workspace(&env.workspace), before, "{label}: workspace untouched");
    }
    assert!(env.sidecar.e2e_requests().is_empty());
}

#[test]
fn existing_playwright_config_is_never_overwritten_and_a_new_spec_is_still_accepted() {
    let env = TestEnv::new("e2e-existing-config", None);
    e2e_workspace(&env);
    let existing_config = "// mevcut proje yapılandırması\nexport default {};\n";
    write_ws_file(&env, "playwright.config.ts", existing_config);
    write_ws_file(&env, "e2e/taken.spec.ts", SPEC_LIST);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    // A proposal that tries to replace the project's config is guard-blocked.
    let prepared = prepare_e2e(&env, e2e_selection());
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(e2e_output(&[
        ("e2e/siparis-listesi.spec.ts", SPEC_LIST),
        ("playwright.config.ts", E2E_CONFIG),
    ]));
    let error = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::FixGuardBlocked);
    let details = error.details.unwrap();
    assert_eq!(details["reason"], "test_guard_blocked");
    assert_eq!(details["guard_result"], "blocked_test_removal_or_skip");
    assert_eq!(details["files"], json!(["playwright.config.ts"]));
    assert_eq!(env.ai_call(&call_id).status, "failed");
    assert_eq!(count_rows(&env, "generated_tests"), 0);
    assert_eq!(snapshot_workspace(&env.workspace), before);

    // Without the config file the spec-only proposal is accepted: the manifest
    // reports the existing config and no config is generated.
    let prepared = prepare_e2e(&env, e2e_selection());
    let items = prepared["items"].as_array().unwrap();
    let e2e_existing = items.iter().find(|i| i["key"] == "e2e_existing").unwrap();
    assert!(e2e_existing["preview"].as_str().unwrap().contains("playwright.config.ts"));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(e2e_output(&[("e2e/siparis-listesi.spec.ts", SPEC_LIST)]));
    let approved = decide_ai(&env, &call_id);
    assert_eq!(approved["status"], "succeeded");
    assert_eq!(approved["guard_result"], "ok");
    let generated_id = approved["generated_test_id"].as_str().unwrap().to_string();
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen["files"].as_array().unwrap().len(), 1);
    assert_eq!(gen["files"][0]["path"], "e2e/siparis-listesi.spec.ts");
    assert_eq!(snapshot_workspace(&env.workspace), before, "the proposal writes nothing");
}

// ---------------------------------------------------------------------------
// E-32 write: prepareWrite, approval, snapshot, atomic write, auto-run
// ---------------------------------------------------------------------------

#[test]
fn e2e_prepare_write_approve_writes_files_snapshots_and_auto_runs_playwright() {
    let env = TestEnv::new("e2e-write", None);
    e2e_workspace(&env);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    let prepared = prepare_e2e(&env, e2e_selection());
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(full_e2e_output());
    let approved = decide_ai(&env, &call_id);
    let generated_id = approved["generated_test_id"].as_str().unwrap().to_string();

    // prepareWrite builds the pending `test_write` approval with the exact files.
    let write = ok(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id, "client_request_id": "e2e-write-1" }),
    ));
    let approval_id = write["approval_id"].as_str().unwrap().to_string();
    assert_eq!(write["payload_hash"].as_str().unwrap().len(), 64);
    let payload = &write["payload"];
    assert_eq!(payload["kind"], "test_write");
    assert_eq!(payload["generated_test_id"], generated_id.as_str());
    assert_eq!(payload["target"], "angular_e2e");
    assert_eq!(payload["test_env_url"], "https://staging.example.com");
    assert_eq!(payload["test_project"], "playwright.config.ts");
    assert_eq!(payload["run_after_approval"], true);
    assert_eq!(payload["test_expectation_changed"], false);
    assert_eq!(payload["requires_confirmations"], json!([]));
    let files = payload["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(
        paths,
        vec![
            "e2e/siparis-detayi.spec.ts",
            "e2e/siparis-listesi.spec.ts",
            "playwright.config.ts"
        ]
    );
    for file in files {
        assert_eq!(file["is_new"], true);
        assert_eq!(file["change_type"], "add");
        assert_eq!(file["content_sha256"].as_str().unwrap().len(), 64);
        assert!(!file["content"].as_str().unwrap().is_empty());
        assert!(
            file["diff"].as_str().unwrap().starts_with(&format!("--- a/{}", file["path"].as_str().unwrap())),
            "diff header for {}",
            file["path"]
        );
    }
    assert_eq!(files[0]["content"], SPEC_DETAIL);
    assert_eq!(files[1]["content"], SPEC_LIST);
    assert_eq!(files[2]["content"], E2E_CONFIG);
    let statements: Vec<&str> = payload["statements"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
    assert!(statements.contains(&"3 yeni dosya yazılacak; 0 mevcut dosya değiştirilecek."), "{statements:?}");
    assert!(
        statements.iter().any(|s| s.contains("Playwright (Chromium)") && s.contains("https://staging.example.com")),
        "{statements:?}"
    );
    assert!(
        statements.iter().any(|s| s.contains("playwright.config.ts yeni dosya") && s.contains("retain-on-failure")),
        "{statements:?}"
    );

    // Idempotent re-prepare; the approval row stores the same payload/hash.
    let again = ok(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id, "client_request_id": "e2e-write-1" }),
    ));
    assert_eq!(again["approval_id"], approval_id.as_str());
    let approval_row = env.approval(&approval_id);
    assert_eq!(approval_row.kind, "test_write");
    assert_eq!(approval_row.subject_type, "generated_test");
    assert_eq!(approval_row.subject_id, generated_id);
    assert_eq!(approval_row.status, "pending");
    assert_eq!(approval_row.payload_hash, write["payload_hash"].as_str().unwrap());
    let stored_payload: Value = serde_json::from_str(&approval_row.payload_json).unwrap();
    assert_eq!(stored_payload, *payload);
    assert_eq!(snapshot_workspace(&env.workspace), before, "prepareWrite writes nothing");

    // Approve: files written, snapshot recorded, automatic angular_e2e run started.
    set_supported_e2e(&env);
    let mut passed = e2e_result(
        "e2e/siparis-listesi.spec.ts > Sipariş listesi",
        "Sipariş listesi",
        TestOutcome::Passed,
    );
    passed.duration_ms = Some(910);
    let mut failed = e2e_result(
        "e2e/siparis-detayi.spec.ts > Sipariş detayı",
        "Sipariş detayı",
        TestOutcome::Failed,
    );
    failed.duration_ms = Some(1540);
    failed.failure_message = Some(
        "expect(locator).toBeVisible() failed\nKanıt: ilk denemede kaldı (son denemede geçti; flaky).".into(),
    );
    failed.location_file = Some("e2e/siparis-detayi.spec.ts".into());
    failed.location_line = Some(7);
    failed.stack_trace = Some("Error: expect(locator).toBeVisible() failed\n    at e2e/siparis-detayi.spec.ts:7:20".into());
    failed.remaining_steps = Some(vec!["detayı aç".into(), "başlığı doğrula".into()]);
    failed.screenshot_path = Some("shots/0123456789abcdef.png".into());
    failed.output_excerpt = Some("stderr: tarayıcı çıktısı".into());
    let mut skipped = e2e_result("e2e/iptal.spec.ts > Satır atlama", "Satır atlama", TestOutcome::Skipped);
    skipped.duration_ms = None;
    env.sidecar.push_e2e(FakeSidecarReply::Outcome(e2e_outcome(vec![passed, failed, skipped])));

    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["generated_test_id"], generated_id.as_str());
    let run_id = decided["test_run_id"].as_str().unwrap().to_string();

    // The three files are on disk byte-for-byte.
    assert_eq!(fs::read_to_string(env.workspace.join("playwright.config.ts")).unwrap(), E2E_CONFIG);
    assert_eq!(fs::read_to_string(env.workspace.join("e2e/siparis-listesi.spec.ts")).unwrap(), SPEC_LIST);
    assert_eq!(fs::read_to_string(env.workspace.join("e2e/siparis-detayi.spec.ts")).unwrap(), SPEC_DETAIL);

    // Snapshot: purpose test_write, three new files, no existing file touched.
    let gen_after = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen_after["state"], "approved_written");
    assert_eq!(gen_after["run_id"], run_id.as_str());
    assert_eq!(gen_after["approval_id"], approval_id.as_str());
    assert!(gen_after["written_at"].is_string());
    let snapshot_id = gen_after["snapshot_id"].as_str().unwrap().to_string();
    let db = env.db();
    let snapshot = {
        let conn = db.conn();
        snapshots_repo::get(&conn, &snapshot_id).unwrap().unwrap()
    };
    assert_eq!(snapshot.purpose, "test_write");
    assert_eq!(snapshot.ref_id, generated_id);
    assert_eq!(snapshot.state, "available");
    let manifest: Vec<Value> = serde_json::from_str(&snapshot.manifest_json).unwrap();
    assert_eq!(manifest.len(), 3);
    for entry in &manifest {
        assert_eq!(entry["existed"], false, "new file {}", entry["path"]);
        assert!(entry["sha256_before"].is_null());
        assert_eq!(entry["sha256_after"].as_str().unwrap().len(), 64);
    }

    // The automatic run is an `angular_e2e` generated run on the generated config.
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["framework"], "angular_e2e");
    assert_eq!(detail["run"]["trigger"], "generated_tests");
    assert_eq!(detail["run"]["target"], "playwright.config.ts");
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["run"]["totals_passed"], 1);
    assert_eq!(detail["run"]["totals_failed"], 1);
    assert_eq!(detail["run"]["totals_skipped"], 1);
    assert_eq!(detail["run"]["totals_total"], 3);
    let session_id = detail["run"]["session_id"].as_str().unwrap().to_string();
    assert_eq!(session_id, gen_after["session_id"].as_str().unwrap());
    let results = detail["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    for result in results {
        assert_eq!(result["framework"], "angular_e2e", "result framework: {result}");
        assert_eq!(result["is_generated"], true, "generated run marks every result: {result}");
    }
    let failed_row = results.iter().find(|r| r["name"] == "Sipariş detayı").unwrap();
    assert_eq!(failed_row["status"], "failed");
    assert_eq!(failed_row["test_key"], "e2e/siparis-detayi.spec.ts > Sipariş detayı");
    assert_eq!(failed_row["duration_ms"], 1540);
    assert!(failed_row["failure_message"].as_str().unwrap().contains("Kanıt: ilk denemede kaldı"));
    assert_eq!(failed_row["location_file"], "e2e/siparis-detayi.spec.ts");
    assert_eq!(failed_row["location_line"], 7);
    assert!(failed_row["stack_trace"].as_str().unwrap().contains("siparis-detayi.spec.ts:7:20"));
    assert_eq!(failed_row["remaining_steps"], json!(["detayı aç", "başlığı doğrula"]));
    assert_eq!(failed_row["screenshot_path"], "shots/0123456789abcdef.png");
    assert_eq!(failed_row["output_excerpt"], "stderr: tarayıcı çıktısı");
    let skipped_row = results.iter().find(|r| r["name"] == "Satır atlama").unwrap();
    assert_eq!(skipped_row["status"], "skipped");
    assert_ne!(skipped_row["status"], "passed", "skipped is never counted as passed");

    // The sidecar received one runE2e request with the generated config target.
    let requests = env.sidecar.e2e_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].run_id, run_id);
    assert_eq!(requests[0].workspace, env.workspace);
    assert_eq!(requests[0].config_path, "playwright.config.ts");
    assert_eq!(requests[0].filter, None);
    assert_eq!(requests[0].base_url, None);
    assert_eq!(requests[0].timeout_ms, 600_000);
    assert_eq!(requests[0].run_dir, env.data_dir.join("runs").join(&run_id));

    // The executed approval recorded the run and written-file count.
    let approval_after = env.approval(&approval_id);
    let result_json: Value = serde_json::from_str(approval_after.result_json.as_deref().unwrap()).unwrap();
    assert_eq!(result_json["test_run_id"], run_id.as_str());
    assert_eq!(result_json["generated_test_id"], generated_id.as_str());
    assert_eq!(result_json["snapshot_id"], snapshot_id.as_str());
    assert_eq!(result_json["test_project"], "playwright.config.ts");
    assert_eq!(result_json["files_written"], 3);
    assert_eq!(result_json["run_start_error"], Value::Null);

    // A second approve is rejected and starts no second run.
    let error = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::ApprovalAlreadyDecided);
    assert_eq!(env.sidecar.e2e_requests().len(), 1, "no second run");
    let conn = db.conn();
    assert_eq!(generated_repo::get(&conn, &generated_id).unwrap().unwrap().state, "approved_written");
    drop(conn);

    // Report: e2e evidence, generated files, AI purpose label and approval label.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "test_results")
        .expect("test_results section present");
    let text = section.to_string();
    for needle in [
        "Angular e2e (Playwright)",
        "Angular e2e",
        "Kalan adımlar",
        "Ekran görüntüsü",
        "shots/0123456789abcdef.png",
        "detayı aç → başlığı doğrula",
        "Kanıt: ilk denemede kaldı",
        "e2e/siparis-listesi.spec.ts (+add)",
        "playwright.config.ts (+add)",
        "tamamlandı (geçti 1, kaldı 1, atlandı 1, toplam 3)",
        "Atlanan testler geçti sayılmaz.",
    ] {
        assert!(text.contains(needle), "report missing {needle}: {text}");
    }
    let approvals_section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "approvals_changes")
        .expect("approvals section present");
    let approvals_text = approvals_section.to_string();
    for needle in ["Test üretimi (Angular e2e)", "Test dosyası yazma"] {
        assert!(approvals_text.contains(needle), "approvals missing {needle}: {approvals_text}");
    }
}

// ---------------------------------------------------------------------------
// manual e2e runs: rejections, result persistence, errors, cancel
// ---------------------------------------------------------------------------

#[test]
fn manual_e2e_run_requires_angular_and_playwright_then_persists_results_and_maps_errors() {
    let env = TestEnv::new("e2e-run", None);
    grant_privacy(&env.engine);
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));

    // Not an Angular workspace: unsupported (no run row created).
    let error = err(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestFrameworkUnsupported);
    let details = error.details.unwrap();
    assert_eq!(details["framework"], "angular_e2e");
    assert_eq!(details["reason"], "not_angular");
    assert_eq!(details["supported_frameworks"], json!(["dotnet", "angular"]));
    assert_eq!(details["supported_label"], ".NET/C# + Angular/TypeScript");
    assert_eq!(count_rows(&env, "test_runs"), 0);

    // Angular workspace, sidecar default discovery -> NO_PLAYWRIGHT typed error.
    write_ws_file(&env, "angular.json", ANGULAR_JSON);
    write_ws_file(&env, "package.json", r#"{ "name": "siparis-app" }"#);
    let error = err(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::PlaywrightUnavailable);
    let details = error.details.unwrap();
    assert_eq!(details["framework"], "angular_e2e");
    assert_eq!(details["target"], "angular_e2e");
    assert_eq!(details["reason"], "NO_PLAYWRIGHT");
    assert_eq!(details["supported_frameworks"], json!(["dotnet", "angular"]));
    assert_eq!(details["supported_label"], ".NET/C# + Angular/TypeScript");
    assert!(error.message.contains(".NET/C# + Angular/TypeScript"));
    assert!(env.sidecar.e2e_discovery_calls() >= 1);
    assert_eq!(count_rows(&env, "test_runs"), 0);

    // Config / tests missing: typed unsupported errors with the specific reason.
    env.sidecar.set_e2e_discovery(E2eDiscovery {
        supported: false,
        config_path: None,
        reason: Some("NO_E2E_CONFIG".into()),
    });
    let error = err(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestFrameworkUnsupported);
    let details = error.details.unwrap();
    assert_eq!(details["framework"], "angular_e2e");
    assert_eq!(details["reason"], "NO_E2E_CONFIG");
    assert!(error.message.contains("Playwright config"));
    assert_eq!(count_rows(&env, "test_runs"), 0);

    env.sidecar.set_e2e_discovery(E2eDiscovery {
        supported: false,
        config_path: None,
        reason: Some("NO_E2E_TESTS".into()),
    });
    let error = err(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestFrameworkUnsupported);
    assert_eq!(error.details.unwrap()["reason"], "NO_E2E_TESTS");
    assert_eq!(count_rows(&env, "test_runs"), 0);

    // Supported: manual run with a grep filter, results persisted with e2e evidence.
    set_supported_e2e(&env);
    let mut passed = e2e_result("e2e/a.spec.ts > A geçer", "A geçer", TestOutcome::Passed);
    passed.duration_ms = Some(120);
    let mut failed = e2e_result("e2e/b.spec.ts > B kalır", "B kalır", TestOutcome::Failed);
    failed.duration_ms = Some(300);
    failed.failure_message = Some("expect(page).toHaveTitle failed".into());
    failed.location_file = Some("e2e/b.spec.ts".into());
    failed.location_line = Some(9);
    failed.stack_trace = Some("Error: expect(page).toHaveTitle failed\n    at e2e/b.spec.ts:9:5".into());
    failed.remaining_steps = Some(vec!["formu doldur".into(), "gönder".into()]);
    failed.screenshot_path = Some("shots/feedfacefeedface.png".into());
    failed.output_excerpt = Some("stdout kuyruğu".into());
    let mut skipped = e2e_result("e2e/c.spec.ts > C atlanır", "C atlanır", TestOutcome::Skipped);
    skipped.duration_ms = None;
    env.sidecar.push_e2e(FakeSidecarReply::Outcome(e2e_outcome(vec![passed, failed, skipped])));
    env.sink.clear();

    let started = ok(env.engine.call(
        "tests.run",
        json!({ "framework": "angular_e2e", "filter": "siparis" }),
    ));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    assert_eq!(started["run"]["framework"], "angular_e2e");
    assert_eq!(started["run"]["target"], "playwright.config.ts");
    assert_eq!(started["run"]["trigger"], "manual");
    assert_eq!(started["run"]["filter"], "siparis");
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["run"]["framework"], "angular_e2e");
    assert_eq!(detail["run"]["totals_passed"], 1);
    assert_eq!(detail["run"]["totals_failed"], 1);
    assert_eq!(detail["run"]["totals_skipped"], 1);
    assert_eq!(detail["run"]["totals_total"], 3);
    let results = detail["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    for result in results {
        assert_eq!(result["framework"], "angular_e2e");
        assert!(result.get("is_generated").is_none(), "manual runs are not marked generated: {result}");
    }
    let failed_row = results.iter().find(|r| r["name"] == "B kalır").unwrap();
    assert_eq!(failed_row["status"], "failed");
    assert_eq!(failed_row["remaining_steps"], json!(["formu doldur", "gönder"]));
    assert_eq!(failed_row["screenshot_path"], "shots/feedfacefeedface.png");
    assert_eq!(failed_row["output_excerpt"], "stdout kuyruğu");
    assert_eq!(failed_row["location_file"], "e2e/b.spec.ts");
    assert_eq!(failed_row["location_line"], 9);
    let skipped_row = results.iter().find(|r| r["name"] == "C atlanır").unwrap();
    assert_eq!(skipped_row["status"], "skipped");
    assert!(results.iter().find(|r| r["name"] == "A geçer").unwrap()["status"] == "passed");

    let requests = env.sidecar.e2e_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].run_id, run_id);
    assert_eq!(requests[0].config_path, "playwright.config.ts");
    assert_eq!(requests[0].filter.as_deref(), Some("siparis"));
    assert_eq!(requests[0].workspace, env.workspace);
    let events = env.sink.names();
    assert!(events.iter().any(|n| n == "evt.tests.progress"), "{events:?}");
    assert!(events.iter().any(|n| n == "evt.tests.updated"), "{events:?}");

    // Runner-missing outcome (sidecar reports NO_PLAYWRIGHT mid-run).
    env.sidecar.push_e2e(FakeSidecarReply::Outcome(RunUnitOutcome {
        status: SidecarStatus::RunnerMissing,
        build_ok: true,
        totals: RunTotals::default(),
        results: Vec::new(),
        error_code: Some("PLAYWRIGHT_UNAVAILABLE".into()),
        error_message: Some("Playwright was not found in this workspace.".into()),
    }));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "runner_missing");
    assert_eq!(detail["run"]["error_code"], "PLAYWRIGHT_UNAVAILABLE");
    assert_eq!(detail["run"]["error_message"], "Playwright was not found in this workspace.");

    // Sidecar client error: Node missing -> runner_missing/NODE_NOT_FOUND.
    env.sidecar.push_e2e(FakeSidecarReply::Error(duyarga_testkit::TestkitError::new(
        duyarga_testkit::TestkitErrorKind::NodeNotFound,
        "node was not found on PATH.",
    )));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    let detail = wait_run(&env.engine, started["run"]["id"].as_str().unwrap());
    assert_eq!(detail["run"]["status"], "runner_missing");
    assert_eq!(detail["run"]["error_code"], "NODE_NOT_FOUND");

    // Cancel: the sidecar is asked to stop the active e2e run; no results are kept.
    env.sidecar.push_e2e(FakeSidecarReply::BlockUntilCancelled);
    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let cancelled = ok(env.engine.call("tests.cancel", json!({ "run_id": run_id })));
    assert_eq!(cancelled["cancelled"], true);
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "cancelled");
    assert_eq!(detail["results"].as_array().unwrap().len(), 0);
    assert!(env.sidecar.cancelled().contains(&run_id), "runner.cancel is sent for angular_e2e");
}

// ---------------------------------------------------------------------------
// tests.screenshot (#17)
// ---------------------------------------------------------------------------

fn set_screenshot_path(env: &TestEnv, result_id: &str, path: Option<&str>) {
    let db = env.db();
    let conn = db.conn();
    let changed = conn
        .execute(
            "UPDATE test_results SET screenshot_path = ?1 WHERE id = ?2",
            [path, Some(result_id)],
        )
        .unwrap();
    assert_eq!(changed, 1, "result {result_id} exists");
}

#[test]
fn tests_screenshot_returns_png_data_of_a_failed_e2e_result_and_rejects_unsafe_paths() {
    // Consent gate first (a fresh env has no privacy consent).
    let fresh = TestEnv::new("e2e-shot-consent", None);
    let error = err(fresh.engine.call("tests.screenshot", json!({ "test_result_id": "x" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::ConsentRequired);

    let env = TestEnv::new("e2e-screenshot", None);
    e2e_workspace(&env);
    set_supported_e2e(&env);

    let png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D];
    let mut passed = e2e_result("e2e/a.spec.ts > A geçer", "A geçer", TestOutcome::Passed);
    passed.screenshot_path = None;
    let mut failed = e2e_result("e2e/b.spec.ts > B kalır", "B kalır", TestOutcome::Failed);
    failed.failure_message = Some("expect(locator).toBeVisible() failed".into());
    failed.screenshot_path = Some("shots/0123456789abcdef.png".into());
    env.sidecar.push_e2e(FakeSidecarReply::Outcome(e2e_outcome(vec![passed, failed])));

    let started = ok(env.engine.call("tests.run", json!({ "framework": "angular_e2e" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    let results = detail["results"].as_array().unwrap();
    let failed_id = results.iter().find(|r| r["status"] == "failed").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let passed_id = results.iter().find(|r| r["status"] == "passed").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let failed_item = ok(env.engine.call("tests.get", json!({ "run_id": run_id })));
    assert!(failed_item["results"].as_array().unwrap().iter().any(|r| r["screenshot_path"] == "shots/0123456789abcdef.png"));

    // Unknown result and a passed result without a screenshot.
    let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": "res-does-not-exist" })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestResultNotFound);
    assert_eq!(error.details.unwrap()["test_result_id"], "res-does-not-exist");
    let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": passed_id })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestScreenshotNotFound);
    assert_eq!(error.details.unwrap()["reason"], "no_screenshot");
    let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": "  " })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);

    // The screenshot file does not exist yet -> not found (nothing was invented).
    let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": failed_id })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestScreenshotNotFound);
    assert_eq!(error.details.unwrap()["reason"], "missing");

    // Write the stored PNG under <appdata>/runs/<run_id>/shots/ -> data URL result.
    let run_dir = env.data_dir.join("runs").join(&run_id);
    let shots_dir = run_dir.join("shots");
    fs::create_dir_all(&shots_dir).unwrap();
    fs::write(shots_dir.join("0123456789abcdef.png"), &png).unwrap();
    let shot = ok(env.engine.call("tests.screenshot", json!({ "test_result_id": failed_id })));
    assert_eq!(shot["test_result_id"], failed_id.as_str());
    assert_eq!(shot["mime"], "image/png");
    assert_eq!(shot["bytes"], png.len() as u64);
    let expected_url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&png));
    assert_eq!(shot["data_url"], expected_url.as_str());
    let encoded = shot["data_url"].as_str().unwrap().strip_prefix("data:image/png;base64,").unwrap();
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(encoded).unwrap(), png);

    // A file outside the shots directory is never read, even if it exists.
    fs::write(run_dir.join("escape.png"), b"outside-secret").unwrap();
    fs::write(env.data_dir.join("runs").join("escape.png"), b"outside-secret").unwrap();
    let evil_cases: Vec<(&str, Option<&str>)> = vec![
        ("parent traversal", Some("../escape.png")),
        ("nested traversal", Some("shots/../../escape.png")),
        ("traversal to sibling file", Some("shots/../escape.png")),
        ("windows separators", Some("shots\\..\\..\\escape.png")),
        ("absolute posix path", Some("/etc/passwd")),
        ("absolute windows path", Some("C:/Windows/win.ini")),
        ("other directory", Some("other/escape.png")),
        ("outside shots prefix", Some("shotsx/escape.png")),
        ("missing file under shots", Some("shots/nope.png")),
    ];
    for (label, path) in evil_cases {
        set_screenshot_path(&env, &failed_id, path);
        let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": failed_id })));
        assert_eq!(error.code, duyarga_contract::ErrorCode::TestScreenshotNotFound, "{label}: {error:?}");
    }

    // A directory, an empty file and a >5 MiB file are rejected without reading.
    fs::create_dir_all(shots_dir.join("dir.png")).unwrap();
    set_screenshot_path(&env, &failed_id, Some("shots/dir.png"));
    let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": failed_id })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestScreenshotNotFound);
    fs::write(shots_dir.join("empty.png"), b"").unwrap();
    set_screenshot_path(&env, &failed_id, Some("shots/empty.png"));
    let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": failed_id })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestScreenshotNotFound);
    assert_eq!(error.details.unwrap()["reason"], "empty");
    let big_len = 5 * 1024 * 1024 + 1;
    fs::write(shots_dir.join("big.png"), vec![0u8; big_len]).unwrap();
    set_screenshot_path(&env, &failed_id, Some("shots/big.png"));
    let error = err(env.engine.call("tests.screenshot", json!({ "test_result_id": failed_id })));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestScreenshotTooLarge);
    let details = error.details.unwrap();
    assert_eq!(details["test_result_id"], failed_id.as_str());
    assert_eq!(details["bytes"], big_len as u64);
    assert_eq!(details["max_bytes"], 5 * 1024 * 1024);
    assert!(!error.message.is_empty());

    // Restoring a valid path works again; the stored file is never modified.
    set_screenshot_path(&env, &failed_id, Some("shots/0123456789abcdef.png"));
    let again = ok(env.engine.call("tests.screenshot", json!({ "test_result_id": failed_id })));
    assert_eq!(again["data_url"], expected_url.as_str());
    assert_eq!(fs::read(shots_dir.join("0123456789abcdef.png")).unwrap(), png);
    assert_eq!(fs::read(run_dir.join("escape.png")).unwrap(), b"outside-secret");
}
