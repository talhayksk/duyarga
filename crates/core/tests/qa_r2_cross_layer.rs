//! Cross-layer contract check for ticket #05 (E-08 Bilgi tabanı): replays the
//! request envelopes the UI sends (`fixtures/qa-contract/fe-kb-requests.json`,
//! consumed on the FE side by `packages/ui/src/qa-r2.cross-layer.test.tsx`)
//! against the real core engine with a deterministic fixture fetcher.
//!
//! Every FE request shape must be accepted (no UNKNOWN_METHOD / INVALID_PARAMS)
//! and every field the FE adapters/screens read from the result must be
//! present in the BE response (`expectKeys`). The flow also proves the KB
//! update result the screen relies on: `kb.updateNow` activates the fixture
//! snapshot + rule packs and a later scan keeps its own versions.

use chrono::{DateTime, TimeZone, Utc};
use duyarga_contract::event::Event;
use duyarga_contract::EventSink;
use duyarga_core::{Engine, EngineConfig};
use duyarga_knowledge::devtools::standard_feeds;
use duyarga_knowledge::feeds::RULE_PACK_CHANNEL_BASE_URL;
use duyarga_knowledge::devtools::MemoryFetcher;
use duyarga_knowledge::signing::TrustedRuleKey;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

static COUNTER: AtomicU32 = AtomicU32::new(0);
const FIXTURE_JSON: &str = include_str!("../../../fixtures/qa-contract/fe-kb-requests.json");
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct NoopSink;
impl EventSink for NoopSink {
    fn emit(&self, _event: &Event) {}
}

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-qa-r2-cross-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 22, 9, 0, 0).unwrap()
}

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
        .to_string_lossy()
        .to_string()
}

