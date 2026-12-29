//! QA round 12 (Tur 13 security hotfix, commit 52ce9b1) independent tests.
//!
//! Written from the security findings (`.team/09-security-r2.md`) and the round
//! 12 decisions — not derived from the build's `sec_hotfix.rs` / `git_hardening.rs`.
//! Secrets are assembled at runtime and the fixture workspace is created from
//! scratch so a leaked raw value is detectable in the manifest, the SQLite/WAL
//! data dir, the approved provider body / CLI stdin prompt and the stored
//! `fixes.files_json` diff view.
//!
//! Covers:
//!  - S2-01: `fix.prepareAi` (solve + own_proposal), `tests.generate.prepare` +
//!    approve (CLI stdin), `tests.fix.prepareAi` + approve, `packages.fix.prepareAi`
//!    + approve: masked forms + non-secret content present, manifest verifies,
//!    `fixes.files_json` masked while the raw file secret survives apply/revert.
//!  - S2-06: encoded traversal (`%2e%2e`, `%252e`, `%2f`, `%5c`) is rejected in
//!    `run.prepare` scope input and an encoded redirect target is out of scope
//!    (no request is ever sent to it).
//!  - S2-08: the process/HTTP boundary scan claim: `Command` and `reqwest` only
//!    in the allowed `forge`/`packages` files.

mod support;

use duyarga_ai::context::{verify_manifest, StoredContext};
use duyarga_active::transport::{HttpMethod, TransportRequest, TransportResponse};
use duyarga_contract::vocab::{CliAgentId, TestFramework, TestOutcome};
use duyarga_contract::ErrorCode;
use duyarga_report::mask_secret;
use duyarga_store::rows::AiCallRow;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use support::*;

const REQUIRED_FLAGS: &[&str] = &[
    "core.fsmonitor=false",
    "core.editor=true",
    "protocol.ext.allow=never",
];

fn write_ws(env: &TestEnv, rel: &str, content: &str) {
    let path = env.workspace.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn files_containing(dir: &Path, needle: &str, skip_snapshots: bool) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, needle: &str, skip_snapshots: bool, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if skip_snapshots && path == root.join("snapshots") {
                // Snapshots are the intentional raw-file backup used for byte-exact
                // revert; they are not the SQLite DB/WAL nor an AI manifest store.
                continue;
            }
            if path.is_dir() {
                walk(root, &path, needle, skip_snapshots, out);
            } else if let Ok(bytes) = fs::read(&path) {
                if !needle.is_empty() && bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                    out.push(path.to_string_lossy().to_string());
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, needle, skip_snapshots, &mut out);
    out
}

/// Before any fix is applied: the whole data dir (DB/WAL/manifests) is clean.
fn assert_no_raw_in_data_dir(env: &TestEnv, raws: &[&str], label: &str) {
    for raw in raws {
        let hits = files_containing(&env.data_dir, raw, false);
        assert!(
            hits.is_empty(),
            "[{label}] raw secret persisted in data dir (DB/WAL): {raw} in {hits:?}"
        );
    }
}

/// After an apply: DB/WAL/manifests stay clean; the pre-apply snapshot copy is
/// the documented raw backup and is excluded on purpose.
fn assert_no_raw_outside_snapshots(env: &TestEnv, raws: &[&str], label: &str) {
    for raw in raws {
        let hits = files_containing(&env.data_dir, raw, true);
        assert!(
            hits.is_empty(),
            "[{label}] raw secret persisted outside snapshots (DB/WAL): {raw} in {hits:?}"
        );
    }
}

/// Manifest invariants: no raw secret anywhere (stored JSON and items), every
/// masked form and every non-secret marker present, hash + item sha/bytes valid.
fn assert_manifest_redacted(call: &AiCallRow, raws: &[&str], masked: &[&str], keep: &[&str], label: &str) {
    let manifest = &call.context_manifest_json;
    for raw in raws {
        assert!(
            !manifest.contains(raw),
            "[{label}] raw secret leaked into context_manifest_json: {raw}"
        );
    }
    for m in masked {
        assert!(
            manifest.contains(m),
            "[{label}] masked form missing from manifest: {m}"
        );
    }
    let ctx: StoredContext = serde_json::from_str(manifest).expect("manifest parses");
    verify_manifest(&ctx, &call.context_hash).expect("manifest hash and item hashes verify");
    let mut all_item_text = String::new();
    for item in &ctx.items {
        assert_eq!(item.bytes as usize, item.content.len(), "[{label}] item {} byte size", item.key);
        assert_eq!(
            item.sha256,
            duyarga_ai::canonical::sha256_hex(item.content.as_bytes()),
            "[{label}] item {} sha256 is over the redacted content",
            item.key
        );
        for raw in raws {
            assert!(
                !item.content.contains(raw),
                "[{label}] raw secret in stored item {}: {raw}",
                item.key
            );
        }
        all_item_text.push_str(&item.content);
        all_item_text.push('\n');
    }
    for k in keep {
        assert!(
            all_item_text.contains(k),
            "[{label}] non-secret content missing from manifest items: {k}"
        );
    }
}

