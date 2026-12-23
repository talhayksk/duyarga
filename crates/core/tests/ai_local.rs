//! #33 local AI discovery/connection commands (architecture §12.8):
//! `ai.discover`, `ai.connectCli`, `ai.connectLocal`, `ai.keyStatus` and
//! `ai.keyRemove` across the three connection kinds. No real process runs, no
//! socket opens, no keyring is touched (injected fakes).

mod support;

use duyarga_ai::secret::SecretStore;
use duyarga_contract::vocab::CliAgentId;
use duyarga_contract::ErrorCode;
use serde_json::{json, Value};
use support::*;

const OLLAMA: &str = "http://127.0.0.1:11434/v1";

fn connection_rows(env: &TestEnv) -> i64 {
    let db = env.db();
    let conn = db.conn();
    let count = conn
        .query_row("SELECT COUNT(*) FROM ai_connections", [], |r| r.get(0))
        .unwrap();
    count
}

fn ai_call_rows(env: &TestEnv) -> i64 {
    let db = env.db();
    let conn = db.conn();
    let count = conn
        .query_row("SELECT COUNT(*) FROM ai_calls", [], |r| r.get(0))
        .unwrap();
    count
}

fn connect_cli(env: &TestEnv, agent: &str) -> Value {
    ok(env.engine.call("ai.connectCli", json!({ "agent_id": agent })))
}

fn connect_local(env: &TestEnv, base_url: &str, model: &str) -> Value {
    ok(env.engine.call(
        "ai.connectLocal",
        json!({ "base_url": base_url, "model": model }),
    ))
}

#[test]
fn discover_and_connect_commands_have_no_privacy_consent_gate() {
    let env = TestEnv::new("ai-discover-gate", None);
    env.cli.set_available(CliAgentId::Opencode, true);
    env.probe.set_models(OLLAMA, &["llama3.2", "qwen2.5"]);

    // Without any privacy consent grant, discover and connections still work
    // (they carry no project data; only PATH stat and loopback GET /models).
    let discovered = ok(env.engine.call("ai.discover", json!({})));
    let agents = discovered["cli_agents"].as_array().unwrap();
    assert_eq!(agents.len(), 4);
    let ids: Vec<&str> = agents.iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["opencode", "claude", "codex", "gemini"]);
    assert_eq!(agents[0]["found"], true);
    assert_eq!(agents[0]["display_name"], "opencode");
    let binary_path = agents[0]["binary_path"].as_str().unwrap();
    assert!(std::path::Path::new(binary_path).is_absolute());
    assert_eq!(agents[1]["found"], false);
    assert!(agents[1].get("binary_path").is_none());

    // Only reachable local endpoints are listed (ollama has models; the other
    // three candidates fail the probe).
    let endpoints = discovered["local_endpoints"].as_array().unwrap();
    assert_eq!(endpoints.len(), 1);
    assert_eq!(endpoints[0]["id"], "ollama");
    assert_eq!(endpoints[0]["display_name"], "Ollama");
    assert_eq!(endpoints[0]["base_url"], OLLAMA);
    assert_eq!(endpoints[0]["models"], json!(["llama3.2", "qwen2.5"]));
    assert_eq!(
        env.probe.probed(),
        vec![
            "http://127.0.0.1:11434/v1",
            "http://127.0.0.1:1234/v1",
            "http://127.0.0.1:8080/v1",
            "http://127.0.0.1:8000/v1",
        ],
        "only the four fixed candidates are probed"
    );

    // connectCli and connectLocal do not require consent either.
    let status = connect_cli(&env, "opencode");
    assert_eq!(status["connected"], true);
    let status = connect_local(&env, OLLAMA, "llama3.2");
    assert_eq!(status["connected"], true);
    assert_eq!(status["connection_kind"], "local");

    // Nothing persisted in the consent/approval/ai_calls stores by discovery.
    let db = env.db();
    let consents: i64 = db.conn().query_row("SELECT COUNT(*) FROM consents", [], |r| r.get(0)).unwrap();
    let approvals: i64 = db.conn().query_row("SELECT COUNT(*) FROM approvals", [], |r| r.get(0)).unwrap();
    assert_eq!(consents, 0, "discover/connect must not create consent rows");
    assert_eq!(approvals, 0, "discover/connect must not open approvals");
    assert_eq!(ai_call_rows(&env), 0, "connect commands never make a live AI call");
    // The CLI runner was never invoked (no live call on connect).
    assert_eq!(env.cli.run_count(), 0);
    assert_eq!(env.transport.request_count(), 0);
    assert!(!data_dir_contains(&env.data_dir, "/duyarga-fake-cli-bin/"));
}

