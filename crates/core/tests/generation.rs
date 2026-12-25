//! Core integration tests for #14: AI-generated .NET tests (E-13 context
//! consent → `generated_tests` proposal → E-32 `test_write` approval → snapshot,
//! atomic write, automatic `generated_tests` run). No real AI provider,
//! network, CLI or `dotnet` process is used: the harness injects the fake
//! transport/CLI/probe/runners.

mod support;

use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_store::repos::{generated as generated_repo, snapshots as snapshots_repo};
use duyarga_testkit::dotnet::DotnetRunResult;
use duyarga_testkit::model::{RunTotals, TestResultData};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use support::{completed_dotnet, connect_openai, err, ok, test_result, FakeDotnetReply, TestEnv};

const CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="17.11.0" />
    <PackageReference Include="xunit" Version="2.9.0" />
  </ItemGroup>
</Project>"#;

const API_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>"#;

const EXISTING_TESTS: &str = "using Xunit;\n\nnamespace Siparis.Tests;\n\npublic class OrderTests\n{\n    // mevcut test notu\n    [Fact]\n    public void Creates()\n    {\n        Assert.Equal(1, 1);\n    }\n}\n";

const NEW_TEST_FILE: &str = "using System.Net.Http;\nusing Xunit;\n\nnamespace Siparis.Tests;\n\npublic class OrderApiTests\n{\n    [Fact]\n    public async Task ListsOrders()\n    {\n        using var client = new HttpClient { BaseAddress = new Uri(\"https://staging.example.com\") };\n        var response = await client.GetAsync(\"/api/siparisler\");\n        Assert.True(response.IsSuccessStatusCode);\n    }\n}\n";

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

fn generation_output(files: &[(&str, &str)]) -> String {
    json!({
        "summary": "Seçilenler için .NET testleri üretildi",
        "files": files
            .iter()
            .map(|(path, content)| json!({ "path": path, "content": content }))
            .collect::<Vec<_>>(),
    })
    .to_string()
}

fn default_selection() -> Value {
    json!({
        "endpoints": [
            { "method": "GET", "path": "/api/siparisler", "description": "Sipariş listesi" },
            { "method": "POST", "path": "/api/siparisler" }
        ],
        "modules": [
            { "name": "Siparis.Application/SiparisService", "description": "Sipariş servisi" }
        ],
        "project": "tests/Order.Tests/Order.Tests.csproj",
        "test_env_url": "https://staging.example.com"
    })
}

fn prepare_generation(env: &TestEnv, selection: Value) -> Value {
    ok(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": selection }),
    ))
}

fn prepare_generation_with(env: &TestEnv, selection: Value, cid: &str) -> Value {
    ok(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": selection, "client_request_id": cid }),
    ))
}

fn decide_ai(env: &TestEnv, ai_call_id: &str) -> Value {
    ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": ai_call_id, "decision": "approve" }),
    ))
}

fn dotnet_workspace(env: &TestEnv) {
    write_ws_file(env, "tests/Order.Tests/Order.Tests.csproj", CSPROJ);
    write_ws_file(env, "tests/Order.Tests/OrderTests.cs", EXISTING_TESTS);
    write_ws_file(env, "src/Api/Api.csproj", API_CSPROJ);
    setup_workspace(env);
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

fn generated_passed_results() -> Vec<TestResultData> {
    let mut passed = test_result(
        TestFramework::Dotnet,
        "Siparis.Tests.OrderApiTests.ListsOrders",
        TestOutcome::Passed,
    );
    passed.duration_ms = Some(7);
    vec![passed]
}

// ---------------------------------------------------------------------------
// validation + consent + connection
// ---------------------------------------------------------------------------

#[test]
fn generate_commands_require_consent_and_validate_selection_target_and_project() {
    let env = TestEnv::new("gen-validate", None);
    // Consent gate on the new commands.
    for (method, params) in [
        ("tests.generate.prepare", json!({ "target": "dotnet", "selection": {} })),
        ("tests.generate.prepareWrite", json!({ "generated_test_id": "x" })),
        ("tests.generate.get", json!({ "generated_test_id": "x" })),
        ("tests.fix.prepareAi", json!({ "test_result_id": "x" })),
    ] {
        let error = err(env.engine.call(method, params));
        assert_eq!(error.code, duyarga_contract::ErrorCode::ConsentRequired, "{method}");
    }

    dotnet_workspace(&env);

    // angular_e2e (#17) is accepted as a target now; its selection is validated
    // separately (a dotnet-only field is rejected with the field name).
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "angular_e2e", "selection": { "modules": [{ "name": "AppComponent" }] } }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "selection.modules");
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "angular_e2e", "selection": {
            "base_url": "https://staging.example.com",
            "flows": [{ "name": "Akış", "description": "Açıklama" }]
        } }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestFrameworkUnsupported);
    let details = error.details.unwrap();
    assert_eq!(details["target"], "angular_e2e");
    assert_eq!(details["reason"], "not_angular");
    assert_eq!(details["supported_frameworks"], json!(["dotnet", "angular"]));
    assert_eq!(details["supported_label"], ".NET/C# + Angular/TypeScript");
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "java", "selection": { "modules": [{ "name": "M" }] } }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);

    // Empty selection / endpoints without test_env_url / invalid URL / too many items.
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": {} }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "selection");

    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": { "endpoints": [{ "method": "GET", "path": "/api/x" }] } }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "selection.test_env_url");

    for bad_url in ["ftp://staging.example.com", "staging.example.com", "https://", "https://user:pw@host", "http://host:notaport", "https://host/with space"] {
        let error = err(env.engine.call(
            "tests.generate.prepare",
            json!({ "target": "dotnet", "selection": { "endpoints": [{ "method": "GET", "path": "/api/x" }], "test_env_url": bad_url } }),
        ));
        assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams, "{bad_url}");
        assert_eq!(error.details.unwrap()["field"], "selection.test_env_url");
    }
    let many: Vec<Value> = (0..21).map(|i| json!({ "method": "GET", "path": format!("/api/{i}") })).collect();
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": { "endpoints": many, "test_env_url": "https://staging.example.com" } }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "selection.endpoints");
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": { "endpoints": [{ "method": "GET", "path": "api/no-slash" }], "test_env_url": "https://staging.example.com" } }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "selection.endpoints");
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": { "modules": [{ "name": "  " }] } }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "selection.modules");
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": { "modules": [{ "name": "M" }], "project": "tests/Missing.csproj" } }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "selection.project");
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": { "modules": [{ "name": "M" }], "project": "../escape.csproj" } }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "selection.project");

    // AI key missing → AI_KEY_MISSING, zero AI/generated rows, no workspace change.
    let before = snapshot_workspace(&env.workspace);
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": { "modules": [{ "name": "SiparisService" }] } }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::AiKeyMissing);
    assert_eq!(count_rows(&env, "ai_calls"), 0);
    assert_eq!(count_rows(&env, "generated_tests"), 0);
    assert_eq!(snapshot_workspace(&env.workspace), before);

    // Non-.NET workspace: refuses with the supported first set even with a connected AI.
    let env2 = TestEnv::new("gen-not-dotnet", None);
    write_ws_file(&env2, "scripts/etl.py", "print('hi')\n");
    setup_workspace(&env2);
    connect_ai(&env2);
    let error = err(env2.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": { "modules": [{ "name": "SiparisService" }] } }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TestFrameworkUnsupported);
    let details = error.details.unwrap();
    assert_eq!(details["supported_frameworks"], json!(["dotnet", "angular"]));
    assert_eq!(details["supported_label"], ".NET/C# + Angular/TypeScript");
    assert_eq!(count_rows(&env2, "generated_tests"), 0);
    assert_eq!(env2.transport.request_count(), 0);
}

