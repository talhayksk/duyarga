//! #18 package inventory, advisories and update proposals through the command
//! envelope (read-only, AI-free, offline-capable).

mod support;

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use support::*;

fn write_ws(env: &TestEnv, rel: &str, content: &str) {
    let path = env.workspace.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn snapshot_bytes(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap().flatten() {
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

fn write_dotnet_project(env: &TestEnv, with_lock: bool) {
    write_ws(
        env,
        "src/Api/Api.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Newtonsoft.Json" Version="12.0.3" />
    <PackageReference Include="Unknown.Pkg" Version="1.0.0" />
  </ItemGroup>
</Project>
"#,
    );
    write_ws(
        env,
        "global.json",
        r#"{ "sdk": { "version": "10.0.405", "rollForward": "latestFeature" } }"#,
    );
    if with_lock {
        write_ws(
            env,
            "src/Api/packages.lock.json",
            r#"{
  "version": 2,
  "dependencies": {
    "net10.0": {
      "Newtonsoft.Json": { "type": "Direct", "requested": "[12.0.3, )", "resolved": "12.0.3" },
      "Unknown.Pkg": { "type": "Direct", "requested": "[1.0.0, )", "resolved": "1.0.0" }
    }
  }
}
"#,
        );
    }
}

fn write_npm_project(env: &TestEnv) {
    write_ws(
        env,
        "package.json",
        r#"{
  "name": "siparis-web",
  "version": "1.0.0",
  "dependencies": {
    "lodash": "4.17.15"
  },
  "devDependencies": {
    "typescript": "~5.8.0"
  }
}
"#,
    );
    write_ws(
        env,
        "package-lock.json",
        r#"{
  "name": "siparis-web",
  "lockfileVersion": 3,
  "packages": {
    "": { "name": "siparis-web", "version": "1.0.0" },
    "node_modules/lodash": { "version": "4.17.15" },
    "node_modules/typescript": { "version": "5.8.3", "dev": true }
  }
}
"#,
    );
}

fn setup(env: &TestEnv) {
    grant_privacy(&env.engine);
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));
}

fn item_by_name<'a>(inventory: &'a Value, name: &str) -> &'a Value {
    inventory["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == name)
        .unwrap_or_else(|| panic!("item {name} not found in {}", inventory["items"]))
}

