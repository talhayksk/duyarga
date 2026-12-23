//! #33 end-to-end AI fix flows over the two local transports (architecture
//! §12.8): CLI agent (`opencode` via a fake runner) and a loopback local
//! endpoint (via the fake transport). No real process, socket, keyring or key.

mod support;

use duyarga_ai::context::{render_context, StoredContext};
use duyarga_ai::provider::{build_http_request, openai_body};
use duyarga_ai::transport::AiTransportErrorKind;
use duyarga_contract::vocab::{AiProvider, CliAgentId};
use duyarga_contract::ErrorCode;
use duyarga_store::repos::ai as ai_repo;
use serde_json::{json, Value};
use std::fs;
use support::*;

const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const SERVICE_FIND: &str = "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);";
const SERVICE_REPLACE: &str = "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();";
const OLLAMA: &str = "http://127.0.0.1:11434/v1";
const CLI_E13_LABEL: &str = "CLI: opencode (kendi oturumu — opencode'un yapılandırdığı sağlayıcı)";
const LOCAL_E13_LABEL: &str = "Yerel model — Ollama (veri cihazdan çıkmaz)";

fn good_fix_text() -> String {
    openai_fix("BinaryFormatter yerine System.Text.Json kullan", SERVICE_FILE, SERVICE_FIND, SERVICE_REPLACE)
        .to_string()
}

fn original_bytes(_env: &TestEnv) -> Vec<u8> {
    fs::read(fixture_path("sample-dotnet").join(SERVICE_FILE)).unwrap()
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

/// The CLI prompt expected from the approved manifest: `<system>\n\n<user>`
/// extracted from the BYOK OpenAI request body built from the same manifest.
fn expected_cli_prompt_from_byok_body(call: &duyarga_store::rows::AiCallRow) -> String {
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json).unwrap();
    let rendered = render_context(&ctx).unwrap();
    let byok = build_http_request(AiProvider::OpenAi, &call.model, None, &rendered).unwrap();
    let body: Value = serde_json::from_slice(&byok.body).unwrap();
    let messages = body["messages"].as_array().unwrap();
    let parts: Vec<&str> = messages
        .iter()
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    parts.join("\n\n")
}