fn assert_body_redacted(body: &str, raws: &[&str], masked: &[&str], keep: &[&str], label: &str) {
    for raw in raws {
        assert!(!body.contains(raw), "[{label}] raw secret sent to provider/CLI: {raw}");
    }
    for m in masked {
        assert!(body.contains(m), "[{label}] masked form missing from sent body: {m}");
    }
    for k in keep {
        assert!(body.contains(k), "[{label}] non-secret content missing from sent body: {k}");
    }
}

// ---------------------------------------------------------------------------
// S2-01 (a) — fix.prepareAi (solve + own_proposal) + masked files_json + raw apply
// ---------------------------------------------------------------------------

#[test]
fn s2_01_fix_manifest_is_redacted_files_diff_is_masked_and_apply_writes_raw() {
    let env = TestEnv::new("qa-r12-s2-01-fix", None);
    // Runtime-assembled fake secrets (never real credentials).
    let raw_aws = format!("AKIA{}", "Q7R12A9B8C7D6E5F");
    // `mask_secret` is the canonical expected mask (4 + 8 bullets + 4).
    let raw_password = format!("PwQaR12{}Pass", "xSecr3t");
    let raw_jwt = format!("K9x2mZ7p{}", "L4wQ8rT5vY3n");
    let pem_body = format!("MIIEowIBAAKCAQEA{}", "qa12rT9wXyZ3abcdEFGH5678");
    let pem = format!("-----BEGIN RSA PRIVATE KEY-----\n{pem_body}\n-----END RSA PRIVATE KEY-----");
    assert!(raw_aws.len() == 20, "AWS key shape");
    let masked_aws = mask_secret(&raw_aws);
    let masked_password = mask_secret(&raw_password);
    let masked_jwt = mask_secret(&raw_jwt);

    let appsettings = format!(
        "{{\n  \"ConnectionStrings\": {{\n    \"Default\": \"Server=db.qa;Database=App;User Id=app;Password={raw_password};\"\n  }},\n  \"Aws\": {{\n    \"AccessKeyId\": \"{raw_aws}\",\n    \"Region\": \"eu-central-1\"\n  }},\n  \"JwtSigningKey\": \"{raw_jwt}\",\n  \"Logging\": {{\n    \"LogLevel\": \"Information\"\n  }}\n}}\n"
    );
    write_ws(&env, "src/Api/Api.csproj", "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>\n</Project>\n");
    write_ws(&env, "src/Api/appsettings.json", &appsettings);
    write_ws(&env, "src/Api/Program.cs", "Console.WriteLine(\"qa-r12-secret-free-marker\");\n");
    write_ws(
        &env,
        "src/Api/secrets.txt",
        &format!("fixture pem block below\n{pem}\nfixture-region: eu-north-1\n"),
    );

    let (session_id, _) = setup_scanned(&env);
    let findings = findings_list(&env.engine, &session_id);
    let in_file = |file: &str| -> Vec<Value> {
        findings
            .iter()
            .filter(|f| f["location"]["file"] == file)
            .cloned()
            .collect()
    };
    let app_findings = in_file("src/Api/appsettings.json");
    let aws_finding = app_findings
        .iter()
        .find(|f| f["rule_id"] == "DUY-SEC-AWSKEY")
        .unwrap_or_else(|| panic!("no DUY-SEC-AWSKEY finding: {app_findings:?}"));
    let conn_finding = app_findings
        .iter()
        .find(|f| f["rule_id"] == "DUY-SEC-CONNSTR")
        .unwrap_or_else(|| panic!("no DUY-SEC-CONNSTR finding: {app_findings:?}"));
    let pem_finding = in_file("src/Api/secrets.txt")
        .into_iter()
        .next()
        .expect("scan finds the PEM secret in secrets.txt");
    let aws_id = aws_finding["finding_id"].as_str().unwrap().to_string();
    let conn_id = conn_finding["finding_id"].as_str().unwrap().to_string();
    let pem_id = pem_finding["finding_id"].as_str().unwrap().to_string();

    connect_openai(&env);
    env.transport.clear_requests();

    let raws = [
        raw_aws.as_str(),
        raw_password.as_str(),
        raw_jwt.as_str(),
        pem_body.as_str(),
    ];
    let masked = [
        masked_aws.as_str(),
        masked_password.as_str(),
        masked_jwt.as_str(),
    ];

    // ---- 1) solve on the AWS secret finding --------------------------------
    let prepared = prepare_solve(&env.engine, &aws_id, None);
    let public_json = prepared.to_string();
    for raw in raws {
        assert!(!public_json.contains(raw), "raw secret in prepareAi response: {raw}");
    }
    assert!(public_json.contains(&masked_aws), "public preview keeps the masked form");
    assert!(prepared["items"].as_array().unwrap().iter().all(|i| i.get("content").is_none()));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "awaiting_approval");
    assert_manifest_redacted(
        &call,
        &raws,
        &masked,
        &["ConnectionStrings", "eu-central-1", "Logging", "Information"],
        "fix solve",
    );
    assert_no_raw_in_data_dir(&env, &raws, "fix solve prepare");
    assert_eq!(env.transport.request_count(), 0, "prepare sends nothing");

    // Approve with an edit whose diff context touches the AWS line and the JWT line.
    env.transport.push_text(
        openai_fix(
            "qa region degistir",
            "src/Api/appsettings.json",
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
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();
    assert_eq!(env.transport.request_count(), 1);
    let body = String::from_utf8(env.transport.last_request().body).unwrap();
    assert_body_redacted(&body, &raws, &masked, &["eu-central-1", "ConnectionStrings"], "fix approve body");
    assert_no_raw_in_data_dir(&env, &raws, "fix approve");
    assert_eq!(
        env.transport.last_request().url.contains(&raw_aws),
        false,
        "no secret in request URL"
    );

    // fixes.files_json (stored diff view) is masked; raw secrets are absent.
    let fix = env.fix(&fix_id);
    assert_eq!(fix.state, "proposed");
    assert_eq!(fix.origin, "ai_solve");
    assert!(!fix.files_json.contains(&raw_aws), "raw AWS in files_json");
    assert!(!fix.files_json.contains(&raw_jwt), "raw JWT in files_json");
    assert!(!fix.files_json.contains(&raw_password), "raw password in files_json");
    assert!(fix.files_json.contains(&masked_aws), "masked AWS missing from files_json");
    assert!(fix.files_json.contains(&masked_jwt), "masked JWT missing from files_json");
    assert!(fix.files_json.contains("eu-west-1"), "diff view keeps the new non-secret line");
    let detail = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    let diff_text = detail["files"][0]["diff"].as_str().unwrap();
    for raw in raws {
        assert!(!diff_text.contains(raw), "raw secret in fix.get diff: {raw}");
    }
    assert!(diff_text.contains(&masked_aws));
    assert!(detail["files"][0]["diff"].as_str().unwrap().contains("eu-central-1"));

    // Apply the approved fix: the raw file on disk keeps every raw secret intact.
    let prepared_apply = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = prepared_apply["approval_id"].as_str().unwrap().to_string();
    assert_eq!(
        prepared_apply["payload"].to_string().contains(&raw_aws),
        false,
        "approval payload never carries the raw secret"
    );
    let applied = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(applied["approval"]["status"], "executed");
    assert_eq!(
        applied["approval"]["result"]["rescan_outcome"], "still_open",
        "the AWS key finding must still be open after a Region-only edit"
    );
    let expected_disk = appsettings.replace(
        "\"Region\": \"eu-central-1\"",
        "\"Region\": \"eu-west-1\"",
    );
    let on_disk = fs::read_to_string(env.workspace.join("src/Api/appsettings.json")).unwrap();
    assert_eq!(on_disk, expected_disk, "apply writes the exact raw edit");
    assert!(on_disk.contains(&raw_aws), "raw AWS survives apply");
    assert!(on_disk.contains(&raw_password), "raw password survives apply");
    assert!(on_disk.contains(&raw_jwt), "raw JWT survives apply");
    assert_no_raw_outside_snapshots(&env, &raws, "fix applied (raw edits contain no secret)");
    // The raw pre-apply snapshot backup lives only under data/snapshots/<id>/.
    let snap_hits = files_containing(&env.data_dir, &raw_aws, false);
    assert!(
        snap_hits.iter().any(|p| p.contains("snapshots")),
        "expected the raw pre-apply snapshot backup: {snap_hits:?}"
    );

    // Revert restores the original raw bytes.
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    let restored = fs::read_to_string(env.workspace.join("src/Api/appsettings.json")).unwrap();
    assert_eq!(restored, appsettings, "revert restores the raw original bytes");

    // ---- 2) own_proposal mode on the connection-string finding --------------
    let prepared_own = ok(env.engine.call(
        "fix.prepareAi",
        json!({
            "finding_id": conn_id,
            "mode": "own_proposal",
            "instruction": "Log seviyesini ortamdan okuyacak sekilde duzenle"
        }),
    ));
    let own_call_id = prepared_own["ai_call_id"].as_str().unwrap().to_string();
    assert!(!prepared_own.to_string().contains(&raw_password));
    let own_call = env.ai_call(&own_call_id);
    assert_eq!(own_call.purpose, "own_proposal_to_diff");
    assert_manifest_redacted(
        &own_call,
        &raws,
        &masked,
        &["eu-central-1", "Log seviyesini ortamdan"],
        "fix own_proposal",
    );
    assert_no_raw_outside_snapshots(&env, &raws, "own_proposal prepare");

    env.transport.push_text(
        openai_fix(
            "qa log seviyesi",
            "src/Api/appsettings.json",
            "\"LogLevel\": \"Information\"",
            "\"LogLevel\": \"Warning\"",
        )
        .to_string(),
    );
    let own_decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": own_call_id, "decision": "approve" }),
    ));
    assert_eq!(own_decided["status"], "succeeded");
    let own_fix_id = own_decided["fix_id"].as_str().unwrap().to_string();
    assert_eq!(env.transport.request_count(), 2);
    let own_body = String::from_utf8(env.transport.last_request().body).unwrap();
    assert_body_redacted(&own_body, &raws, &masked, &["eu-central-1"], "own_proposal approve body");
    assert_no_raw_outside_snapshots(&env, &raws, "own_proposal approve");
    let own_fix = env.fix(&own_fix_id);
    assert_eq!(own_fix.origin, "ai_own_proposal");
    assert!(own_fix.diff_json.contains("Log seviyesini ortamdan"), "instruction stored");
    for raw in raws {
        assert!(!own_fix.files_json.contains(raw), "raw secret in own_proposal files_json: {raw}");
    }
    // The LogLevel context touches the JWT line above it, so the masked JWT shows.
    assert!(own_fix.files_json.contains(&masked_jwt), "masked JWT missing from own_proposal files_json");
    let rejected = ok(env.engine.call("fix.reject", json!({ "fix_id": own_fix_id })));
    assert_eq!(rejected["state"], "rejected");

    // ---- 3) PEM secret file: whole block masked, note kept -------------------
    let prepared_pem = prepare_solve(&env.engine, &pem_id, None);
    let pem_call_id = prepared_pem["ai_call_id"].as_str().unwrap().to_string();
    assert!(!prepared_pem.to_string().contains(&pem_body));
    let pem_call = env.ai_call(&pem_call_id);
    assert_manifest_redacted(
        &pem_call,
        &[pem_body.as_str(), pem.as_str()],
        &["••••••••"],
        &["fixture-region: eu-north-1"],
        "pem solve",
    );
    assert!(
        !pem_call.context_manifest_json.contains("BEGIN RSA PRIVATE KEY"),
        "PEM block must be masked as a whole (not only its body)"
    );
    assert_no_raw_outside_snapshots(&env, &[pem_body.as_str()], "pem prepare");
    let denied = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": pem_call_id, "decision": "deny" }),
    ));
    assert_eq!(denied["status"], "denied");
    assert_eq!(env.transport.request_count(), 2, "deny sends nothing");
}

