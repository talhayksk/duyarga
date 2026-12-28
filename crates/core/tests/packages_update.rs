//! #19 approved package update: prepare → approve (major ack, context hash) →
//! background snapshot/edit/restore/build/test → deterministic state rule →
//! revert (conflict on user edit) → reject/cancel → restart recovery → report.

mod support;

use duyarga_contract::ErrorCode;
use serde_json::{json, Value};
use std::fs;
use std::time::{Duration, Instant};
use support::*;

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

const CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
    <Nullable>enable</Nullable>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Newtonsoft.Json" Version="12.0.3" />
  </ItemGroup>
</Project>
"#;

const LOCK: &str = r#"{
  "version": 2,
  "dependencies": {
    "net10.0": {
      "Newtonsoft.Json": { "type": "Direct", "requested": "[12.0.3, )", "resolved": "12.0.3" }
    }
  }
}
"#;

fn write_dotnet_ws(env: &TestEnv, with_tests: bool) {
    write_ws(env, "App/App.csproj", CSPROJ);
    write_ws(env, "App/packages.lock.json", LOCK);
    if with_tests {
        write_ws(
            env,
            "App.Tests/App.Tests.csproj",
            r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
    <IsTestProject>true</IsTestProject>
  </PropertyGroup>
</Project>
"#,
        );
    }
}

fn write_npm_ws(env: &TestEnv) {
    write_ws(
        env,
        "package.json",
        "{\n  \"name\": \"web\",\n  \"version\": \"1.0.0\",\n  \"scripts\": {\n    \"build\": \"ng build\"\n  },\n  \"dependencies\": {\n    \"lodash\": \"4.17.15\"\n  }\n}\n",
    );
    write_ws(
        env,
        "package-lock.json",
        "{\n  \"name\": \"web\",\n  \"lockfileVersion\": 3,\n  \"packages\": {\n    \"\": { \"name\": \"web\", \"version\": \"1.0.0\" },\n    \"node_modules/lodash\": { \"version\": \"4.17.15\" }\n  }\n}\n",
    );
}

fn setup(env: &TestEnv) {
    grant_privacy(&env.engine);
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));
    env.dotnet_probe.set(
        &["10.0.405 [C:\\Program Files\\dotnet\\sdk]"],
        &["Microsoft.NETCore.App 10.0.0 [C:\\Program Files\\dotnet]"],
    );
}

