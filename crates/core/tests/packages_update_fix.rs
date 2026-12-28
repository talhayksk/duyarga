//! #20 post-update AI error analysis and approved fix: E-13 manifest, deny
//! zero-call, strict proposal parsing + guard, approved apply with full
//! build+test rerun (verified / still_open / unverified), separate fix.revert
//! and packages.update.revert semantics, report entries.

mod support;

use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_contract::ErrorCode;
use serde_json::{json, Value};
use std::fs;
use std::time::{Duration, Instant};
use support::*;

const CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Newtonsoft.Json" Version="12.0.3" />
  </ItemGroup>
</Project>
"#;

const APP_CS: &str = "using Newtonsoft.Json;\nnamespace App;\npublic class Parser\n{\n    public object Parse(string json)\n    {\n        return JsonConvert.DeserializeObject(json);\n    }\n    public string Name()\n    {\n        return \"parser\";\n    }\n}\n";

const TEST_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
    <IsTestProject>true</IsTestProject>
  </PropertyGroup>
</Project>
"#;

const TEST_CS: &str = "using Xunit;\npublic class ParserTests\n{\n    [Fact]\n    public void Parse_Returns_Object()\n    {\n        Assert.Equal(12, 12);\n    }\n}\n";

const BUILD_ERROR: &str = "App/App.cs(8,22): error CS0246: The type or namespace name 'JsonConvert' could not be found";