// ---------------------------------------------------------------------------
// S2-01 (b) — tests.generate.prepare + approve over a CLI connection (stdin)
// ---------------------------------------------------------------------------

const XUNIT_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="17.11.0" />
    <PackageReference Include="xunit" Version="2.9.0" />
  </ItemGroup>
</Project>"#;

fn grant_and_choose(env: &TestEnv) {
    grant_privacy(&env.engine);
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));
}

#[test]
fn s2_01_generate_prepare_manifest_and_cli_stdin_are_redacted() {
    let env = TestEnv::new("qa-r12-s2-01-gen", None);
    let raw_aws = format!("AKIA{}", "IOSFODNN7EXAMPQZ");
    let raw_gh = format!("ghp_{}", "QaR12Tk9mZx7Lp4Rw8Tf1Yb6Nc3Hd5Sg2Vj0");
    // DUY-SEC-CONNSTR capture: the value after `Password=`.
    let raw_pw_value = format!("GenQaR{}Secret99", "12");
    let masked_aws = mask_secret(&raw_aws);
    let masked_gh = mask_secret(&raw_gh);
    let masked_pw = mask_secret(&raw_pw_value);

    write_ws(
        &env,
        "src/Api/Api.csproj",
        &format!(
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n  <!-- qa fixture key: {raw_aws} -->\n  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>\n</Project>\n"
        ),
    );
    write_ws(&env, "tests/Order.Tests/Order.Tests.csproj", XUNIT_CSPROJ);
    write_ws(
        &env,
        "tests/Order.Tests/OrderTests.cs",
        &format!(
            "using Xunit;\n// fixture token: {raw_gh}\n// connection: Password={raw_pw_value};\npublic class OrderTests\n{{\n    [Fact]\n    public void Creates()\n    {{\n        Assert.Equal(1, 1);\n    }}\n}}\n"
        ),
    );
    grant_and_choose(&env);
    env.cli.set_available(CliAgentId::Opencode, true);
    ok(env.engine.call("ai.connectCli", json!({ "agent_id": "opencode" })));

    let selection = json!({
        "endpoints": [{ "method": "GET", "path": "/api/orders", "description": "Order listesi" }],
        "modules": [{ "name": "Api/OrderService", "description": "Siparis servisi" }],
        "project": "src/Api/Api.csproj",
        "test_env_url": "https://staging.qa-app.test"
    });
    let prepared = ok(env.engine.call(
        "tests.generate.prepare",
        json!({ "target": "dotnet", "selection": selection }),
    ));
    assert_eq!(prepared["connection_kind"], "cli");
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let call = env.ai_call(&call_id);
    let raws = [raw_aws.as_str(), raw_gh.as_str(), raw_pw_value.as_str()];
    let masked = [masked_aws.as_str(), masked_gh.as_str(), masked_pw.as_str()];
    assert_manifest_redacted(
        &call,
        &raws,
        &masked,
        &["<TargetFramework>", "[Fact]", "OrderTests", "staging.qa-app.test"],
        "generate prepare",
    );
    assert!(!prepared.to_string().contains(&raw_aws));
    assert!(!prepared.to_string().contains(&raw_gh));
    assert_no_raw_in_data_dir(&env, &raws, "generate prepare");
    assert_eq!(env.cli.run_count(), 0, "prepare sends nothing");

    let new_test = "using Xunit;\npublic class QaGeneratedTests { [Fact] public void Works() { Assert.Equal(1, 1); } }\n";
    env.cli.push_stdout(
        &json!({
            "summary": "qa uretilen testler",
            "files": [{ "path": "tests/Order.Tests/QaGeneratedTests.cs", "content": new_test }]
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
        &masked,
        &["staging.qa-app.test", "<TargetFramework>", "[Fact]"],
        "generate CLI stdin",
    );
    for arg in &req.args {
        for raw in raws {
            assert!(!arg.contains(raw), "secret in CLI argv");
        }
    }
    assert_no_raw_in_data_dir(&env, &raws, "generate approve");
}

// ---------------------------------------------------------------------------
// S2-01 (c) + (d) — tests.fix.prepareAi and packages.fix.prepareAi
// ---------------------------------------------------------------------------

fn wait_test_run(engine: &duyarga_core::Engine, run_id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let detail = ok(engine.call("tests.get", json!({ "run_id": run_id })));
        if detail["run"]["status"] != "running" {
            return detail;
        }
        assert!(Instant::now() < deadline, "test run {run_id} never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn s2_01_test_fix_manifest_window_is_redacted_on_prepare_and_approve() {
    let env = TestEnv::new("qa-r12-s2-01-testfix", None);
    let raw_aws = format!("AKIA{}", "IOSFODNN7EXAMPQR");
    let raw_password = format!("TfQaR12{}Pass99", "S3cret");
    let masked_aws = mask_secret(&raw_aws);
    let masked_pw = mask_secret(&raw_password);

    let mut test_content = String::from("using Xunit;\n\nnamespace QaR12.Tests;\n\npublic class OrderTests\n{\n");
    for i in 0..38 {
        test_content.push_str(&format!("    // filler line {i}\n"));
    }
    test_content.push_str(&format!("    // fixture aws: {raw_aws}\n"));
    test_content.push_str(&format!("    // fixture Password={raw_password};\n"));
    test_content.push_str("    [Fact]\n    public void Import_Throws()\n    {\n");
    let fail_line = test_content.lines().count() as u32 + 1;
    test_content.push_str("        Assert.Equal(13.0m, new QaR12.OrderService().ImportLimit());\n");
    test_content.push_str("    }\n}\n");
    write_ws(&env, "tests/Order.Tests/Order.Tests.csproj", XUNIT_CSPROJ);
    write_ws(&env, "tests/Order.Tests/OrderTests.cs", &test_content);
    write_ws(
        &env,
        "src/OrderService.cs",
        "namespace QaR12;\n\npublic class OrderService\n{\n    public decimal ImportLimit()\n    {\n        return 1.0m;\n    }\n}\n",
    );
    grant_and_choose(&env);
    connect_openai(&env);
    env.transport.clear_requests();

    let test_key = "QaR12.Tests.OrderTests.Import_Throws";
    let mut failed = test_result(TestFramework::Dotnet, test_key, TestOutcome::Failed);
    failed.name = test_key.into();
    failed.failure_message = Some("Assert.Equal() Failure: expected 13.0m but got 1.0m".into());
    failed.location_file = Some("tests/Order.Tests/OrderTests.cs".into());
    failed.location_line = Some(fail_line);
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![failed])));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let run_id = started["run"]["id"].as_str().unwrap().to_string();
    let detail = wait_test_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    let result_id = detail["results"][0]["id"].as_str().unwrap().to_string();

    let prepared = ok(env.engine.call(
        "tests.fix.prepareAi",
        json!({ "test_result_id": result_id }),
    ));
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let call = env.ai_call(&call_id);
    let raws = [raw_aws.as_str(), raw_password.as_str()];
    let masked = [masked_aws.as_str(), masked_pw.as_str()];
    assert_manifest_redacted(
        &call,
        &raws,
        &masked,
        &["[Fact]", "Import_Throws", "OrderService"],
        "test fix prepare",
    );
    assert!(!prepared.to_string().contains(&raw_aws));
    assert_no_raw_in_data_dir(&env, &raws, "test fix prepare");
    assert_eq!(env.transport.request_count(), 0);

    env.transport.push_text(
        json!({
            "summary": "qa sinir duzeltmesi",
            "root_cause": "OrderService.ImportLimit eski siniri donduruyor.",
            "edits": [{ "path": "src/OrderService.cs", "find": "return 1.0m;", "replace": "return 13.0m;" }]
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
        &masked,
        &["[Fact]", "Import_Throws"],
        "test fix approve body",
    );
    assert_no_raw_in_data_dir(&env, &raws, "test fix approve");
}

const PKG_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Newtonsoft.Json" Version="12.0.3" />
  </ItemGroup>
</Project>
"#;

fn wait_package_update(engine: &duyarga_core::Engine, update_id: &str) -> Value {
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
fn s2_01_packages_fix_manifest_window_is_redacted_on_prepare_and_approve() {
    let env = TestEnv::new("qa-r12-s2-01-pkgfix", None);
    let raw_aws = format!("AKIA{}", "IOSFODNN7EXAMPQS");
    let raw_password = format!("PkQaR12{}Pass77", "S3cret");
    let masked_aws = mask_secret(&raw_aws);
    let masked_pw = mask_secret(&raw_password);
    let app_cs = format!(
        "using Newtonsoft.Json;\nnamespace QaR12;\n// fixture key: {raw_aws}\npublic class Parser\n{{\n    // fixture Password={raw_password};\n    public object Parse(string json)\n    {{\n        return JsonConvert.DeserializeObject(json);\n    }}\n    // filler below the window\n{}\n}}\n",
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
    let update = wait_package_update(&env.engine, &update_id);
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
    let raws = [raw_aws.as_str(), raw_password.as_str()];
    let masked = [masked_aws.as_str(), masked_pw.as_str()];
    assert_manifest_redacted(
        &call,
        &raws,
        &masked,
        &["error CS0246", "JsonConvert.DeserializeObject", "App/App.cs"],
        "packages fix prepare",
    );
    assert!(!prepared.to_string().contains(&raw_aws));
    assert_no_raw_in_data_dir(&env, &raws, "packages fix prepare");
    assert_eq!(env.transport.request_count(), 0);

    env.transport.push_text(
        json!({
            "summary": "qa JsonConvert duzeltmesi",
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
        &masked,
        &["error CS0246", "JsonConvert.DeserializeObject"],
        "packages fix approve body",
    );
    assert_no_raw_in_data_dir(&env, &raws, "packages fix approve");
}

// ---------------------------------------------------------------------------
// S2-06 — encoded traversal in active scope input and redirects
// ---------------------------------------------------------------------------

const STATEMENT: &str = "duyarga-active-terms-v1";

fn resp(status: u16, headers: &[(&str, &str)], body: &str) -> TransportResponse {
    TransportResponse {
        status,
        headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: body.as_bytes().to_vec(),
        truncated: false,
        duration_ms: 3,
    }
}

fn wait_active_run(engine: &duyarga_core::Engine, run_id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let detail = ok(engine.call("run.get", json!({ "run_id": run_id })));
        if detail["run"]["status"] != "running" {
            return detail;
        }
        assert!(Instant::now() < deadline, "active run {run_id} never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn s2_06_encoded_traversal_is_rejected_in_scope_and_never_followed() {
    let env = TestEnv::new("qa-r12-s2-06", None);
    grant_privacy(&env.engine);
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));

    // 1) authorization.save rejects encoded dot/separator forms in path_prefix.
    for bad_prefix in [
        "/app/%2e%2e",
        "/app/%2E%2E/admin",
        "/app/%252e%252e",
        "/app/%2fadmin",
        "/app/%5cadmin",
    ] {
        let e = err(env.engine.call(
            "authorization.save",
            json!({
                "targets": [{ "origin": "https://app.qa.test", "path_prefix": bad_prefix }],
                "statement_version": STATEMENT,
                "confirm_ownership": true,
                "confirm_terms": true,
            }),
        ));
        assert_eq!(
            e.code,
            ErrorCode::InvalidParams,
            "encoded traversal must be rejected in path_prefix {bad_prefix}: {e:?}"
        );
    }

    // Valid authorization for the run-level checks.
    let auth = ok(env.engine.call(
        "authorization.save",
        json!({
            "targets": [{ "origin": "https://app.qa.test", "path_prefix": "/app" }],
            "statement_version": STATEMENT,
            "confirm_ownership": true,
            "confirm_terms": true,
        }),
    ));
    let auth_id = auth["id"].as_str().unwrap().to_string();

    // 2) run.prepare rejects encoded protected_paths and reflection_probes paths.
    for bad in ["/app/%2e%2e/admin", "/app/%252e%252e/x", "/app/%2f", "/app/%5c"] {
        let e = err(env.engine.call(
            "run.prepare",
            json!({
                "authorization_id": auth_id,
                "check_classes": ["auth_required_probe"],
                "protected_paths": [bad],
                "budget_requests": 5,
                "rate_limit_per_sec": 1,
            }),
        ));
        assert_eq!(e.code, ErrorCode::InvalidParams, "protected_paths {bad}: {e:?}");
        assert_eq!(e.details.as_ref().unwrap()["field"], "protected_paths");

        let e = err(env.engine.call(
            "run.prepare",
            json!({
                "authorization_id": auth_id,
                "check_classes": ["input_reflection_probe"],
                "reflection_probes": [{ "path": bad, "param": "q" }],
                "budget_requests": 5,
                "rate_limit_per_sec": 1,
            }),
        ));
        assert_eq!(e.code, ErrorCode::InvalidParams, "reflection_probes {bad}: {e:?}");
        assert_eq!(e.details.as_ref().unwrap()["field"], "reflection_probes");
    }

    // 3) An encoded redirect target inside the authorized prefix textually but
    // escaping it after server-side decoding (`/app/..%2fadmin`) is out of
    // scope: the run stops and no request is sent to it. This is the S2-06
    // risky shape (a plain `%2e%2e` segment is already normalised by the URL
    // parser, while `%2f`/`%5c`/`%252e` are not).
    env.active_transport.clear_requests();
    env.active_transport.set_responder(|request| {
        if request.method == HttpMethod::Options {
            return Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""));
        }
        if request.url == "https://app.qa.test/app" {
            return Ok(resp(302, &[("location", "https://app.qa.test/app/..%2fadmin")], ""));
        }
        Ok(resp(200, &[("content-type", "text/html")], "<html>ok</html>"))
    });
    let prepared = ok(env.engine.call(
        "run.prepare",
        json!({
            "authorization_id": auth_id,
            "check_classes": ["security_headers_config"],
            "budget_requests": 20,
            "rate_limit_per_sec": 5,
        }),
    ));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    let detail = wait_active_run(&env.engine, &run_id);
    assert_eq!(
        detail["run"]["status"], "stopped_out_of_scope",
        "encoded redirect target must be out of scope: {detail}"
    );
    let requests: Vec<TransportRequest> = env.active_transport.requests();
    assert!(
        !requests.iter().any(|r| r.url.contains("%2f") || r.url.contains("%2F") || r.url.contains("%5c") || r.url.contains("%25")),
        "encoded traversal URL was actually requested: {requests:?}"
    );
    assert!(
        requests.iter().all(|r| r.url == "https://app.qa.test/app"),
        "only the authorized base URL may be requested: {requests:?}"
    );
}

// ---------------------------------------------------------------------------
// S2-08 — boundary scan claim: Command / reqwest locations in forge + packages
// ---------------------------------------------------------------------------

fn walk_rs_files(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_rs_files(&path, root, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            if let Ok(text) = fs::read_to_string(&path) {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, text));
            }
        }
    }
}