// ---------------------------------------------------------------------------
// E-13 manifest + deny
// ---------------------------------------------------------------------------

#[test]
fn prepare_builds_the_e13_manifest_and_deny_sends_nothing_or_writes_nothing() {
    let env = TestEnv::new("gen-manifest", None);
    dotnet_workspace(&env);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    let prepared = prepare_generation(&env, default_selection());
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["status"], "awaiting_approval");
    assert_eq!(prepared["connection_kind"], "byok");
    assert_eq!(prepared["provider"], "openai");
    assert_eq!(prepared["provider_label"], "OpenAI");
    assert_eq!(prepared["context_hash"].as_str().unwrap().len(), 64);
    assert!(prepared["context_bytes"].as_u64().unwrap() > 0);
    assert!(prepared.get("finding_id").is_none());

    let items = prepared["items"].as_array().unwrap();
    let by_key: BTreeMap<&str, &Value> = items.iter().map(|i| (i["key"].as_str().unwrap(), i)).collect();
    for key in [
        "instruction",
        "target",
        "endpoints",
        "modules",
        "test_env_url",
        "project",
        "test_projects",
        "workspace_projects",
        "csproj_excerpt",
        "test_files",
        "test_file_1",
    ] {
        assert!(by_key.contains_key(key), "manifest missing item {key}: {items:?}");
    }
    // Item previews are bounded and never carry the full content in the public view.
    for item in items {
        assert!(item.get("content").is_none(), "public manifest item must not expose content");
        let preview = item["preview"].as_str().unwrap();
        assert!(preview.chars().count() <= 401, "preview of {} is bounded", item["key"]);
        assert_eq!(item["sha256"].as_str().unwrap().len(), 64);
        assert!(item["bytes"].as_u64().unwrap() > 0);
    }
    assert_eq!(by_key["test_env_url"]["label"], "Test ortamı adresi");
    assert_eq!(by_key["test_projects"]["kind"], "project");
    let not_sent: Vec<&str> = prepared["not_sent"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(not_sent.iter().any(|s| s.contains("projenin geri kalanı")));

    // Stored manifest holds the exact content; the call row is awaiting approval.
    let db = env.db();
    let call = {
        let conn = db.conn();
        duyarga_store::repos::ai::get_call(&conn, &call_id).unwrap().unwrap()
    };
    assert_eq!(call.purpose, "generate_tests");
    assert_eq!(call.status, "awaiting_approval");
    assert_eq!(call.linked_entity_type.as_deref(), Some("test_generation"));
    assert!(call.session_id.is_some() && call.workspace_id.is_some());
    let manifest_json = &call.context_manifest_json;
    assert!(manifest_json.contains("https://staging.example.com"));
    assert!(manifest_json.contains("/api/siparisler"));
    assert!(manifest_json.contains("Siparis.Application/SiparisService"));
    assert!(manifest_json.contains("tests/Order.Tests/OrderTests.cs"));
    assert!(!manifest_json.contains("AGENTS.md"));
    // No provider request happened before approval.
    assert_eq!(env.transport.request_count(), 0);

    // Idempotency: same client_request_id returns the same pending call; a
    // different selection with the same key is rejected.
    let sel = default_selection();
    let first = prepare_generation_with(&env, sel.clone(), "gen-req-1");
    let second = prepare_generation_with(&env, sel.clone(), "gen-req-1");
    assert_eq!(first["ai_call_id"], second["ai_call_id"]);
    let mut changed = sel.clone();
    changed["modules"][0]["name"] = json!("Siparis.Application/OtherService");
    let error = err(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": changed, "client_request_id": "gen-req-1" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::InvalidParams);
    assert_eq!(error.details.unwrap()["field"], "client_request_id");
    assert_eq!(
        count_rows(&env, "ai_calls"),
        3,
        "key_verify + first prepare + idempotent key (the retry reused it)"
    );
    assert_eq!(count_rows(&env, "generated_tests"), 0);

    // Deny the original call: nothing is sent and no generated_tests row exists.
    let denied = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "deny" }),
    ));
    assert_eq!(denied["status"], "denied");
    assert_eq!(env.transport.request_count(), 0, "deny sends nothing to the provider");
    assert_eq!(count_rows(&env, "generated_tests"), 0);
    assert_eq!(count_rows(&env, "approvals"), 0);
    assert_eq!(snapshot_workspace(&env.workspace), before);
    let call_after = env.ai_call(&call_id);
    assert_eq!(call_after.status, "denied");
    assert_eq!(call_after.decided_by.as_deref(), Some("yerel kullanıcı"));
    // Second decide on a consumed call is rejected.
    let error = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::AiCallAlreadyDecided);
}