#[test]
fn cli_full_flow_deny_runs_nothing_stdin_is_the_manifest_body_and_revert_restores_bytes() {
    let env = TestEnv::new("ai-flow-cli", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let finding_id = finding["finding_id"].as_str().unwrap().to_string();
    let original = original_bytes(&env);

    // Connect the allowlisted CLI agent (no key, no keyring write).
    env.cli.set_available(CliAgentId::Opencode, true);
    let status = connect_cli(&env, "opencode");
    assert_eq!(status["connection_kind"], "cli");
    assert_eq!(status["provider_label"], "CLI: opencode (kendi oturumu)");

    // --- prepareAi: E-13 manifest for the CLI connection (no live call yet).
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call1_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["status"], "awaiting_approval");
    assert_eq!(prepared["provider"], Value::Null);
    assert_eq!(prepared["connection_kind"], "cli");
    assert_eq!(prepared["provider_label"], CLI_E13_LABEL);
    assert_eq!(prepared["display_name"], CLI_E13_LABEL);
    assert_eq!(prepared["model"], "cli-default");
    assert_eq!(prepared["context_hash"].as_str().unwrap().len(), 64);
    let item_keys: Vec<&str> = prepared["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["key"].as_str().unwrap())
        .collect();
    assert_eq!(item_keys, vec!["instruction", "finding", "file"]);
    assert_eq!(env.cli.run_count(), 0, "prepareAi never runs the CLI");
    assert_eq!(env.transport.request_count(), 0);
    let call1 = env.ai_call(&call1_id);
    assert_eq!(call1.provider, "cli:opencode");
    assert_eq!(call1.model, "cli-default");
    assert_eq!(call1.base_url, None);
    assert_eq!(call1.status, "awaiting_approval");

    // --- deny: the runner is NOT called and the workspace is untouched.
    let denied = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call1_id, "decision": "deny" }),
    ));
    assert_eq!(denied["status"], "denied");
    assert_eq!(env.cli.run_count(), 0, "deny must not invoke the CLI runner");
    assert_eq!(env.ai_call(&call1_id).status, "denied");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);

    // --- new call -> approve: runner receives the approved manifest body on stdin.
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call2_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    assert_ne!(call2_id, call1_id);
    let call2 = env.ai_call(&call2_id);
    let expected_prompt = expected_cli_prompt_from_byok_body(&call2);
    assert!(expected_prompt.contains("BinaryFormatter"));
    env.cli.push_stdout(&good_fix_text());
    let last_used_before = ai_repo::get_connection(&env.db().conn()).unwrap().unwrap().last_used_at;

    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call2_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(decided["guard_result"], "ok");
    assert_eq!(decided["summary"], "BinaryFormatter yerine System.Text.Json kullan");
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();

    // Runner request: prompt on stdin byte-for-byte equal to the approved
    // manifest body; fixed args; never the prompt in argv.
    assert_eq!(env.cli.run_count(), 1);
    let requests = env.cli.requests();
    let req = &requests[0];
    assert_eq!(req.agent, CliAgentId::Opencode);
    assert_eq!(req.args, vec!["run", "--format", "default"]);
    assert_eq!(req.stdin.as_deref(), Some(expected_prompt.as_bytes()));
    for arg in &req.args {
        assert!(!arg.contains("BinaryFormatter"));
        assert!(!arg.contains("OrderImportService"));
        assert!(!arg.contains("Duyarga"));
    }
    // The neutral cwd was created under the app data dir and removed afterwards.
    assert_eq!(req.cwd, env.data_dir.join("ai_cli_cwd").join(&call2_id));
    assert!(!req.cwd.exists(), "ai_cli_cwd/<call_id> is deleted after the call");

    // Persisted ai_calls row: CLI provider, http_status NULL, no key anywhere.
    let call2 = env.ai_call(&call2_id);
    assert_eq!(call2.provider, "cli:opencode");
    assert_eq!(call2.model, "cli-default");
    assert_eq!(call2.base_url, None);
    assert_eq!(call2.status, "succeeded");
    assert_eq!(call2.http_status, None, "CLI calls have no HTTP status");
    assert_eq!(call2.response_sha256.as_deref().unwrap().len(), 64);
    assert_eq!(call2.context_hash, prepared["context_hash"].as_str().unwrap());
    assert!(call2.error_code.is_none());
    assert!(!call2.context_manifest_json.contains(OPENAI_KEY));
    // last_used_at was touched on the connection row.
    let connection = ai_repo::get_connection(&env.db().conn()).unwrap().unwrap();
    assert!(connection.last_used_at.is_some());
    assert!(connection.last_used_at >= last_used_before);
    assert_eq!(connection.provider, "cli:opencode");
    assert_eq!(connection.masked_hint, None);

    // Proposal only: the workspace file is untouched until apply approval.
    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["state"], "proposed");
    assert_eq!(fix["origin"], "ai_solve");
    assert_eq!(fix["files"][0]["path"], SERVICE_FILE);
    assert_eq!(fix["files"][0]["removed"], 2);
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);

    // Apply approval → file changed → internal rescan verified.
    let prepared_apply = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = prepared_apply["approval_id"].as_str().unwrap().to_string();
    let decided_approval = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided_approval["approval"]["status"], "executed");
    assert_eq!(decided_approval["approval"]["result"]["rescan_outcome"], "verified");
    assert_eq!(decided_approval["approval"]["result"]["finding_status"], "verified");
    let after = fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap();
    assert!(!after.contains("BinaryFormatter"));
    assert!(after.contains("System.Text.Json.JsonSerializer.Deserialize"));
    assert_ne!(after.as_bytes(), original.as_slice());
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    assert_eq!(detail["status"], "verified");
    assert_eq!(detail["decision_history"][0]["option"], "solve");
    assert_eq!(detail["decision_history"][0]["outcome"], "verified");

    // Revert → byte-identical original file, finding back to open.
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    assert_eq!(detail["status"], "open");

    // No key material or provider secrets were ever written to disk.
    assert!(!data_dir_contains(&env.data_dir, OPENAI_KEY));
    assert!(!data_dir_contains(&env.data_dir, "Authorization"));
}