#[test]
fn s2_08_process_and_http_boundary_holds_for_forge_and_packages() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for member in ["forge", "packages"] {
        walk_rs_files(&root.join("crates").join(member).join("src"), &root, &mut files);
    }
    assert!(files.len() >= 8, "scanned forge + packages sources: {}", files.len());

    let command_files: Vec<&str> = files
        .iter()
        .filter(|(_, text)| text.contains("Command::new") || text.contains("process::Command"))
        .map(|(rel, _)| rel.as_str())
        .collect();
    assert_eq!(
        command_files,
        vec!["crates/forge/src/gitcli.rs", "crates/packages/src/runner.rs"],
        "process spawning is confined to the git and package runner modules (S2-08)"
    );

    let reqwest_files: Vec<&str> = files
        .iter()
        .filter(|(_, text)| text.contains("reqwest::"))
        .map(|(rel, _)| rel.as_str())
        .collect();
    assert_eq!(
        reqwest_files,
        vec!["crates/forge/src/github.rs", "crates/packages/src/registry.rs"],
        "HTTP client use is confined to the GitHub and registry modules (S2-08)"
    );

    // The e2e boundary test must scan these two crates itself (claim in S2-08).
    let e2e = fs::read_to_string(root.join("crates/core/tests/e2e.rs")).unwrap();
    assert!(
        e2e.contains("\"forge\", \"packages\"") || (e2e.contains("\"forge\"") && e2e.contains("\"packages\"")),
        "e2e boundary list includes forge + packages"
    );
    assert!(
        e2e.contains("crates/forge/src/gitcli.rs") && e2e.contains("crates/packages/src/runner.rs"),
        "e2e expected Command file list names forge/packages"
    );

    // S2-02 fixed -c flags are present in the shared config flag list.
    let gitcli = files
        .iter()
        .find(|(rel, _)| rel == "crates/forge/src/gitcli.rs")
        .unwrap()
        .1
        .clone();
    for flag in REQUIRED_FLAGS {
        assert!(gitcli.contains(flag), "gitcli is missing hardening flag {flag}");
    }
    assert!(gitcli.contains("--no-textconv") && gitcli.contains("--no-ext-diff"));
    assert!(gitcli.contains("core.hooksPath="), "push hooksPath override present");
    let _ = HttpMethod::Get;
}