/// Refreshes the inventory and returns `(inventory_id, item_id_of_package)`.
fn refresh_inventory(env: &TestEnv, package: &str) -> (String, String) {
    let refreshed = ok(env.engine.call("packages.inventory.refresh", json!({})));
    let inventory = &refreshed["inventory"];
    let inventory_id = inventory["id"].as_str().unwrap().to_string();
    let item_id = inventory["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == package)
        .unwrap_or_else(|| panic!("package {package} missing in inventory: {inventory}"))["id"]
        .as_str()
        .unwrap()
        .to_string();
    (inventory_id, item_id)
}

fn prepare(env: &TestEnv, inventory_id: &str, item_id: &str, to_version: &str) -> Value {
    ok(env.engine.call(
        "packages.prepareUpdate",
        json!({
            "inventory_id": inventory_id,
            "items": [{ "inventory_item_id": item_id, "to_version": to_version }],
        }),
    ))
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
            panic!("update did not finish; state={state} value={value}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn approve(env: &TestEnv, approval_id: &str, major_ack: bool) -> Value {
    let params = if major_ack {
        json!({ "approval_id": approval_id, "decision": "approve", "confirmations": { "major_ack": true } })
    } else {
        json!({ "approval_id": approval_id, "decision": "approve" })
    };
    ok(env.engine.call("approvals.decide", params))
}

fn snapshot_id_of(env: &TestEnv, update_id: &str) -> String {
    let db = env.db();
    let conn = db.conn();
    duyarga_store::repos::packages::get_update(&conn, update_id)
        .unwrap()
        .expect("update row")
        .snapshot_id
        .expect("update has a snapshot")
}

fn step_status<'a>(update: &'a Value, step: &str) -> &'a str {
    update["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["step"] == step)
        .unwrap_or_else(|| panic!("step {step} missing in {update}"))["status"]
        .as_str()
        .unwrap()
}

#[test]
fn approved_dotnet_update_edits_snapshots_verifies_reports_and_reverts() {
    let env = TestEnv::new("pkg-update-dotnet", None);
    write_dotnet_ws(&env, true);
    env.registry.set_latest("nuget", "Newtonsoft.Json", "13.0.3");
    setup(&env);
    let (inventory_id, item_id) = refresh_inventory(&env, "Newtonsoft.Json");

    let prepared = prepare(&env, &inventory_id, &item_id, "13.0.3");
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let payload = &prepared["payload"];
    let update_id = payload["update_id"].as_str().unwrap().to_string();
    assert_eq!(payload["inventory_id"], inventory_id.as_str());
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
    assert!(payload["reversibility_note"].as_str().unwrap().contains("Geri alınabilir"));
    assert_eq!(prepared["payload_hash"].as_str().unwrap().len(), 64);

    // Nothing changes before the approval. The update is `proposed` and the
    // approval payload is readable through approvals.get.
    let before_csproj = read_ws(&env, "App/App.csproj");
    assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ);
    let approval = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(approval["kind"], "package_update");
    assert_eq!(approval["status"], "pending");
    assert_eq!(approval["payload"]["update_id"], update_id.as_str());
    let proposed = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
    assert_eq!(proposed["state"], "proposed");
    assert_eq!(proposed["has_major"], true);

    // Major update without major_ack=true -> APPROVAL_CONFIRMATION_REQUIRED, no change.
    let resp = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(resp.code, ErrorCode::ApprovalConfirmationRequired);
    assert_eq!(resp.details.as_ref().unwrap()["required"], json!(["major_ack"]));
    assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ);
    let still_pending = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(still_pending["status"], "pending");

    // Approve with the ack: the update runs in the background and verifies.
    env.dotnet.push(FakeDotnetReply::Result(completed_dotnet(vec![
        test_result(duyarga_contract::vocab::TestFramework::Dotnet, "App.Tests.A.Passes", duyarga_contract::vocab::TestOutcome::Passed),
        test_result(duyarga_contract::vocab::TestFramework::Dotnet, "App.Tests.B.Passes", duyarga_contract::vocab::TestOutcome::Passed),
    ])));
    let decided = approve(&env, &approval_id, true);
    assert_eq!(decided["approval"]["status"], "approved");
    assert_eq!(decided["update_id"], update_id.as_str());
    let confirmed = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(confirmed["confirmations"]["major_ack"], true);

    let update = wait_update(&env.engine, &update_id);
    assert_eq!(update["state"], "verified", "{update}");
    assert_eq!(update["build_ok"], true);
    assert_eq!(
        update["test_summary"],
        json!({ "passed": 2, "failed": 0, "skipped": 0, "total": 2 })
    );
    assert!(update.get("error_message").is_none());
    assert!(update.get("guidance").is_none());
    for step in ["snapshot", "edit", "restore", "build", "test"] {
        assert_eq!(step_status(&update, step), "done", "step {step}: {update}");
    }
    assert_eq!(update["items"][0]["item_id"], item_id.as_str());

    // The csproj edit is exact: only the Version attribute changed; the rest is byte-identical.
    let after_csproj = read_ws(&env, "App/App.csproj");
    assert_eq!(
        after_csproj,
        before_csproj.replace("Version=\"12.0.3\"", "Version=\"13.0.3\"")
    );
    let file = &update["files"][0];
    assert_eq!(file["path"], "App/App.csproj");
    assert_eq!(file["change_type"], "modify");
    let expected_after = duyarga_wsops::sha256_hex(after_csproj.as_bytes());
    let expected_before = duyarga_wsops::sha256_hex(before_csproj.as_bytes());
    assert_eq!(file["before_sha256"], expected_before.as_str());
    assert_eq!(file["after_sha256"], expected_after.as_str());
    let diff = update["diff"].as_str().unwrap();
    assert!(diff.contains("-    <PackageReference Include=\"Newtonsoft.Json\" Version=\"12.0.3\" />"), "{diff}");
    assert!(diff.contains("+    <PackageReference Include=\"Newtonsoft.Json\" Version=\"13.0.3\" />"), "{diff}");

    // Commands went through the injectable runner: restore (with --force-evaluate
    // because a lock file exists), build with --no-restore, then the existing tests.
    let keys = env.process.call_keys();
    assert_eq!(keys, vec!["dotnet restore --force-evaluate", "dotnet build --no-restore -c Debug"]);
    let test_runs = env.dotnet.requests();
    assert_eq!(test_runs.len(), 1, "one update_verification test run");
    assert_eq!(test_runs[0].filter, None);
    assert_eq!(test_runs[0].results_dir.file_name().unwrap().to_str().unwrap().len(), 36);

    // The approval was executed with the update outcome.
    let executed = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(executed["status"], "executed");
    assert_eq!(executed["result"]["update_id"], update_id.as_str());
    assert_eq!(executed["result"]["state"], "verified");

    // A rollback snapshot exists for the update (purpose `package_update`).
    let snap_id = snapshot_id_of(&env, &update_id);
    let snap = env.snapshot(&snap_id);
    assert_eq!(snap.purpose, "package_update");
    assert_eq!(snap.ref_id, update_id);
    assert_eq!(snap.state, "available");
    let manifest: Vec<duyarga_wsops::ManifestEntry> = serde_json::from_str(&snap.manifest_json).unwrap();
    let paths: Vec<&str> = manifest.iter().map(|m| m.path.as_str()).collect();
    assert!(paths.contains(&"App/App.csproj"));
    assert!(paths.contains(&"App/packages.lock.json"));
    assert!(manifest.iter().all(|m| m.sha256_after.is_some()));

    // evt.packages.updated (inventory) + progress events were emitted.
    let updated_events = env.sink.payloads("evt.packages.updated");
    assert!(updated_events.iter().any(|e| e["inventory_id"] == inventory_id.as_str()));
    let progress = env.sink.payloads("evt.packages.progress");
    assert!(progress.iter().any(|e| e["update_id"] == update_id.as_str() && e["step"] == "build" && e["status"] == "done"));

    // Evidence report: "Paket güncellemeleri" section with the package row.
    let session_id = update["session_id"].as_str().unwrap();
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let sections = preview["content"]["sections"].as_array().unwrap();
    let pkg_section = sections
        .iter()
        .find(|s| s["key"] == "package_updates")
        .unwrap_or_else(|| panic!("package_updates section missing: {sections:?}"));
    assert_eq!(pkg_section["title"], "Paket güncellemeleri");
    let table = &pkg_section["tables"][0];
    assert_eq!(table["title"], "Paket güncellemeleri");
    assert_eq!(
        table["rows"][0],
        json!(["Newtonsoft.Json", "12.0.3", "13.0.3", "major (kırılma riski)", "başarılı", "2 geçti, 0 kaldı, 0 atlandı (toplam 2)", "doğrulandı"])
    );
    assert!(preview["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .contains(&json!("package_updates")));
    // Deterministic + masked model; HTML and Markdown render from the same model.
    let out_dir = env.root.join("out");
    fs::create_dir_all(&out_dir).unwrap();
    let md = ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "markdown", "target_path": out_dir.join("r.md").to_string_lossy() }),
    ));
    let md_text = fs::read_to_string(&md["target_path"].as_str().unwrap()).unwrap();
    assert!(md_text.contains("## Paket güncellemeleri"));
    assert!(md_text.contains("güncelleme doğrulanmadı") == false);
    assert!(md_text.contains("doğrulandı"));

    // Revert: no approval needed; the files return to the pre-update bytes and
    // packages are re-synced through the runner.
    env.process.clear();
    let reverted = ok(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(reverted["state"], "reverted");
    assert!(reverted["reverted_at"].is_string());
    assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ);
    assert_eq!(env.process.call_keys(), vec!["dotnet restore"]);
    assert_eq!(env.snapshot(&snap_id).state, "restored");
    // A second revert is rejected with a typed error.
    let again = err(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(again.code, ErrorCode::UpdateInvalidState);
}