fn write_ws(env: &TestEnv, rel: &str, content: &str) {
    let path = env.workspace.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn read_ws(env: &TestEnv, rel: &str) -> String {
    fs::read_to_string(env.workspace.join(rel)).unwrap()
}

fn wait_update(engine: &duyarga_core::Engine, update_id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let value = ok(engine.call("packages.update.get", json!({ "update_id": update_id })));
        let state = value["state"].as_str().unwrap().to_string();
        if !matches!(state.as_str(), "running" | "approved" | "proposed") {
            return value;
        }
        if Instant::now() >= deadline {
            panic!("update stuck in {state}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn long_app_cs() -> String {
    let mut text = String::from(APP_CS);
    text.push_str("// ---- filler below the error window ----\n");
    for i in 0..130 {
        text.push_str(&format!("// filler line {i}\n"));
    }
    text.push_str("// TAIL-SENTINEL-NOT-IN-WINDOW\n");
    text
}

fn write_workspace(env: &TestEnv) {
    write_ws(env, "App/App.csproj", CSPROJ);
    write_ws(
        env,
        "App/packages.lock.json",
        r#"{"version":2,"dependencies":{"net10.0":{"Newtonsoft.Json":{"type":"Direct","requested":"[12.0.3, )","resolved":"12.0.3"}}}}"#,
    );
    write_ws(env, "App/App.cs", &long_app_cs());
    // A file that is never sent to the model (contains a sentinel).
    write_ws(env, "App/Unrelated.cs", "// SENTINEL-NOT-IN-MANIFEST\npublic class Unrelated { }\n");
    write_ws(env, "App.Tests/App.Tests.csproj", TEST_CSPROJ);
    write_ws(env, "App.Tests/AppTests.cs", TEST_CS);
}

/// Runs an update that ends `unverified` because the build fails, and returns
/// `(update_id, session_id)`.
fn setup_unverified_update(env: &TestEnv) -> (String, String) {
    grant_privacy(&env.engine);
    ok(env.engine.call("workspace.choose", json!({ "path": env.workspace.to_string_lossy() })));
    env.dotnet_probe.set(
        &["10.0.405 [C:\\Program Files\\dotnet\\sdk]"],
        &["Microsoft.NETCore.App 10.0.0 [C:\\Program Files\\dotnet]"],
    );
    let refreshed = ok(env.engine.call("packages.inventory.refresh", json!({})));
    let inventory = &refreshed["inventory"];
    let inventory_id = inventory["id"].as_str().unwrap();
    let item_id = inventory["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Newtonsoft.Json")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    env.process
        .set_failure("dotnet", &["build", "--no-restore", "-c", "Debug"], BUILD_ERROR);
    let prepared = ok(env.engine.call(
        "packages.prepareUpdate",
        json!({ "inventory_id": inventory_id, "items": [{ "inventory_item_id": item_id, "to_version": "13.0.3" }] }),
    ));
    let approval_id = prepared["approval_id"].as_str().unwrap();
    let update_id = prepared["payload"]["update_id"].as_str().unwrap().to_string();
    ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve", "confirmations": { "major_ack": true } }),
    ));
    let update = wait_update(&env.engine, &update_id);
    assert_eq!(update["state"], "unverified", "setup expects a failed build: {update}");
    (update_id, update["session_id"].as_str().unwrap().to_string())
}

fn fix_edit_json(summary: &str, path: &str, find: &str, replace: &str) -> String {
    json!({
        "summary": summary,
        "root_cause": "Newtonsoft.Json 13 sürümünde JsonConvert imzası değişti.",
        "edits": [{ "path": path, "find": find, "replace": replace }]
    })
    .to_string()
}

fn wait_for_ai_decide_call_exists(env: &TestEnv, update_id: &str) -> Value {
    let prepared = ok(env.engine.call("packages.fix.prepareAi", json!({ "update_id": update_id })));
    assert_eq!(prepared["update_id"], update_id);
    assert_eq!(prepared["status"], "awaiting_approval");
    prepared
}

#[test]
fn prepare_ai_requires_unverified_update_and_ai_connection() {
    // Verified update -> UPDATE_FIX_NOT_APPLICABLE.
    let env = TestEnv::new("pkg-fix-na", None);
    write_workspace(&env);
    grant_privacy(&env.engine);
    ok(env.engine.call("workspace.choose", json!({ "path": env.workspace.to_string_lossy() })));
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
    let prepared = ok(env.engine.call(
        "packages.prepareUpdate",
        json!({ "inventory_id": inventory_id, "items": [{ "inventory_item_id": item_id, "to_version": "13.0.3" }] }),
    ));
    ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": prepared["approval_id"], "decision": "approve", "confirmations": { "major_ack": true } }),
    ));
    let update_id = prepared["payload"]["update_id"].as_str().unwrap().to_string();
    let update = wait_update(&env.engine, &update_id);
    assert_eq!(update["state"], "verified");
    let not_applicable = err(env.engine.call("packages.fix.prepareAi", json!({ "update_id": update_id })));
    assert_eq!(not_applicable.code, ErrorCode::UpdateFixNotApplicable);
    assert_eq!(not_applicable.details.as_ref().unwrap()["reason"], "update_not_unverified");
    // Unknown update id.
    let missing = err(env.engine.call("packages.fix.prepareAi", json!({ "update_id": "nope" })));
    assert_eq!(missing.code, ErrorCode::UpdateNotFound);

    // Unverified update without an AI connection -> AI_KEY_MISSING (no ai_call row).
    let env2 = TestEnv::new("pkg-fix-aikey", None);
    write_workspace(&env2);
    let (update_id2, _session) = setup_unverified_update(&env2);
    let key_missing = err(env2.engine.call("packages.fix.prepareAi", json!({ "update_id": update_id2 })));
    assert_eq!(key_missing.code, ErrorCode::AiKeyMissing);
    // No AI call was opened.
    let no_calls: i64 = {
        let db = env2.db();
        let conn = db.conn();
        conn.query_row("SELECT COUNT(*) FROM ai_calls", [], |r| r.get(0)).unwrap()
    };
    assert_eq!(no_calls, 0);
}