#[test]
fn refresh_lists_packages_with_advisories_proposals_and_never_writes_the_workspace() {
    let env = TestEnv::new("pkg-inv", None);
    write_dotnet_project(&env, true);
    write_npm_project(&env);
    env.dotnet_probe.set(
        &["10.0.405 [C:\\Program Files\\dotnet\\sdk]"],
        &["Microsoft.NETCore.App 10.0.0 [C:\\Program Files\\dotnet]"],
    );
    env.registry.set_latest("nuget", "Newtonsoft.Json", "13.0.3");
    env.registry.set_latest("nuget", "Unknown.Pkg", "1.2.0");
    // lodash lookup stays offline (fake default) -> KB fixed-version fallback.
    setup(&env);
    let before = snapshot_bytes(&env.workspace);

    let refreshed = ok(env.engine.call("packages.inventory.refresh", json!({})));
    let inventory = &refreshed["inventory"];
    let inventory_id = inventory["id"].as_str().unwrap();
    let session_id = inventory["session_id"].as_str().unwrap();
    assert_eq!(inventory["state"], "complete");
    assert_eq!(inventory["workspace_id"].is_string(), true);
    assert_eq!(inventory["sdk_guidance"]["status"], "ok");
    assert!(inventory["sdk_guidance"].get("guidance").is_none());
    assert_eq!(inventory["dotnet_tfm"][0]["project"], "src/Api/Api.csproj");
    assert_eq!(inventory["dotnet_tfm"][0]["tfms"], json!(["net10.0"]));
    assert_eq!(inventory["dotnet_sdk"]["global_json_pin"], "10.0.405");
    assert_eq!(
        inventory["dotnet_sdk"]["installed_sdks"][0],
        "10.0.405 [C:\\Program Files\\dotnet\\sdk]"
    );
    assert_eq!(
        inventory["lockfiles"],
        json!(["package-lock.json", "src/Api/packages.lock.json"])
    );
    assert_eq!(inventory["summary"]["total_items"], 4);
    assert_eq!(inventory["summary"]["vuln_items"], 2);
    assert_eq!(inventory["summary"]["outdated_items"], 3);

    // Newtonsoft.Json 12.0.3: registry latest 13.0.3, but the safe fixed version
    // (KB advisory fixed_versions 13.0.1) is preferred as the proposal.
    let newtonsoft = item_by_name(inventory, "Newtonsoft.Json");
    assert_eq!(newtonsoft["ecosystem"], "nuget");
    assert_eq!(newtonsoft["installed_version"], "12.0.3");
    assert_eq!(newtonsoft["latest_version"], "13.0.3");
    assert_eq!(newtonsoft["latest_source"], "registry");
    assert_eq!(newtonsoft["proposed_version"], "13.0.1");
    assert_eq!(newtonsoft["update_type"], "major");
    assert_eq!(newtonsoft["is_outdated"], true);
    assert_eq!(newtonsoft["advisory_count"], 1);
    assert_eq!(newtonsoft["source_file"], "src/Api/Api.csproj");
    assert_eq!(newtonsoft["dependency_kind"], "package_reference");
    assert_eq!(newtonsoft["knowledge"], "known");
    let advisory = &newtonsoft["advisories"][0];
    assert_eq!(advisory["osv_id"], "GHSA-5crp-9r3c-p9vr");
    assert_eq!(advisory["cve_ids"], json!(["CVE-2024-21907"]));
    assert_eq!(advisory["severity"], "high");
    assert_eq!(advisory["severity_source"], "cvss_v3");
    assert_eq!(advisory["cvss_score"], 7.5);
    assert_eq!(advisory["fixed_versions"], json!(["13.0.1"]));
    assert_eq!(advisory["kb_snapshot_version"], "2026.12.21");
    assert_eq!(advisory["knowledge"], "known");
    // The seed KB carries no KEV feed: KEV is unknown (null), never a fabricated false.
    assert_eq!(advisory["kev"], Value::Null, "kev unknown is serialized as null: {advisory}");
    assert!(advisory.get("epss_score").is_none(), "no EPSS entry for this CVE");

    // lodash 4.17.15: offline registry -> KB fixed version 4.17.19; EPSS known from seed.
    let lodash = item_by_name(inventory, "lodash");
    assert_eq!(lodash["ecosystem"], "npm");
    assert_eq!(lodash["installed_version"], "4.17.15");
    assert_eq!(lodash["latest_version"], "4.17.19");
    assert_eq!(lodash["latest_source"], "kb");
    assert_eq!(lodash["proposed_version"], "4.17.19");
    assert_eq!(lodash["update_type"], "patch");
    assert_eq!(lodash["is_outdated"], true);
    assert_eq!(lodash["is_dev"], false);
    let lodash_adv = &lodash["advisories"][0];
    assert_eq!(lodash_adv["osv_id"], "GHSA-p6mc-m468-83gw");
    assert_eq!(lodash_adv["cve_ids"], json!(["CVE-2020-8203"]));
    assert_eq!(lodash_adv["epss_score"], 0.05213);
    assert_eq!(lodash_adv["epss_percentile"], 0.92899);
    assert_eq!(lodash_adv["kev"], Value::Null);
    assert!(lodash_adv.get("kev_due_date").is_none());

    // A package the KB has never heard of: no advisory rows, honest "unknown".
    let unknown = item_by_name(inventory, "Unknown.Pkg");
    assert_eq!(unknown["advisory_count"], 0);
    assert_eq!(unknown["advisories"], json!([]));
    assert_eq!(unknown["knowledge"], "unknown");
    assert_eq!(unknown["latest_version"], "1.2.0");
    assert_eq!(unknown["latest_source"], "registry");
    assert_eq!(unknown["proposed_version"], "1.2.0");
    assert_eq!(unknown["update_type"], "minor");

    // typescript 5.8.3 via lock; no registry (offline) and no advisory -> no proposal.
    let ts = item_by_name(inventory, "typescript");
    assert_eq!(ts["installed_version"], "5.8.3");
    assert_eq!(ts["is_dev"], true);
    assert_eq!(ts["is_outdated"], false);
    assert_eq!(ts["latest_source"], "unknown");
    assert_eq!(ts["update_type"], "unknown");
    assert!(ts.get("proposed_version").is_none());

    // The registry client only ever saw package names (no other outbound data).
    let calls = env.registry.calls();
    assert!(calls.contains(&("nuget".to_string(), "Newtonsoft.Json".to_string())));
    assert!(calls.contains(&("npm".to_string(), "lodash".to_string())));

    // Read-only guarantee: not a single workspace byte changed.
    assert_eq!(before, snapshot_bytes(&env.workspace), "inventory refresh must be read-only");

    // Persistence: the inventory is attached to the session and retrievable.
    let got = ok(env.engine.call("packages.inventory.get", json!({ "inventory_id": inventory_id })));
    assert_eq!(got["inventory"], *inventory);
    let latest = ok(env.engine.call("packages.inventory.latest", json!({})));
    assert_eq!(latest["inventory"]["id"], inventory_id);
    let latest_session = ok(env.engine.call(
        "packages.inventory.latest",
        json!({ "session_id": session_id }),
    ));
    assert_eq!(latest_session["inventory"]["id"], inventory_id);

    // evt.packages.updated {inventory_id} was emitted.
    let events = env.sink.payloads("evt.packages.updated");
    assert!(events.iter().any(|e| e["inventory_id"] == inventory_id), "{events:?}");

    // A second refresh with an explicit session_id attaches to that session and
    // becomes the latest inventory for it.
    let second = ok(env.engine.call(
        "packages.inventory.refresh",
        json!({ "session_id": session_id }),
    ));
    assert_eq!(second["inventory"]["session_id"], session_id);
    assert_ne!(second["inventory"]["id"], inventory_id);
    let latest = ok(env.engine.call(
        "packages.inventory.latest",
        json!({ "session_id": session_id }),
    ));
    assert_eq!(latest["inventory"]["id"], second["inventory"]["id"]);

    // Unknown ids and sessions are typed errors.
    let err_missing = err(env.engine.call("packages.inventory.get", json!({ "inventory_id": "nope" })));
    assert_eq!(err_missing.code, duyarga_contract::ErrorCode::InventoryNotFound);
    let err_session = err(env.engine.call("packages.inventory.latest", json!({ "session_id": "nope" })));
    assert_eq!(err_session.code, duyarga_contract::ErrorCode::SessionNotFound);
    let err_param = err(env.engine.call("packages.inventory.refresh", json!({ "extra": true })));
    assert_eq!(err_param.code, duyarga_contract::ErrorCode::InvalidParams);
}

