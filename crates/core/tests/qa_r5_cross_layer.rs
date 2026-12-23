//! QA round 5 cross-layer contract check (#33 local AI discovery): replays the
//! request envelopes the UI sends (`fixtures/qa-contract/fe-r5-requests.json`,
//! consumed on the FE side by `packages/ui/src/r5-cross-layer.test.tsx`)
//! against the real Rust core with an in-memory secret store, a fake endpoint
//! probe, a fake CLI executor and a scripted AI transport (no real process,
//! socket, keyring or AI provider is ever touched).
//!
//! Proves, beyond shape acceptance:
//!  - every fixture step is accepted by the real core and returns every field
//!    the UI reads (`expectKeys`);
//!  - `ai.discover` looks up the allowlisted CLI agents on PATH (never runs
//!    them) and probes only the four fixed `127.0.0.1` candidates;
//!  - `ai.connectCli` stores `cli:opencode` with no key (memory secret store
//!    stays empty, `masked_hint` null) and no live call;
//!  - `fix.prepareAi` under the CLI connection shows the E-13 CLI target label
//!    and, after `ai.decide(deny)`, runs nothing and leaves the file untouched;
//!  - `ai.connectLocal` stores `local:http://127.0.0.1:11434/v1`, `ai.keyStatus`
//!    returns the table shapes for cli/local, and `ai.keyRemove` disconnects;
//!  - no key material, `Authorization` header or foreign credential ever lands
//!    under the data directory.

mod support;

use duyarga_ai::secret::SecretStore;
use duyarga_contract::vocab::CliAgentId;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use support::*;

