//! Cross-layer contract check (#01 + #02): replays the request envelopes the
//! UI sends (`fixtures/qa-contract/fe-requests.json`, consumed on the FE side
//! by `packages/ui/src/qa.cross-layer.test.ts`) against the real core engine.
//!
//! Two guarantees:
//!  - every FE request shape is accepted (no UNKNOWN_METHOD / INVALID_PARAMS);
//!  - every field the FE adapter/screens read from the result is present in
//!    the BE response (`expectKeys`), so the generated wire contract and the
//!    UI's expectations stay aligned.

use duyarga_contract::EventSink;
use duyarga_contract::event::Event;
use duyarga_core::Engine;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

static COUNTER: AtomicU32 = AtomicU32::new(0);

const FIXTURE_JSON: &str = include_str!("../../../fixtures/qa-contract/fe-requests.json");

struct NoopSink;
impl EventSink for NoopSink {
    fn emit(&self, _event: &Event) {}
}

fn temp_data_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-qa-cross-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn sample_dotnet() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/sample-dotnet")
        .to_string_lossy()
        .to_string()
}

fn substitute(value: &Value, bindings: &[(String, String)]) -> Value {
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

#[test]
fn core_accepts_every_fe_request_shape_and_returns_the_expected_fields() {
    let fixture: Value = serde_json::from_str(FIXTURE_JSON).expect("fixture is valid JSON");
    let steps = fixture["steps"].as_array().expect("steps array");
    assert!(steps.len() >= 14, "fixture lists the #01/#02 request shapes");

    let dir = temp_data_dir("replay");
    let engine = Engine::open(&dir, Arc::new(NoopSink)).expect("engine opens offline");
    let workspace = sample_dotnet();

    let mut bindings: Vec<(String, String)> = vec![("<WORKSPACE>".into(), workspace.clone())];
    let mut seen_steps: Vec<String> = Vec::new();
    let mut ids: std::collections::BTreeMap<String, Value> = std::collections::BTreeMap::new();

    for (index, step) in steps.iter().enumerate() {
        let name = step["step"].as_str().expect("step name").to_string();
        let method = step["method"].as_str().expect("step method").to_string();
        let raw_params = step["params"].clone();
        let params = substitute(&raw_params, &bindings);

        // Build the envelope exactly like the FE IpcClient does.
        let envelope = json!({
            "id": format!("qa-cross-{index}"),
            "method": method,
            "params": params,
        });
        let raw = engine.handle_json(&envelope.to_string());
        let response: Value = serde_json::from_str(&raw).unwrap_or_else(|e| panic!("{name}: non-JSON response ({e}): {raw}"));

        assert_eq!(
            response["id"],
            format!("qa-cross-{index}"),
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

        // Bind ids returned by the core so later steps reference real records.
        match name.as_str() {
            "consents-grant" => {
                assert_eq!(result["granted"], true, "{name}: consent is granted");
                assert_eq!(result["subject_label"], "yerel kullanıcı");
            }
            "workspace-detect" => {
                assert_eq!(result["kind"], "dotnet", "sample-dotnet is detected as .NET");
                assert_eq!(result["modules"]["a"]["status"], "ready");
                assert!(result["unsupported"].is_array());
                assert!(result["notes"].is_array());
                assert!(result["saved_workspace_id"].is_null(), "detect is read-only");
            }
            "workspace-choose" => {
                let ws_id = result["workspace"]["id"].as_str().expect("workspace id").to_string();
                ids.insert("workspace".into(), json!(ws_id));
                assert_eq!(result["workspace"]["kind"], "dotnet");
                assert_eq!(result["detection"]["saved_workspace_id"], result["workspace"]["id"]);
            }
            "scan-list" => {
                assert_eq!(result["items"], json!([]), "no scan exists before the first scan.start");
                assert!(result["next_cursor"].is_null());
            }
            "scan-start" => {
                assert_eq!(result["status"], "completed", "passive scan completes offline");
                let scan_id = result["scan_id"].as_str().expect("scan id").to_string();
                let session_id = result["session_id"].as_str().expect("session id").to_string();
                bindings.push(("<SCAN_ID>".into(), scan_id.clone()));
                bindings.push(("<SESSION_ID>".into(), session_id.clone()));
                ids.insert("scan".into(), json!(scan_id));
                ids.insert("session".into(), json!(session_id));
            }
            "scan-summary" => {
                assert_eq!(result["status"], "completed");
                assert_eq!(result["findings_total"], 6, "sample-dotnet yields the 6 documented findings");
                assert_eq!(result["kb_snapshot_version"], "2026.12.21");
                assert_eq!(result["rule_pack_versions"]["dotnet_csharp"], "2026.12.1");
                assert_eq!(result["rule_pack_versions"]["angular_ts"], "2026.12.1");
                assert!(result["duration_ms"].is_u64());
                assert_eq!(result["files_total"], 6);
                assert_eq!(result["files_scanned"], 6);
                assert_eq!(result["by_class"]["code"], 2);
                assert_eq!(result["by_class"]["secret"], 3);
                assert_eq!(result["by_class"]["dependency"], 1);
            }
            "consents-list" => {
                let items = result["items"].as_array().expect("consent items");
                assert_eq!(items.len(), 1);
                assert_eq!(items[0]["kind"], "privacy_onboarding");
                assert_eq!(items[0]["text_id"], "privacy.v1");
                assert_eq!(items[0]["text_version"], "1.0");
                assert_eq!(
                    items[0]["text_sha256"],
                    "293905886006d747d9e23a067f4010ebb57bddcea368c5bea5074e97d74c0ee3",
                    "the FE privacy text digest is stored verbatim (already lowercase)"
                );
            }
            "findings-counts" => {
                assert_eq!(result["total"], 6);
                assert_eq!(result["by_status"]["open"], 6);
                assert_eq!(result["by_status"]["verified"], 0);
                assert_eq!(result["by_origin"]["dependency"], 1);
            }
            "findings-list" => {
                assert_eq!(result["total"], 6);
                assert!(result["next_cursor"].is_null(), "6 findings fit in one 200-item page");
                let items = result["items"].as_array().expect("finding items");
                assert_eq!(items.len(), 6);
                assert_eq!(items[0]["severity"], "critical", "default sort is severity_rank:desc");
                let finding_id = items[0]["finding_id"].as_str().expect("finding id").to_string();
                bindings.push(("<FINDING_ID>".into(), finding_id.clone()));
                ids.insert("finding".into(), json!(finding_id));
            }
            "finding-get" => {
                assert_eq!(result["finding_id"], ids["finding"]);
                assert_eq!(result["status"], "open");
                assert!(result["location"]["file"].is_string());
                assert!(result["fix_guidance"]["steps"].is_array());
                assert_eq!(result["decision_history"], json!([]));
            }
            "scan-cancel-after-completed" => {
                assert_eq!(result["cancelled"], false, "cancelling a completed scan is a no-op");
                assert_eq!(result["status"], "completed");
            }
            "runtime-stop-all" => {
                assert_eq!(result["cancelled_scan_ids"], json!([]), "nothing is running");
            }
            _ => {}
        }
        seen_steps.push(name);
    }

    assert!(seen_steps.iter().any(|s| s == "scan-start"));
    assert!(seen_steps.iter().any(|s| s == "findings-list"));
    assert!(seen_steps.iter().any(|s| s == "finding-get"));

    // Replaying the flow left exactly one completed scan and six open findings behind.
    let scans = engine.handle_json(&json!({ "id": "final-1", "method": "scan.list", "params": {} }).to_string());
    let scans: Value = serde_json::from_str(&scans).unwrap();
    assert_eq!(scans["result"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(scans["result"]["items"][0]["status"], "completed");
    assert_eq!(scans["result"]["items"][0]["findings_total"], 6);
}
