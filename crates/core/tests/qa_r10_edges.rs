//! QA round 10 edge-case tests (#18 + #19 + #20 package inventory / approved
//! update / post-update AI fix).
//!
//! Complements `packages_inventory.rs`, `packages_update.rs` and
//! `packages_update_fix.rs` with boundaries they do not pin directly:
//!  - update verification while another test run occupies the single test
//!    slot -> deterministic `unverified` (TEST_RUN_FAILED path), the manual run
//!    can still be cancelled, and a user edit of the updated dependency file
//!    produces `UPDATE_REVERT_CONFLICT` until the applied bytes are restored;
//!  - npm 0.x rule (`0.2.1 -> 0.3.0` is `major`, requires `major_ack`), the
//!    npm command sequence (`npm install --package-lock-only`, `npm ci`,
//!    `npm run build`), a project without tests verified "build only", and a
//!    transitive npm item (`source_file: package-lock.json`) failing the edit
//!    step with the files restored and the update `failed`;
//!  - a revert conflict on the *fix-touched* source file after an applied
//!    update fix, then a successful update revert whose `dotnet restore` sync
//!    fails (state still `reverted`, error noted, files pre-update).

mod support;

use duyarga_contract::vocab::{TestFramework, TestOutcome};
use duyarga_contract::ErrorCode;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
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
const LOCK: &str = r#"{"version":2,"dependencies":{"net10.0":{"Newtonsoft.Json":{"type":"Direct","requested":"[12.0.3, )","resolved":"12.0.3"}}}}"#;
const TEST_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
    <IsTestProject>true</IsTestProject>
  </PropertyGroup>
</Project>
"#;
const APP_CS: &str = "using Newtonsoft.Json;\nnamespace App;\npublic class Parser\n{\n    public object Parse(string json)\n    {\n        return JsonConvert.DeserializeObject(json);\n    }\n    public string Name()\n    {\n        return \"parser\";\n    }\n}\n";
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