// ---------------------------------------------------------------------------
// approve → proposal (all connection kinds)
// ---------------------------------------------------------------------------

#[test]
fn approve_stores_a_proposed_generated_test_for_byok_cli_and_local_connections() {
    // --- BYOK ---
    let env = TestEnv::new("gen-approve-byok", None);
    dotnet_workspace(&env);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);
    let prepared = prepare_generation(&env, default_selection());
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(generation_output(&[
        ("tests/Order.Tests/OrderApiTests.cs", NEW_TEST_FILE),
        (
            "tests/Order.Tests/OrderTests.cs",
            &EXISTING_TESTS.replace("// mevcut test notu", "// mevcut test notu (güncellendi)"),
        ),
    ]));
    let approved = decide_ai(&env, &call_id);
    assert_eq!(approved["status"], "succeeded");
    assert_eq!(approved["guard_result"], "ok");
    let generated_id = approved["generated_test_id"].as_str().unwrap().to_string();
    assert_eq!(env.transport.request_count(), 1);
    let request = env.transport.last_request();
    assert!(request.url.contains("api.openai.com"));
    let body = String::from_utf8_lossy(&request.body).to_string();
    assert!(body.contains("https://staging.example.com"), "approved manifest body carries the env URL");
    assert!(body.contains("/api/siparisler"));
    assert!(body.contains("Siparis.Application/SiparisService"));
    assert_eq!(
        count_rows(&env, "ai_calls"),
        2,
        "key_verify + one generate_tests call"
    );
    assert_eq!(snapshot_workspace(&env.workspace), before, "proposal never writes workspace files");
    assert_eq!(count_rows(&env, "approvals"), 0);

    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen["state"], "proposed");
    assert_eq!(gen["target"], "dotnet");
    assert_eq!(gen["selection"]["test_env_url"], "https://staging.example.com");
    assert_eq!(gen["selection"]["project"], "tests/Order.Tests/Order.Tests.csproj");
    let files = gen["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let added = files.iter().find(|f| f["path"] == "tests/Order.Tests/OrderApiTests.cs").unwrap();
    assert_eq!(added["is_new"], true);
    assert_eq!(added["change_type"], "add");
    assert_eq!(added["content"].as_str().unwrap(), NEW_TEST_FILE);
    assert_eq!(added["content_sha256"].as_str().unwrap().len(), 64);
    assert!(added["diff"].as_str().unwrap().starts_with("--- a/tests/Order.Tests/OrderApiTests.cs"));
    assert_eq!(added["expectation_changed"], false);
    let modified = files.iter().find(|f| f["path"] == "tests/Order.Tests/OrderTests.cs").unwrap();
    assert_eq!(modified["is_new"], false);
    assert_eq!(modified["change_type"], "modify");
    assert!(modified["diff"].as_str().unwrap().contains("+(güncellendi)") || modified["diff"].as_str().unwrap().contains("-    // mevcut test notu"));
    assert_eq!(gen["test_expectation_changed"], false);
    assert_eq!(gen["ai_call_id"], call_id.as_str());
    assert!(gen["approval_id"].is_null());
    let db = env.db();
    let row = {
        let conn = db.conn();
        generated_repo::get(&conn, &generated_id).unwrap().unwrap()
    };
    assert_eq!(row.state, "proposed");
    assert_eq!(row.guard_result, "ok");
    assert_eq!(row.session_id, gen["session_id"].as_str().unwrap());
    let stored_files: Vec<Value> = serde_json::from_str(&row.files_json).unwrap();
    assert!(stored_files[0].get("base_sha256").is_some() || stored_files[1].get("base_sha256").is_some());
    assert!(stored_files.iter().any(|f| f["base_sha256"].is_string()), "modify keeps its base hash");
    let ai_call = env.ai_call(&call_id);
    assert_eq!(ai_call.status, "succeeded");
    assert_eq!(ai_call.purpose, "generate_tests");

    // --- CLI (fake runner, allowlisted agent) ---
    let env_cli = TestEnv::new("gen-approve-cli", None);
    dotnet_workspace(&env_cli);
    env_cli.cli.set_available(duyarga_contract::vocab::CliAgentId::Opencode, true);
    ok(env_cli.engine.call("ai.connectCli", json!({ "agent_id": "opencode" })));
    env_cli.cli.push_stdout(&generation_output(&[("tests/Order.Tests/OrderApiTests.cs", NEW_TEST_FILE)]));
    let prepared = prepare_generation(&env_cli, default_selection());
    assert_eq!(prepared["connection_kind"], "cli");
    assert_eq!(prepared["provider"], Value::Null);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let approved = decide_ai(&env_cli, &call_id);
    assert_eq!(approved["status"], "succeeded");
    assert_eq!(env_cli.cli.run_count(), 1, "CLI runs only after approval");
    let cli_request = &env_cli.cli.requests()[0];
    let prompt = String::from_utf8_lossy(cli_request.stdin.as_deref().unwrap_or_default()).to_string();
    assert!(prompt.contains("https://staging.example.com"));
    assert!(prompt.contains("/api/siparisler"));
    assert_eq!(env_cli.transport.request_count(), 0);
    let ai_call = env_cli.ai_call(&call_id);
    assert_eq!(ai_call.provider, "cli:opencode");
    assert!(ai_call.http_status.is_none());
    assert!(approved["generated_test_id"].is_string());

    // --- Local OpenAI-compatible loopback endpoint (fake transport) ---
    let env_local = TestEnv::new("gen-approve-local", None);
    dotnet_workspace(&env_local);
    env_local.probe.set_models("http://127.0.0.1:11434/v1", &["llama3.2"]);
    ok(env_local.engine.call(
        "ai.connectLocal",
        json!({ "base_url": "http://127.0.0.1:11434/v1", "model": "llama3.2" }),
    ));
    env_local.transport.clear_requests();
    env_local.transport.push_text(&generation_output(&[("tests/Order.Tests/OrderApiTests.cs", NEW_TEST_FILE)]));
    let prepared = prepare_generation(&env_local, default_selection());
    assert_eq!(prepared["connection_kind"], "local");
    assert_eq!(prepared["provider"], Value::Null);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let approved = decide_ai(&env_local, &call_id);
    assert_eq!(approved["status"], "succeeded");
    assert_eq!(env_local.transport.request_count(), 1);
    let request = env_local.transport.last_request();
    assert_eq!(request.url, "http://127.0.0.1:11434/v1/chat/completions");
    assert!(!request.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")));
    let body = String::from_utf8_lossy(&request.body).to_string();
    assert!(body.contains("https://staging.example.com"));
    assert!(env_local.ai_call(&call_id).http_status.is_some());
}

// ---------------------------------------------------------------------------
// invalid model output (all-or-nothing)
// ---------------------------------------------------------------------------

#[test]
fn invalid_generation_output_variants_fail_without_rows_or_files() {
    let env = TestEnv::new("gen-invalid", None);
    dotnet_workspace(&env);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    let huge = format!("// {}\n[Fact]\npublic void X() {{}}\n", "a".repeat(129 * 1024));
    let eleven: Vec<Value> = (0..11)
        .map(|i| json!({ "path": format!("tests/Order.Tests/T{i}Tests.cs"), "content": "[Fact]\npublic void T() {}\n" }))
        .collect();
    let variants: Vec<(String, String)> = vec![
        ("plain text, no JSON".to_string(), "not json at all".to_string()),
        ("no files array".to_string(), r#"{"summary":"x"}"#.to_string()),
        ("empty files".to_string(), r#"{"files":[]}"#.to_string()),
        ("too many files".to_string(), json!({"files": eleven}).to_string()),
        ("absolute path".to_string(), json!({"files":[{"path":"/tmp/Evil.cs","content":"[Fact] public void X(){}"}]}).to_string()),
        ("parent traversal".to_string(), json!({"files":[{"path":"../evil/Evil.cs","content":"[Fact] public void X(){}"}]}).to_string()),
        ("git path".to_string(), json!({"files":[{"path":".git/Evil.cs","content":"[Fact] public void X(){}"}]}).to_string()),
        ("wrong extension".to_string(), json!({"files":[{"path":"tests/Order.Tests/notes.txt","content":"[Fact] public void X(){}"}]}).to_string()),
        ("binary content".to_string(), json!({"files":[{"path":"tests/Order.Tests/BinTests.cs","content":"[Fact]\u{0000}public void X(){}"}]}).to_string()),
        ("oversize file".to_string(), json!({"files":[{"path":"tests/Order.Tests/HugeTests.cs","content": huge}]}).to_string()),
        ("not a test location".to_string(), json!({"files":[{"path":"src/OrderService.cs","content":"public class OrderService {}"}]}).to_string()),
        ("csproj is not a test project".to_string(), json!({"files":[{"path":"tests/Order.Tests/Bad.csproj","content":"<Project Sdk=\"Microsoft.NET.Sdk\"></Project>"}]}).to_string()),
        ("duplicate path".to_string(), json!({"files":[
            {"path":"tests/Order.Tests/DupTests.cs","content":"[Fact] public void A(){}"},
            {"path":"tests/Order.Tests/DupTests.cs","content":"[Fact] public void B(){}"}
        ]}).to_string()),
        ("unchanged modify".to_string(), json!({"files":[{"path":"tests/Order.Tests/OrderTests.cs","content": EXISTING_TESTS}]}).to_string()),
    ];

    for (label, output) in variants {
        let prepared = prepare_generation(&env, default_selection());
        let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
        env.transport.push_text(output);
        let error = err(env.engine.call(
            "ai.decide",
            json!({ "ai_call_id": call_id, "decision": "approve" }),
        ));
        assert_eq!(error.code, duyarga_contract::ErrorCode::TestGenerationBadResponse, "{label}: {error:?}");
        let call = env.ai_call(&call_id);
        assert_eq!(call.status, "failed", "{label}");
        assert_eq!(call.error_code.as_deref(), Some("TEST_GENERATION_BAD_RESPONSE"), "{label}");
        assert_eq!(count_rows(&env, "generated_tests"), 0, "{label}: zero proposal rows");
        assert_eq!(count_rows(&env, "approvals"), 0, "{label}: zero approvals");
        assert_eq!(snapshot_workspace(&env.workspace), before, "{label}: workspace untouched");
    }
}

// ---------------------------------------------------------------------------
// guard: modify-existing-test attempts
// ---------------------------------------------------------------------------

#[test]
fn guard_blocks_modify_that_deletes_skips_or_disables_existing_tests() {
    let env = TestEnv::new("gen-guard", None);
    dotnet_workspace(&env);
    connect_ai(&env);
    let before = snapshot_workspace(&env.workspace);

    let cases: Vec<(&str, String)> = vec![
        (
            "delete test declaration",
            EXISTING_TESTS.replace("[Fact]\n    public void Creates()", "// kaldırıldı\n    public void Creates()"),
        ),
        (
            "add Skip",
            EXISTING_TESTS.replace("[Fact]", "[Fact(Skip = \"geçici\")]"),
        ),
        (
            "add Ignore",
            EXISTING_TESTS.replace("[Fact]", "[Ignore]\n    [Fact]"),
        ),
        (
            "disable with if(false)",
            EXISTING_TESTS.replace("Assert.Equal(1, 1);", "if (false) { Assert.Equal(1, 1); }"),
        ),
    ];
    for (label, modified_content) in cases {
        let prepared = prepare_generation(&env, default_selection());
        let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
        env.transport.push_text(&generation_output(&[(
            "tests/Order.Tests/OrderTests.cs",
            &modified_content,
        )]));
        let error = err(env.engine.call(
            "ai.decide",
            json!({ "ai_call_id": call_id, "decision": "approve" }),
        ));
        assert_eq!(error.code, duyarga_contract::ErrorCode::FixGuardBlocked, "{label}: {error:?}");
        let details = error.details.unwrap();
        assert_eq!(details["guard_result"], "blocked_test_removal_or_skip", "{label}");
        let call = env.ai_call(&call_id);
        assert_eq!(call.status, "failed", "{label}");
        assert_eq!(call.error_code.as_deref(), Some("FIX_GUARD_BLOCKED"), "{label}");
        assert_eq!(count_rows(&env, "generated_tests"), 0, "{label}: no proposal row");
        assert_eq!(snapshot_workspace(&env.workspace), before, "{label}: workspace untouched");
    }
}

// ---------------------------------------------------------------------------
// E-32 write: prepareWrite, expectation confirmation, snapshot, auto-run
// ---------------------------------------------------------------------------

#[test]
fn generated_test_write_requires_confirmation_for_expectation_changes_and_reports_separately() {
    let env = TestEnv::new("gen-expectation", None);
    dotnet_workspace(&env);
    connect_ai(&env);
    let prepared = prepare_generation(&env, default_selection());
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let changed_tests = EXISTING_TESTS.replace("Assert.Equal(1, 1);", "Assert.Equal(2, 1 + 1);");
    env.transport.push_text(&generation_output(&[(
        "tests/Order.Tests/OrderTests.cs",
        &changed_tests,
    )]));
    let approved = decide_ai(&env, &call_id);
    assert_eq!(approved["status"], "succeeded");
    assert_eq!(approved["guard_result"], "expectation_requires_confirm");
    let generated_id = approved["generated_test_id"].as_str().unwrap().to_string();
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen["state"], "proposed");
    assert_eq!(gen["test_expectation_changed"], true);
    assert_eq!(gen["expectation_change_files"], json!(["tests/Order.Tests/OrderTests.cs"]));
    assert_eq!(gen["files"][0]["change_type"], "modify");
    assert_eq!(gen["files"][0]["expectation_changed"], true);

    let write = ok(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id }),
    ));
    let approval_id = write["approval_id"].as_str().unwrap().to_string();
    let payload = &write["payload"];
    assert_eq!(payload["kind"], "test_write");
    assert_eq!(payload["generated_test_id"], generated_id.as_str());
    assert_eq!(payload["run_after_approval"], true);
    assert_eq!(payload["test_expectation_changed"], true);
    assert_eq!(payload["expectation_change_files"], json!(["tests/Order.Tests/OrderTests.cs"]));
    assert_eq!(payload["requires_confirmations"], json!(["test_expectation_change"]));
    assert_eq!(payload["test_project"], "tests/Order.Tests/Order.Tests.csproj");
    assert_eq!(payload["test_env_url"], "https://staging.example.com");
    assert_eq!(payload["files"][0]["content"].as_str().unwrap(), changed_tests.as_str());
    assert!(payload["files"][0]["diff"].as_str().unwrap().contains("+        Assert.Equal(2, 1 + 1);"));
    let statements = payload["statements"].as_array().unwrap();
    assert!(statements.iter().any(|s| s.as_str().unwrap().contains("Test beklentisi değişikliği")));

    // Without the explicit confirmation flag the approval stays pending and no file changes.
    let before = snapshot_workspace(&env.workspace);
    let error = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::ApprovalConfirmationRequired);
    assert_eq!(error.details.unwrap()["required"], json!(["test_expectation_change"]));
    assert_eq!(env.approval(&approval_id).status, "pending");
    assert_eq!(snapshot_workspace(&env.workspace), before);

    // Explicit confirmation: snapshot, write, mark approved_written, auto-run.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(generated_passed_results())));
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({
            "approval_id": approval_id,
            "decision": "approve",
            "confirmations": { "test_expectation_change": true }
        }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["generated_test_id"], generated_id.as_str());
    let run_id = decided["test_run_id"].as_str().unwrap().to_string();
    let written = fs::read_to_string(env.workspace.join("tests/Order.Tests/OrderTests.cs")).unwrap();
    assert_eq!(written, changed_tests);
    let gen_after = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen_after["state"], "approved_written");
    assert_eq!(gen_after["run_id"], run_id.as_str());
    assert_eq!(gen_after["approval_id"], approval_id.as_str());
    assert!(gen_after["snapshot_id"].is_string());
    assert!(gen_after["written_at"].is_string());
    let approval_dto = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(approval_dto["confirmations"]["test_expectation_change"], true);

    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["run"]["trigger"], "generated_tests");
    assert_eq!(detail["results"][0]["is_generated"], true);

    // Report: generated files table + separate expectation-change item.
    let session_id = gen_after["session_id"].as_str().unwrap().to_string();
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "test_results")
        .expect("test_results section present");
    let text = section.to_string();
    for needle in [
        "Üretilen test dosyaları",
        "Test beklentisi değişikliği: tests/Order.Tests/OrderTests.cs",
        "kullanıcı onayıyla uygulandı",
        "tamamlandı (geçti 1, kaldı 0, atlandı 0, toplam 1)",
    ] {
        assert!(text.contains(needle), "report missing {needle}: {text}");
    }
    // The approvals section records the AI generation call through the E-13 gate.
    let approvals_section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "approvals_changes")
        .expect("approvals section present");
    let approvals_text = approvals_section.to_string();
    assert!(approvals_text.contains("Test üretimi (.NET)"), "{approvals_text}");
    assert!(approvals_text.contains("Test dosyası yazma"), "{approvals_text}");
}