#[test]
fn major_ack_and_context_change_between_plan_and_approve() {
    let env = TestEnv::new("pkg-update-ctx", None);
    write_dotnet_ws(&env, false);
    setup(&env);
    let (inventory_id, item_id) = refresh_inventory(&env, "Newtonsoft.Json");

    let prepared = prepare(&env, &inventory_id, &item_id, "13.0.3");
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let update_id = prepared["payload"]["update_id"].as_str().unwrap().to_string();
    // The user edits the dependency file after planning: approve must refuse.
    let edited = CSPROJ.replace("<Nullable>enable</Nullable>", "<Nullable>disable</Nullable>");
    write_ws(&env, "App/App.csproj", &edited);
    let rejected = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve", "confirmations": { "major_ack": true } }),
    ));
    assert_eq!(rejected.code, ErrorCode::ApprovalContextChanged);
    assert_eq!(rejected.details.as_ref().unwrap()["reason"], "file_hash_changed");
    assert_eq!(rejected.details.as_ref().unwrap()["files"], json!(["App/App.csproj"]));
    // Approval invalidated, update cancelled, file untouched, no snapshot, no runner call.
    let approval = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_id })));
    assert_eq!(approval["status"], "invalidated");
    assert_eq!(approval["invalidated_reason"], "file_hash_changed");
    let update = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
    assert_eq!(update["state"], "cancelled");
    assert_eq!(read_ws(&env, "App/App.csproj"), edited);
    assert!(env.process.calls().is_empty());

    // Minor/patch update does not require major_ack.
    let plain = prepare(&env, &inventory_id, &item_id, "12.0.4");
    assert_eq!(plain["payload"]["has_major"], false);
    assert_eq!(plain["payload"]["items"][0]["update_type"], "patch");
    // Idempotency: same client_request_id returns the same pending approval.
    let cid = "pkg-update-req-1";
    let first = ok(env.engine.call(
        "packages.prepareUpdate",
        json!({
            "inventory_id": inventory_id,
            "items": [{ "inventory_item_id": item_id, "to_version": "12.0.4" }],
            "client_request_id": cid,
        }),
    ));
    let retry = ok(env.engine.call(
        "packages.prepareUpdate",
        json!({
            "inventory_id": inventory_id,
            "items": [{ "inventory_item_id": item_id, "to_version": "12.0.4" }],
            "client_request_id": cid,
        }),
    ));
    assert_eq!(first["approval_id"], retry["approval_id"]);
    assert_eq!(first["payload"]["update_id"], retry["payload"]["update_id"]);
}