fn item_id_of(inventory: &Value, name: &str) -> String {
    inventory["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == name)
        .unwrap_or_else(|| panic!("{name} missing in inventory: {inventory}"))["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn dotnet_ws(env: &TestEnv, with_tests: bool) {
    write_ws(env, "App/App.csproj", CSPROJ);
    write_ws(env, "App/packages.lock.json", LOCK);
    write_ws(env, "App/App.cs", APP_CS);
    write_ws(
        env,
        "App/Unrelated.cs",
        "// QA-R10-EDGE-SENTINEL\npublic class Unrelated { }\n",
    );
    if with_tests {
        write_ws(env, "App.Tests/App.Tests.csproj", TEST_CSPROJ);
        write_ws(env, "App.Tests/AppTests.cs", TEST_CS);
    }
}

fn setup_dotnet(env: &TestEnv, with_tests: bool) {
    dotnet_ws(env, with_tests);
    grant_privacy(&env.engine);
    ok(env.engine.call("workspace.choose", json!({ "path": env.workspace.to_string_lossy() })));
    env.dotnet_probe.set(
        &["10.0.405 [C:\\Program Files\\dotnet\\sdk]"],
        &["Microsoft.NETCore.App 10.0.0 [C:\\Program Files\\dotnet]"],
    );
    env.registry.set_latest("nuget", "Newtonsoft.Json", "13.0.3");
}

fn approve_update(env: &TestEnv, approval_id: &str, major_ack: bool) -> Value {
    let params = if major_ack {
        json!({ "approval_id": approval_id, "decision": "approve", "confirmations": { "major_ack": true } })
    } else {
        json!({ "approval_id": approval_id, "decision": "approve" })
    };
    ok(env.engine.call("approvals.decide", params))
}

// ---------------------------------------------------------------------------
// 1. busy test slot + revert conflict on the dependency file
// ---------------------------------------------------------------------------

#[test]
fn update_verification_is_unverified_when_the_test_slot_is_busy_and_revert_conflict_waits_for_restored_bytes() {
    let env = TestEnv::new("qa-r10-busy-slot", None);
    setup_dotnet(&env, true);
    let refreshed = ok(env.engine.call("packages.inventory.refresh", json!({})));
    let inventory_id = refreshed["inventory"]["id"].as_str().unwrap().to_string();
    let item_id = item_id_of(&refreshed["inventory"], "Newtonsoft.Json");

    // A manual test run occupies the single test-run slot (blocks until cancelled).
    env.dotnet.push(FakeDotnetReply::BlockUntilCancelled(vec![]));
    let started = ok(env.engine.call("tests.run", json!({ "framework": "dotnet" })));
    let manual_run = started["run"]["id"].as_str().unwrap().to_string();
    assert_eq!(started["run"]["status"], "running");

    // While it runs, approve the major update: restore/build use the package
    // runner (unaffected), but the verification test run cannot start.
    let prepared = ok(env.engine.call(
        "packages.prepareUpdate",
        json!({ "inventory_id": inventory_id, "items": [{ "inventory_item_id": item_id, "to_version": "13.0.3" }] }),
    ));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let update_id = prepared["payload"]["update_id"].as_str().unwrap().to_string();
    let decided = approve_update(&env, &approval_id, true);
    assert_eq!(decided["approval"]["status"], "approved");
    let update = wait_update(&env.engine, &update_id);
    assert_eq!(update["state"], "unverified", "a busy test slot is never verified: {update}");
    assert_eq!(update["build_ok"], true, "build still succeeded: {update}");
    let steps: BTreeMap<&str, &str> = update["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["step"].as_str().unwrap(), s["status"].as_str().unwrap()))
        .collect();
    assert_eq!(steps.get("snapshot"), Some(&"done"));
    assert_eq!(steps.get("edit"), Some(&"done"));
    assert_eq!(steps.get("restore"), Some(&"done"));
    assert_eq!(steps.get("build"), Some(&"done"));
    assert_eq!(steps.get("test"), Some(&"failed"), "test step fails when the slot is busy: {steps:?}");
    let error_message = update["error_message"].as_str().unwrap_or("");
    assert!(
        error_message.to_lowercase().contains("test") || error_message.contains("koşu"),
        "busy-slot reason is recorded: {error_message}"
    );
    assert!(update["guidance"].as_str().unwrap().contains("Güncellemeyi geri al"));
    assert!(read_ws(&env, "App/App.csproj").contains("Version=\"13.0.3\""), "files keep the update");
    // The manual run is still alive and can be cancelled normally.
    assert_eq!(env.dotnet.requests().len(), 1, "the update never reached the dotnet test runner");
    let cancelled = ok(env.engine.call("tests.cancel", json!({ "run_id": manual_run })));
    assert_eq!(cancelled["cancelled"], true);
    let manual_detail = wait_run(&env.engine, &manual_run);
    assert_eq!(manual_detail["run"]["status"], "cancelled");

    // Revert conflict: a user edit of the updated dependency file blocks the
    // revert and the user's bytes are kept.
    let post_update_csproj = read_ws(&env, "App/App.csproj");
    let user_edited = format!("{post_update_csproj}<!-- kullanıcı notu -->\n");
    write_ws(&env, "App/App.csproj", &user_edited);
    let conflict = err(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(conflict.code, ErrorCode::UpdateRevertConflict);
    let details = conflict.details.unwrap();
    assert_eq!(details["update_id"], update_id.as_str());
    assert_eq!(details["files"], json!(["App/App.csproj"]));
    assert_eq!(read_ws(&env, "App/App.csproj"), user_edited, "the user edit is preserved");
    let still = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
    assert_eq!(still["state"], "unverified", "a conflicting revert does not change the state");

    // Restoring the applied bytes allows the revert; files return to the
    // pre-update bytes and the snapshot is marked restored.
    write_ws(&env, "App/App.csproj", &post_update_csproj);
    let reverted = ok(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ);
    assert_eq!(read_ws(&env, "App/packages.lock.json"), LOCK);
    assert_eq!(env.process.call_keys().last().unwrap(), "dotnet restore");
    let again = err(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(again.code, ErrorCode::UpdateInvalidState);
}

// ---------------------------------------------------------------------------
// 2. npm 0.x rule, build-only verification, transitive item fails the edit
// ---------------------------------------------------------------------------

const NPM_PKG: &str = "{\n  \"name\": \"web\",\n  \"version\": \"1.0.0\",\n  \"scripts\": {\n    \"build\": \"ng build\"\n  },\n  \"dependencies\": {\n    \"mini-lib\": \"0.2.1\"\n  }\n}\n";
const NPM_LOCK: &str = "{\n  \"name\": \"web\",\n  \"lockfileVersion\": 3,\n  \"packages\": {\n    \"\": { \"name\": \"web\", \"version\": \"1.0.0\" },\n    \"node_modules/mini-lib\": { \"version\": \"0.2.1\" },\n    \"node_modules/lodash\": { \"version\": \"4.17.15\" }\n  }\n}\n";

#[test]
fn npm_zero_x_minor_is_major_and_build_only_verifies_while_a_transitive_item_fails_the_edit() {
    let env = TestEnv::new("qa-r10-npm", None);
    write_ws(&env, "package.json", NPM_PKG);
    write_ws(&env, "package-lock.json", NPM_LOCK);
    grant_privacy(&env.engine);
    ok(env.engine.call("workspace.choose", json!({ "path": env.workspace.to_string_lossy() })));
    env.registry.set_latest("npm", "mini-lib", "0.3.0");
    env.registry.set_latest("npm", "lodash", "4.17.21");

    let refreshed = ok(env.engine.call("packages.inventory.refresh", json!({})));
    let inventory = &refreshed["inventory"];
    let inventory_id = inventory["id"].as_str().unwrap().to_string();
    let mini = inventory["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "mini-lib")
        .unwrap();
    let mini_id = mini["id"].as_str().unwrap().to_string();
    assert_eq!(mini["ecosystem"], "npm");
    assert_eq!(mini["installed_version"], "0.2.1");
    assert_eq!(mini["latest_version"], "0.3.0");
    assert_eq!(mini["proposed_version"], "0.3.0");
    assert_eq!(mini["update_type"], "major", "0.x minor bump is a major update: {mini}");
    assert_eq!(mini["is_outdated"], true);
    let lodash = inventory["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "lodash")
        .expect("transitive lodash item");
    assert_eq!(lodash["source_file"], "package-lock.json");
    assert_eq!(lodash["is_direct"], false);
    let lodash_id = lodash["id"].as_str().unwrap().to_string();

    // mini-lib 0.2.1 -> 0.3.0: has_major is true, so approval needs major_ack.
    let prepared = ok(env.engine.call(
        "packages.prepareUpdate",
        json!({ "inventory_id": inventory_id, "items": [{ "inventory_item_id": mini_id, "to_version": "0.3.0" }] }),
    ));
    let payload = &prepared["payload"];
    assert_eq!(payload["has_major"], true);
    assert_eq!(payload["items"][0]["update_type"], "major");
    assert_eq!(payload["files"], json!([{ "path": "package.json", "change_type": "modify" }]));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let update_id = payload["update_id"].as_str().unwrap().to_string();
    let refused = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(refused.code, ErrorCode::ApprovalConfirmationRequired);
    assert_eq!(refused.details.unwrap()["required"], json!(["major_ack"]));
    assert_eq!(read_ws(&env, "package.json"), NPM_PKG, "no file change before major_ack");

    let decided = approve_update(&env, &approval_id, true);
    assert_eq!(decided["approval"]["status"], "approved");
    let update = wait_update(&env.engine, &update_id);
    assert_eq!(update["state"], "verified", "build succeeded and the project has no tests: {update}");
    assert_eq!(update["build_ok"], true);
    assert_eq!(
        update["test_summary"],
        json!({ "passed": 0, "failed": 0, "skipped": 0, "total": 0 })
    );
    let steps: BTreeMap<&str, &str> = update["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["step"].as_str().unwrap(), s["status"].as_str().unwrap()))
        .collect();
    assert_eq!(steps.get("test"), Some(&"skipped"), "no tests -> skipped test step: {steps:?}");
    // package.json pins the exact version (the range is not preserved).
    assert_eq!(read_ws(&env, "package.json"), NPM_PKG.replace("\"0.2.1\"", "\"0.3.0\""));
    assert_eq!(
        env.process.call_keys(),
        vec![
            "npm install --package-lock-only",
            "npm ci",
            "npm run build",
        ],
        "npm restore+build command sequence"
    );
    assert!(env.dotnet.requests().is_empty(), "no .NET tests run for an npm-only project");

    // Revert returns the pre-update bytes and syncs packages with `npm ci`.
    env.process.clear();
    let reverted = ok(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(read_ws(&env, "package.json"), NPM_PKG);
    assert_eq!(env.process.call_keys(), vec!["npm ci"]);

    // Transitive npm item (source_file = package-lock.json): prepareUpdate
    // accepts it, but the edit step fails, the snapshot is restored and the
    // update ends `failed` with no file change.
    let prepared = ok(env.engine.call(
        "packages.prepareUpdate",
        json!({ "inventory_id": inventory_id, "items": [{ "inventory_item_id": lodash_id, "to_version": "4.17.21" }] }),
    ));
    assert_eq!(prepared["payload"]["has_major"], false, "4.17 -> 4.17 is not a major update");
    assert_eq!(prepared["payload"]["files"], json!([{ "path": "package-lock.json", "change_type": "modify" }]));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let update_id = prepared["payload"]["update_id"].as_str().unwrap().to_string();
    let before = snapshot_workspace(&env.workspace);
    let decided = approve_update(&env, &approval_id, false);
    assert_eq!(decided["approval"]["status"], "approved");
    let update = wait_update(&env.engine, &update_id);
    assert_eq!(update["state"], "failed", "transitive npm items cannot be edited: {update}");
    let steps: BTreeMap<&str, &str> = update["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["step"].as_str().unwrap(), s["status"].as_str().unwrap()))
        .collect();
    assert_eq!(steps.get("edit"), Some(&"failed"), "edit step fails: {steps:?}");
    assert_eq!(snapshot_workspace(&env.workspace), before, "the snapshot restore leaves the workspace unchanged");
    assert_eq!(read_ws(&env, "package.json"), NPM_PKG);
    assert_eq!(read_ws(&env, "package-lock.json"), NPM_LOCK);
    // A failed update cannot be reverted (nothing was applied).
    let not_revertable = err(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(not_revertable.code, ErrorCode::UpdateInvalidState);
}

// ---------------------------------------------------------------------------
// 3. revert conflict on the fix-touched file + sync failure still reverts
// ---------------------------------------------------------------------------

#[test]
fn update_revert_conflicts_on_an_edited_fix_file_and_survives_a_failed_package_sync() {
    let env = TestEnv::new("qa-r10-fix-conflict", None);
    setup_dotnet(&env, true);
    connect_openai(&env);
    env.transport.clear_requests();
    let refreshed = ok(env.engine.call("packages.inventory.refresh", json!({})));
    let inventory_id = refreshed["inventory"]["id"].as_str().unwrap().to_string();
    let item_id = item_id_of(&refreshed["inventory"], "Newtonsoft.Json");
    env.process.set_failure("dotnet", &["build", "--no-restore", "-c", "Debug"], BUILD_ERROR);
    let prepared = ok(env.engine.call(
        "packages.prepareUpdate",
        json!({ "inventory_id": inventory_id, "items": [{ "inventory_item_id": item_id, "to_version": "13.0.3" }] }),
    ));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let update_id = prepared["payload"]["update_id"].as_str().unwrap().to_string();
    approve_update(&env, &approval_id, true);
    let update = wait_update(&env.engine, &update_id);
    assert_eq!(update["state"], "unverified");

    // Apply a verified update fix that edits App/App.cs.
    env.transport.push_text(
        json!({
            "summary": "JsonConvert kullanımını System.Text.Json'a taşı",
            "root_cause": "Newtonsoft.Json 13 sürümünde JsonConvert imzası değişti.",
            "edits": [{
                "path": "App/App.cs",
                "find": "        return JsonConvert.DeserializeObject(json);",
                "replace": "        return System.Text.Json.JsonSerializer.Deserialize<object>(json);"
            }]
        })
        .to_string(),
    );
    let ctx = ok(env.engine.call("packages.fix.prepareAi", json!({ "update_id": update_id })));
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": ctx["ai_call_id"], "decision": "approve" }),
    ));
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();
    let apply = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let fix_approval = apply["approval_id"].as_str().unwrap().to_string();
    env.process.clear_reply("dotnet", &["build", "--no-restore", "-c", "Debug"]);
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![test_result(
        TestFramework::Dotnet,
        "ParserTests.Parse_Returns_Object",
        TestOutcome::Passed,
    )])));
    ok(env.engine.call("approvals.decide", json!({ "approval_id": fix_approval, "decision": "approve" })));
    let fix = env.fix(&fix_id);
    assert_eq!(fix.state, "applied");
    assert_eq!(fix.rescan_outcome.as_deref(), Some("verified"));
    let fixed_bytes = read_ws(&env, "App/App.cs");
    assert!(fixed_bytes.contains("System.Text.Json.JsonSerializer"));

    // The user edits the fix-touched source file -> the update revert conflicts
    // (the applied fix's file was changed by the user), nothing is touched.
    let user_edited = format!("{fixed_bytes}// kullanıcı eklentisi\n");
    write_ws(&env, "App/App.cs", &user_edited);
    let conflict = err(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(conflict.code, ErrorCode::UpdateRevertConflict);
    let details = conflict.details.unwrap();
    assert_eq!(details["files"], json!(["App/App.cs"]));
    assert_eq!(read_ws(&env, "App/App.cs"), user_edited, "user edit kept");
    let update = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
    assert_eq!(update["state"], "unverified");
    let fix = env.fix(&fix_id);
    assert_eq!(fix.state, "applied", "the fix still stands after the refused revert");

    // Restore the applied bytes, but make the package sync (`dotnet restore`)
    // fail: the revert still succeeds (files pre-update) and the sync error is
    // recorded on the update.
    write_ws(&env, "App/App.cs", &fixed_bytes);
    env.process.clear();
    env.process
        .set_missing("dotnet", &["restore"]);
    let reverted = ok(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(reverted["state"], "reverted", "a failed package sync does not block the file revert");
    assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ);
    assert_eq!(read_ws(&env, "App/App.cs"), APP_CS);
    assert_eq!(read_ws(&env, "App/packages.lock.json"), LOCK);
    let note = reverted["error_message"].as_str().unwrap_or("");
    assert!(!note.is_empty(), "the failed restore sync is recorded: {reverted}");
    // The applied fix becomes logically reverted together with the update.
    let fix = env.fix(&fix_id);
    assert_eq!(fix.state, "reverted");
    assert!(fix.reverted_at.is_some());
    assert_eq!(fix.rescan_outcome.as_deref(), Some("verified"), "the fix verification history is kept");
    // And the workspace is back to its initial bytes (only the sentinel file was always there).
    assert_eq!(read_ws(&env, "App/Unrelated.cs"), "// QA-R10-EDGE-SENTINEL\npublic class Unrelated { }\n");
}