#[test]
fn prepare_write_is_idempotent_detects_changed_targets_and_cancel_keeps_the_proposal() {
    let env = TestEnv::new("gen-prepare-write", None);
    dotnet_workspace(&env);
    connect_ai(&env);
    let prepared = prepare_generation(&env, default_selection());
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(&generation_output(&[
        ("tests/Order.Tests/OrderApiTests.cs", NEW_TEST_FILE),
        (
            "tests/Order.Tests/OrderTests.cs",
            &EXISTING_TESTS.replace("// mevcut test notu", "// mevcut test notu 2"),
        ),
    ]));
    let generated_id = decide_ai(&env, &call_id)["generated_test_id"]
        .as_str()
        .unwrap()
        .to_string();

    // Unknown id.
    let error = err(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": "does-not-exist" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::GeneratedTestNotFound);

    // Edit the modify target on disk after the proposal → TARGET_FILE_CHANGED, no approval.
    let edited = EXISTING_TESTS.replace("// mevcut test notu", "// kullanıcı değiştirdi");
    fs::write(env.workspace.join("tests/Order.Tests/OrderTests.cs"), &edited).unwrap();
    let error = err(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TargetFileChanged);
    assert_eq!(error.details.unwrap()["files"], json!(["tests/Order.Tests/OrderTests.cs"]));
    assert_eq!(count_rows(&env, "approvals"), 0);
    fs::write(env.workspace.join("tests/Order.Tests/OrderTests.cs"), EXISTING_TESTS).unwrap();

    // Create the add target on disk after the proposal → TARGET_FILE_CHANGED too.
    fs::write(env.workspace.join("tests/Order.Tests/OrderApiTests.cs"), "// existed\n").unwrap();
    let error = err(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TargetFileChanged);
    assert_eq!(error.details.unwrap()["files"], json!(["tests/Order.Tests/OrderApiTests.cs"]));
    fs::remove_file(env.workspace.join("tests/Order.Tests/OrderApiTests.cs")).unwrap();

    // Clean prepareWrite → pending approval; retry returns the same approval; client_request_id idempotent.
    let write = ok(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id, "client_request_id": "write-req-1" }),
    ));
    let approval_id = write["approval_id"].as_str().unwrap().to_string();
    let payload = &write["payload"];
    assert_eq!(payload["files"].as_array().unwrap().len(), 2);
    let added = payload["files"].as_array().unwrap().iter().find(|f| f["is_new"] == true).unwrap();
    assert_eq!(added["path"], "tests/Order.Tests/OrderApiTests.cs");
    assert_eq!(added["content_sha256"].as_str().unwrap().len(), 64);
    assert!(added["diff"].as_str().unwrap().starts_with("--- a/tests/Order.Tests/OrderApiTests.cs"));
    let statements = payload["statements"].as_array().unwrap();
    assert!(statements.iter().any(|s| s.as_str().unwrap().contains("1 yeni dosya yazılacak; 1 mevcut dosya değiştirilecek.")));
    assert!(statements.iter().any(|s| s.as_str().unwrap().contains("testler")));
    let write_again = ok(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id }),
    ));
    assert_eq!(write_again["approval_id"], approval_id.as_str());
    let write_by_cid = ok(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id, "client_request_id": "write-req-1" }),
    ));
    assert_eq!(write_by_cid["approval_id"], approval_id.as_str());
    let write_by_cid2 = ok(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id, "client_request_id": "write-req-1" }),
    ));
    assert_eq!(write_by_cid2["approval_id"], approval_id.as_str());
    assert_eq!(count_rows(&env, "approvals"), 1);
    let approval_row = env.approval(&approval_id);
    assert_eq!(approval_row.kind, "test_write");
    assert_eq!(approval_row.subject_type, "generated_test");
    assert_eq!(approval_row.status, "pending");
    let stored_payload: Value = serde_json::from_str(&approval_row.payload_json).unwrap();
    assert_eq!(stored_payload, *payload);
    let approval_dto = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(approval_dto["generated_test_id"], generated_id.as_str());

    // Cancel keeps the proposal `proposed`; a new prepareWrite opens a new approval.
    let cancelled = ok(env.engine.call("approvals.cancel", json!({ "approval_id": approval_id })));
    assert_eq!(cancelled["approval"]["status"], "cancelled");
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen["state"], "proposed");
    let write2 = ok(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id }),
    ));
    let approval_id2 = write2["approval_id"].as_str().unwrap().to_string();
    assert_ne!(approval_id2, approval_id);
    assert_eq!(count_rows(&env, "approvals"), 2);

    // Approve the new one: snapshot + files + auto-run.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(generated_passed_results())));
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id2, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["generated_test_id"], generated_id.as_str());
    let run_id = decided["test_run_id"].as_str().unwrap().to_string();
    assert_eq!(
        fs::read_to_string(env.workspace.join("tests/Order.Tests/OrderApiTests.cs")).unwrap(),
        NEW_TEST_FILE
    );
    assert_eq!(
        fs::read_to_string(env.workspace.join("tests/Order.Tests/OrderTests.cs")).unwrap(),
        EXISTING_TESTS.replace("// mevcut test notu", "// mevcut test notu 2")
    );

    // Snapshot row has purpose test_write and ref_id = generated id; manifest has hashes.
    let gen_after = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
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
    assert_eq!(manifest.len(), 2);
    let add_entry = manifest.iter().find(|m| m["path"] == "tests/Order.Tests/OrderApiTests.cs").unwrap();
    assert_eq!(add_entry["existed"], false);
    assert!(add_entry["sha256_after"].is_string());
    let modify_entry = manifest.iter().find(|m| m["path"] == "tests/Order.Tests/OrderTests.cs").unwrap();
    assert_eq!(modify_entry["existed"], true);
    assert!(modify_entry["sha256_before"].is_string());
    assert!(modify_entry["sha256_after"].is_string());
    assert_ne!(modify_entry["sha256_before"], modify_entry["sha256_after"]);

    // Auto-run: trigger generated_tests, results marked generated, same session.
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["trigger"], "generated_tests");
    assert_eq!(detail["run"]["framework"], "dotnet");
    assert_eq!(detail["run"]["target"], "tests/Order.Tests/Order.Tests.csproj");
    assert_eq!(detail["run"]["session_id"], gen_after["session_id"]);
    assert_eq!(detail["results"].as_array().unwrap().len(), 1);
    assert_eq!(detail["results"][0]["is_generated"], true);
    let requests = env.dotnet.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].run_id, run_id);
    assert_eq!(requests[0].target, "tests/Order.Tests/Order.Tests.csproj");
    assert_eq!(requests[0].filter, None);
    assert_eq!(requests[0].filter_exact, false);
    let approval_after = env.approval(&approval_id2);
    let result_json: Value = serde_json::from_str(approval_after.result_json.as_deref().unwrap()).unwrap();
    assert_eq!(result_json["test_run_id"], run_id.as_str());
    assert_eq!(result_json["generated_test_id"], generated_id.as_str());
    assert_eq!(result_json["files_written"], 2);

    // Second decide on the same approval is rejected as already decided.
    let error = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id2, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::ApprovalAlreadyDecided);
    assert_eq!(env.dotnet.requests().len(), 1, "no second run");
    assert_eq!(generated_repo::get(&db.conn(), &generated_id).unwrap().unwrap().state, "approved_written");

    // Reject path: no writes, state rejected.
    let prepared2 = prepare_generation(&env, default_selection());
    let call2 = prepared2["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(&generation_output(&[(
        "tests/Order.Tests/OrderApiExtraTests.cs",
        &NEW_TEST_FILE.replace("OrderApiTests", "OrderApiExtraTests"),
    )]));
    let generated2 = decide_ai(&env, &call2)["generated_test_id"].as_str().unwrap().to_string();
    let write3 = ok(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated2 }),
    ));
    let approval3 = write3["approval_id"].as_str().unwrap().to_string();
    let before_reject = snapshot_workspace(&env.workspace);
    let rejected = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval3, "decision": "reject" }),
    ));
    assert_eq!(rejected["approval"]["status"], "rejected");
    assert_eq!(rejected["generated_test_id"], generated2.as_str());
    assert_eq!(snapshot_workspace(&env.workspace), before_reject, "reject changes no file");
    let gen2 = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated2 })));
    assert_eq!(gen2["state"], "rejected");
    let error = err(env.engine.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated2 }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::ApprovalAlreadyDecided);
}