#[test]
fn cli_binary_missing_at_call_time_fails_the_call_and_keeps_the_connection() {
    let env = TestEnv::new("ai-flow-cli-gone", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let finding_id = finding["finding_id"].as_str().unwrap().to_string();
    let original = original_bytes(&env);

    env.cli.set_available(CliAgentId::Opencode, true);
    connect_cli(&env, "opencode");
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();

    // The binary disappears from PATH before the approval is decided.
    env.cli.set_available(CliAgentId::Opencode, false);
    env.sink.clear();
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiCliNotFound);
    let details = e.details.unwrap();
    assert_eq!(details["agent_id"], "opencode");
    assert_eq!(details["retryable"], false);
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "failed");
    assert_eq!(call.error_code.as_deref(), Some("AI_CLI_NOT_FOUND"));
    assert_eq!(call.http_status, None);
    assert_eq!(env.cli.run_count(), 0, "no process starts when the binary is missing");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);
    assert_eq!(env.sink.payloads("evt.ai.updated").last().unwrap()["status"], "failed");
    // The connection row remains; the user can re-scan or disconnect.
    let status = ok(env.engine.call("ai.keyStatus", json!({})));
    assert_eq!(status["connected"], true);
    assert_eq!(status["connection_kind"], "cli");

    // Invalid CLI output goes through the same strict proposal parser:
    // FIX_BAD_RESPONSE and no file change.
    env.cli.set_available(CliAgentId::Opencode, true);
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.cli.push_stdout("sorry, I cannot help with that");
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::FixBadResponse);
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "failed");
    assert_eq!(call.error_code.as_deref(), Some("FIX_BAD_RESPONSE"));
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);
    // The raw CLI stdout is never persisted (DB, WAL, events, error text).
    assert!(
        !data_dir_contains(&env.data_dir, "sorry, I cannot help with that"),
        "raw CLI output leaked to disk"
    );
    assert!(!e.message.contains("sorry"));
    assert!(!e.details.unwrap().to_string().contains("sorry"));
}

#[test]
fn local_flow_url_body_no_auth_deny_sends_nothing_timeout_maps_and_provider_is_stored() {
    let env = TestEnv::new("ai-flow-local", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let finding_id = finding["finding_id"].as_str().unwrap().to_string();
    let original = original_bytes(&env);

    env.probe.set_models(OLLAMA, &["llama3.2"]);
    let status = connect_local(&env, OLLAMA, "llama3.2");
    assert_eq!(status["connection_kind"], "local");
    assert_eq!(status["provider_label"], "Yerel model — Ollama");
    assert_eq!(status["base_url"], OLLAMA);
    assert_eq!(status["masked_hint"], Value::Null);

    // --- prepareAi: E-13 manifest for the local connection.
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["provider"], Value::Null);
    assert_eq!(prepared["connection_kind"], "local");
    assert_eq!(prepared["provider_label"], LOCAL_E13_LABEL);
    assert_eq!(prepared["display_name"], LOCAL_E13_LABEL);
    assert_eq!(prepared["model"], "llama3.2");
    let call = env.ai_call(&call_id);
    assert_eq!(call.provider, "local:http://127.0.0.1:11434/v1");
    assert_eq!(call.base_url.as_deref(), Some(OLLAMA));
    assert_eq!(env.transport.request_count(), 0, "nothing is sent before approval");

    // --- deny: zero requests.
    let denied = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "deny" }),
    ));
    assert_eq!(denied["status"], "denied");
    assert_eq!(env.transport.request_count(), 0, "deny sends no request");

    // --- approve: URL /chat/completions, body from manifest, no Authorization.
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let call = env.ai_call(&call_id);
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json).unwrap();
    let rendered = render_context(&ctx).unwrap();
    let byok_reference = build_http_request(AiProvider::OpenAi, "llama3.2", None, &rendered).unwrap();
    env.transport.push_text(good_fix_text());

    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(decided["guard_result"], "ok");
    assert!(decided["fix_id"].is_string());
    assert_eq!(env.transport.request_count(), 1);
    let req = env.transport.last_request();
    assert_eq!(req.url, "http://127.0.0.1:11434/v1/chat/completions");
    let header_names: Vec<&str> = req.headers.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(header_names, vec!["Content-Type", "User-Agent"]);
    for forbidden in ["Authorization", "x-api-key", "x-goog-api-key", "api-key"] {
        assert!(
            !req.headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(forbidden)),
            "local request must not carry {forbidden}"
        );
    }
    // The body is the same openai_body as BYOK built from the approved manifest.
    assert_eq!(req.body, byok_reference.body);
    let body_text = String::from_utf8(req.body.clone()).unwrap();
    assert!(body_text.contains("BinaryFormatter"));
    for foreign in ["JwtSecret", "bypassSecurityTrustHtml", "NewDataContractSerializer"] {
        assert!(!body_text.contains(foreign), "unapproved context leaked: {foreign}");
    }
    let call = env.ai_call(&call_id);
    assert_eq!(call.provider, "local:http://127.0.0.1:11434/v1");
    assert_eq!(call.model, "llama3.2");
    assert_eq!(call.base_url.as_deref(), Some(OLLAMA));
    assert_eq!(call.status, "succeeded");
    assert_eq!(call.http_status, Some(200));
    assert_eq!(call.response_sha256.as_deref().unwrap().len(), 64);
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);

    // --- timeout: AI_TIMEOUT with base_url detail, call failed, no fix created.
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport
        .push(Reply::Fail(AiTransportErrorKind::Timeout, "timed out".into()));
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiTimeout);
    let details = e.details.unwrap();
    assert_eq!(details["retryable"], true);
    assert_eq!(details["base_url"], OLLAMA);
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "failed");
    assert_eq!(call.error_code.as_deref(), Some("AI_TIMEOUT"));
    assert_eq!(call.provider, "local:http://127.0.0.1:11434/v1");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);
    // The runner/CLI was never involved in the local flow.
    assert_eq!(env.cli.run_count(), 0);
    // No key existed anywhere in this flow.
    assert!(!data_dir_contains(&env.data_dir, OPENAI_KEY));
    assert!(!data_dir_contains(&env.data_dir, "Authorization"));
}