#[test]
fn reject_and_cancel_never_touch_files() {
    let env = TestEnv::new("pkg-update-reject", None);
    write_dotnet_ws(&env, false);
    setup(&env);
    let (inventory_id, item_id) = refresh_inventory(&env, "Newtonsoft.Json");

    // Reject: approved=no, update cancelled, file untouched.
    let p1 = prepare(&env, &inventory_id, &item_id, "12.0.4");
    let a1 = p1["approval_id"].as_str().unwrap();
    let u1 = p1["payload"]["update_id"].as_str().unwrap();
    let rejected = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": a1, "decision": "reject" }),
    ));
    assert_eq!(rejected["approval"]["status"], "rejected");
    assert_eq!(rejected["update_id"], u1);
    let update = ok(env.engine.call("packages.update.get", json!({ "update_id": u1 })));
    assert_eq!(update["state"], "cancelled");
    assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ);

    // Cancel a pending approval (X): approval cancelled, update cancelled.
    let p2 = prepare(&env, &inventory_id, &item_id, "12.0.4");
    let a2 = p2["approval_id"].as_str().unwrap();
    let u2 = p2["payload"]["update_id"].as_str().unwrap();
    let cancelled = ok(env.engine.call("approvals.cancel", json!({ "approval_id": a2 })));
    assert_eq!(cancelled["approval"]["status"], "cancelled");
    let update2 = ok(env.engine.call("packages.update.get", json!({ "update_id": u2 })));
    assert_eq!(update2["state"], "cancelled");
    assert_eq!(read_ws(&env, "App/App.csproj"), CSPROJ);
    assert!(env.process.calls().is_empty(), "no runner command after reject/cancel");
    // A second decide on the cancelled approval is rejected as already decided.
    let resp = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": a2, "decision": "approve" }),
    ));
    assert_eq!(resp.code, ErrorCode::ApprovalAlreadyDecided);
}

fn run_dotnet_update(
    env: &TestEnv,
    with_tests: bool,
    test_replies: Vec<FakeDotnetReply>,
    build_failure: Option<&str>,
) -> Value {
    write_dotnet_ws(env, with_tests);
    setup(env);
    let (inventory_id, item_id) = refresh_inventory(env, "Newtonsoft.Json");
    if let Some(stderr) = build_failure {
        env.process
            .set_failure("dotnet", &["build", "--no-restore", "-c", "Debug"], stderr);
    }
    for reply in test_replies {
        env.dotnet.push(reply);
    }
    let prepared = prepare(env, &inventory_id, &item_id, "13.0.3");
    let approval_id = prepared["approval_id"].as_str().unwrap();
    let update_id = prepared["payload"]["update_id"].as_str().unwrap().to_string();
    approve(env, approval_id, true);
    wait_update(&env.engine, &update_id)
}