#[test]
fn auto_run_start_failure_is_reflected_and_proposal_stays_approved_written() {
    let env = TestEnv::new("gen-start-fail", None);
    dotnet_workspace(&env);
    connect_ai(&env);
    let prepared = prepare_generation(&env, default_selection());
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(&generation_output(&[("tests/Order.Tests/OrderApiTests.cs", NEW_TEST_FILE)]));
    let generated_id = decide_ai(&env, &call_id)["generated_test_id"].as_str().unwrap().to_string();
    let write = ok(env.engine.call("tests.generate.prepareWrite", json!({ "generated_test_id": generated_id })));
    let approval_id = write["approval_id"].as_str().unwrap().to_string();

    // Occupy the single test-run slot with a blocking manual run.
    env.dotnet.push(FakeDotnetReply::BlockUntilCancelled(Vec::new()));
    let blocking = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let blocking_id = blocking["run"]["id"].as_str().unwrap().to_string();
    std::thread::sleep(Duration::from_millis(20));

    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed", "the write itself succeeded");
    assert_eq!(decided["generated_test_id"], generated_id.as_str());
    assert!(decided.get("test_run_id").is_none(), "no run could be started");
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen["state"], "approved_written");
    assert!(gen["run_id"].is_null());
    let approval_after = env.approval(&approval_id);
    let result_json: Value = serde_json::from_str(approval_after.result_json.as_deref().unwrap()).unwrap();
    assert_eq!(result_json["run_start_error"], "TEST_RUN_ALREADY_RUNNING");
    assert!(fs::read_to_string(env.workspace.join("tests/Order.Tests/OrderApiTests.cs")).unwrap().contains("ListsOrders"));

    // Cancel the blocking run so the test leaves no live task behind.
    let cancelled = ok(env.engine.call("tests.cancel", json!({ "run_id": blocking_id })));
    assert_eq!(cancelled["cancelled"], true);
    wait_run(&env.engine, &blocking_id);
}

