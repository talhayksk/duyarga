//! Security hotfix round (2026-12-29) S2-01 regression tests: every file-content
//! item placed into an AI context manifest is canonical-redacted BEFORE the
//! manifest is hashed, stored in `ai_calls.context_manifest_json` (SQLite/WAL)
//! and rendered into a provider request body or CLI stdin prompt.
//!
//! Covers the four manifest builders: `fix.prepareAi` (solve + own_proposal),
//! `tests.generate.prepare` (CLI connection -> stdin prompt), `tests.fix.prepareAi`
//! and `packages.fix.prepareAi`. Non-secret content stays usable and the manifest
//! hash still verifies end to end.

mod support;

use duyarga_ai::context::{verify_manifest, StoredContext};
use duyarga_contract::vocab::{CliAgentId, TestFramework, TestOutcome};
use duyarga_report::mask_secret;
use duyarga_store::rows::AiCallRow;
use serde_json::{json, Value};
use std::fs;
use std::time::{Duration, Instant};
use support::*;

// Fixture secrets in `fixtures/sample-dotnet/src/Siparis.Api/appsettings.json`.
const RAW_AWS: &str = "AKIAZ7Q2M4X9T8K3L5P6";
const RAW_PASSWORD: &str = "Sup3rS3cret!Pass";
const RAW_JWT: &str = "k9Qv!2mZx7#Lp4Rw8$Tf1Yb6Nc3Hd5Sg";

fn write_ws(env: &TestEnv, rel: &str, content: &str) {
    let path = env.workspace.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn grant_and_choose(env: &TestEnv) {
    grant_privacy(&env.engine);
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));
}

/// (a) manifest text (public preview and stored `ai_calls` row) has no raw
/// secret; masked forms and non-secret content are present; (c) the manifest
/// hash and every item hash still verify.
fn assert_manifest_redacted(call: &AiCallRow, raws: &[&str], masked: &[&str], keep: &[&str]) {
    let manifest = &call.context_manifest_json;
    for raw in raws {
        assert!(!manifest.contains(raw), "raw secret leaked into manifest: {raw}");
    }
    for m in masked {
        assert!(manifest.contains(m), "masked form missing from manifest: {m}");
    }
    for k in keep {
        assert!(manifest.contains(k), "non-secret content missing from manifest: {k}");
    }
    let ctx: StoredContext = serde_json::from_str(manifest).expect("manifest parses");
    verify_manifest(&ctx, &call.context_hash).expect("manifest hash and item hashes verify");
    for item in &ctx.items {
        assert_eq!(item.bytes as usize, item.content.len(), "item {} byte size", item.key);
        assert_eq!(
            item.sha256,
            duyarga_ai::canonical::sha256_hex(item.content.as_bytes()),
            "item {} sha256 reflects the redacted content",
            item.key
        );
        for raw in raws {
            assert!(!item.content.contains(raw), "raw secret in stored item {}", item.key);
        }
    }
}

fn files_containing(dir: &std::path::Path, needle: &str) -> Vec<String> {
    fn walk(dir: &std::path::Path, needle: &str, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, needle, out);
            } else if let Ok(bytes) = fs::read(&path) {
                if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                    out.push(path.to_string_lossy().to_string());
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, needle, &mut out);
    out
}

fn assert_no_raw_in_data_dir(env: &TestEnv, raws: &[&str]) {
    for raw in raws {
        let hits = files_containing(&env.data_dir, raw);
        assert!(
            hits.is_empty(),
            "raw secret persisted in the data dir (DB/WAL): {raw} in {hits:?}"
        );
    }
}

fn assert_body_redacted(body: &str, raws: &[&str], masked: &[&str], keep: &[&str]) {
    for raw in raws {
        assert!(!body.contains(raw), "raw secret sent to the provider/CLI: {raw}");
    }
    for m in masked {
        assert!(body.contains(m), "masked form missing from sent body: {m}");
    }
    for k in keep {
        assert!(body.contains(k), "non-secret content missing from sent body: {k}");
    }
}

// ---------------------------------------------------------------------------
// 1) fix.prepareAi (solve + own_proposal) with secret findings / files
// ---------------------------------------------------------------------------