#[test]
fn manifest_is_bounded_deny_makes_zero_calls_and_approve_creates_a_proposed_fix() {
    let env = TestEnv::new("pkg-fix-manifest", None);
    write_workspace(&env);
    let (update_id, _session) = setup_unverified_update(&env);
    connect_openai(&env);
    env.transport.clear_requests();

    let prepared = wait_for_ai_decide_call_exists(&env, &update_id);
    let ai_call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["provider"], "openai");
    assert_eq!(prepared["connection_kind"], "byok");
    assert_eq!(prepared["provider_label"], "OpenAI");
    assert_eq!(prepared["display_name"], "OpenAI");
    let item_keys: Vec<&str> = prepared["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["key"].as_str().unwrap())
        .collect();
    assert_eq!(item_keys[0], "instruction");
    assert!(item_keys.contains(&"update_summary"), "{item_keys:?}");
    assert!(item_keys.contains(&"build_error"), "{item_keys:?}");
    assert!(item_keys.contains(&"file"), "{item_keys:?}");
    assert!(prepared["not_sent"].as_array().unwrap().len() >= 2);
    let manifest_text = serde_json::to_string(&prepared["items"]).unwrap();
    // The manifest carries the update summary, the build error excerpt and the
    // source window around the error location...
    assert!(manifest_text.contains("Newtonsoft.Json"), "{manifest_text}");
    assert!(manifest_text.contains("error CS0246"), "{manifest_text}");
    assert!(manifest_text.contains("JsonConvert.DeserializeObject"), "file window around line 8");
    // ...and never unrelated files (sentinel) or the unbounded file tail (the
    // source window is bounded to 120 lines around the error).
    assert!(!manifest_text.contains("SENTINEL-NOT-IN-MANIFEST"));
    assert!(!manifest_text.contains("TAIL-SENTINEL-NOT-IN-WINDOW"));
    // The ai_calls row is recorded with purpose update_fix and the update link.
    let call = env.ai_call(&ai_call_id);
    assert_eq!(call.purpose, "update_fix");
    assert_eq!(call.linked_entity_type.as_deref(), Some("update"));
    assert_eq!(call.linked_entity_id.as_deref(), Some(update_id.as_str()));
    assert_eq!(call.status, "awaiting_approval");

    // Deny: zero transport calls, no fix row.
    let denied = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": ai_call_id, "decision": "deny" }),
    ));
    assert_eq!(denied["status"], "denied");
    assert_eq!(env.transport.request_count(), 0, "deny must not call the provider");
    assert!(env.fix_list_for_update(&update_id).is_empty());
    let denied_row = env.ai_call(&ai_call_id);
    assert_eq!(denied_row.status, "denied");

    // Approve: the transport receives only the approved manifest body; the fix
    // proposal is parsed strictly and stored as a `proposed` `ai_update_fix` row.
    env.transport.push_text(fix_edit_json(
        "JsonConvert kullanımını düzelt",
        "App/App.cs",
        "        return JsonConvert.DeserializeObject(json);",
        "        return System.Text.Json.JsonSerializer.Deserialize<object>(json);",
    ));
    let prepared2 = wait_for_ai_decide_call_exists(&env, &update_id);
    let call2 = prepared2["ai_call_id"].as_str().unwrap().to_string();
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call2, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(decided["guard_result"], "ok");
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();
    assert_eq!(env.transport.request_count(), 1);
    let body = env.transport.last_request().body;
    let body_text = String::from_utf8_lossy(&body);
    assert!(body_text.contains("error CS0246"), "only the manifest is sent");
    assert!(!body_text.contains("SENTINEL-NOT-IN-MANIFEST"));
    let fix = env.fix(&fix_id);
    assert_eq!(fix.origin, "ai_update_fix");
    assert_eq!(fix.state, "proposed");
    assert_eq!(fix.update_id.as_deref(), Some(update_id.as_str()));
    assert_eq!(fix.finding_id, None);
    assert_eq!(fix.test_result_id, None);
    assert!(fix.root_cause.as_deref().unwrap().contains("Newtonsoft.Json 13"));
    // The workspace file is untouched until the apply approval.
    assert_eq!(read_ws(&env, "App/App.cs"), long_app_cs());
    let detail = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(detail["origin"], "ai_update_fix");
    assert_eq!(detail["update_id"], update_id.as_str());
    assert_eq!(detail["files"][0]["path"], "App/App.cs");
    let update = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
    assert_eq!(update["fix_id"], fix_id.as_str());

    // Invalid model output -> FIX_BAD_RESPONSE, no fix row, call failed.
    env.transport.push_text("this is not json");
    let prepared3 = wait_for_ai_decide_call_exists(&env, &update_id);
    let call3 = prepared3["ai_call_id"].as_str().unwrap().to_string();
    let bad = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call3, "decision": "approve" }),
    ));
    assert_eq!(bad.code, ErrorCode::FixBadResponse);
    assert_eq!(env.ai_call(&call3).status, "failed");
    assert_eq!(env.fix_list_for_update(&update_id).len(), 1);
}