#[test]
fn generation_without_existing_test_project_proposes_a_tests_csproj_and_runs_it() {
    let env = TestEnv::new("gen-new-csproj", None);
    write_ws_file(&env, "src/Api/Api.csproj", API_CSPROJ);
    write_ws_file(&env, "src/Api/Program.cs", "var builder = WebApplication.CreateBuilder(args);\n");
    setup_workspace(&env);
    connect_ai(&env);

    let selection = json!({
        "endpoints": [{ "method": "GET", "path": "/api/siparisler" }],
        "test_env_url": "https://staging.example.com"
    });
    let prepared = prepare_generation(&env, selection);
    let items = prepared["items"].as_array().unwrap();
    let test_projects = items.iter().find(|i| i["key"] == "test_projects").unwrap();
    assert!(test_projects["preview"].as_str().unwrap().contains("*.Tests.csproj"));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();

    let csproj_path = "tests/Order.Tests/Order.Tests.csproj";
    let test_path = "tests/Order.Tests/OrderApiTests.cs";
    env.transport.push_text(&generation_output(&[
        (csproj_path, CSPROJ),
        (test_path, NEW_TEST_FILE),
    ]));
    let approved = decide_ai(&env, &call_id);
    assert_eq!(approved["status"], "succeeded");
    let generated_id = approved["generated_test_id"].as_str().unwrap().to_string();
    assert_eq!(count_rows(&env, "test_runs"), 0, "no run before write approval");

    let write = ok(env.engine.call("tests.generate.prepareWrite", json!({ "generated_test_id": generated_id })));
    assert_eq!(write["payload"]["test_project"], csproj_path);
    let approval_id = write["approval_id"].as_str().unwrap().to_string();
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(generated_passed_results())));
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let run_id = decided["test_run_id"].as_str().unwrap().to_string();
    assert!(env.workspace.join(csproj_path).is_file());
    assert!(env.workspace.join(test_path).is_file());
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["run"]["target"], csproj_path);
    assert_eq!(detail["run"]["trigger"], "generated_tests");
    let requests = env.dotnet.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].target, csproj_path);
}

