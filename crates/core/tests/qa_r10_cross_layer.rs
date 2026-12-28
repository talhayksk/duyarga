//! QA round 10 cross-layer check (#18 + #19 + #20): replays the request
//! envelopes the UI sends (`fixtures/qa-contract/fe-r10-requests.json`,
//! consumed on the FE side by `packages/ui/src/r10-cross-layer.test.tsx`)
//! against the real Rust core with injected fake registry, package process
//! runner, dotnet probe, dotnet test runner and AI transport (no real process,
//! network, NuGet/npm restore or AI provider is touched).
//!
//! Proves the full round-10 chain end to end:
//!  - `packages.inventory.latest` starts empty; `packages.inventory.refresh`
//!    builds the .NET inventory from the workspace + seed KB (advisory row,
//!    registry proposal 12.0.3 -> 13.0.3 major) without writing the workspace;
//!  - `packages.prepareUpdate` exposes the E-27 payload (items, files, major,
//!    steps, statements, hash) and nothing changes before approval; the major
//!    update is refused without `major_ack` and accepted with it;
//!  - the background update snapshots (`package_update`), edits the csproj,
//!    runs restore/build (build fails with a masked secret in the error),
//!    persists `unverified`/`BUILD_FAILED` with deterministic guidance;
//!  - `packages.fix.prepareAi` produces the bounded E-13 manifest (update
//!    summary, build error, file window; the unrelated sentinel never
//!    appears) and `deny` sends nothing; approving sends only the manifest,
//!    stores a `proposed` `ai_update_fix` fix without touching files;
//!  - `fix.prepareApply` opens the `update_fix_apply` approval; approving
//!    applies the edit, reruns the full build + tests and marks the fix
//!    `verified` ("düzeltildi ve doğrulandı") while the update stays
//!    `unverified`;
//!  - `fix.revert` restores the fix-touched file only (update stays);
//!    `packages.update.revert` restores the pre-update file byte-identically
//!    and marks the update `reverted`;
//!  - the evidence report (preview + HTML/MD export) shows the package table,
//!    the update, the fix, the revert items and masks secrets; the raw AI key
//!    and the unrelated sentinel never land in the data dir.

mod support;

use duyarga_contract::vocab::{TestFramework, TestOutcome};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use support::*;

const FIXTURE_JSON: &str = include_str!("../../../fixtures/qa-contract/fe-r10-requests.json");
const AWS_SECRET: &str = "AKIAIOSFODNN7EXAMPLE";

const CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Newtonsoft.Json" Version="12.0.3" />
  </ItemGroup>
</Project>
"#;

const LOCK: &str = r#"{"version":2,"dependencies":{"net10.0":{"Newtonsoft.Json":{"type":"Direct","requested":"[12.0.3, )","resolved":"12.0.3"}}}}"#;

const APP_CS: &str = "using Newtonsoft.Json;\nnamespace App;\npublic class Parser\n{\n    public object Parse(string json)\n    {\n        return JsonConvert.DeserializeObject(json);\n    }\n    public string Name()\n    {\n        return \"parser\";\n    }\n}\n";
fn fixed_app_cs() -> String {
    app_cs_with_tail().replace(
        "        return JsonConvert.DeserializeObject(json);",
        "        return System.Text.Json.JsonSerializer.Deserialize<object>(json);",
    )
}

const TEST_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
    <IsTestProject>true</IsTestProject>
  </PropertyGroup>
</Project>
"#;
const TEST_CS: &str = "using Xunit;\npublic class ParserTests\n{\n    [Fact]\n    public void Parse_Returns_Object()\n    {\n        Assert.Equal(12, 12);\n    }\n}\n";

const UNRELATED_SENTINEL: &str = "QA-R10-UNRELATED-SENTINEL-9f2c";
const TAIL_SENTINEL: &str = "QA-R10-TAIL-SENTINEL-5a7b";

fn build_error() -> String {
    format!(
        "App/App.cs(8,22): error CS0246: The type or namespace name 'JsonConvert' could not be found\nnote: token={AWS_SECRET}"
    )
}