#[test]
fn local_model_ids_with_slash_at_and_plus_connect_prepare_and_complete_the_fix_flow() {
    let env = TestEnv::new("ai-flow-local-ids", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let finding_id = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_bytes(&env);
    const VLLM: &str = "http://127.0.0.1:8000/v1";
    const SLASH_MODEL: &str = "meta-llama/Llama-3.1-8B-Instruct";
    env.probe
        .set_models(VLLM, &[SLASH_MODEL, "org/model@v2", "name+tag"]);

    // QA-R5-02: typical vLLM / LM Studio ids connect AND prepare (was INVALID_PARAMS).
    for model in [SLASH_MODEL, "org/model@v2", "name+tag"] {
        let status = connect_local(&env, VLLM, model);
        assert_eq!(status["connection_kind"], "local");
        assert_eq!(status["model"], model);
        let prepared = prepare_solve(&env.engine, &finding_id, None);
        assert_eq!(prepared["connection_kind"], "local");
        assert_eq!(prepared["provider_label"], "Yerel model — vLLM (veri cihazdan çıkmaz)");
        assert_eq!(prepared["model"], model);
        let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
        let call = env.ai_call(&call_id);
        assert_eq!(call.provider, "local:http://127.0.0.1:8000/v1");
        assert_eq!(call.model, model);
        assert_eq!(env.transport.request_count(), 0, "prepareAi never sends");
        let denied = ok(env.engine.call(
            "ai.decide",
            json!({ "ai_call_id": call_id, "decision": "deny" }),
        ));
        assert_eq!(denied["status"], "denied");
        assert_eq!(env.transport.request_count(), 0, "deny sends nothing");
    }

    // Full fix flow with the slash id: request body `model` equals the id verbatim.
    ok(env.engine.call(
        "ai.connectLocal",
        json!({ "base_url": VLLM, "model": SLASH_MODEL }),
    ));
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let call = env.ai_call(&call_id);
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json).unwrap();
    let rendered = render_context(&ctx).unwrap();
    let expected_body = serde_json::to_vec(&openai_body(SLASH_MODEL, &rendered)).unwrap();
    env.transport.push_text(good_fix_text());

    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(decided["guard_result"], "ok");
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();
    assert_eq!(env.transport.request_count(), 1);
    let req = env.transport.last_request();
    assert_eq!(req.url, "http://127.0.0.1:8000/v1/chat/completions");
    let names: Vec<&str> = req.headers.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["Content-Type", "User-Agent"]);
    let body: Value = serde_json::from_slice(&req.body).unwrap();
    assert_eq!(body["model"], SLASH_MODEL);
    assert_eq!(req.body, expected_body, "same openai_body as BYOK, model id verbatim");
    assert_eq!(env.ai_call(&call_id).model, SLASH_MODEL);
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);

    // Apply -> rescan verified -> revert restores the original bytes.
    let prepared_apply = ok(env.engine.call("fix.prepareApply", json!({ "fix_id": fix_id })));
    let approval_id = prepared_apply["approval_id"].as_str().unwrap().to_string();
    let decided_approval = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided_approval["approval"]["status"], "executed");
    assert_eq!(decided_approval["approval"]["result"]["rescan_outcome"], "verified");
    assert_eq!(decided_approval["approval"]["result"]["finding_status"], "verified");
    let after = fs::read_to_string(env.workspace.join(SERVICE_FILE)).unwrap();
    assert!(!after.contains("BinaryFormatter"));
    assert!(after.contains("System.Text.Json.JsonSerializer.Deserialize"));
    let reverted = ok(env.engine.call("fix.revert", json!({ "fix_id": fix_id })));
    assert_eq!(reverted["state"], "reverted");
    assert_eq!(fs::read(env.workspace.join(SERVICE_FILE)).unwrap(), original);
    assert_eq!(env.cli.run_count(), 0, "the CLI is never involved");
}