#[test]
fn approving_a_stale_test_write_is_refused_with_target_file_changed_and_invalidates() {
    let env = TestEnv::new("gen-context-changed", None);
    dotnet_workspace(&env);
    connect_ai(&env);
    let prepared = prepare_generation(&env, default_selection());
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(&generation_output(&[(
        "tests/Order.Tests/OrderTests.cs",
        &EXISTING_TESTS.replace("// mevcut test notu", "// mevcut test notu 2"),
    )]));
    let generated_id = decide_ai(&env, &call_id)["generated_test_id"].as_str().unwrap().to_string();
    let write = ok(env.engine.call("tests.generate.prepareWrite", json!({ "generated_test_id": generated_id })));
    let approval_id = write["approval_id"].as_str().unwrap().to_string();

    // Edit the target after prepareWrite but before decide.
    let user_edit = EXISTING_TESTS.replace("// mevcut test notu", "// kullanıcı sonradan düzenledi");
    fs::write(env.workspace.join("tests/Order.Tests/OrderTests.cs"), &user_edit).unwrap();
    let error = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(error.code, duyarga_contract::ErrorCode::TargetFileChanged);
    let details = error.details.unwrap();
    assert_eq!(details["approval_id"], approval_id.as_str());
    assert_eq!(details["generated_test_id"], generated_id.as_str());
    assert_eq!(details["files"], json!(["tests/Order.Tests/OrderTests.cs"]));
    // Approval invalidated, proposal failed, the user's edit is not overwritten, no run.
    let approval = env.approval(&approval_id);
    assert_eq!(approval.status, "invalidated");
    assert_eq!(approval.invalidated_reason.as_deref(), Some("context_changed"));
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen["state"], "failed");
    assert_eq!(
        fs::read_to_string(env.workspace.join("tests/Order.Tests/OrderTests.cs")).unwrap(),
        user_edit
    );
    assert_eq!(count_rows(&env, "test_runs"), 0);
    assert_eq!(count_rows(&env, "snapshots"), 0);
}

