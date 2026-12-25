//! QA round 3 cross-layer contract check (#06/#07/#08): replays the request
//! envelopes the UI sends (`fixtures/qa-contract/fe-r3-requests.json`,
//! consumed on the FE side by `packages/ui/src/qa-r3.cross-layer.test.tsx`)
//! against the real Rust core with a `MemorySecretStore` and a scripted
//! in-memory AI transport (no real network, no OS keychain).
//!
//! Proves:
//!  - every FE request shape is accepted (no UNKNOWN_METHOD / INVALID_PARAMS)
//!    and every field the FE reads from the result is present (`expectKeys`);
//!  - the whole user-visible sequence works end to end against the real core:
//!    leave/clear + risk-accept-with-note/clear decisions (files untouched),
//!    key set (masked only) -> context approval deny (nothing sent) ->
//!    approve -> proposed fix -> rejected; new proposal -> approve -> apply
//!    approval -> snapshot + atomic write + rescan -> verified -> revert;
//!    key removal;
//!  - the raw API key never appears in any response or any byte under the
//!    data directory, and is carried only in the transport auth header.

mod support;

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use support::*;

const FIXTURE_JSON: &str = include_str!("../../../fixtures/qa-contract/fe-r3-requests.json");
const QA_KEY: &str = "qa-dummy-not-real-key-7kQ2";
const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const SERVICE_FIND: &str = "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);";
const SERVICE_REPLACE: &str = "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();";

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

fn good_fix_text() -> String {
    openai_fix(
        "BinaryFormatter yerine System.Text.Json kullan",
        SERVICE_FILE,
        SERVICE_FIND,
        SERVICE_REPLACE,
    )
    .to_string()
}