#[test]
fn fix_prepare_ai_redacts_secret_files_in_manifests_and_approved_bodies() {
    let env = TestEnv::new("sec-fix", Some("sample-dotnet"));

    // Extra fixture file with the remaining secret shapes (PEM block, GitHub
    // token, Google key, Stripe key), assembled at runtime.
    let pem_body = ["MIIEow", "IBAAKCAQEAtestpemline0123456789"].concat();
    let github = ["github_pat_", "11TESTTOKEN_abcdefghijklmnopqrstuvwxyz012345"].concat();
    let google = ["AIza", "SyA1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q"].concat();
    let stripe = ["sk_live_", "TestToken0123456789abcdef"].concat();
    let secrets_file = format!(
        "(fake fixture secrets)\n-----BEGIN RSA PRIVATE KEY-----\n{pem_body}\n-----END RSA PRIVATE KEY-----\nGITHUB_TOKEN={github}\nGOOGLE_KEY={google}\nSTRIPE_KEY={stripe}\n"
    );
    write_ws(&env, "src/Siparis.Api/secrets.txt", &secrets_file);

    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    env.transport.clear_requests();

    let masked_aws = mask_secret(RAW_AWS);
    let masked_password = mask_secret(RAW_PASSWORD);
    let masked_jwt = mask_secret(RAW_JWT);
    let all_raws = [RAW_AWS, RAW_PASSWORD, RAW_JWT];

    // --- solve on the secret finding in appsettings.json ---
    let aws_finding = finding_by_rule(&env.engine, &session_id, "DUY-SEC-AWSKEY");
    let finding_id = aws_finding["finding_id"].as_str().unwrap().to_string();
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let public_json = prepared.to_string();
    for raw in all_raws {
        assert!(!public_json.contains(raw), "raw secret in prepareAi response: {raw}");
    }
    assert!(public_json.contains(&masked_aws), "public preview shows the masked secret");
    assert!(!prepared["items"].as_array().unwrap().is_empty());
    for item in prepared["items"].as_array().unwrap() {
        assert!(item.get("content").is_none(), "public item never carries content");
    }
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "awaiting_approval");
    assert_manifest_redacted(
        &call,
        &all_raws,
        &[&masked_aws, &masked_password, &masked_jwt],
        &["ConnectionStrings", "Aws", "eu-central-1", "Logging"],
    );
    assert_no_raw_in_data_dir(&env, &all_raws);
    assert_eq!(env.transport.request_count(), 0, "prepare sends nothing");

    // Approve: the provider body is the approved (redacted) manifest only.
    env.transport.push_text(
        openai_fix(
            "Bolgeyi degistir",
            "src/Siparis.Api/appsettings.json",
            "\"Region\": \"eu-central-1\"",
            "\"Region\": \"eu-west-1\"",
        )
        .to_string(),
    );
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(env.transport.request_count(), 1);
    let body = String::from_utf8(env.transport.last_request().body).unwrap();
    assert_body_redacted(
        &body,
        &all_raws,
        &[&masked_aws, &masked_password, &masked_jwt],
        &["eu-central-1", "ConnectionStrings"],
    );
    assert_no_raw_in_data_dir(&env, &all_raws);

    // --- own_proposal mode on another finding in the same file ---
    let conn_finding = finding_by_rule(&env.engine, &session_id, "DUY-SEC-CONNSTR");
    let conn_id = conn_finding["finding_id"].as_str().unwrap().to_string();
    let prepared_own = ok(env.engine.call(
        "fix.prepareAi",
        json!({
            "finding_id": conn_id,
            "mode": "own_proposal",
            "instruction": "Baglanti dizesini ortam degiskeninden okunacak sekilde duzenle"
        }),
    ));
    let own_call_id = prepared_own["ai_call_id"].as_str().unwrap().to_string();
    assert!(!prepared_own.to_string().contains(RAW_PASSWORD));
    let own_call = env.ai_call(&own_call_id);
    assert_eq!(own_call.purpose, "own_proposal_to_diff");
    assert_manifest_redacted(
        &own_call,
        &all_raws,
        &[&masked_aws, &masked_password, &masked_jwt],
        &["eu-central-1", "Baglanti dizesini ortam degiskeninden"],
    );
    env.transport.push_text(
        openai_fix(
            "Bolgeyi degistir (kendi onerim)",
            "src/Siparis.Api/appsettings.json",
            "\"Region\": \"eu-central-1\"",
            "\"Region\": \"eu-north-1\"",
        )
        .to_string(),
    );
    let own_decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": own_call_id, "decision": "approve" }),
    ));
    assert_eq!(own_decided["status"], "succeeded");
    assert_eq!(env.transport.request_count(), 2);
    let own_body = String::from_utf8(env.transport.last_request().body).unwrap();
    assert_body_redacted(
        &own_body,
        &all_raws,
        &[&masked_aws, &masked_password],
        &["eu-central-1"],
    );

    // --- secret file with PEM / GitHub / Google / Stripe shapes ---
    let security_findings = findings_list(&env.engine, &session_id);
    let secrets_finding = security_findings
        .iter()
        .find(|f| f["location"]["file"] == "src/Siparis.Api/secrets.txt")
        .expect("scan reports a secret finding in secrets.txt");
    let secrets_finding_id = secrets_finding["finding_id"].as_str().unwrap().to_string();
    let prepared_txt = prepare_solve(&env.engine, &secrets_finding_id, None);
    let txt_call_id = prepared_txt["ai_call_id"].as_str().unwrap().to_string();
    let txt_call = env.ai_call(&txt_call_id);
    let txt_raws = [pem_body.as_str(), github.as_str(), google.as_str(), stripe.as_str()];
    let full_mask = "••••••••";
    assert_manifest_redacted(
        &txt_call,
        &txt_raws,
        &[full_mask, "GITHUB_TOKEN=", "GOOGLE_KEY=", "STRIPE_KEY="],
        &["fake fixture secrets"],
    );
    assert!(!txt_call.context_manifest_json.contains("BEGIN RSA PRIVATE KEY"));
    assert_no_raw_in_data_dir(&env, &txt_raws);
}