#[test]
fn startup_recovery_cancels_pending_generation_calls_and_invalidates_approved_approvals() {
    let env = TestEnv::new("gen-restart", None);
    dotnet_workspace(&env);
    connect_ai(&env);
    // 1) awaiting_approval generation call → cancelled on restart (never auto-approved).
    let prepared = prepare_generation(&env, default_selection());
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let reopened = env.reopen();
    {
        let db = env.db();
        let conn = db.conn();
        let call = duyarga_store::repos::ai::get_call(&conn, &call_id).unwrap().unwrap();
        assert_eq!(call.status, "cancelled");
        assert_eq!(call.error_code.as_deref(), Some("APP_RESTARTED"));
    }

    // 2) an approval left `approved` (not executed) by a crash is invalidated;
    //    the proposal itself stays `proposed` and can be prepared again.
    let prepared = ok(reopened.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": default_selection() }),
    ));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(&generation_output(&[(
        "tests/Order.Tests/OrderApiTests.cs",
        NEW_TEST_FILE,
    )]));
    let approved = ok(reopened.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    let generated_id = approved["generated_test_id"].as_str().unwrap().to_string();
    let write = ok(reopened.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id }),
    ));
    let approval_id = write["approval_id"].as_str().unwrap().to_string();
    {
        let db = env.db();
        let conn = db.conn();
        conn.execute("UPDATE approvals SET status = 'approved' WHERE id = ?1", [&approval_id])
            .unwrap();
    }
    let reopened2 = env.reopen();
    let approval = env.approval(&approval_id);
    assert_eq!(approval.status, "invalidated");
    assert_eq!(approval.invalidated_reason.as_deref(), Some("app_restarted"));
    let gen_row = {
        let db = env.db();
        let conn = db.conn();
        generated_repo::get(&conn, &generated_id).unwrap().unwrap()
    };
    assert_eq!(gen_row.state, "proposed");
    let gen = ok(reopened2.call(
        "tests.generate.get",
        json!({ "generated_test_id": generated_id }),
    ));
    assert_eq!(gen["state"], "proposed");
    let write2 = ok(reopened2.call(
        "tests.generate.prepareWrite",
        json!({ "generated_test_id": generated_id }),
    ));
    assert_ne!(write2["approval_id"], approval_id.as_str());
    assert!(!env.workspace.join("tests/Order.Tests/OrderApiTests.cs").exists());
}

#[test]
fn generated_run_build_failure_is_reflected_on_the_run_and_proposal_stays_written() {
    let env = TestEnv::new("gen-build-fail", None);
    dotnet_workspace(&env);
    connect_ai(&env);
    let prepared = prepare_generation(&env, default_selection());
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.push_text(&generation_output(&[("tests/Order.Tests/OrderApiTests.cs", NEW_TEST_FILE)]));
    let generated_id = decide_ai(&env, &call_id)["generated_test_id"].as_str().unwrap().to_string();
    let write = ok(env.engine.call("tests.generate.prepareWrite", json!({ "generated_test_id": generated_id })));
    let approval_id = write["approval_id"].as_str().unwrap().to_string();
    env.dotnet.push(FakeDotnetReply::Result(DotnetRunResult {
        status: duyarga_testkit::dotnet::DotnetRunStatus::BuildFailed,
        results: Vec::new(),
        totals: RunTotals::default(),
        duration_ms: 15,
        error_code: Some("BUILD_FAILED".into()),
        error_message: Some("error CS1002: ; expected".into()),
    }));
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let run_id = decided["test_run_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "build_failed");
    assert_eq!(detail["run"]["error_code"], "BUILD_FAILED");
    let gen = ok(env.engine.call("tests.generate.get", json!({ "generated_test_id": generated_id })));
    assert_eq!(gen["state"], "approved_written");
    assert_eq!(gen["run_id"], run_id.as_str());
}