fn app_cs_with_tail() -> String {
    let mut text = String::from(APP_CS);
    text.push_str("// ---- filler below the error window ----\n");
    for i in 0..130 {
        text.push_str(&format!("// filler line {i}\n"));
    }
    text.push_str(&format!("// {TAIL_SENTINEL}\n"));
    text
}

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

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let conn = db.conn();
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

fn snapshot_workspace(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.insert(rel, fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn wait_update(engine: &duyarga_core::Engine, update_id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let value = ok(engine.call("packages.update.get", json!({ "update_id": update_id })));
        let state = value["state"].as_str().unwrap_or("").to_string();
        if !matches!(state.as_str(), "running" | "approved" | "proposed") {
            return value;
        }
        assert!(Instant::now() < deadline, "update {update_id} never finished: {value}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn update_snapshot_id(env: &TestEnv, update_id: &str) -> String {
    let db = env.db();
    let conn = db.conn();
    duyarga_store::repos::packages::get_update(&conn, update_id)
        .unwrap()
        .expect("update row")
        .snapshot_id
        .expect("update has a snapshot")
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

fn fix_output() -> String {
    json!({
        "summary": "JsonConvert kullanımını System.Text.Json'a taşı",
        "root_cause": "Newtonsoft.Json 13 sürümünde JsonConvert imzası değişti.",
        "edits": [
            {
                "path": "App/App.cs",
                "find": "        return JsonConvert.DeserializeObject(json);",
                "replace": "        return System.Text.Json.JsonSerializer.Deserialize<object>(json);"
            }
        ]
    })
    .to_string()
}

#[test]
fn fe_round10_requests_replay_updates_fixes_reverts_and_reports() {
    let fixture: Value = serde_json::from_str(FIXTURE_JSON).expect("fixture is valid JSON");
    let steps = fixture["steps"].as_array().expect("steps array");
    assert_eq!(steps.len(), 12, "fixture step count");

    let env = TestEnv::new("qa-r10-cross", None);
    write_ws(&env, "App/App.csproj", CSPROJ);
    write_ws(&env, "App/packages.lock.json", LOCK);
    write_ws(&env, "App/App.cs", &app_cs_with_tail());
    write_ws(&env, "App/Unrelated.cs", &format!("// {UNRELATED_SENTINEL}\npublic class Unrelated {{ }}\n"));
    write_ws(&env, "App.Tests/App.Tests.csproj", TEST_CSPROJ);
    write_ws(&env, "App.Tests/AppTests.cs", TEST_CS);
    grant_privacy(&env.engine);
    ok(env.engine.call("workspace.choose", json!({ "path": env.workspace.to_string_lossy() })));
    env.dotnet_probe.set(
        &["10.0.405 [C:\\Program Files\\dotnet\\sdk]"],
        &["Microsoft.NETCore.App 10.0.0 [C:\\Program Files\\dotnet]"],
    );
    env.registry.set_latest("nuget", "Newtonsoft.Json", "13.0.3");
    connect_openai(&env);
    env.transport.clear_requests();
    // The first update run fails to build (with a secret-looking token in the
    // compiler output); the fix removes the JsonConvert call and the rerun
    // builds and passes one test.
    env.process
        .set_failure("dotnet", &["build", "--no-restore", "-c", "Debug"], &build_error());
    env.sink.clear();
    let workspace_before = snapshot_workspace(&env.workspace);

    let mut bindings: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_methods: Vec<String> = Vec::new();
    let mut inventory_id = String::new();
    let mut item_id = String::new();
    let mut update_id = String::new();
    let mut fix_id = String::new();
    let mut update_approval = String::new();
    let mut session_id = String::new();

    for step in steps {
        let name = step["step"].as_str().expect("step name");
        let method = step["method"].as_str().expect("step method");

        // Queue scripted replies / bind client request ids for this step.
        match name {
            "approvals-package-update" => {
                let approval = bindings.get("<APPROVAL_ID>").expect("approval id bound").clone();
                bindings.insert("<CLIENT_REQUEST_ID>".into(), format!("pkg-update-{approval}"));
                // Without the major acknowledgement the approval is refused and
                // nothing changes (still pending for the fixture step).
                let missing = err(env.engine.call(
                    "approvals.decide",
                    json!({ "approval_id": approval, "decision": "approve" }),
                ));
                assert_eq!(missing.code, duyarga_contract::ErrorCode::ApprovalConfirmationRequired);
                assert_eq!(missing.details.unwrap()["required"], json!(["major_ack"]));
                assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ, "no file change before major_ack");
            }
            "update-fix-ai-decide" => env.transport.push_text(fix_output()),
            "approvals-update-fix-apply" => {
                let approval = bindings.get("<APPROVAL_ID>").expect("approval id bound").clone();
                bindings.insert("<CLIENT_REQUEST_ID>".into(), format!("pkg-fix-{approval}"));
                // The fix makes the build pass and the single test pass.
                env.process.clear_reply("dotnet", &["build", "--no-restore", "-c", "Debug"]);
                env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![test_result(
                    TestFramework::Dotnet,
                    "ParserTests.Parse_Returns_Object",
                    TestOutcome::Passed,
                )])));
            }
            _ => {}
        }

        // The update runs in the background; wait before reading it.
        if name == "packages-update-get" {
            let id = bindings.get("<UPDATE_ID>").expect("update id bound").clone();
            let _ = wait_update(&env.engine, &id);
        }

        let params = substitute(&step["params"], &bindings);
        let result = ok(env.engine.call(method, params));
        for key in step["expectKeys"].as_array().expect("expectKeys") {
            let key = key.as_str().unwrap();
            assert!(result.get(key).is_some(), "step {name} ({method}) result missing `{key}`: {result}");
        }
        seen_methods.push(method.to_string());

        match name {
            "packages-inventory-latest" => {
                assert!(result["inventory"].is_null(), "no inventory exists before the first refresh");
            }
            "packages-inventory-refresh" => {
                let inv = &result["inventory"];
                inventory_id = inv["id"].as_str().unwrap().to_string();
                session_id = inv["session_id"].as_str().unwrap().to_string();
                assert_eq!(inv["state"], "partial", "App.Tests has no lockfile -> partial, never invented: {inv}");
                assert_eq!(inv["sdk_guidance"]["status"], "ok", "SDK guidance: {inv}");
                let items = inv["items"].as_array().unwrap();
                let item = items
                    .iter()
                    .find(|i| i["name"] == "Newtonsoft.Json")
                    .unwrap_or_else(|| panic!("Newtonsoft.Json missing from inventory: {inv}"));
                item_id = item["id"].as_str().unwrap().to_string();
                assert_eq!(item["ecosystem"], "nuget");
                assert_eq!(item["installed_version"], "12.0.3");
                assert_eq!(item["latest_version"], "13.0.3");
                assert_eq!(item["latest_source"], "registry");
                assert_eq!(item["proposed_version"], "13.0.1", "the safe fixed version is preferred as the proposal");
                assert_eq!(item["update_type"], "major");
                let advisories = item["advisories"].as_array().unwrap();
                assert!(!advisories.is_empty(), "seed KB advisory expected for 12.0.3: {item}");
                assert_eq!(advisories[0]["knowledge"], "known");
                assert_eq!(advisories[0]["kev"], Value::Null, "seed KB has no KEV data -> null, not false");
                assert!(inv["dotnet_tfm"].to_string().contains("net10.0"), "TFM listed: {inv}");
                assert!(inv["dotnet_sdk"]["installed_sdks"].to_string().contains("10.0.405"), "SDK listed: {inv}");
                assert_eq!(snapshot_workspace(&env.workspace), workspace_before, "inventory refresh is read-only");
                assert!(env.process.calls().is_empty(), "inventory never runs restore/build");
                assert_eq!(env.transport.request_count(), 0, "inventory works without AI");
                let updated = env.sink.payloads("evt.packages.updated");
                assert!(updated.iter().any(|e| e["inventory_id"] == inventory_id.as_str()), "evt.packages.updated");
                bindings.insert("<INVENTORY_ID>".into(), inventory_id.clone());
                bindings.insert("<INVENTORY_ITEM_ID>".into(), item_id.clone());
            }
            "packages-prepare-update" => {
                let approval_id = result["approval_id"].as_str().unwrap().to_string();
                update_approval = approval_id.clone();
                assert_eq!(result["payload_hash"].as_str().unwrap().len(), 64);
                let payload = &result["payload"];
                update_id = payload["update_id"].as_str().unwrap().to_string();
                bindings.insert("<UPDATE_ID>".into(), update_id.clone());
                bindings.insert("<APPROVAL_ID>".into(), approval_id.clone());
                assert_eq!(payload["inventory_id"], inventory_id.as_str());
                let stored_approval = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
                assert_eq!(stored_approval["kind"], "package_update");
                assert_eq!(stored_approval["status"], "pending");
                assert_eq!(stored_approval["payload"]["update_id"], update_id.as_str());
                assert_eq!(payload["has_major"], true);
                assert_eq!(
                    payload["items"][0],
                    json!({
                        "inventory_item_id": item_id,
                        "package": "Newtonsoft.Json",
                        "ecosystem": "nuget",
                        "from_version": "12.0.3",
                        "to_version": "13.0.3",
                        "update_type": "major",
                    })
                );
                assert_eq!(payload["files"], json!([{ "path": "App/App.csproj", "change_type": "modify" }]));
                assert_eq!(payload["steps"].as_array().unwrap().len(), 6);
                assert!(payload["statements"].as_array().unwrap().len() >= 1);
                assert!(payload["reversibility_note"].as_str().unwrap().contains("Geri alınabilir"));
                assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ, "prepareUpdate writes nothing");
                let proposed = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
                assert_eq!(proposed["state"], "proposed");
                assert_eq!(proposed["has_major"], true);
            }
            "approvals-package-update" => {
                assert_eq!(result["approval"]["status"], "approved");
                assert_eq!(result["approval"]["confirmations"]["major_ack"], true);
                assert_eq!(result["update_id"], update_id.as_str());
                assert_eq!(result["approval"]["kind"], "package_update");
            }
            "packages-update-get" => {
                assert_eq!(result["id"], update_id.as_str());
                assert_eq!(result["inventory_id"], inventory_id.as_str());
                assert_eq!(result["session_id"], session_id.as_str());
                assert_eq!(result["state"], "unverified", "build failure -> unverified: {result}");
                assert_eq!(result["has_major"], true);
                assert_eq!(result["build_ok"], false);
                let steps_map: BTreeMap<&str, &str> = result["steps"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| (s["step"].as_str().unwrap(), s["status"].as_str().unwrap()))
                    .collect();
                assert_eq!(steps_map.get("snapshot"), Some(&"done"));
                assert_eq!(steps_map.get("edit"), Some(&"done"));
                assert_eq!(steps_map.get("restore"), Some(&"done"));
                assert_eq!(steps_map.get("build"), Some(&"failed"));
                assert_eq!(steps_map.get("test"), Some(&"skipped"), "tests never run after a failed build: {steps_map:?}");
                assert_eq!(result["test_summary"]["total"], 0);
                let error_message = result["error_message"].as_str().unwrap();
                assert!(error_message.contains("error CS0246"), "build error excerpt: {error_message}");
                assert!(!error_message.contains(AWS_SECRET), "secret masked in error_message: {error_message}");
                let guidance = result["guidance"].as_str().unwrap();
                assert!(guidance.contains("Güncellemeyi geri al"), "deterministic guidance: {guidance}");
                assert_eq!(result["items"][0]["item_id"], item_id.as_str());
                assert_eq!(result["files"][0]["path"], "App/App.csproj");
                assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ.replace("Version=\"12.0.3\"", "Version=\"13.0.3\""));
                assert_eq!(read_ws(&env, "App/App.cs"), app_cs_with_tail(), "only the planned dependency file was edited");
                let diff = result["diff"].as_str().unwrap();
                assert!(diff.contains("-    <PackageReference Include=\"Newtonsoft.Json\" Version=\"12.0.3\" />"), "{diff}");
                assert!(diff.contains("+    <PackageReference Include=\"Newtonsoft.Json\" Version=\"13.0.3\" />"), "{diff}");
                let snapshot_id = update_snapshot_id(&env, &update_id);
                let snapshot = env.snapshot(&snapshot_id);
                assert_eq!(snapshot.purpose, "package_update");
                assert_eq!(snapshot.state, "available");
                assert_eq!(env.process.call_keys()[0], "dotnet restore --force-evaluate");
                assert_eq!(env.process.call_keys()[1], "dotnet build --no-restore -c Debug");
                assert_eq!(env.dotnet.requests().len(), 0, "no test run after a failed build");
                assert!(env.sink.payloads("evt.packages.progress").iter().any(|p| p["update_id"] == update_id.as_str() && p["step"] == "build" && p["status"] == "failed"));
                let executed = ok(env.engine.call("approvals.get", json!({ "approval_id": update_approval })));
                assert_eq!(executed["status"], "executed");
                assert_eq!(executed["result"]["state"], "unverified");
                assert_eq!(executed["result"]["update_id"], update_id.as_str());
            }
            "packages-fix-prepare-ai" => {
                assert_eq!(result["update_id"], update_id.as_str());
                assert_eq!(result["status"], "awaiting_approval");
                assert_eq!(result["connection_kind"], "byok");
                let keys: Vec<&str> = result["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|i| i["key"].as_str().unwrap())
                    .collect();
                assert_eq!(keys[0], "instruction");
                assert!(keys.contains(&"update_summary"), "items: {keys:?}");
                assert!(keys.contains(&"build_error"), "items: {keys:?}");
                assert!(keys.contains(&"file"), "items: {keys:?}");
                let manifest_text = serde_json::to_string(&result["items"]).unwrap();
                assert!(manifest_text.contains("Newtonsoft.Json") && manifest_text.contains("error CS0246"), "{manifest_text}");
                assert!(manifest_text.contains("JsonConvert.DeserializeObject"), "file window around line 8");
                assert!(!manifest_text.contains(UNRELATED_SENTINEL), "unrelated file never in the manifest");
                assert!(!manifest_text.contains(TAIL_SENTINEL), "file window is bounded (no tail)");
                assert!(!manifest_text.contains(AWS_SECRET), "secret-looking token is not sent raw in the manifest preview");
                assert!(!result["not_sent"].as_array().unwrap().is_empty());
                assert_eq!(env.transport.request_count(), 0, "prepareAi sends nothing before approval");
                let call = env.ai_call(result["ai_call_id"].as_str().unwrap());
                assert_eq!(call.purpose, "update_fix");
                assert_eq!(call.linked_entity_type.as_deref(), Some("update"));
                assert_eq!(call.linked_entity_id.as_deref(), Some(update_id.as_str()));
                assert_eq!(call.status, "awaiting_approval");
                assert!(!call.context_manifest_json.contains(UNRELATED_SENTINEL));
                assert!(!call.context_manifest_json.contains(AWS_SECRET));
                bindings.insert("<AI_CALL_ID>".into(), result["ai_call_id"].as_str().unwrap().to_string());
                assert!(env.fix_list_for_update(&update_id).is_empty(), "no fix before the decision");
            }
            "update-fix-ai-decide" => {
                assert_eq!(result["status"], "succeeded");
                fix_id = result["fix_id"].as_str().expect("fix_id").to_string();
                bindings.insert("<FIX_ID>".into(), fix_id.clone());
                assert_eq!(env.transport.request_count(), 1, "exactly one approved AI request");
                let body = String::from_utf8_lossy(&env.transport.last_request().body).to_string();
                for needle in ["Newtonsoft.Json", "error CS0246", "JsonConvert.DeserializeObject", "App/App.cs"] {
                    assert!(body.contains(needle), "approved body is missing `{needle}`");
                }
                assert!(!body.contains(UNRELATED_SENTINEL), "unrelated file was sent");
                assert!(!body.contains(TAIL_SENTINEL), "tail of the file was sent");
                assert!(!body.contains(AWS_SECRET), "raw secret was sent");
                assert_eq!(read_ws(&env, "App/App.cs"), app_cs_with_tail(), "approving the AI call writes no file");
                assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ.replace("Version=\"12.0.3\"", "Version=\"13.0.3\""));
            }
            "update-fix-get" => {
                assert_eq!(result["fix_id"], fix_id.as_str());
                assert_eq!(result["origin"], "ai_update_fix");
                assert_eq!(result["update_id"], update_id.as_str());
                assert_eq!(result["state"], "proposed");
                assert_eq!(result["guard_result"], "ok");
                assert_eq!(result["test_expectation_changed"], false);
                assert!(result["root_cause"].as_str().unwrap().contains("Newtonsoft.Json 13"));
                assert_eq!(result["files"][0]["path"], "App/App.cs");
                assert!(result["files"][0]["diff"].as_str().unwrap().contains("System.Text.Json.JsonSerializer"));
            }
            "update-fix-prepare-apply" => {
                let fix_approval = result["approval_id"].as_str().unwrap().to_string();
                bindings.insert("<APPROVAL_ID>".into(), fix_approval.clone());
                assert_eq!(result["fix_id"], fix_id.as_str());
                assert_eq!(result["payload_hash"].as_str().unwrap().len(), 64);
                assert_eq!(result["requires_confirmations"], json!([]));
                let payload = &result["payload"];
                assert_eq!(payload["kind"], "fix_apply");
                assert_eq!(payload["origin"], "ai_update_fix");
                assert_eq!(payload["fix_id"], fix_id.as_str());
                assert_eq!(payload["update_fix"]["update_id"], update_id.as_str());
                let approval = ok(env.engine.call("approvals.get", json!({ "approval_id": fix_approval })));
                assert_eq!(approval["kind"], "update_fix_apply");
                assert_eq!(approval["status"], "pending");
                assert_eq!(read_ws(&env, "App/App.cs"), app_cs_with_tail(), "prepareApply writes nothing");
            }
            "approvals-update-fix-apply" => {
                assert_eq!(result["approval"]["status"], "executed");
                assert_eq!(result["update_id"], update_id.as_str());
                assert!(result["test_run_id"].is_string(), "the fix rerun started a test run");
                assert_eq!(read_ws(&env, "App/App.cs"), fixed_app_cs(), "the fix edit was applied");
                assert_eq!(read_ws(&env, "App.Tests/AppTests.cs"), TEST_CS, "test files untouched");
                let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
                assert_eq!(fix["state"], "applied");
                assert_eq!(fix["rescan_outcome"], "verified");
                assert_eq!(fix["update_id"], update_id.as_str());
                let fix_snap_id = fix["snapshot_id"].as_str().expect("fix snapshot id");
                let fix_snap = env.snapshot(fix_snap_id);
                assert_eq!(fix_snap.purpose, "update_fix_apply");
                assert_eq!(fix_snap.state, "available");
                assert_eq!(fix["rerun_run_id"].as_str().unwrap().len() > 0, true);
                let update = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
                assert_eq!(update["state"], "unverified", "the update stays unverified; the fix outcome is separate");
                assert_eq!(env.process.call_keys().last().unwrap(), "dotnet build --no-restore -c Debug");
                assert_eq!(env.dotnet.requests().len(), 1, "one full rerun test request");
            }
            "update-fix-revert" => {
                assert_eq!(result["fix_id"], fix_id.as_str());
                assert_eq!(result["state"], "reverted");
                assert!(result["reverted_at"].is_string());
                assert_eq!(result["rescan_outcome"], "verified");
                assert_eq!(read_ws(&env, "App/App.cs"), app_cs_with_tail(), "fix revert restores the post-update bytes only");
                assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ.replace("Version=\"12.0.3\"", "Version=\"13.0.3\""), "the update stays in place");
                let update = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
                assert_eq!(update["state"], "unverified", "update state unchanged after fix revert");
            }
            "packages-update-revert" => {
                assert_eq!(result["id"], update_id.as_str());
                assert_eq!(result["state"], "reverted");
                assert!(result["reverted_at"].is_string());
                assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ, "pre-update dependency file bytes restored");
                assert_eq!(read_ws(&env, "App/packages.lock.json"), LOCK);
                assert_eq!(read_ws(&env, "App/App.cs"), app_cs_with_tail());
                assert_eq!(snapshot_workspace(&env.workspace), workspace_before, "the workspace is byte-identical to the start");
                assert_eq!(env.process.call_keys().last().unwrap(), "dotnet restore", "packages re-synced after revert");
                let snap_id = update_snapshot_id(&env, &update_id);
                assert_eq!(env.snapshot(&snap_id).state, "restored");
            }
            other => panic!("unhandled fixture step {other}"),
        }

        // Bind runtime ids for the following steps.
        if let Some(v) = result.get("ai_call_id").and_then(Value::as_str) {
            if !v.is_empty() {
                bindings.insert("<AI_CALL_ID>".into(), v.to_string());
            }
        }
        if let Some(v) = result.get("fix_id").and_then(Value::as_str) {
            bindings.insert("<FIX_ID>".into(), v.to_string());
        }
        if let Some(v) = result.get("approval_id").and_then(Value::as_str) {
            bindings.insert("<APPROVAL_ID>".into(), v.to_string());
        }
        if let Some(v) = result.pointer("/payload/update_id").and_then(Value::as_str) {
            bindings.insert("<UPDATE_ID>".into(), v.to_string());
        }
    }

    assert_eq!(
        seen_methods,
        vec![
            "packages.inventory.latest",
            "packages.inventory.refresh",
            "packages.prepareUpdate",
            "approvals.decide",
            "packages.update.get",
            "packages.fix.prepareAi",
            "ai.decide",
            "fix.get",
            "fix.prepareApply",
            "approvals.decide",
            "fix.revert",
            "packages.update.revert",
        ]
    );
    assert!(!update_id.is_empty() && !fix_id.is_empty());

    // A second revert is refused; the update row stays reverted.
    let again = err(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(again.code, duyarga_contract::ErrorCode::UpdateInvalidState);
    // A fix on the reverted update is not applicable any more.
    let not_applicable = err(env.engine.call("packages.fix.prepareAi", json!({ "update_id": update_id })));
    assert_eq!(not_applicable.code, duyarga_contract::ErrorCode::UpdateFixNotApplicable);

    // DB totals and boundaries that must never change.
    assert_eq!(count_rows(&env, "package_inventories"), 1);
    assert_eq!(count_rows(&env, "updates"), 1);
    assert_eq!(count_rows(&env, "approvals"), 2, "package_update + update_fix_apply");
    assert_eq!(count_rows(&env, "snapshots"), 2, "package_update + update_fix_apply");
    assert_eq!(count_rows(&env, "fixes"), 1);
    assert_eq!(count_rows(&env, "findings"), 0);
    assert_eq!(
        count_rows(&env, "ai_calls WHERE purpose = 'update_fix' AND status = 'succeeded'"),
        1
    );
    assert_eq!(
        count_rows(&env, "ai_calls WHERE status IN ('awaiting_approval', 'approved')"),
        0,
        "no AI call is left undecided"
    );
    assert_eq!(count_rows(&env, "test_runs"), 1, "the fix rerun ran the full existing tests once");
    assert_eq!(env.transport.request_count(), 1, "exactly one approved AI request");
    assert!(env.sidecar.requests().is_empty());
    assert_eq!(env.cli.run_count(), 0);
    assert!(!data_dir_contains(&env.data_dir, OPENAI_KEY), "the raw AI key never lands in the data dir");
    assert!(!data_dir_contains(&env.data_dir, AWS_SECRET), "the secret in the build error was never stored raw");
    assert!(!data_dir_contains(&env.data_dir, UNRELATED_SENTINEL), "unrelated workspace content never reached the data dir");

    // Evidence report preview: "Paket güncellemeleri" with the package row, the
    // update item, the fix item, the separate revert items and masked secrets;
    // deterministic across two previews.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let included: Vec<&str> = preview["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(included.contains(&"package_updates"), "package_updates included: {included:?}");
    let section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "package_updates")
        .expect("package_updates section present")
        .clone();
    assert_eq!(section["title"], "Paket güncellemeleri");
    let table = &section["tables"][0];
    assert_eq!(table["title"], "Paket güncellemeleri");
    let row = table["rows"][0].as_array().expect("package row");
    assert_eq!(row[0], "Newtonsoft.Json");
    assert_eq!(row[1], "12.0.3");
    assert_eq!(row[2], "13.0.3");
    assert_eq!(row[3], "major (kırılma riski)");
    assert_eq!(row[4], "başarısız");
    assert_eq!(row[6], "geri alındı");
    let titles: Vec<&str> = section["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    let fix_title = format!("Güncelleme düzeltmesi {fix_id} — düzeltildi ve doğrulandı");
    assert!(titles.contains(&fix_title.as_str()), "fix item: {titles:?}");
    assert!(
        titles.iter().any(|t| *t == format!("Geri alma — güncelleme düzeltmesi {fix_id}")),
        "fix revert item: {titles:?}"
    );
    assert!(
        titles.iter().any(|t| *t == format!("Geri alma — paket güncellemesi {update_id}")),
        "update revert item: {titles:?}"
    );
    assert!(!titles.iter().any(|t| t.starts_with("Test beklentisi değişikliği")), "no expectation change item");
    let text = section.to_string();
    for needle in ["Newtonsoft.Json", "error CS0246", "JsonConvert", "Geri alma"] {
        assert!(text.contains(needle), "report section missing `{needle}`: {text}");
    }
    assert!(!text.contains(AWS_SECRET), "secret masked in the report preview");
    assert!(!text.contains(UNRELATED_SENTINEL) && !text.contains(TAIL_SENTINEL), "no unrelated content in the report");
    let preview2 = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let section2 = preview2["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "package_updates")
        .unwrap()
        .clone();
    assert_eq!(section, section2, "the report section is deterministic");

    // Real HTML and Markdown exports carry the same package-update evidence.
    let html_path = env.root.join("qa-r10-report.html");
    let md_path = env.root.join("qa-r10-report.md");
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
            "Paket güncellemeleri",
            "Newtonsoft.Json",
            "13.0.3",
            "geri alındı",
            "düzeltildi ve doğrulandı",
            "Geri alma — paket güncellemesi",
            "Geri alma — güncelleme düzeltmesi",
        ] {
            assert!(doc.contains(needle), "{label} export missing `{needle}`");
        }
        assert!(!doc.contains(AWS_SECRET), "{label} export leaks the secret");
        assert!(!doc.contains(OPENAI_KEY), "{label} export leaks the raw AI key");
        assert!(!doc.contains(UNRELATED_SENTINEL), "{label} export leaks unrelated content");
    }
    assert!(md.contains("## Paket güncellemeleri"), "markdown heading");
    assert!(html.to_lowercase().contains("<html"));

    // Events: package progress/updated events were emitted for the update.
    let updated_ids: Vec<String> = env
        .sink
        .payloads("evt.packages.updated")
        .iter()
        .filter_map(|p| p["inventory_id"].as_str().map(|s| s.to_string()))
        .collect();
    assert!(updated_ids.iter().any(|id| id == &inventory_id), "inventory update events emitted");
    let progress_steps: Vec<String> = env
        .sink
        .payloads("evt.packages.progress")
        .iter()
        .filter(|p| p["update_id"] == update_id.as_str())
        .map(|p| format!("{}:{}", p["step"].as_str().unwrap_or(""), p["status"].as_str().unwrap_or("")))
        .collect();
    assert!(progress_steps.contains(&"build:failed".to_string()), "progress events: {progress_steps:?}");
}