// ---------------------------------------------------------------------------
// 2) tests.generate.prepare: csproj + test-file excerpts, CLI stdin prompt
// ---------------------------------------------------------------------------

#[test]
fn generate_prepare_redacts_excerpts_and_cli_stdin_prompt() {
    let env = TestEnv::new("sec-gen", None);
    let raw_csproj = "AKIAIOSFODNN7EXAMPXY";
    let raw_test = "ghp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let raw_password = "Password=GenSecretPass1234";
    write_ws(
        &env,
        "src/Api/Api.csproj",
        &format!(
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n  <!-- {raw_csproj} -->\n  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>\n</Project>\n"
        ),
    );
    write_ws(
        &env,
        "tests/Order.Tests/Order.Tests.csproj",
        "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><IsTestProject>true</IsTestProject></PropertyGroup></Project>",
    );
    write_ws(
        &env,
        "tests/Order.Tests/OrderTests.cs",
        &format!(
            "using Xunit;\n// {raw_test}\n// {raw_password}\npublic class OrderTests\n{{\n    [Fact]\n    public void Creates()\n    {{\n        Assert.Equal(1, 1);\n    }}\n}}\n"
        ),
    );
    grant_and_choose(&env);
    env.cli.set_available(CliAgentId::Opencode, true);
    ok(env.engine.call("ai.connectCli", json!({ "agent_id": "opencode" })));

    let selection = json!({
        "endpoints": [{ "method": "GET", "path": "/api/siparisler", "description": "Siparis listesi" }],
        "modules": [{ "name": "Siparis.Application/SiparisService", "description": "Siparis servisi" }],
        "project": "src/Api/Api.csproj",
        "test_env_url": "https://staging.example.com"
    });
    let prepared = ok(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": selection }),
    ));
    assert_eq!(prepared["connection_kind"], "cli");
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let call = env.ai_call(&call_id);
    let raws = [raw_csproj, raw_test, raw_password];
    let masked = [mask_secret(raw_csproj), mask_secret(raw_test)];
    assert_manifest_redacted(
        &call,
        &raws,
        &[&masked[0], &masked[1]],
        &["<TargetFramework>", "[Fact]", "OrderTests"],
    );
    assert!(!prepared.to_string().contains(raw_csproj));
    assert_no_raw_in_data_dir(&env, &raws);
    assert_eq!(env.cli.run_count(), 0, "prepare sends nothing");

    let new_test = "using Xunit;\npublic class GeneratedTests { [Fact] public void Works() { Assert.Equal(1, 1); } }\n";
    env.cli.push_stdout(
        &json!({
            "summary": "Testler uretildi",
            "files": [{ "path": "tests/Order.Tests/GeneratedTests.cs", "content": new_test }]
        })
        .to_string(),
    );
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(env.cli.run_count(), 1, "CLI runs only after approval");
    let req = &env.cli.requests()[0];
    let stdin = String::from_utf8(req.stdin.clone().expect("prompt on stdin")).unwrap();
    assert_body_redacted(
        &stdin,
        &raws,
        &[&masked[0], &masked[1]],
        &["staging.example.com", "<TargetFramework>", "[Fact]"],
    );
    for arg in &req.args {
        assert!(!arg.contains(raw_csproj) && !arg.contains(raw_test), "secret in argv");
    }
    assert_no_raw_in_data_dir(&env, &raws);
}