const FIXTURE_JSON: &str = include_str!("../../../fixtures/qa-contract/fe-r5-requests.json");
const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const OLLAMA: &str = "http://127.0.0.1:11434/v1";
const CANDIDATES: [&str; 4] = [
    "http://127.0.0.1:11434/v1",
    "http://127.0.0.1:1234/v1",
    "http://127.0.0.1:8080/v1",
    "http://127.0.0.1:8000/v1",
];
const CLI_E13_LABEL: &str = "CLI: opencode (kendi oturumu — opencode'un yapılandırdığı sağlayıcı)";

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

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let guard = db.conn();
    guard
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn core_accepts_every_round5_fe_request_shape_and_runs_the_cli_and_local_flow() {
    let fixture: Value = serde_json::from_str(FIXTURE_JSON).expect("fixture is valid JSON");
    let steps = fixture["steps"].as_array().expect("steps array");
    assert_eq!(steps.len(), 8, "fixture step count");

    let env = TestEnv::new("qa-r5-cross-layer", Some("sample-dotnet"));
    let (session_id, _scan_id) = setup_scanned(&env);
    env.cli.set_available(CliAgentId::Opencode, true);
    env.probe.set_models(OLLAMA, &["llama3.2", "qwen2.5"]);
    env.sink.clear();
    let finding_id = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original_service = fs::read(env.workspace.join(SERVICE_FILE)).unwrap();

    let mut bindings: BTreeMap<String, String> = BTreeMap::new();
    bindings.insert("<FINDING_ID>".into(), finding_id.clone());

    let mut seen_methods: Vec<String> = Vec::new();
    for step in steps {
        let name = step["step"].as_str().expect("step name");
        let method = step["method"].as_str().expect("step method");
        let params = substitute(&step["params"], &bindings);
        let expect_keys = step["expectKeys"].as_array().expect("expectKeys array");

        let result = ok(env.engine.call(method, params.clone()));
        for key in expect_keys {
            let key = key.as_str().unwrap();
            assert!(
                result.get(key).is_some(),
                "step {name} ({method}) result is missing key `{key}`: {result}"
            );
        }
        seen_methods.push(method.to_string());

        match name {
            "ai-discover" => {
                let agents = result["cli_agents"].as_array().unwrap();
                let ids: Vec<&str> = agents.iter().map(|a| a["id"].as_str().unwrap()).collect();
                assert_eq!(ids, vec!["opencode", "claude", "codex", "gemini"]);
                assert_eq!(agents[0]["found"], true);
                let binary = agents[0]["binary_path"].as_str().unwrap();
                assert!(Path::new(binary).is_absolute(), "binary_path must be absolute");
                for agent in &agents[1..] {
                    assert_eq!(agent["found"], false);
                    assert!(agent.get("binary_path").is_none());
                }
                let endpoints = result["local_endpoints"].as_array().unwrap();
                assert_eq!(endpoints.len(), 1, "only the reachable candidate is listed");
                assert_eq!(endpoints[0]["id"], "ollama");
                assert_eq!(endpoints[0]["display_name"], "Ollama");
                assert_eq!(endpoints[0]["base_url"], OLLAMA);
                assert_eq!(endpoints[0]["models"], json!(["llama3.2", "qwen2.5"]));
                assert_eq!(env.probe.probed(), CANDIDATES, "only the four fixed candidates are probed");
                assert_eq!(env.cli.run_count(), 0, "discovery never runs a CLI binary");
                assert_eq!(env.transport.request_count(), 0, "discovery sends no AI request");
                assert_eq!(count_rows(&env, "ai_connections"), 0);
            }
            "ai-connect-cli" => {
                assert_eq!(result["connected"], true);
                assert_eq!(result["provider"], Value::Null);
                assert_eq!(result["connection_kind"], "cli");
                assert_eq!(result["provider_label"], "CLI: opencode (kendi oturumu)");
                assert_eq!(result["display_name"], "CLI: opencode (kendi oturumu)");
                assert_eq!(result["model"], "cli-default");
                assert_eq!(result["base_url"], Value::Null);
                assert_eq!(result["masked_hint"], Value::Null);
                assert!(result["connected_at"].is_string());
                assert!(result["last_used_at"].is_string());
                assert_eq!(env.cli.run_count(), 0, "connectCli makes no live call");
                assert_eq!(env.transport.request_count(), 0);
                // No key was requested or written into the secret store.
                for provider in ["openai", "anthropic", "gemini", "azure_openai", "openai_compatible"] {
                    assert_eq!(env.secrets.get(&format!("ai:{provider}")).unwrap(), None);
                }
                assert_eq!(env.secrets.get("ai:opencode").unwrap(), None);
                assert_eq!(count_rows(&env, "ai_connections"), 1);
                let db = env.db();
                let conn = db.conn();
                let (provider, model, base_url, masked): (String, String, Option<String>, Option<String>) = conn
                    .query_row(
                        "SELECT provider, model, base_url, masked_hint FROM ai_connections WHERE id = 1",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .unwrap();
                assert_eq!(provider, "cli:opencode");
                assert_eq!(model, "cli-default");
                assert_eq!(base_url, None);
                assert_eq!(masked, None);
            }
            "fix-prepare-ai-cli" => {
                let call_id = result["ai_call_id"].as_str().unwrap().to_string();
                bindings.insert("<AI_CALL_ID>".into(), call_id.clone());
                assert_eq!(result["status"], "awaiting_approval");
                assert_eq!(result["provider"], Value::Null);
                assert_eq!(result["connection_kind"], "cli");
                assert_eq!(result["provider_label"], CLI_E13_LABEL);
                assert_eq!(result["display_name"], CLI_E13_LABEL);
                assert_eq!(result["model"], "cli-default");
                assert_eq!(result["context_hash"].as_str().unwrap().len(), 64);
                assert!(result["context_bytes"].as_u64().unwrap() > 0);
                let call = env.ai_call(&call_id);
                assert_eq!(call.provider, "cli:opencode");
                assert_eq!(call.model, "cli-default");
                assert_eq!(call.base_url, None);
                assert_eq!(call.status, "awaiting_approval");
                assert_eq!(env.cli.run_count(), 0, "prepareAi never runs the CLI");
                assert_eq!(env.transport.request_count(), 0);
                assert_eq!(count_rows(&env, "approvals"), 0, "AI consent does not open an approval row");
            }
            "ai-decide-deny" => {
                assert_eq!(result["status"], "denied");
                assert_eq!(result["decision"], "deny");
                assert_eq!(env.cli.run_count(), 0, "deny must not invoke the CLI runner");
                assert_eq!(env.transport.request_count(), 0, "deny sends no request");
                let call_id = result["ai_call_id"].as_str().unwrap();
                assert_eq!(env.ai_call(call_id).status, "denied");
                assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service);
            }
            "ai-key-status-cli" => {
                assert_eq!(result["connected"], true);
                assert_eq!(result["provider"], Value::Null);
                assert_eq!(result["connection_kind"], "cli");
                assert_eq!(result["provider_label"], "CLI: opencode (kendi oturumu)");
                assert_eq!(result["display_name"], "CLI: opencode (kendi oturumu)");
                assert_eq!(result["model"], "cli-default");
                assert_eq!(result["base_url"], Value::Null);
                assert_eq!(result["masked_hint"], Value::Null);
                assert!(result["connected_at"].is_string());
                assert!(result["last_used_at"].is_string());
            }
            "ai-connect-local" => {
                assert_eq!(result["connected"], true);
                assert_eq!(result["provider"], Value::Null);
                assert_eq!(result["connection_kind"], "local");
                assert_eq!(result["provider_label"], "Yerel model — Ollama");
                assert_eq!(result["display_name"], "Yerel model — Ollama");
                assert_eq!(result["model"], "llama3.2");
                assert_eq!(result["base_url"], OLLAMA);
                assert_eq!(result["masked_hint"], Value::Null);
                assert_eq!(env.cli.run_count(), 0);
                assert_eq!(env.transport.request_count(), 0, "connectLocal only probes /models");
                assert_eq!(count_rows(&env, "ai_connections"), 1, "still a single active connection");
                let db = env.db();
                let provider: String = db
                    .conn()
                    .query_row("SELECT provider FROM ai_connections WHERE id = 1", [], |r| r.get(0))
                    .unwrap();
                assert_eq!(provider, format!("local:{OLLAMA}"));
            }
            "ai-key-status-local" => {
                assert_eq!(result["connected"], true);
                assert_eq!(result["provider"], Value::Null);
                assert_eq!(result["connection_kind"], "local");
                assert_eq!(result["provider_label"], "Yerel model — Ollama");
                assert_eq!(result["display_name"], "Yerel model — Ollama");
                assert_eq!(result["model"], "llama3.2");
                assert_eq!(result["base_url"], OLLAMA);
                assert_eq!(result["masked_hint"], Value::Null);
            }
            "ai-key-remove" => {
                assert_eq!(result, json!({ "removed": true, "connected": false }));
                assert_eq!(count_rows(&env, "ai_connections"), 0);
                let status = ok(env.engine.call("ai.keyStatus", json!({})));
                assert_eq!(status["connected"], false);
                for field in [
                    "provider", "connection_kind", "provider_label", "display_name", "model",
                    "base_url", "masked_hint", "connected_at", "last_used_at",
                ] {
                    assert_eq!(status[field], Value::Null, "disconnected keyStatus.{field}");
                }
                assert_eq!(
                    env.sink.payloads("evt.ai.updated").last().unwrap(),
                    &json!({ "status": "disconnected" })
                );
            }
            other => panic!("unhandled fixture step {other}"),
        }
    }

    assert_eq!(
        seen_methods,
        vec![
            "ai.discover",
            "ai.connectCli",
            "fix.prepareAi",
            "ai.decide",
            "ai.keyStatus",
            "ai.connectLocal",
            "ai.keyStatus",
            "ai.keyRemove",
        ]
    );

    // Only approval-checked AI work ever creates an ai_calls row (none approved
    // here, so no fix and no extra call row was produced).
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(count_rows(&env, "ai_calls"), 1, "only the prepared+denied call");
    assert_eq!(env.cli.run_count(), 0);
    assert_eq!(env.transport.request_count(), 0);
    // No key material, no auth header, no foreign credential under the data dir.
    for provider in ["openai", "anthropic", "gemini", "azure_openai", "openai_compatible"] {
        assert_eq!(env.secrets.get(&format!("ai:{provider}")).unwrap(), None);
    }
    assert!(!data_dir_contains(&env.data_dir, OPENAI_KEY));
    assert!(!data_dir_contains(&env.data_dir, "Authorization"));
    assert!(!data_dir_contains(&env.data_dir, "auth.json"));
    // The project file was never touched.
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original_service);
}