#[test]
fn core_accepts_every_e08_fe_request_shape_and_returns_the_expected_fields() {
    let fixture_json: Value = serde_json::from_str(FIXTURE_JSON).expect("fixture is valid JSON");
    let steps = fixture_json["steps"].as_array().expect("steps array");
    assert!(steps.len() >= 9, "fixture lists the #05 E-08 request shapes");

    let dir = temp_dir("replay");
    let fetcher = Arc::new(MemoryFetcher::new());
    let feeds = standard_feeds("2026.12.3", RULE_PACK_CHANNEL_BASE_URL, 11);
    feeds.install(&fetcher);
    let trusted: Vec<TrustedRuleKey> = vec![feeds.trusted_key.clone()];
    let engine = Engine::open_with_config(
        &dir,
        Arc::new(NoopSink),
        EngineConfig {
            fetcher: fetcher.clone(),
            rule_keys: trusted.clone(),
            channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
            started_at: t0(),
        },
    )
    .expect("engine opens offline");
    assert_eq!(fetcher.call_count(), 0, "opening the engine performs no network access");

    // Setup the UI does through earlier onboarding screens (not part of the
    // E-08 recording): privacy consent + active workspace.
    let response = engine.handle_json(
        &json!({
            "id": "qa-setup-consent",
            "method": "consents.grant",
            "params": {
                "kind": "privacy_onboarding",
                "text_id": "privacy.v1",
                "text_version": "1.0",
                "text_sha256": SHA,
                "subject_label": "yerel kullanıcı"
            }
        })
        .to_string(),
    );
    let response: Value = serde_json::from_str(&response).unwrap();
    assert!(response.get("error").is_none(), "consent setup failed: {response}");
    let response = engine.handle_json(
        &json!({
            "id": "qa-setup-workspace",
            "method": "workspace.choose",
            "params": { "path": fixture("sample-dotnet") }
        })
        .to_string(),
    );
    let response: Value = serde_json::from_str(&response).unwrap();
    assert!(response.get("error").is_none(), "workspace setup failed: {response}");

    let today = Utc::now().format("%Y.%m.%d").to_string();
    let mut seen_steps: Vec<String> = Vec::new();
    let mut kb_updated_status: Option<Value> = None;

    for (index, step) in steps.iter().enumerate() {
        let name = step["step"].as_str().expect("step name").to_string();
        let method = step["method"].as_str().expect("step method").to_string();
        let params = step["params"].clone();

        // Same envelope the FE IpcClient sends (`{id, method, params}`).
        let envelope = json!({
            "id": format!("qa-kb-cross-{index}"),
            "method": method,
            "params": params,
        });
        let raw = engine.handle_json(&envelope.to_string());
        let response: Value = serde_json::from_str(&raw)
            .unwrap_or_else(|e| panic!("{name}: non-JSON response ({e}): {raw}"));

        assert_eq!(
            response["id"],
            format!("qa-kb-cross-{index}"),
            "{name}: correlation id must be echoed; response: {response}"
        );
        assert!(
            response.get("error").is_none(),
            "{name} ({method}) must be accepted by the core, got: {response}"
        );
        let result = &response["result"];

        let expect_keys = step["expectKeys"].as_array().expect("expectKeys array");
        for key in expect_keys {
            let key = key.as_str().expect("expect key string");
            assert!(
                result.get(key).is_some(),
                "{name}: FE reads `{key}` from the `{method}` result, but the core omitted it; result keys: {:?}",
                result.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>())
            );
        }

        match name.as_str() {
            "bootstrap" => {
                assert_eq!(result["consent_required"], false);
                assert_eq!(result["active_workspace"]["name"], "sample-dotnet");
                assert_eq!(result["privacy_consent"]["granted"], true);
            }
            "settings-get" => {
                assert_eq!(result["values"]["auto_update_kb"], true, "auto-update defaults on");
                assert_eq!(result["values"]["telemetry_enabled"], false);
            }
            "scan-list" => {
                assert_eq!(result["items"], json!([]), "no scan exists yet");
                assert!(result["next_cursor"].is_null());
            }
            "kb-status" => {
                assert_eq!(result["active_version"], "2026.12.21");
                assert_eq!(result["origin"], "bundled_seed");
                assert_eq!(result["signature_status"], "bundled_seed");
                assert_eq!(result["counts"], json!({ "advisories": 2, "kev": 0, "epss": 1 }));
                assert_eq!(result["state"], "up_to_date");
                assert_eq!(result["update_available"], false);
                assert_eq!(result["ecosystems"], json!(["NuGet", "npm"]));
                let packs = result["rule_packs"].as_array().unwrap();
                assert_eq!(packs.len(), 2);
                for pack in packs {
                    for key in [
                        "pack_id",
                        "version",
                        "language",
                        "rule_count",
                        "sha256",
                        "signature_status",
                        "signer_key_id",
                        "state",
                        "installed_at",
                        "activated_at",
                    ] {
                        assert!(pack.get(key).is_some(), "rule pack missing `{key}`: {pack}");
                    }
                    assert_eq!(pack["version"], "2026.12.2");
                    assert_eq!(pack["signature_status"], "bundled_seed");
                    assert!(pack["signer_key_id"].is_null());
                }
            }
            "kb-history" => {
                let items = result["items"].as_array().unwrap();
                assert!(items.is_empty(), "no update history on a fresh install");
            }
            "settings-set-auto-off" => {
                assert_eq!(result["key"], "auto_update_kb");
                assert_eq!(result["value"], false);
                assert!(result["updated_at"].is_string());
            }
            "settings-set-auto-on" => {
                assert_eq!(result["key"], "auto_update_kb");
                assert_eq!(result["value"], true);
                assert!(result["updated_at"].is_string());
            }
            "kb-check-now" => {
                assert_eq!(result["active_version"], "2026.12.21");
                assert_eq!(result["available_version"], today);
                assert_eq!(result["kb_update_available"], true);
                assert_eq!(result["rules_update_available"], true);
                assert_eq!(result["newer_rule_packs"], json!(["dotnet_csharp", "angular_ts"]));
                assert!(result["checked_at"].is_string());
                // A check never installs anything.
                let status = engine.handle_json(
                    &json!({ "id": "qa-check-status", "method": "kb.status", "params": {} }).to_string(),
                );
                let status: Value = serde_json::from_str(&status).unwrap();
                assert_eq!(status["result"]["active_version"], "2026.12.21");
                assert_eq!(status["result"]["state"], "update_available");
            }
            "kb-update-now" => {
                assert_eq!(result["updated"], true);
                assert_eq!(result["kb_updated"], true);
                assert_eq!(result["rules_updated"], json!(["dotnet_csharp", "angular_ts"]));
                assert_eq!(result["previous_version"], "2026.12.21");
                let status = &result["status"];
                assert_eq!(status["active_version"], today);
                assert_eq!(status["origin"], "downloaded");
                assert_eq!(status["state"], "up_to_date");
                assert_eq!(status["last_error_code"], Value::Null);
                assert_eq!(status["counts"], json!({ "advisories": 3, "kev": 1, "epss": 2 }));
                let packs = status["rule_packs"].as_array().unwrap();
                assert!(packs.iter().all(|p| p["version"] == "2026.12.3"));
                assert!(packs.iter().all(|p| p["signature_status"] == "verified"));
                assert!(packs.iter().all(|p| p["signer_key_id"] == "duyarga-rules-test-11"));
                kb_updated_status = Some(status.clone());
            }
            _ => {}
        }
        seen_steps.push(name);
    }

    for needed in [
        "bootstrap",
        "settings-get",
        "kb-status",
        "kb-history",
        "kb-check-now",
        "kb-update-now",
    ] {
        assert!(seen_steps.iter().any(|s| s == needed), "fixture step `{needed}` ran");
    }
    assert!(kb_updated_status.is_some());

    // The toggle ended enabled and persisted.
    let raw = engine.handle_json(&json!({ "id": "qa-final-settings", "method": "settings.get", "params": {} }).to_string());
    let settings: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(settings["result"]["values"]["auto_update_kb"], true);

    // History now has the check + successful update rows.
    let raw = engine.handle_json(&json!({ "id": "qa-final-history", "method": "kb.history", "params": { "limit": 10 } }).to_string());
    let history: Value = serde_json::from_str(&raw).unwrap();
    let items = history["result"]["items"].as_array().unwrap();
    assert!(items.len() >= 3, "check + kb + rule_pack rows: {history}");
    assert!(items.iter().any(|i| i["kind"] == "version_metadata" && i["status"] == "succeeded"));
    assert!(items.iter().any(|i| i["kind"] == "kb" && i["status"] == "succeeded" && i["to_version"] == today));
    assert!(items.iter().any(|i| i["kind"] == "rule_pack" && i["status"] == "succeeded"));

    // A scan after the update uses the downloaded KB + packs and fetches nothing.
    let calls_before_scan = fetcher.call_count();
    let start = engine.handle_json(&json!({ "id": "qa-scan", "method": "scan.start", "params": { "kind": "passive" } }).to_string());
    let start: Value = serde_json::from_str(&start).unwrap();
    assert!(start.get("error").is_none(), "scan failed: {start}");
    assert_eq!(start["result"]["status"], "completed");
    assert_eq!(fetcher.call_count(), calls_before_scan, "scanning fetches nothing");
    let summary = engine.handle_json(
        &json!({ "id": "qa-summary", "method": "scan.summary", "params": { "scan_id": start["result"]["scan_id"] } }).to_string(),
    );
    let summary: Value = serde_json::from_str(&summary).unwrap();
    assert_eq!(summary["result"]["kb_snapshot_version"], today);
    assert_eq!(
        summary["result"]["rule_pack_versions"],
        json!({ "angular_ts": "2026.12.3", "dotnet_csharp": "2026.12.3" })
    );
    // The dependency finding carries downloaded KB data (KEV + EPSS known).
    let session_id = start["result"]["session_id"].as_str().unwrap();
    let raw = engine.handle_json(
        &json!({ "id": "qa-findings", "method": "findings.list", "params": { "session_id": session_id, "filter": { "origin": ["dependency"] }, "limit": 50 } }).to_string(),
    );
    let findings: Value = serde_json::from_str(&raw).unwrap();
    let dep = &findings["result"]["items"][0];
    assert_eq!(dep["dependency"]["name"], "Newtonsoft.Json");
    assert_eq!(dep["dependency"]["kev"], false);
    assert!(dep["dependency"]["epss"].as_f64().unwrap() > 0.0);

    drop(engine);
    let _ = fs::remove_dir_all(&dir);
}