#[test]
fn missing_sdk_and_missing_lockfile_yield_partial_inventory_with_guidance() {
    let env = TestEnv::new("pkg-inv-partial", None);
    write_ws(
        &env,
        "Siparis.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net8.0</TargetFramework></PropertyGroup>
  <ItemGroup><PackageReference Include="Newtonsoft.Json" Version="12.0.3" /></ItemGroup>
</Project>
"#,
    );
    env.dotnet_probe.set(&[], &[]);
    setup(&env);

    let refreshed = ok(env.engine.call("packages.inventory.refresh", json!({})));
    let inventory = &refreshed["inventory"];
    assert_eq!(inventory["state"], "partial");
    assert_eq!(inventory["sdk_guidance"]["status"], "missing");
    let message = inventory["sdk_guidance"]["message"].as_str().unwrap();
    assert!(message.contains("net8.0"), "message names the required TFM: {message}");
    let guidance = inventory["sdk_guidance"]["guidance"].as_str().unwrap();
    assert!(guidance.contains("kurmaz"), "guidance states Duyarga never installs SDKs: {guidance}");
    assert!(inventory["dotnet_sdk"]["installed_sdks"].as_array().unwrap().is_empty());
    // No lock file: transitive packages are not listed, direct ones still are.
    let item = item_by_name(inventory, "Newtonsoft.Json");
    assert_eq!(item["installed_version"], "12.0.3");
    assert_eq!(inventory["items"].as_array().unwrap().len(), 1);
    assert_eq!(inventory["lockfiles"], json!([]));
    // No proposal offline (no KB fixed > 12.0.3 in seed? 13.0.1 is > 12.0.3, so KB fallback applies).
    assert_eq!(item["latest_source"], "kb");
    assert_eq!(item["proposed_version"], "13.0.1");

    // The Workspace row's SDK guidance is never applied to the machine: the fake
    // probe was only read (--list-sdks/--list-runtimes), never written.
    let events = env.sink.payloads("evt.packages.updated");
    assert_eq!(events.len(), 1);
}

#[test]
fn inventory_commands_respect_the_consent_gate_and_active_workspace() {
    let env = TestEnv::new("pkg-inv-gate", None);
    let blocked = err(env.engine.call("packages.inventory.refresh", json!({})));
    assert_eq!(blocked.code, duyarga_contract::ErrorCode::ConsentRequired);
    grant_privacy(&env.engine);
    let no_ws = err(env.engine.call("packages.inventory.refresh", json!({})));
    assert_eq!(no_ws.code, duyarga_contract::ErrorCode::NoActiveWorkspace);
    let latest = ok(env.engine.call("packages.inventory.latest", json!({})));
    assert_eq!(latest, json!({ "inventory": null }));
    // No workspace -> nothing to refresh; an empty workspace is not an error but
    // a `failed` inventory once one is chosen.
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));
    let empty = ok(env.engine.call("packages.inventory.refresh", json!({})));
    assert_eq!(empty["inventory"]["state"], "failed");
    assert_eq!(empty["inventory"]["items"], json!([]));
    assert_eq!(empty["inventory"]["summary"]["total_items"], 0);
}