// ---------------------------------------------------------------------------
// 3) tests.fix.prepareAi: source window around a failing test
// ---------------------------------------------------------------------------

const TEST_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="17.11.0" />
    <PackageReference Include="xunit" Version="2.9.0" />
  </ItemGroup>
</Project>"#;
const TESTS_PATH: &str = "tests/Order.Tests/OrderTests.cs";
const SERVICE_PATH: &str = "src/OrderService.cs";
const SERVICE_ORIGINAL: &str = "namespace Siparis.Application;\n\npublic class OrderService\n{\n    public decimal ImportLimit()\n    {\n        return 1.0m;\n    }\n}\n";
const TEST_KEY: &str = "Siparis.Tests.OrderTests.Import_Throws";

fn wait_run(engine: &duyarga_core::Engine, run_id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let detail = ok(engine.call("tests.get", json!({ "run_id": run_id })));
        let status = detail["run"]["status"].as_str().unwrap_or("");
        let settled = status != "running" && (status != "cancelled" || detail["run"]["duration_ms"].is_u64());
        if settled {
            return detail;
        }
        assert!(Instant::now() < deadline, "test run {run_id} never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn test_fix_prepare_ai_redacts_the_failing_test_file_window() {
    let env = TestEnv::new("sec-test-fix", None);
    let raw_aws = "AKIAIOSFODNN7EXAMPYZ";
    let raw_password = "Password=TestFixSecret9876";
    let mut test_content = String::from("using Xunit;\n\nnamespace Siparis.Tests;\n\npublic class OrderTests\n{\n");
    for i in 0..40 {
        test_content.push_str(&format!("    // filler line {i}\n"));
    }
    // Secret lines sit INSIDE the ±20-line window around the failing line.
    test_content.push_str(&format!("    // fake fixture: {raw_aws}\n"));
    test_content.push_str(&format!("    // fake fixture: {raw_password}\n"));
    test_content.push_str("    [Fact]\n    public void Import_Throws()\n    {\n");
    let fail_line = test_content.lines().count() as u32 + 1;
    test_content.push_str("        Assert.Equal(13.0m, new Siparis.Application.OrderService().ImportLimit());\n");
    test_content.push_str("    }\n}\n");
    write_ws(&env, "tests/Order.Tests/Order.Tests.csproj", TEST_CSPROJ);
    write_ws(&env, TESTS_PATH, &test_content);
    write_ws(&env, SERVICE_PATH, SERVICE_ORIGINAL);
    grant_and_choose(&env);
    connect_openai(&env);
    env.transport.clear_requests();

    let mut failed = test_result(TestFramework::Dotnet, TEST_KEY, TestOutcome::Failed);
    failed.name = TEST_KEY.into();
    failed.duration_ms = Some(12);
    failed.failure_message = Some("Assert.Equal() Failure: expected 13.0m but got 1.0m".into());
    failed.location_file = Some(TESTS_PATH.into());
    failed.location_line = Some(fail_line);
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![failed])));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    let result_id = detail["results"][0]["id"].as_str().unwrap().to_string();

    let prepared = ok(env.engine.call(
        "tests.fix.prepareAi",
        json!({ "test_result_id": result_id }),
    ));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let call = env.ai_call(&call_id);
    let raws = [raw_aws, raw_password];
    let masked_aws = mask_secret(raw_aws);
    assert_manifest_redacted(
        &call,
        &raws,
        &[&masked_aws],
        &["[Fact]", "Import_Throws", "OrderService"],
    );
    assert!(!prepared.to_string().contains(raw_aws));
    assert_no_raw_in_data_dir(&env, &raws);

    env.transport.push_text(
        json!({
            "summary": "ImportLimit sinirini duzelt",
            "root_cause": "OrderService.ImportLimit eski siniri donduruyor.",
            "edits": [{ "path": SERVICE_PATH, "find": "return 1.0m;", "replace": "return 13.0m;" }]
        })
        .to_string(),
    );
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(env.transport.request_count(), 1);
    let body = String::from_utf8(env.transport.last_request().body).unwrap();
    assert_body_redacted(
        &body,
        &raws,
        &[&masked_aws],
        &["[Fact]", "Import_Throws"],
    );
    assert_no_raw_in_data_dir(&env, &raws);
}