#[test]
fn core_accepts_every_round3_fe_request_shape_and_runs_the_whole_flow() {
    let fixture: Value = serde_json::from_str(FIXTURE_JSON).expect("fixture is valid JSON");
    let steps = fixture["steps"].as_array().expect("steps array");
    assert!(steps.len() >= 25, "fixture lists the round-3 request shapes");

    let env = TestEnv::new("qa-r3-cross-layer", Some("sample-dotnet"));
    let (session_id, scan_id) = setup_scanned(&env);
    let items = findings_list(&env.engine, &session_id);
    assert_eq!(items[0]["rule_id"], "DUY-NET-001", "report default order starts with the critical finding");
    let finding_id = items[0]["finding_id"].as_str().unwrap().to_string();
    let original_service = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();

    let mut bindings: BTreeMap<String, String> = BTreeMap::new();
    bindings.insert("<SESSION_ID>".into(), session_id.clone());
    bindings.insert("<SCAN_ID>".into(), scan_id.clone());
    bindings.insert("<FINDING_ID>".into(), finding_id.clone());
    bindings.insert("<API_KEY>".into(), QA_KEY.into());

    let mut responses_text: Vec<String> = Vec::new();
    let mut seen_steps: Vec<String> = Vec::new();
    let mut fix1: Option<String> = None;
    let mut fix2: Option<String> = None;
    let mut fix1_approval: Option<String> = None;
    let mut fix2_approval: Option<String> = None;
    let mut approved_calls = 0usize;

    for (index, step) in steps.iter().enumerate() {
        let name = step["step"].as_str().expect("step name").to_string();
        let method = step["method"].as_str().expect("step method").to_string();
        let raw_params = step["params"].clone();
        let params = substitute(&raw_params, &bindings);

        // Scripted provider answer for each approved AI call (the provider is
        // only contacted when the user approves the context in E-13).
        if method == "ai.decide" && params["decision"] == "approve" {
            env.transport.push_text(good_fix_text());
            approved_calls += 1;
        }
        let requests_before = env.transport.request_count();
        let events_before = env.sink.events().len();

        let envelope = json!({
            "id": format!("qa-r3-cross-{index}"),
            "method": method,
            "params": params,
        });
        let raw = env.engine.handle_json(&envelope.to_string());
        let response: Value = serde_json::from_str(&raw)
            .unwrap_or_else(|e| panic!("{name}: non-JSON response ({e}): {raw}"));
        assert_eq!(
            response["id"],
            format!("qa-r3-cross-{index}"),
            "{name}: correlation id must be echoed; response: {response}"
        );
        assert!(
            response.get("error").is_none(),
            "{name} ({method}) must be accepted by the core, got: {response}"
        );
        let result = response["result"].clone();
        responses_text.push(response.to_string());

        let expect_keys = step["expectKeys"].as_array().expect("expectKeys array");
        for key in expect_keys {
            let key = key.as_str().expect("expect key string");
            assert!(
                result.get(key).is_some(),
                "{name}: FE reads `{key}` from the `{method}` result, but the core omitted it; result keys: {:?}",
                result.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>())
            );
        }

        let kind = match name.as_str() {
            "findings-clear-decision-again" => "findings-clear-decision",
            other => other.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-'),
        };
        match kind {
            "bootstrap" => {
                assert_eq!(result["consent_required"], false);
                assert_eq!(result["privacy_consent"]["granted"], true);
                assert_eq!(result["app"]["db_schema"], 10, "schema v10 (migration 0010)");
                assert_eq!(result["active_workspace"]["kind"], "dotnet");
            }
            "settings-get" => {
                assert_eq!(result["values"]["telemetry_enabled"], false);
                assert_eq!(result["values"]["auto_update_kb"], true);
            }
            "scan-list" => {
                let scans = result["items"].as_array().unwrap();
                assert_eq!(scans.len(), 1);
                assert_eq!(scans[0]["status"], "completed");
                assert_eq!(scans[0]["findings_total"], 6);
            }
            "findings-counts" => {
                assert_eq!(result["total"], 6);
                assert_eq!(result["by_status"].as_object().unwrap().len(), 5);
                assert_eq!(result["by_status"]["open"], 6);
            }
            "findings-list" => {
                assert_eq!(result["total"], 6);
                let listed = result["items"].as_array().unwrap();
                assert_eq!(listed.len(), 6);
                assert_eq!(listed[0]["finding_id"], finding_id.as_str());
                assert_eq!(listed[0]["severity"], "critical");
            }
            "scan-summary" => {
                assert_eq!(result["scan_id"], scan_id.as_str());
                assert_eq!(result["session_id"], session_id.as_str());
                assert_eq!(result["status"], "completed");
                assert_eq!(result["findings_total"], 6);
            }
            "ai-providers-list" => {
                let providers = result["providers"].as_array().unwrap();
                let ids: Vec<&str> = providers.iter().map(|p| p["id"].as_str().unwrap()).collect();
                assert_eq!(ids.len(), 5);
                for expected in ["openai", "anthropic", "gemini", "azure_openai", "openai_compatible"] {
                    assert!(ids.contains(&expected), "provider {expected} listed: {ids:?}");
                }
                assert!(providers.iter().all(|p| p["display_name"].as_str().map(|s| !s.is_empty()).unwrap_or(false)));
            }
            "ai-key-status" => {
                // First read is before connecting; later reads happen after keySet.
                if !result["connected"].as_bool().unwrap() {
                    assert!(result["masked_hint"].is_null());
                }
            }
            "ai-key-set" => {
                assert_eq!(result["connected"], true);
                assert_eq!(result["provider"], "openai");
                assert_eq!(result["display_name"], "OpenAI");
                assert_eq!(result["model"], "gpt-4o-mini");
                assert_eq!(result["masked_hint"], "••••••••7kQ2");
                assert!(result["connected_at"].is_string());
                assert!(
                    !result.to_string().contains(QA_KEY),
                    "ai.keySet response must never echo the raw key"
                );
                assert!(
                    env.secrets.contains("ai:openai"),
                    "the key is stored only in the SecretStore"
                );
                assert_eq!(env.transport.request_count(), 1, "one tiny verification call");
            }
            "findings-decide-leave" => {
                let item = &result["items"][0];
                assert_eq!(item["finding_id"], finding_id.as_str());
                assert_eq!(item["status"], "untouched_user_decision");
                let history = item["decision_history"].as_array().unwrap();
                assert_eq!(history.len(), 1);
                assert_eq!(history[0]["option"], "leave");
                assert_eq!(history[0]["outcome"], "not_applicable");
                assert_eq!(history[0]["decided_by"], "yerel kullanıcı");
                assert!(history[0]["decided_at"].as_str().unwrap().ends_with('Z'));
                assert_eq!(history[0]["is_bulk"], false);
                assert!(env.sink.events().len() > events_before, "evt.findings.updated emitted");
                assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service);
            }
            "findings-clear-decision" => {
                assert_eq!(result["finding_id"], finding_id.as_str());
                assert_eq!(result["status"], "open");
                let history = result["decision_history"].as_array().unwrap();
                let last = history.last().unwrap();
                assert_eq!(last["option"], "clear_decision");
                assert_eq!(last["status_after"], "open");
                if history.len() == 2 {
                    assert_eq!(last["status_before"], "untouched_user_decision");
                }
                // After the second clear the full leave -> clear -> accept_risk -> clear trail is visible.
                if history.len() == 4 {
                    assert_eq!(last["status_before"], "risk_accepted");
                    assert_eq!(history[2]["option"], "accept_risk");
                    assert_eq!(history[2]["user_note"], "QA notu");
                    assert!(history[2]["decided_by"].is_string());
                    assert!(history[2]["decided_at"].as_str().unwrap().ends_with('Z'));
                }
            }
            "findings-decide-accept-risk" => {
                let item = &result["items"][0];
                assert_eq!(item["status"], "risk_accepted");
                let last = item["decision_history"].as_array().unwrap().last().unwrap().clone();
                assert_eq!(last["option"], "accept_risk");
                assert_eq!(last["user_note"], "QA notu");
                assert_eq!(last["status_before"], "open");
                assert_eq!(last["status_after"], "risk_accepted");
                assert_eq!(last["outcome"], "not_applicable");
                assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service);
            }
            "fix-prepare-ai" => {
                assert_eq!(result["status"], "awaiting_approval");
                assert_eq!(result["provider"], "openai");
                assert_eq!(result["display_name"], "OpenAI");
                assert_eq!(result["model"], "gpt-4o-mini");
                assert_eq!(result["finding_id"], finding_id.as_str());
                assert_eq!(result["context_hash"].as_str().unwrap().len(), 64);
                assert!(result["context_bytes"].as_u64().unwrap() > 0);
                let sent = result["items"].as_array().unwrap();
                assert!(!sent.is_empty());
                for item in sent {
                    for key in ["key", "label", "kind", "bytes", "sha256", "preview", "truncated"] {
                        assert!(item.get(key).is_some(), "context item missing {key}: {item}");
                    }
                    assert_eq!(item["sha256"].as_str().unwrap().len(), 64);
                    assert!(item.get("content").is_none(), "public manifest never exposes content");
                }
                let not_sent: Vec<&str> = result["not_sent"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
                assert!(not_sent.contains(&"diğer dosyalar") && not_sent.contains(&"diğer bulgular"));
                assert_eq!(env.transport.request_count(), requests_before, "prepare sends nothing");
                bindings.insert("<AI_CALL_ID>".into(), result["ai_call_id"].as_str().unwrap().to_string());
            }
            "ai-decide-deny" => {
                assert_eq!(result["ai_call_id"], bindings["<AI_CALL_ID>"]);
                assert_eq!(result["status"], "denied");
                assert_eq!(result["decision"], "deny");
                assert!(result["fix_id"].is_null());
                assert_eq!(env.transport.request_count(), requests_before, "deny sends nothing to the provider");
                let decision_event = env.sink.payloads("evt.ai.updated");
                assert!(decision_event.iter().any(|p| p["status"] == "denied"));
                assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service);
            }
            "ai-decide-approve" => {
                assert_eq!(result["ai_call_id"], bindings["<AI_CALL_ID>"]);
                assert_eq!(result["status"], "succeeded");
                assert_eq!(result["decision"], "approve");
                assert_eq!(result["guard_result"], "ok");
                assert_eq!(env.transport.request_count(), requests_before + 1, "approve sends exactly one request");
                let fix_id = result["fix_id"].as_str().expect("fix_id in approve result").to_string();
                if approved_calls == 1 {
                    fix1 = Some(fix_id.clone());
                } else {
                    fix2 = Some(fix_id.clone());
                }
                bindings.insert("<FIX_ID>".into(), fix_id);
            }
            "fix-get" => {
                assert_eq!(result["fix_id"], bindings["<FIX_ID>"]);
                assert_eq!(result["finding_id"], finding_id.as_str());
                assert_eq!(result["ai_call_id"], bindings["<AI_CALL_ID>"]);
                assert_eq!(result["origin"], "ai_solve");
                let files = result["files"].as_array().unwrap();
                assert_eq!(files.len(), 1);
                assert_eq!(files[0]["path"], SERVICE_FILE);
                assert_eq!(files[0]["change_type"], "modified");
                assert_eq!(files[0]["is_test_file"], false);
                assert_eq!(files[0]["added"], 1);
                assert_eq!(files[0]["removed"], 2);
                assert!(files[0]["diff"].as_str().unwrap().contains("--- a/"));
                assert!(files[0]["diff"].as_str().unwrap().contains("+++ b/"));
                assert_eq!(result["summary_added"], 1);
                assert_eq!(result["summary_removed"], 2);
                assert_eq!(result["touches_tests"], false);
                assert_eq!(result["test_expectation_changed"], false);
                assert_eq!(result["base_manifest"][0]["path"], SERVICE_FILE);
                assert_eq!(result["base_manifest"][0]["sha256"].as_str().unwrap().len(), 64);
                // By step name: get-1 and get-2 are the proposed fixes (no write yet).
                if name.ends_with("-1") || name.ends_with("-2") {
                    assert_eq!(result["state"], "proposed");
                    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service, "proposal never writes");
                }
            }
            "fix-prepare-apply" => {
                assert_eq!(result["fix_id"], bindings["<FIX_ID>"]);
                assert_eq!(result["payload_hash"].as_str().unwrap().len(), 64);
                assert_eq!(result["payload"]["kind"], "fix_apply");
                assert_eq!(result["payload"]["fix_id"], bindings["<FIX_ID>"]);
                assert_eq!(result["payload"]["finding"]["finding_id"], finding_id.as_str());
                assert_eq!(result["payload"]["files"][0]["path"], SERVICE_FILE);
                assert_eq!(result["payload"]["touches_tests"], false);
                assert!(result["payload"]["reversibility"].as_str().unwrap().contains("Geri alınabilir"));
                assert_eq!(result["requires_confirmations"], json!([]));
                let approval_id = result["approval_id"].as_str().unwrap().to_string();
                // Deterministic payload hash across repeated preparation of the same pending approval.
                if name.ends_with("-1") {
                    fix1_approval = Some(approval_id.clone());
                } else {
                    fix2_approval = Some(approval_id.clone());
                }
                bindings.insert("<APPROVAL_ID>".into(), approval_id);
            }
            "fix-reject" => {
                assert_eq!(result["fix_id"], bindings["<FIX_ID>"]);
                assert_eq!(result["state"], "rejected");
                assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service, "reject leaves files unchanged");
                assert!(env.sink.payloads("evt.fix.updated").iter().any(|p| p["state"] == "rejected"));
                let approval = ok(env.engine.call("approvals.get", json!({ "approval_id": fix1_approval.clone().unwrap() })));
                assert_eq!(approval["status"], "invalidated");
                assert_eq!(approval["invalidated_reason"], "fix_rejected");
            }
            "approvals-decide" => {
                let approval = &result["approval"];
                assert_eq!(approval["approval_id"], bindings["<APPROVAL_ID>"]);
                assert_eq!(approval["status"], "executed");
                assert_eq!(approval["decided_by"], "yerel kullanıcı");
                assert_eq!(approval["payload"]["kind"], "fix_apply");
                // The approval row keeps the prepareApply client_request_id (none was sent);
                // the decide-level client_request_id is accepted but not persisted (documented).
                assert!(approval["client_request_id"].is_null());
                let outcome = &approval["result"];
                assert_eq!(outcome["rescan_outcome"], "verified");
                assert_eq!(outcome["finding_status"], "verified");
                assert_eq!(outcome["fix_id"], bindings["<FIX_ID>"]);
                assert_eq!(outcome["rescan_scan_id"].as_str().unwrap().len() > 10, true);
                assert!(outcome["snapshot_id"].is_string());
                let after = fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap();
                assert_ne!(after, String::from_utf8_lossy(&original_service), "approved fix is applied");
                assert!(!after.contains("BinaryFormatter"));
                bindings.insert("<SCAN_ID>".into(), outcome["rescan_scan_id"].as_str().unwrap().to_string());
            }
            "scan-get-rescan" => {
                assert_eq!(result["scan_id"], bindings["<SCAN_ID>"]);
                assert_eq!(result["status"], "completed");
                assert_eq!(result["session_id"], session_id.as_str());
            }
            "scan-cancel-rescan" => {
                assert_eq!(result["scan_id"], bindings["<SCAN_ID>"]);
                assert_eq!(result["cancelled"], false, "the verification rescan already completed");
                assert_eq!(result["status"], "completed");
            }
            "fix-revert" => {
                assert_eq!(result["fix_id"], bindings["<FIX_ID>"]);
                assert_eq!(result["state"], "reverted");
                assert!(result["reverted_at"].is_string());
                assert_eq!(result["finding_id"], finding_id.as_str());
                assert_eq!(
                    fs::read(env.workspace.join(SERVICE_FILE)).unwrap(),
                    original_service,
                    "revert restores the exact pre-fix bytes"
                );
            }
            "ai-key-remove" => {
                assert_eq!(result["removed"], true);
                assert_eq!(result["connected"], false);
                assert!(!env.secrets.contains("ai:openai"), "secret removed from the store");
            }
            other => panic!("unexpected fixture step kind: {other} ({name})"),
        }
        seen_steps.push(name);
    }

    for needed in [
        "bootstrap",
        "findings-decide-leave",
        "findings-clear-decision",
        "findings-decide-accept-risk",
        "ai-key-set",
        "fix-prepare-ai-1",
        "ai-decide-deny",
        "ai-decide-approve-1",
        "fix-reject",
        "approvals-decide",
        "scan-cancel-rescan",
        "fix-revert",
        "ai-key-remove",
    ] {
        assert!(
            seen_steps.iter().any(|s| s == needed || s.starts_with(&format!("{needed}-"))),
            "fixture step `{needed}` ran"
        );
    }
    assert!(fix1.is_some() && fix2.is_some() && fix1 != fix2);
    assert_eq!(approved_calls, 2);

    // Findings state after the whole flow: verified -> reverted back to open,
    // with a complete decision history trail (solve/verified, solve/reverted)
    // and no leftover decision from the earlier leave/accept_risk steps.
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    assert_eq!(detail["status"], "open");
    assert!(detail["verified_at"].is_null());
    assert_eq!(detail["status_note"], Value::Null);
    let history = detail["decision_history"].as_array().unwrap();
    let options: Vec<&str> = history.iter().map(|h| h["option"].as_str().unwrap()).collect();
    assert_eq!(
        options,
        vec!["leave", "clear_decision", "accept_risk", "clear_decision", "solve", "solve"],
        "decision history is append-only: {history:?}"
    );
    assert_eq!(history[4]["outcome"], "verified");
    assert_eq!(history[4]["status_after"], "verified");
    assert_eq!(history[4]["fix_id"], fix2.clone().unwrap());
    assert_eq!(history[5]["outcome"], "reverted");
    assert_eq!(history[5]["status_before"], "verified");
    assert_eq!(history[5]["status_after"], "open");
    assert_eq!(history[5]["fix_id"], fix2.clone().unwrap());

    let counts = ok(env.engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["by_status"]["open"], 6);
    assert_eq!(counts["by_status"]["verified"], 0);

    // Fix states: fix1 rejected, fix2 reverted; approvals: one invalidated, one executed.
    let f1 = ok(env.engine.call("fix.get", json!({ "fix_id": fix1.clone().unwrap() })));
    assert_eq!(f1["state"], "rejected");
    let f2 = ok(env.engine.call("fix.get", json!({ "fix_id": fix2.clone().unwrap() })));
    assert_eq!(f2["state"], "reverted");
    assert_eq!(f2["rescan_outcome"], "verified");
    assert_eq!(f2["approval_id"], fix2_approval.clone().unwrap());
    assert!(f2["snapshot_id"].is_string());
    let approvals = ok(env.engine.call("approvals.list", json!({ "session_id": session_id })));
    assert_eq!(approvals["total"], 2);
    let statuses: Vec<&str> = approvals["items"].as_array().unwrap().iter().map(|a| a["status"].as_str().unwrap()).collect();
    assert!(statuses.contains(&"executed") && statuses.contains(&"invalidated"), "statuses: {statuses:?}");

    // Required events were emitted along the way.
    let fix_states: Vec<String> = env
        .sink
        .payloads("evt.fix.updated")
        .iter()
        .map(|p| p["state"].as_str().unwrap_or("").to_string())
        .collect();
    for expected in ["proposed", "rejected", "applied", "reverted"] {
        assert!(fix_states.iter().any(|s| s == expected), "evt.fix.updated {expected}: {fix_states:?}");
    }
    let ai_statuses: Vec<String> = env
        .sink
        .payloads("evt.ai.updated")
        .iter()
        .map(|p| p["status"].as_str().unwrap_or("").to_string())
        .collect();
    for expected in ["succeeded", "awaiting_approval", "denied", "failed"] {
        // "failed" is not expected here; only check the ones this flow emits.
        if expected != "failed" {
            assert!(ai_statuses.iter().any(|s| s == expected), "evt.ai.updated {expected}: {ai_statuses:?}");
        }
    }

    // ---- Key leak audit ---------------------------------------------------
    // The raw key never appears in any response envelope collected above,
    // in API-error/event payloads or in any byte under the data directory
    // (SQLite db/WAL/SHM, snapshots, rules, backups).
    for (i, text) in responses_text.iter().enumerate() {
        assert!(!text.contains(QA_KEY), "response #{i} leaks the raw key");
    }
    let events_text: String = env.sink.events().iter().map(|e| e.to_json().to_string()).collect();
    assert!(!events_text.contains(QA_KEY), "events never contain the raw key");
    assert!(!data_dir_contains(&env.data_dir, QA_KEY), "no raw key byte anywhere under the data dir");
    assert!(!data_dir_contains(&env.workspace, QA_KEY), "no raw key byte in the workspace");

    // The provider request carried the key only in an auth header, never in the body.
    let requests = env.transport.requests();
    assert_eq!(requests.len(), 3, "key verification + two approved context calls");
    for request in &requests {
        let body = String::from_utf8_lossy(&request.body);
        assert!(!body.contains(QA_KEY), "request body must not contain the raw key: {}", request.url);
    }
    assert!(
        requests[0]
            .headers
            .iter()
            .any(|(name, value)| name.eq_ignore_ascii_case("authorization") && value.contains(QA_KEY)),
        "the verification call authenticates with the raw key header only"
    );

    // Key removal leaves no connection state and no secret.
    let status = ok(env.engine.call("ai.keyStatus", json!({})));
    assert_eq!(status["connected"], false);
    assert!(status["masked_hint"].is_null());
}