#[test]
fn connect_cli_validates_the_allowlist_records_the_row_and_writes_no_key() {
    let env = TestEnv::new("ai-connect-cli", None);
    env.sink.clear();

    // Unknown agent / extra fields -> INVALID_PARAMS (closed allowlist).
    let e = err(env.engine.call("ai.connectCli", json!({ "agent_id": "cursor" })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let e = err(env.engine.call(
        "ai.connectCli",
        json!({ "agent_id": "opencode", "args": ["--auto"] }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let e = err(env.engine.call("ai.connectCli", json!({})));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(connection_rows(&env), 0);

    // Binary not on PATH -> AI_CLI_NOT_FOUND, no row, no call.
    let e = err(env.engine.call("ai.connectCli", json!({ "agent_id": "claude" })));
    assert_eq!(e.code, ErrorCode::AiCliNotFound);
    let details = e.details.unwrap();
    assert_eq!(details["agent_id"], "claude");
    assert_eq!(details["retryable"], false);
    assert_eq!(connection_rows(&env), 0);
    assert_eq!(env.cli.run_count(), 0);

    // Found agent -> connection row only; no keyring write, no live call.
    env.cli.set_available(CliAgentId::Opencode, true);
    let status = connect_cli(&env, "opencode");
    assert_eq!(
        status,
        json!({
            "connected": true,
            "provider": null,
            "connection_kind": "cli",
            "provider_label": "CLI: opencode (kendi oturumu)",
            "display_name": "CLI: opencode (kendi oturumu)",
            "model": "cli-default",
            "base_url": null,
            "masked_hint": null,
            "connected_at": status["connected_at"],
            "last_used_at": status["last_used_at"],
        })
    );
    assert!(status["connected_at"].is_string());
    assert!(status["last_used_at"].is_string());
    assert_eq!(connection_rows(&env), 1);
    assert_eq!(ai_call_rows(&env), 0);
    assert_eq!(env.cli.run_count(), 0, "connectCli makes no live call");
    assert_eq!(env.transport.request_count(), 0);
    // The secret store stayed empty: no key was requested or written.
    for provider in ["openai", "anthropic", "gemini", "azure_openai", "openai_compatible"] {
        assert_eq!(env.secrets.get(&format!("ai:{provider}")).unwrap(), None);
    }
    assert_eq!(env.secrets.get("ai:opencode").unwrap(), None);
    assert_eq!(env.secrets.get("ai:claude").unwrap(), None);
    // evt.ai.updated { status: "connected" } with no ai_call_id / fix_id.
    let events = env.sink.payloads("evt.ai.updated");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0], json!({ "status": "connected" }));
    // keyStatus reflects the same single row.
    let status = ok(env.engine.call("ai.keyStatus", json!({})));
    assert_eq!(status["connection_kind"], "cli");
    assert_eq!(status["masked_hint"], Value::Null);
}

#[test]
fn connect_local_validation_probe_model_and_connection_table() {
    let env = TestEnv::new("ai-connect-local", None);
    env.sink.clear();

    // (1) base_url must be exactly one of the four fixed candidates.
    let rejected_urls = [
        "https://127.0.0.1:11434/v1",
        "http://localhost:11434/v1",
        "http://127.0.0.1:11435/v1",
        "http://127.0.0.1:11434/v1/",
        "http://127.0.0.1:11434/v1/chat/completions",
        "http://10.0.0.5:11434/v1",
        "http://user@127.0.0.1:11434/v1",
        "http://127.0.0.1:11434/v1?x=1",
    ];
    let probes_before = env.probe.probe_count();
    for base_url in rejected_urls {
        let e = err(env.engine.call(
            "ai.connectLocal",
            json!({ "base_url": base_url, "model": "llama3.2" }),
        ));
        assert_eq!(e.code, ErrorCode::InvalidParams, "url {base_url}");
        assert_eq!(e.details.unwrap()["field"], "base_url");
    }
    let e = err(env.engine.call(
        "ai.connectLocal",
        json!({ "base_url": OLLAMA, "model": "llama3.2", "extra": true }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(env.probe.probe_count(), probes_before, "rejected URLs are never probed");

    // (2) Candidate but unreachable -> AI_LOCAL_UNAVAILABLE.
    let e = err(env.engine.call(
        "ai.connectLocal",
        json!({ "base_url": OLLAMA, "model": "llama3.2" }),
    ));
    assert_eq!(e.code, ErrorCode::AiLocalUnavailable);
    let details = e.details.unwrap();
    assert_eq!(details["base_url"], OLLAMA);
    assert_eq!(details["retryable"], true);
    assert_eq!(connection_rows(&env), 0);

    // (3) Reachable endpoint; model must be 1..=128 and in the /models list.
    env.probe.set_models(OLLAMA, &["llama3.2", "qwen2.5"]);
    for model in ["missing-model", "", &"m".repeat(129)] {
        let e = err(env.engine.call(
            "ai.connectLocal",
            json!({ "base_url": OLLAMA, "model": model }),
        ));
        assert_eq!(e.code, ErrorCode::AiModelNotFound, "model {model:?}");
        let details = e.details.unwrap();
        assert_eq!(details["base_url"], OLLAMA);
        assert_eq!(details["model"], model);
        assert_eq!(details["retryable"], false);
    }
    // A model from another endpoint's list is not accepted either.
    env.probe
        .set_models("http://127.0.0.1:1234/v1", &["other-model"]);
    let e = err(env.engine.call(
        "ai.connectLocal",
        json!({ "base_url": "http://127.0.0.1:1234/v1", "model": "llama3.2" }),
    ));
    assert_eq!(e.code, ErrorCode::AiModelNotFound);
    assert_eq!(connection_rows(&env), 0);
    assert_eq!(ai_call_rows(&env), 0);
    assert_eq!(env.cli.run_count(), 0);
    assert_eq!(env.transport.request_count(), 0, "connectLocal only probes /models");

    // (4) Success: trimmed candidate stored canonically, no key written.
    let status = connect_local(&env, "  http://127.0.0.1:11434/v1  ", "llama3.2");
    assert_eq!(
        status,
        json!({
            "connected": true,
            "provider": null,
            "connection_kind": "local",
            "provider_label": "Yerel model — Ollama",
            "display_name": "Yerel model — Ollama",
            "model": "llama3.2",
            "base_url": OLLAMA,
            "masked_hint": null,
            "connected_at": status["connected_at"],
            "last_used_at": status["last_used_at"],
        })
    );
    assert_eq!(connection_rows(&env), 1);
    // Stored wire provider is `local:<base_url>` (schema 6 CHECK accepts it).
    let db = env.db();
    let provider: String = db
        .conn()
        .query_row("SELECT provider FROM ai_connections WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(provider, format!("local:{OLLAMA}"));
    let masked: Option<String> = db
        .conn()
        .query_row("SELECT masked_hint FROM ai_connections WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(masked, None);
    assert_eq!(env.sink.payloads("evt.ai.updated").last().unwrap(), &json!({ "status": "connected" }));
    for provider in ["openai", "anthropic", "gemini", "azure_openai", "openai_compatible"] {
        assert_eq!(env.secrets.get(&format!("ai:{provider}")).unwrap(), None);
    }
}

#[test]
fn key_status_matches_the_table_for_all_three_kinds_and_switching_deletes_byok_keys() {
    let env = TestEnv::new("ai-status-kinds", Some("sample-dotnet"));
    grant_privacy(&env.engine);

    // Disconnected: additive fields exist and are null.
    let status = ok(env.engine.call("ai.keyStatus", json!({})));
    assert_eq!(
        status,
        json!({
            "connected": false,
            "provider": null,
            "connection_kind": null,
            "provider_label": null,
            "display_name": null,
            "model": null,
            "base_url": null,
            "masked_hint": null,
            "connected_at": null,
            "last_used_at": null,
        })
    );

    // BYOK row (table §12.2).
    let status = connect_openai(&env);
    assert_eq!(status["connected"], true);
    assert_eq!(status["provider"], "openai");
    assert_eq!(status["connection_kind"], "byok");
    assert_eq!(status["provider_label"], "OpenAI");
    assert_eq!(status["display_name"], "OpenAI");
    assert_eq!(status["model"], "gpt-4o-mini");
    assert_eq!(status["base_url"], Value::Null);
    assert_eq!(status["masked_hint"], "••••••••7kQ2");
    assert_eq!(env.secrets.get("ai:openai").unwrap().as_deref(), Some(OPENAI_KEY));

    // Switching BYOK -> CLI deletes the BYOK keyring entry (single connection).
    env.cli.set_available(CliAgentId::Opencode, true);
    let status = connect_cli(&env, "opencode");
    assert_eq!(status["connection_kind"], "cli");
    assert_eq!(status["provider"], Value::Null);
    assert_eq!(status["masked_hint"], Value::Null);
    assert_eq!(status["model"], "cli-default");
    assert_eq!(status["base_url"], Value::Null);
    assert_eq!(status["provider_label"], "CLI: opencode (kendi oturumu)");
    assert_eq!(env.secrets.get("ai:openai").unwrap(), None, "BYOK key deleted on switch to CLI");
    assert_eq!(connection_rows(&env), 1, "always a single active connection row");

    // CLI -> local (probe succeeds).
    env.probe.set_models(OLLAMA, &["llama3.2"]);
    let status = connect_local(&env, OLLAMA, "llama3.2");
    assert_eq!(status["connection_kind"], "local");
    assert_eq!(status["provider_label"], "Yerel model — Ollama");
    assert_eq!(status["base_url"], OLLAMA);
    assert_eq!(status["model"], "llama3.2");
    assert_eq!(status["masked_hint"], Value::Null);
    assert_eq!(connection_rows(&env), 1);

    // local -> BYOK again deletes nothing from cli/local (no key existed) and
    // keySet replaces the connection.
    env.transport.push_text("OK");
    let status = connect_openai(&env);
    assert_eq!(status["connection_kind"], "byok");
    assert_eq!(status["provider"], "openai");
    assert_eq!(env.secrets.get("ai:openai").unwrap().as_deref(), Some(OPENAI_KEY));
    assert_eq!(connection_rows(&env), 1);

    // BYOK -> local also deletes the BYOK keyring entry.
    env.probe.set_models(OLLAMA, &["llama3.2"]);
    let status = connect_local(&env, OLLAMA, "llama3.2");
    assert_eq!(status["connection_kind"], "local");
    assert_eq!(env.secrets.get("ai:openai").unwrap(), None, "BYOK key deleted on switch to local");
}

#[test]
fn key_remove_disconnects_every_kind_and_blocks_further_ai_actions() {
    // --- CLI connection ---
    let env = TestEnv::new("ai-remove-cli", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    env.cli.set_available(CliAgentId::Claude, true);
    env.sink.clear();
    connect_cli(&env, "claude");
    let removed = ok(env.engine.call("ai.keyRemove", json!({})));
    assert_eq!(removed, json!({ "removed": true, "connected": false }));
    assert_eq!(connection_rows(&env), 0);
    assert_eq!(env.sink.payloads("evt.ai.updated").last().unwrap(), &json!({ "status": "disconnected" }));
    assert_eq!(ok(env.engine.call("ai.keyStatus", json!({})))["connected"], false);
    let again = ok(env.engine.call("ai.keyRemove", json!({})));
    assert_eq!(again, json!({ "removed": false, "connected": false }));
    // AI-requiring actions are closed again.
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let e = err(env.engine.call(
        "fix.prepareAi",
        json!({ "finding_id": finding["finding_id"], "mode": "solve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiKeyMissing);

    // --- Local connection ---
    let env = TestEnv::new("ai-remove-local", None);
    env.probe.set_models(OLLAMA, &["llama3.2"]);
    connect_local(&env, OLLAMA, "llama3.2");
    let removed = ok(env.engine.call("ai.keyRemove", json!({})));
    assert_eq!(removed, json!({ "removed": true, "connected": false }));
    assert_eq!(connection_rows(&env), 0);
    assert_eq!(ok(env.engine.call("ai.keyStatus", json!({})))["connected"], false);

    // --- BYOK connection (unchanged behaviour: keyring entry deleted too) ---
    let env = TestEnv::new("ai-remove-byok", None);
    grant_privacy(&env.engine);
    env.transport.push_text("OK");
    connect_openai(&env);
    assert_eq!(env.secrets.get("ai:openai").unwrap().as_deref(), Some(OPENAI_KEY));
    let removed = ok(env.engine.call("ai.keyRemove", json!({})));
    assert_eq!(removed, json!({ "removed": true, "connected": false }));
    assert_eq!(env.secrets.get("ai:openai").unwrap(), None);
    assert_eq!(connection_rows(&env), 0);
}