// ---------------------------------------------------------------------------
// 4) packages.fix.prepareAi: build-error source window
// ---------------------------------------------------------------------------

const PKG_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Newtonsoft.Json" Version="12.0.3" />
  </ItemGroup>
</Project>
"#;

fn wait_update(engine: &duyarga_core::Engine, update_id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let value = ok(engine.call("packages.update.get", json!({ "update_id": update_id })));
        let state = value["state"].as_str().unwrap_or("").to_string();
        if !matches!(state.as_str(), "running" | "approved" | "proposed") {
            return value;
        }
        assert!(Instant::now() < deadline, "update stuck in {state}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn packages_fix_prepare_ai_redacts_the_build_error_source_window() {
    let env = TestEnv::new("sec-pkg-fix", None);
    let raw_aws = "AKIAIOSFODNN7EXAMPZA";
    let raw_password = "Password=PkgFixSecret5432";
    let app_cs = format!(
        "using Newtonsoft.Json;\nnamespace App;\n// {raw_aws}\npublic class Parser\n{{\n    // {raw_password}\n    public object Parse(string json)\n    {{\n        return JsonConvert.DeserializeObject(json);\n    }}\n    // filler below the window\n{}\n}}\n",
        (0..130).map(|i| format!("    // filler {i}")).collect::<Vec<_>>().join("\n")
    );
    write_ws(&env, "App/App.csproj", PKG_CSPROJ);
    write_ws(
        &env,
        "App/packages.lock.json",
        r#"{"version":2,"dependencies":{"net10.0":{"Newtonsoft.Json":{"type":"Direct","requested":"[12.0.3, )","resolved":"12.0.3"}}}}"#,
    );
    write_ws(&env, "App/App.cs", &app_cs);
    grant_and_choose(&env);
    env.dotnet_probe.set(
        &["10.0.405 [C:\\Program Files\\dotnet\\sdk]"],
        &["Microsoft.NETCore.App 10.0.0 [C:\\Program Files\\dotnet]"],
    );
    let refreshed = ok(env.engine.call("packages.inventory.refresh", json!({})));
    let inventory_id = refreshed["inventory"]["id"].as_str().unwrap().to_string();
    let item_id = refreshed["inventory"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Newtonsoft.Json")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    env.process.set_failure(
        "dotnet",
        &["build", "--no-restore", "-c", "Debug"],
        "App/App.cs(9,16): error CS0246: The type or namespace name 'JsonConvert' could not be found",
    );
    let prepared_update = ok(env.engine.call(
        "packages.prepareUpdate",
        json!({ "inventory_id": inventory_id, "items": [{ "inventory_item_id": item_id, "to_version": "13.0.3" }] }),
    ));
    let approval_id = prepared_update["approval_id"].as_str().unwrap().to_string();
    let update_id = prepared_update["payload"]["update_id"].as_str().unwrap().to_string();
    ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve", "confirmations": { "major_ack": true } }),
    ));
    let update = wait_update(&env.engine, &update_id);
    assert_eq!(update["state"], "unverified", "setup expects a failed build: {update}");

    connect_openai(&env);
    env.transport.clear_requests();
    let prepared = ok(env.engine.call(
        "packages.fix.prepareAi",
        json!({ "update_id": update_id }),
    ));
    assert_eq!(prepared["status"], "awaiting_approval");
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let call = env.ai_call(&call_id);
    let raws = [raw_aws, raw_password];
    let masked_aws = mask_secret(raw_aws);
    assert_manifest_redacted(
        &call,
        &raws,
        &[&masked_aws],
        &["error CS0246", "JsonConvert.DeserializeObject", "App/App.cs"],
    );
    assert!(!prepared.to_string().contains(raw_aws));
    assert_no_raw_in_data_dir(&env, &raws);

    env.transport.push_text(
        json!({
            "summary": "JsonConvert kullanimini duzelt",
            "root_cause": "Newtonsoft.Json 13 surumunde JsonConvert imzasi degisti.",
            "edits": [{
                "path": "App/App.cs",
                "find": "        return JsonConvert.DeserializeObject(json);",
                "replace": "        return System.Text.Json.JsonSerializer.Deserialize<object>(json);"
            }]
        })
        .to_string(),
    );
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(env.transport.request_count(), 1);
    let body = String::from_utf8(env.transport.last_request().body).unwrap();
    assert_body_redacted(
        &body,
        &raws,
        &[&masked_aws],
        &["error CS0246", "JsonConvert.DeserializeObject"],
    );
    assert_no_raw_in_data_dir(&env, &raws);
}