#[test]
fn guard_blocks_test_skip_expectation_change_requires_confirmation_and_is_reported_separately() {
    let env = TestEnv::new("pkg-fix-guard", None);
    write_workspace(&env);
    let (update_id, session_id) = setup_unverified_update(&env);
    connect_openai(&env);

    // 1) The model tries to skip a test: the guard blocks it, nothing is appliable.
    env.transport.push_text(fix_edit_json(
        "Testi atla",
        "App.Tests/AppTests.cs",
        "    [Fact]\n",
        "    [Fact(Skip = \"geçici\")]\n",
    ));
    let prepared = wait_for_ai_decide_call_exists(&env, &update_id);
    let call = prepared["ai_call_id"].as_str().unwrap();
    let blocked = err(env.engine.call("ai.decide", json!({ "ai_call_id": call, "decision": "approve" })));
    assert_eq!(blocked.code, ErrorCode::FixGuardBlocked);
    let fix_id = blocked.details.as_ref().unwrap()["fix_id"].as_str().unwrap().to_string();
    assert_eq!(blocked.details.as_ref().unwrap()["guard_result"], "blocked_test_removal_or_skip");
    let fix = env.fix(&fix_id);
    assert_eq!(fix.guard_result, "blocked_test_removal_or_skip");
    assert_eq!(fix.state, "proposed");
    let prepare_blocked = err(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    assert_eq!(prepare_blocked.code, ErrorCode::FixGuardBlocked);
    // Reject the blocked fix.
    let rejected = ok(env.engine.call("fix.reject", json!({ "fix_id": fix_id })));
    assert_eq!(rejected["state"], "rejected");

    // 2) Expectation change: allowed only with the explicit confirmation, and
    // reported as its own item.
    env.transport.push_text(fix_edit_json(
        "Beklenen değeri güncelle",
        "App.Tests/AppTests.cs",
        "        Assert.Equal(12, 12);",
        "        Assert.Equal(13, 13);",
    ));
    let prepared = wait_for_ai_decide_call_exists(&env, &update_id);
    let call = prepared["ai_call_id"].as_str().unwrap();
    let decided = ok(env.engine.call("ai.decide", json!({ "ai_call_id": call, "decision": "approve" })));
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();
    assert_eq!(decided["guard_result"], "expectation_requires_confirm");
    let apply = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    assert_eq!(apply["requires_confirmations"], json!(["test_expectation_change"]));
    let approval_id = apply["approval_id"].as_str().unwrap();
    let approval = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(approval["kind"], "update_fix_apply");
    assert_eq!(approval["payload"]["origin"], "ai_update_fix");
    assert_eq!(approval["payload"]["update_fix"]["update_id"], update_id.as_str());

    // Missing confirmation -> APPROVAL_CONFIRMATION_REQUIRED, nothing applied.
    let needs_confirm = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(needs_confirm.code, ErrorCode::ApprovalConfirmationRequired);
    assert_eq!(read_ws(&env, "App.Tests/AppTests.cs"), TEST_CS);

    // Build is fixed now and the single test passes.
    env.process.clear_reply("dotnet", &["build", "--no-restore", "-c", "Debug"]);
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![test_result(
        TestFramework::Dotnet,
        "ParserTests.Parse_Returns_Object",
        TestOutcome::Passed,
    )])));
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({
            "approval_id": approval_id,
            "decision": "approve",
            "confirmations": { "test_expectation_change": true }
        }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["update_id"], update_id.as_str());
    assert!(decided["test_run_id"].is_string(), "the rerun test run id is returned");
    let fix = env.fix(&fix_id);
    assert_eq!(fix.state, "applied");
    assert_eq!(fix.rescan_outcome.as_deref(), Some("verified"));
    assert!(fix.test_expectation_changed);
    assert!(read_ws(&env, "App.Tests/AppTests.cs").contains("Assert.Equal(13, 13);"));
    // The update itself stays `unverified` (the fix result is recorded separately).
    let update = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
    assert_eq!(update["state"], "unverified");

    // Report: update-fix item + separate expectation item + rerun outcome.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "package_updates")
        .unwrap()
        .clone();
    let items = section["items"].as_array().unwrap();
    let fix_item = items
        .iter()
        .find(|i| {
            let title = i["title"].as_str().unwrap();
            title.starts_with("Güncelleme düzeltmesi") && title.contains("düzeltildi ve doğrulandı")
        })
        .unwrap_or_else(|| panic!("verified update fix item missing: {items:?}"));
    assert!(fix_item["title"].as_str().unwrap().contains("düzeltildi ve doğrulandı"));
    // The guard-blocked proposal is also listed, with no verified outcome.
    let blocked_item = items
        .iter()
        .find(|i| {
            i["title"].as_str().unwrap().starts_with("Güncelleme düzeltmesi")
                && i["fields"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|f| f["value"] == "blocked_test_removal_or_skip")
        })
        .unwrap_or_else(|| panic!("guard-blocked fix item missing: {items:?}"));
    let blocked_values: Vec<&str> = blocked_item["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["value"].as_str().unwrap())
        .collect();
    assert!(blocked_values.contains(&"blocked_test_removal_or_skip"), "{blocked_values:?}");
    assert!(blocked_values.contains(&"reddedildi"), "{blocked_values:?}");
    let fix_fields: Vec<&str> = fix_item["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["value"].as_str().unwrap())
        .collect();
    assert!(fix_fields.contains(&"düzeltildi ve doğrulandı"), "{fix_fields:?}");
    assert!(fix_item["body"].as_str().unwrap().contains("Assert.Equal(13, 13)"));
    let expectation_item = items
        .iter()
        .find(|i| i["title"] == "Test beklentisi değişikliği: App.Tests/AppTests.cs")
        .unwrap_or_else(|| panic!("expectation item missing: {items:?}"));
    assert_eq!(expectation_item["fields"][0]["value"], "AI güncelleme düzeltmesi");
    assert_eq!(expectation_item["fields"][4]["value"], "kullanıcı onayıyla uygulandı");

    // Revert only the fix: the file returns to the post-update state, the update
    // stays unverified, the expectation record stays in the report.
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(reverted["rescan_outcome"], "verified");
    assert_eq!(read_ws(&env, "App.Tests/AppTests.cs"), TEST_CS);
    assert!(read_ws(&env, "App/App.csproj").contains("Version=\"13.0.3\""), "update stays in place");
    let update = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
    assert_eq!(update["state"], "unverified");
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "package_updates")
        .unwrap()
        .clone();
    let titles: Vec<&str> = section["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert!(titles.iter().any(|t| t.starts_with("Geri alma — güncelleme düzeltmesi")), "{titles:?}");
    assert!(titles.iter().any(|t| t.starts_with("Test beklentisi değişikliği: App.Tests/AppTests.cs")), "{titles:?}");
}


#[test]
fn fix_apply_rerun_outcomes_still_open_unverified_and_update_revert_after_applied_fix() {
    // 1) Build fixed but tests fail -> still_open ("hâlâ başarısız").
    let env = TestEnv::new("pkg-fix-stillopen", None);
    write_workspace(&env);
    let (update_id, _session) = setup_unverified_update(&env);
    connect_openai(&env);
    env.transport.push_text(fix_edit_json(
        "JsonConvert kullanımını düzelt",
        "App/App.cs",
        "        return JsonConvert.DeserializeObject(json);",
        "        return System.Text.Json.JsonSerializer.Deserialize<object>(json);",
    ));
    let prepared = wait_for_ai_decide_call_exists(&env, &update_id);
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": prepared["ai_call_id"], "decision": "approve" }),
    ));
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();
    let apply = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = apply["approval_id"].as_str().unwrap().to_string();
    env.process.clear_reply("dotnet", &["build", "--no-restore", "-c", "Debug"]);
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![test_result(
        TestFramework::Dotnet,
        "ParserTests.Parse_Returns_Object",
        TestOutcome::Failed,
    )])));
    ok(env.engine.call("approvals.decide", json!({ "approval_id": approval_id, "decision": "approve" })));
    let fix = env.fix(&fix_id);
    assert_eq!(fix.state, "applied");
    assert_eq!(fix.rescan_outcome.as_deref(), Some("still_open"));
    assert!(fix.rerun_note.as_deref().unwrap().contains("hâlâ başarısız"));
    let update = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
    assert_eq!(update["state"], "unverified");

    // 2) Runner error during the rerun -> unverified.
    let env_unv = TestEnv::new("pkg-fix-unverified", None);
    write_workspace(&env_unv);
    let (update_id_u, _s) = setup_unverified_update(&env_unv);
    connect_openai(&env_unv);
    env_unv.transport.push_text(fix_edit_json(
        "JsonConvert kullanımını düzelt",
        "App/App.cs",
        "        return JsonConvert.DeserializeObject(json);",
        "        return System.Text.Json.JsonSerializer.Deserialize<object>(json);",
    ));
    let prepared = wait_for_ai_decide_call_exists(&env_unv, &update_id_u);
    let decided = ok(env_unv.engine.call(
        "ai.decide",
        json!({ "ai_call_id": prepared["ai_call_id"], "decision": "approve" }),
    ));
    let fix_id_u = decided["fix_id"].as_str().unwrap().to_string();
    let apply = ok(env_unv.engine.call("fix.prepareApply", json!({ "fix_id": fix_id_u })));
    env_unv.process.clear_reply("dotnet", &["build", "--no-restore", "-c", "Debug"]);
    env_unv.dotnet.push(FakeDotnetReply::Error(duyarga_testkit::TestkitError::new(
        duyarga_testkit::TestkitErrorKind::DotnetSdkNotFound,
        "dotnet executable not found",
    )));
    ok(env_unv.engine.call(
        "approvals.decide",
        json!({ "approval_id": apply["approval_id"], "decision": "approve" }),
    ));
    let fix = env_unv.fix(&fix_id_u);
    assert_eq!(fix.rescan_outcome.as_deref(), Some("unverified"));

    // 3) Verified apply, then update.revert: the applied fix is reverted logically
    // too and every file returns to the pre-update bytes.
    let env_ok = TestEnv::new("pkg-fix-update-revert", None);
    write_workspace(&env_ok);
    let (update_id_ok, _s) = setup_unverified_update(&env_ok);
    connect_openai(&env_ok);
    env_ok.transport.push_text(fix_edit_json(
        "JsonConvert kullanımını düzelt",
        "App/App.cs",
        "        return JsonConvert.DeserializeObject(json);",
        "        return System.Text.Json.JsonSerializer.Deserialize<object>(json);",
    ));
    let prepared = wait_for_ai_decide_call_exists(&env_ok, &update_id_ok);
    let decided = ok(env_ok.engine.call(
        "ai.decide",
        json!({ "ai_call_id": prepared["ai_call_id"], "decision": "approve" }),
    ));
    let fix_id_ok = decided["fix_id"].as_str().unwrap().to_string();
    let apply = ok(env_ok.engine.call("fix.prepareApply", json!({ "fix_id": fix_id_ok })));
    env_ok.process.clear_reply("dotnet", &["build", "--no-restore", "-c", "Debug"]);
    env_ok.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![test_result(
        TestFramework::Dotnet,
        "ParserTests.Parse_Returns_Object",
        TestOutcome::Passed,
    )])));
    let decided = ok(env_ok.engine.call(
        "approvals.decide",
        json!({ "approval_id": apply["approval_id"], "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    let fixed_cs = read_ws(&env_ok, "App/App.cs");
    assert_ne!(fixed_cs, long_app_cs());
    assert!(fixed_cs.contains("System.Text.Json"));
    let fix = env_ok.fix(&fix_id_ok);
    assert_eq!(fix.rescan_outcome.as_deref(), Some("verified"));
    let update = ok(env_ok.engine.call("packages.update.get", json!({ "update_id": update_id_ok })));
    assert_eq!(update["state"], "unverified");

    // Reverting the whole update succeeds although the applied fix changed a file
    // in the update snapshot: the fix is reverted logically with it.
    let reverted = ok(env_ok.engine.call("packages.update.revert", json!({ "update_id": update_id_ok })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(env_ok.fix(&fix_id_ok).state, "reverted");
    assert_eq!(read_ws(&env_ok, "App/App.csproj"), CSPROJ, "pre-update csproj");
    assert_eq!(read_ws(&env_ok, "App/App.cs"), long_app_cs(), "pre-fix (pre-update) source");

    // 4) After the update is reverted, an update-fix approval cannot be applied.
    let env_late = TestEnv::new("pkg-fix-late", None);
    write_workspace(&env_late);
    let (update_id_l, _s) = setup_unverified_update(&env_late);
    connect_openai(&env_late);
    env_late.transport.push_text(fix_edit_json(
        "JsonConvert kullanımını düzelt",
        "App/App.cs",
        "        return JsonConvert.DeserializeObject(json);",
        "        return System.Text.Json.JsonSerializer.Deserialize<object>(json);",
    ));
    let prepared = wait_for_ai_decide_call_exists(&env_late, &update_id_l);
    let decided = ok(env_late.engine.call(
        "ai.decide",
        json!({ "ai_call_id": prepared["ai_call_id"], "decision": "approve" }),
    ));
    let fix_id_l = decided["fix_id"].as_str().unwrap().to_string();
    let apply = ok(env_late.engine.call("fix.prepareApply", json!({ "fix_id": fix_id_l })));
    ok(env_late.engine.call("packages.update.revert", json!({ "update_id": update_id_l })));
    let late = err(env_late.engine.call(
        "approvals.decide",
        json!({ "approval_id": apply["approval_id"], "decision": "approve" }),
    ));
    assert_eq!(late.code, ErrorCode::UpdateInvalidState);
    assert_eq!(env_late.fix(&fix_id_l).state, "invalidated");
    assert_eq!(read_ws(&env_late, "App/App.cs"), long_app_cs());
}