#[test]
fn unverified_variants_build_failure_test_failure_and_skipped_tests() {
    use duyarga_contract::vocab::{TestFramework, TestOutcome};

    // 1) Build failure -> "güncelleme doğrulanmadı" (never "verified"), tests are not run.
    let env = TestEnv::new("pkg-update-buildfail", None);
    let update = run_dotnet_update(
        &env,
        true,
        vec![],
        Some("src/App.cs(3,5): error CS0246: The type or namespace name 'Newtonsoft' could not be found"),
    );
    assert_eq!(update["state"], "unverified", "{update}");
    assert_eq!(update["build_ok"], false);
    assert_eq!(step_status(&update, "build"), "failed");
    assert_eq!(step_status(&update, "test"), "skipped");
    assert_eq!(update["test_summary"]["total"], 0);
    let error_message = update["error_message"].as_str().unwrap();
    assert!(error_message.contains("error CS0246"), "{error_message}");
    assert!(update["guidance"].as_str().unwrap().contains("Güncellemeyi geri al"));
    assert!(env.dotnet.requests().is_empty(), "tests are not run after a failed build");
    // The rollback snapshot was still recorded and files keep the updated version.
    assert!(read_ws(&env, "App/App.csproj").contains("Version=\"13.0.3\""));
    let report = ok(env.engine.call("reports.preview", json!({ "session_id": update["session_id"] })));
    let section = report["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "package_updates")
        .unwrap();
    assert_eq!(section["tables"][0]["rows"][0][6], "güncelleme doğrulanmadı");
    let md = serde_json::to_string(&report["content"]).unwrap();
    assert!(!md.contains("\"doğrulandı\""), "the report must never say verified for an unverified update");
    // Reported state of the update also shows the failure in the report item.
    assert_eq!(section["items"][0]["fields"][1]["value"], "güncelleme doğrulanmadı");

    // 2) Failing test -> unverified with failed count.
    let env2 = TestEnv::new("pkg-update-testfail", None);
    let update2 = run_dotnet_update(
        &env2,
        true,
        vec![FakeDotnetReply::Result(completed_dotnet(vec![
            test_result(TestFramework::Dotnet, "App.Tests.A", TestOutcome::Passed),
            test_result(TestFramework::Dotnet, "App.Tests.B", TestOutcome::Failed),
        ]))],
        None,
    );
    assert_eq!(update2["state"], "unverified");
    assert_eq!(update2["build_ok"], true);
    assert_eq!(
        update2["test_summary"],
        json!({ "passed": 1, "failed": 1, "skipped": 0, "total": 2 })
    );
    assert_eq!(step_status(&update2, "test"), "failed");
    assert!(update2["error_message"].as_str().unwrap().contains("1 test başarısız"));
    assert!(update2["guidance"].as_str().unwrap().contains("Güncellemeyi geri al"));

    // 3) Skipped tests are never "verified": skipped > 0 -> unverified with the note.
    let env3 = TestEnv::new("pkg-update-skip", None);
    let update3 = run_dotnet_update(
        &env3,
        true,
        vec![FakeDotnetReply::Result(completed_dotnet(vec![
            test_result(TestFramework::Dotnet, "App.Tests.A", TestOutcome::Passed),
            test_result(TestFramework::Dotnet, "App.Tests.C", TestOutcome::Skipped),
        ]))],
        None,
    );
    assert_eq!(update3["state"], "unverified", "{update3}");
    assert_eq!(
        update3["test_summary"],
        json!({ "passed": 1, "failed": 0, "skipped": 1, "total": 2 })
    );
    let skip_message = update3["error_message"].as_str().unwrap();
    assert!(skip_message.contains("atlandı") && skip_message.contains("geçti sayılmaz"), "{skip_message}");
    assert!(update3["guidance"].as_str().unwrap().contains("atlanan testler geçti sayılmaz"));
    let test_step = update3["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["step"] == "test")
        .unwrap();
    assert!(test_step["message"].as_str().unwrap().contains("Atlanan testler geçti sayılmaz"));
}

#[test]
fn project_without_tests_is_verified_build_only_with_note() {
    let env = TestEnv::new("pkg-update-buildonly", None);
    let update = run_dotnet_update(&env, false, vec![], None);
    assert_eq!(update["state"], "verified", "{update}");
    assert_eq!(update["build_ok"], true);
    assert_eq!(
        update["test_summary"],
        json!({ "passed": 0, "failed": 0, "skipped": 0, "total": 0 })
    );
    assert_eq!(step_status(&update, "test"), "skipped");
    let test_step = update["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["step"] == "test")
        .unwrap();
    let message = test_step["message"].as_str().unwrap();
    assert!(message.contains("yalnız derleme"), "{message}");
    assert!(message.contains("Doğrulandı (yalnız derleme - projede test bulunamadı)"), "{message}");
    assert!(env.dotnet.requests().is_empty(), "no test run is started without test projects");
}

#[test]
fn npm_update_pins_the_exact_version_and_runs_npm_commands() {
    let env = TestEnv::new("pkg-update-npm", None);
    write_npm_ws(&env);
    setup(&env);
    // The package.json project has no .NET files; probe is not needed for it.
    let refreshed = ok(env.engine.call("packages.inventory.refresh", json!({})));
    let inventory = &refreshed["inventory"];
    let inventory_id = inventory["id"].as_str().unwrap().to_string();
    let item_id = inventory["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "lodash")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Offline + advisory fixed version: proposal is 4.17.19 (patch).
    // The user chooses 4.17.21 (still a patch).
    let prepared = prepare(&env, &inventory_id, &item_id, "4.17.21");
    assert_eq!(prepared["payload"]["has_major"], false);
    assert_eq!(prepared["payload"]["items"][0]["update_type"], "patch");
    assert_eq!(
        prepared["payload"]["files"],
        json!([{ "path": "package.json", "change_type": "modify" }])
    );
    let approval_id = prepared["approval_id"].as_str().unwrap();
    let update_id = prepared["payload"]["update_id"].as_str().unwrap().to_string();
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["update_id"], update_id.as_str());
    let update = wait_update(&env.engine, &update_id);
    assert_eq!(update["state"], "verified", "{update}");
    assert_eq!(update["build_ok"], true);
    // package.json is pinned to the exact version (no range), rest byte-identical.
    let pkg = read_ws(&env, "package.json");
    assert!(pkg.contains("\"lodash\": \"4.17.21\""), "{pkg}");
    assert!(!pkg.contains("4.17.15"));
    assert!(pkg.contains("\"build\": \"ng build\""));
    // Steps: npm install --package-lock-only, npm ci, npm run build (script exists).
    assert_eq!(
        env.process.call_keys(),
        vec!["npm install --package-lock-only", "npm ci", "npm run build"]
    );
    // The snapshot includes package.json and package-lock.json.
    let snap_id = snapshot_id_of(&env, &update_id);
    let manifest: Vec<duyarga_wsops::ManifestEntry> =
        serde_json::from_str(&env.snapshot(&snap_id).manifest_json).unwrap();
    let paths: Vec<&str> = manifest.iter().map(|m| m.path.as_str()).collect();
    assert!(paths.contains(&"package.json"));
    assert!(paths.contains(&"package-lock.json"));
    // Revert restores package.json and re-syncs with `npm ci`.
    env.process.clear();
    let reverted = ok(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(reverted["state"], "reverted");
    assert!(read_ws(&env, "package.json").contains("\"lodash\": \"4.17.15\""));
    assert_eq!(env.process.call_keys(), vec!["npm ci"]);
}

#[test]
fn revert_is_refused_with_conflict_when_the_user_edited_the_file() {
    let env = TestEnv::new("pkg-update-conflict", None);
    let update = run_dotnet_update(&env, false, vec![], None);
    let update_id = update["id"].as_str().unwrap();
    assert_eq!(update["state"], "verified");
    // The user edits the csproj after the update.
    let user_edit = read_ws(&env, "App/App.csproj") + "<!-- user edit -->\n";
    write_ws(&env, "App/App.csproj", &user_edit);
    let conflict = err(env.engine.call("packages.update.revert", json!({ "update_id": update_id })));
    assert_eq!(conflict.code, ErrorCode::UpdateRevertConflict);
    assert_eq!(conflict.details.as_ref().unwrap()["files"], json!(["App/App.csproj"]));
    assert_eq!(read_ws(&env, "App/App.csproj"), user_edit, "user edit is never overwritten");
    let still = ok(env.engine.call("packages.update.get", json!({ "update_id": update_id })));
    assert_eq!(still["state"], "verified");
}

#[test]
fn a_running_update_left_by_a_crash_becomes_failed_on_reopen_without_retry() {
    let env = TestEnv::new("pkg-update-crash", None);
    let update = run_dotnet_update(&env, false, vec![], None);
    let update_id = update["id"].as_str().unwrap().to_string();
    assert_eq!(update["state"], "verified");
    // Simulate a crash mid-run: put the update and its plan back into `running`.
    {
        let db = env.db();
        let conn = db.conn();
        conn.execute(
            "UPDATE updates SET state = 'running', finished_at = NULL WHERE id = ?1",
            [&update_id],
        )
        .unwrap();
        conn.execute(
            "UPDATE update_plans SET state = 'running' WHERE id = (SELECT plan_id FROM updates WHERE id = ?1)",
            [&update_id],
        )
        .unwrap();
    }
    let reopened = env.reopen();
    let after = ok(reopened.call("packages.update.get", json!({ "update_id": update_id })));
    assert_eq!(after["state"], "failed", "{after}");
    assert!(after.get("error_message").is_some());
    assert!(after.get("guidance").is_none());
    // No auto-retry: the state stays failed and no new runner call happened.
    env.process.clear();
    std::thread::sleep(Duration::from_millis(50));
    let again = ok(reopened.call("packages.update.get", json!({ "update_id": update_id })));
    assert_eq!(again["state"], "failed");
    assert!(env.process.calls().is_empty());
}


#[test]
fn prepare_update_validates_inventory_items_and_versions() {
    let env = TestEnv::new("pkg-update-validate", None);
    write_dotnet_ws(&env, false);
    setup(&env);
    let (inventory_id, item_id) = refresh_inventory(&env, "Newtonsoft.Json");

    let invalid = |params: Value| err(env.engine.call("packages.prepareUpdate", params));

    // Unknown inventory.
    let e = invalid(json!({ "inventory_id": "nope", "items": [{ "inventory_item_id": item_id, "to_version": "13.0.3" }] }));
    assert_eq!(e.code, ErrorCode::InventoryNotFound);
    // Empty items.
    let e = invalid(json!({ "inventory_id": inventory_id, "items": [] }));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.as_ref().unwrap()["field"], "items");
    // Item not in inventory.
    let e = invalid(json!({ "inventory_id": inventory_id, "items": [{ "inventory_item_id": "other", "to_version": "13.0.3" }] }));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    // Duplicate item.
    let e = invalid(json!({ "inventory_id": inventory_id, "items": [
        { "inventory_item_id": item_id, "to_version": "13.0.3" },
        { "inventory_item_id": item_id, "to_version": "13.0.4" }
    ] }));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.as_ref().unwrap()["reason"], "duplicate_item");
    // Invalid versions: range, non-semver, not newer, same version.
    for bad in ["^13.0.3", "[13.0.3]", "13.x", "abc", "12.0.3", "12.0.2", ""] {
        let e = invalid(json!({ "inventory_id": inventory_id, "items": [{ "inventory_item_id": item_id, "to_version": bad }] }));
        assert_eq!(e.code, ErrorCode::InvalidParams, "to_version={bad:?}");
        assert_eq!(e.details.as_ref().unwrap()["field"], "to_version", "to_version={bad:?}");
    }
    // NuGet target is normalized (trailing .0 revision dropped) and computed type is patch.
    let prepared = prepare(&env, &inventory_id, &item_id, "12.0.3.1");
    assert_eq!(prepared["payload"]["items"][0]["to_version"], "12.0.3.1");
    assert_eq!(prepared["payload"]["items"][0]["update_type"], "patch");
    let prepared = prepare(&env, &inventory_id, &item_id, "12.0.4.0");
    assert_eq!(prepared["payload"]["items"][0]["to_version"], "12.0.4");
    // Unknown update id.
    let e = err(env.engine.call("packages.update.get", json!({ "update_id": "nope" })));
    assert_eq!(e.code, ErrorCode::UpdateNotFound);
    // No active workspace: prepareUpdate fails typed.
    let env2 = TestEnv::new("pkg-update-nows", None);
    grant_privacy(&env2.engine);
    let ws_err = err(env2.engine.call("packages.prepareUpdate", json!({
        "inventory_id": inventory_id,
        "items": [{ "inventory_item_id": item_id, "to_version": "13.0.3" }]
    })));
    assert_eq!(ws_err.code, ErrorCode::NoActiveWorkspace);
}
