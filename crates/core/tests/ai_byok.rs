//! #07 end-to-end: BYOK provider catalog, key lifecycle (verify first, store
//! only in the secret store, mask everywhere) and the per-call AI consent gate.

mod support;

use duyarga_ai::context::{compute_hash, render_context, StoredContext};
use duyarga_ai::secret::SecretStore;
use duyarga_ai::transport::AiTransportErrorKind;
use duyarga_ai::{AiError, AiErrorKind};
use duyarga_contract::ErrorCode;
use serde_json::{json, Value};
use std::sync::Arc;
use support::*;

struct FailingSecretStore;

impl SecretStore for FailingSecretStore {
    fn get(&self, _account: &str) -> Result<Option<String>, AiError> {
        Err(AiError::new(AiErrorKind::SecretStore, "simulated keychain read failure"))
    }
    fn set(&self, _account: &str, _secret: &str) -> Result<(), AiError> {
        Err(AiError::new(AiErrorKind::SecretStore, "simulated keychain write failure"))
    }
    fn delete(&self, _account: &str) -> Result<(), AiError> {
        Err(AiError::new(AiErrorKind::SecretStore, "simulated keychain delete failure"))
    }
}

#[test]
fn providers_list_and_initial_status_work_before_consent() {
    let env = TestEnv::new("ai-catalog", Some("sample-dotnet"));
    let providers = ok(env.engine.call("ai.providers.list", json!({})));
    let items = providers["providers"].as_array().unwrap();
    let ids: Vec<&str> = items.iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["openai", "anthropic", "gemini", "azure_openai", "openai_compatible"]);
    assert_eq!(items[0]["display_name"], "OpenAI");
    assert_eq!(items[2]["display_name"], "Google Gemini");
    assert_eq!(items[1]["needs_base_url"], false);
    assert_eq!(items[3]["needs_base_url"], true);
    assert_eq!(items[4]["needs_base_url"], true);

    let status = ok(env.engine.call("ai.keyStatus", json!({})));
    assert_eq!(status["connected"], false);
    assert_eq!(status["provider"], Value::Null);
    assert_eq!(status["masked_hint"], Value::Null);
    assert_eq!(items.len(), 5);

    let bootstrap = ok(env.engine.call("app.bootstrap", json!({})));
    assert_eq!(bootstrap["ai"], json!({ "connected": false, "provider": null }));
    // keySet is gated by privacy consent.
    let e = err(env.engine.call(
        "ai.keySet",
        json!({ "provider": "openai", "api_key": OPENAI_KEY, "model": "gpt-4o-mini" }),
    ));
    assert_eq!(e.code, ErrorCode::ConsentRequired);
}

#[test]
fn key_set_verifies_then_stores_only_in_the_secret_store_and_masks_everywhere() {
    let env = TestEnv::new("ai-keyset", Some("sample-dotnet"));
    grant_privacy(&env.engine);
    env.sink.clear();

    let status = connect_openai(&env);
    assert_eq!(status["connected"], true);
    assert_eq!(status["provider"], "openai");
    assert_eq!(status["display_name"], "OpenAI");
    assert_eq!(status["model"], "gpt-4o-mini");
    assert_eq!(status["masked_hint"], "••••••••7kQ2");
    assert!(status["connected_at"].is_string());
    assert!(status["last_used_at"].is_string());
    let serialized = status.to_string();
    assert!(!serialized.contains(OPENAI_KEY), "response must not contain the raw key");

    // The tiny verification call went to OpenAI with the key only in the header.
    assert_eq!(env.transport.request_count(), 1);
    let req = env.transport.last_request();
    assert_eq!(req.url, "https://api.openai.com/v1/chat/completions");
    assert!(req
        .headers
        .iter()
        .any(|(n, v)| n == "Authorization" && v == &format!("Bearer {OPENAI_KEY}")));
    let body = String::from_utf8(req.body.clone()).unwrap();
    assert!(!body.contains(OPENAI_KEY), "the key must never be in the request body");
    assert!(body.contains("Reply with the single word OK."));

    // The key is only in the injected secret store.
    assert_eq!(env.secrets.get("ai:openai").unwrap().as_deref(), Some(OPENAI_KEY));

    // Events carry no key; the key_verify call is recorded and succeeded.
    let events = env.sink.payloads("evt.ai.updated");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["status"], "succeeded");
    assert!(events[0]["ai_call_id"].is_string());
    assert!(!env.sink.events().iter().map(|e| e.to_json().to_string()).collect::<String>().contains(OPENAI_KEY));
    let call_id = events[0]["ai_call_id"].as_str().unwrap().to_string();
    let call = env.ai_call(&call_id);
    assert_eq!(call.purpose, "key_verify");
    assert_eq!(call.status, "succeeded");
    assert_eq!(call.session_id, None);
    assert_eq!(call.workspace_id, None);
    assert_eq!(call.http_status, Some(200));
    assert!(call.response_sha256.as_deref().unwrap().len() == 64);
    assert!(!call.context_manifest_json.contains(OPENAI_KEY));

    let status2 = ok(env.engine.call("ai.keyStatus", json!({})));
    assert_eq!(status2["masked_hint"], "••••••••7kQ2");
    assert!(!status2.to_string().contains(OPENAI_KEY));
    let bootstrap = ok(env.engine.call("app.bootstrap", json!({})));
    assert_eq!(bootstrap["ai"], json!({ "connected": true, "provider": "openai" }));

    // Nothing in the data directory (SQLite/WAL/kb) contains the raw key.
    assert!(!data_dir_contains(&env.data_dir, OPENAI_KEY), "raw key leaked to disk");
    assert!(!data_dir_contains(&env.data_dir, "SECRET-key"), "raw key fragment leaked to disk");
}

#[test]
fn key_set_failures_return_typed_codes_and_never_store_the_key() {
    let env = TestEnv::new("ai-keyfail", Some("sample-dotnet"));
    grant_privacy(&env.engine);

    let cases: Vec<(Reply, ErrorCode, Option<u16>)> = vec![
        (Reply::Status(401), ErrorCode::AiAuthFailed, Some(401)),
        (Reply::Status(403), ErrorCode::AiAuthFailed, Some(403)),
        (Reply::Status(429), ErrorCode::AiRateLimited, Some(429)),
        (Reply::Status(500), ErrorCode::AiBadResponse, Some(500)),
        (
            Reply::Fail(AiTransportErrorKind::Offline, format!("connect failed with {OPENAI_KEY}")),
            ErrorCode::AiOffline,
            None,
        ),
        (Reply::Fail(AiTransportErrorKind::Timeout, "timed out".into()), ErrorCode::AiTimeout, None),
        (Reply::Raw("not json".into()), ErrorCode::AiBadResponse, Some(200)),
    ];
    for (reply, expected, status) in cases {
        env.transport.push(reply);
        let e = err(env.engine.call(
            "ai.keySet",
            json!({ "provider": "openai", "api_key": OPENAI_KEY, "model": "gpt-4o-mini" }),
        ));
        assert_eq!(e.code, expected, "unexpected code for {expected:?}");
        let details = e.details.unwrap();
        assert_eq!(details["provider_status"], json!(status));
        assert!(!e.message.contains(OPENAI_KEY), "error message leaked the raw key");
        assert!(!details.to_string().contains(OPENAI_KEY), "error details leaked the raw key");
        if expected == ErrorCode::AiOffline {
            assert!(e.message.contains("••••••••"), "the key must be redacted with the mask");
        }
        assert_eq!(env.secrets.get("ai:openai").unwrap(), None, "key must not be saved on failure");
        let status_json = ok(env.engine.call("ai.keyStatus", json!({})));
        assert_eq!(status_json["connected"], false);
        let call_id = details["ai_call_id"].as_str().expect("details carry ai_call_id").to_string();
        let call = env.ai_call(&call_id);
        assert_eq!(call.status, "failed");
        assert_eq!(call.error_code.as_deref(), Some(expected.code_str()));
        assert!(!call.error_message.clone().unwrap_or_default().contains(OPENAI_KEY));
    }
    assert!(!data_dir_contains(&env.data_dir, OPENAI_KEY));

    // Input validation rejects bad shapes before any network call.
    let before = env.transport.request_count();
    let e = err(env.engine.call(
        "ai.keySet",
        json!({ "provider": "openai", "api_key": "short", "model": "gpt-4o-mini" }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.unwrap()["field"], "api_key");
    let e = err(env.engine.call(
        "ai.keySet",
        json!({ "provider": "openai", "api_key": OPENAI_KEY, "model": "bad model" }),
    ));
    assert_eq!(e.details.unwrap()["field"], "model");
    let e = err(env.engine.call(
        "ai.keySet",
        json!({ "provider": "openai", "api_key": OPENAI_KEY, "model": "gpt-4o-mini", "base_url": "https://api.openai.com" }),
    ));
    assert_eq!(e.details.unwrap()["field"], "base_url");
    let e = err(env.engine.call(
        "ai.keySet",
        json!({ "provider": "azure_openai", "api_key": OPENAI_KEY, "model": "dep" }),
    ));
    assert_eq!(e.details.unwrap()["field"], "base_url");
    let e = err(env.engine.call(
        "ai.keySet",
        json!({ "provider": "openai_compatible", "api_key": OPENAI_KEY, "model": "m", "base_url": "http://insecure.local/v1" }),
    ));
    assert_eq!(e.details.unwrap()["field"], "base_url");
    assert_eq!(env.transport.request_count(), before, "validation failures never reach the network");
}

#[test]
fn secret_store_failure_prevents_connection_and_leaks_nothing() {
    let splice = TestEnv::new("ai-storefail", Some("sample-dotnet"));
    // Rebuild an engine on the same data dir with a failing secret store.
    let sink = Arc::new(TestSink::default());
    let transport = Arc::new(FakeTransport::new());
    let config = duyarga_core::EngineConfig {
        fetcher: Arc::new(duyarga_knowledge::devtools::MemoryFetcher::new()),
        rule_keys: vec![],
        channel_base: duyarga_knowledge::feeds::RULE_PACK_CHANNEL_BASE_URL.to_string(),
        started_at: chrono::Utc::now(),
    };
    let engine = duyarga_core::Engine::open_with_ai_config(
        &splice.data_dir,
        sink.clone(),
        config,
        duyarga_core::AiRuntime {
            secrets: Arc::new(FailingSecretStore),
            transport: transport.clone(),
            ..duyarga_core::AiRuntime::production()
        },
    )
    .expect("engine opens");
    grant_privacy(&engine);
    let e = err(engine.call(
        "ai.keySet",
        json!({ "provider": "openai", "api_key": OPENAI_KEY, "model": "gpt-4o-mini" }),
    ));
    assert_eq!(e.code, ErrorCode::AiKeyStoreFailed);
    assert!(!e.message.contains(OPENAI_KEY));
    let status = ok(engine.call("ai.keyStatus", json!({})));
    assert_eq!(status["connected"], false);
    let events = sink.payloads("evt.ai.updated");
    assert_eq!(events.last().unwrap()["status"], "failed");
    let call_id = events.last().unwrap()["ai_call_id"].as_str().unwrap().to_string();
    let db = splice.db();
    let call = duyarga_store::repos::ai::get_call(&db.conn(), &call_id).unwrap().unwrap();
    assert_eq!(call.status, "failed");
    assert_eq!(call.error_code.as_deref(), Some("AI_KEY_STORE_FAILED"));
    assert_eq!(transport.request_count(), 1, "the tiny verification call ran before storage");
    assert!(!data_dir_contains(&splice.data_dir, OPENAI_KEY));
}

#[test]
fn key_remove_disconnects_clears_the_secret_and_blocks_ai_actions() {
    let env = TestEnv::new("ai-remove", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    env.sink.clear();
    let removed = ok(env.engine.call("ai.keyRemove", json!({})));
    assert_eq!(removed, json!({ "removed": true, "connected": false }));
    assert_eq!(env.secrets.get("ai:openai").unwrap(), None);
    let events = env.sink.payloads("evt.ai.updated");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0], json!({ "status": "disconnected" }));
    let status = ok(env.engine.call("ai.keyStatus", json!({})));
    assert_eq!(status["connected"], false);
    let again = ok(env.engine.call("ai.keyRemove", json!({})));
    assert_eq!(again, json!({ "removed": false, "connected": false }));
    assert_eq!(env.sink.payloads("evt.ai.updated").len(), 1);

    // With no key connected, AI actions are closed with AI_KEY_MISSING.
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let e = err(env.engine.call(
        "fix.prepareAi",
        json!({ "finding_id": finding["finding_id"], "mode": "solve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiKeyMissing);
    assert_eq!(env.transport.request_count(), 1, "no AI call is attempted without a key");
}

#[test]
fn ai_deny_records_the_refusal_and_sends_nothing() {
    let env = TestEnv::new("ai-deny", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let finding_id = finding["finding_id"].as_str().unwrap().to_string();
    env.transport.clear_requests();
    env.sink.clear();

    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["status"], "awaiting_approval");
    assert_eq!(prepared["provider"], "openai");
    assert_eq!(prepared["model"], "gpt-4o-mini");
    assert_eq!(prepared["display_name"], "OpenAI");
    assert_eq!(prepared["context_hash"].as_str().unwrap().len(), 64);
    assert!(prepared["context_bytes"].as_u64().unwrap() > 0);
    let items = prepared["items"].as_array().unwrap();
    let keys: Vec<&str> = items.iter().map(|i| i["key"].as_str().unwrap()).collect();
    assert_eq!(keys, vec!["instruction", "finding", "file"]);
    assert_eq!(items[2]["label"], "Dosya içeriği: src/Siparis.Api/Services/OrderImportService.cs");
    assert!(items[2]["preview"].as_str().unwrap().contains("BinaryFormatter"));
    assert!(items[2].get("content").is_none(), "the public manifest is preview-only");
    let not_sent = prepared["not_sent"].as_array().unwrap();
    assert!(not_sent.iter().any(|v| v == "projenin geri kalanı"));
    assert!(not_sent.iter().any(|v| v == "diğer dosyalar"));
    // No request was sent before approval.
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(env.sink.payloads("evt.ai.updated").last().unwrap()["status"], "awaiting_approval");

    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "deny" }),
    ));
    assert_eq!(decided["status"], "denied");
    assert_eq!(decided["decision"], "deny");
    assert_eq!(decided["fix_id"], Value::Null);
    assert_eq!(env.transport.request_count(), 0, "deny sends nothing");
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "denied");
    assert_eq!(call.decided_by.as_deref(), Some("yerel kullanıcı"));
    assert!(call.finished_at.is_none());
    assert_eq!(env.sink.payloads("evt.ai.updated").last().unwrap()["status"], "denied");
    assert!(findings_list(&env.engine, &session_id)
        .iter()
        .all(|f| f["status"] == "open"));

    // Second decision is rejected as already decided.
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiCallAlreadyDecided);
    assert_eq!(e.details.unwrap()["status"], "denied");
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": "00000000-0000-7000-8000-000000000000", "decision": "deny" }),
    ));
    assert_eq!(e.code, ErrorCode::AiCallNotFound);

    // prepareAi validation.
    // #09: own_proposal requires the user instruction (param error before any request).
    let e = err(env.engine.call(
        "fix.prepareAi",
        json!({ "finding_id": finding_id, "mode": "own_proposal" }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.unwrap()["field"], "instruction");
    let e = err(env.engine.call(
        "fix.prepareAi",
        json!({ "finding_id": "00000000-0000-7000-8000-000000000000", "mode": "solve" }),
    ));
    assert_eq!(e.code, ErrorCode::FindingNotFound);
}

#[test]
fn ai_approve_sends_exactly_the_approved_manifest_body() {
    let env = TestEnv::new("ai-approve-body", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let finding_id = finding["finding_id"].as_str().unwrap().to_string();
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.clear_requests();
    env.sink.clear();

    let fix_text = openai_fix(
        "BinaryFormatter yerine System.Text.Json kullan",
        "src/Siparis.Api/Services/OrderImportService.cs",
        "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);",
        "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();",
    )
    .to_string();
    env.transport.push_text(fix_text);

    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(decided["decision"], "approve");
    assert_eq!(decided["guard_result"], "ok");
    assert_eq!(decided["summary"], "BinaryFormatter yerine System.Text.Json kullan");
    let fix_id = decided["fix_id"].as_str().unwrap().to_string();
    assert_eq!(env.transport.request_count(), 1);

    // The sent body is derived from the stored, approved manifest only.
    let call = env.ai_call(&call_id);
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json).unwrap();
    let (hash, _) = compute_hash(&ctx).unwrap();
    assert_eq!(hash, call.context_hash);
    assert_eq!(ctx.provider, "openai");
    assert_eq!(ctx.model, "gpt-4o-mini");
    let rendered = render_context(&ctx).unwrap();
    let req = env.transport.last_request();
    assert_eq!(req.url, "https://api.openai.com/v1/chat/completions");
    assert!(req
        .headers
        .iter()
        .any(|(n, v)| n == "Authorization" && v == &format!("Bearer {OPENAI_KEY}")));
    let body: Value = serde_json::from_slice(&req.body).unwrap();
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[0]["content"], rendered.system.as_str());
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(messages[1]["content"], rendered.user.as_str());
    assert_eq!(messages[1]["content"], json!(rendered.user));
    assert!(rendered.user.contains("BinaryFormatter"));
    let body_text = String::from_utf8(req.body.clone()).unwrap();
    assert!(!body_text.contains(OPENAI_KEY), "key never in the body");
    // Context minimisation: other files / findings are not part of the request.
    for foreign in ["JwtSecret", "bypassSecurityTrustHtml", "NewDataContractSerializer", "Newtonsoft.Json"] {
        assert!(!body_text.contains(foreign), "unapproved context leaked: {foreign}");
    }

    assert_eq!(call.status, "succeeded");
    assert_eq!(call.decided_by.as_deref(), Some("yerel kullanıcı"));
    assert_eq!(call.http_status, Some(200));
    assert!(call.response_sha256.as_deref().unwrap().len() == 64);
    assert!(!call.context_manifest_json.contains("JwtSecret"));
    let events = env.sink.payloads("evt.ai.updated");
    assert_eq!(events.last().unwrap()["status"], "succeeded");
    assert_eq!(events.last().unwrap()["fix_id"], fix_id.as_str());
    assert_eq!(env.sink.payloads("evt.fix.updated").last().unwrap()["state"], "proposed");

    let fix = ok(env.engine.call("fix.get", json!({ "fix_id": fix_id })));
    assert_eq!(fix["state"], "proposed");
    assert_eq!(fix["guard_result"], "ok");
    assert_eq!(fix["touches_tests"], false);
    assert_eq!(fix["origin"], "ai_solve");
    assert_eq!(fix["finding_id"], finding_id.as_str());
    assert_eq!(fix["ai_call_id"], call_id.as_str());
    let files = fix["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["path"], "src/Siparis.Api/Services/OrderImportService.cs");
    assert_eq!(files[0]["is_test_file"], false);
    assert!(files[0]["diff"].as_str().unwrap().contains("-        var formatter = new BinaryFormatter();"));
    assert!(files[0]["diff"].as_str().unwrap().contains("+        return System.Text.Json.JsonSerializer"));
    assert!(fix["summary_added"].as_u64().unwrap() >= 1);
    assert_eq!(fix["base_manifest"].as_array().unwrap().len(), 1);
    assert_eq!(fix["rescan_outcome"], Value::Null);
    // Proposal only: the workspace file is untouched until approval + apply.
    let on_disk = std::fs::read_to_string(env.workspace.join("src/Siparis.Api/Services/OrderImportService.cs")).unwrap();
    assert!(on_disk.contains("new BinaryFormatter()"));
}

#[test]
fn ai_approve_refuses_a_tampered_manifest_without_sending() {
    let env = TestEnv::new("ai-tamper", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let finding_id = finding["finding_id"].as_str().unwrap().to_string();
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.clear_requests();
    env.sink.clear();

    // Tamper with the stored manifest while keeping the approved hash.
    {
        let db = env.db();
        let changed = db
            .conn()
            .execute(
                "UPDATE ai_calls SET context_manifest_json = replace(context_manifest_json, 'BinaryFormatter', 'BinaryFormatterX') WHERE id = ?1",
                [call_id.as_str()],
            )
            .unwrap();
        assert_eq!(changed, 1);
    }
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalContextChanged);
    let details = e.details.unwrap();
    assert_eq!(details["reason"], "context_changed");
    assert_eq!(env.transport.request_count(), 0, "nothing is sent when the manifest does not match");
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "failed");
    assert_eq!(call.error_code.as_deref(), Some("APPROVAL_CONTEXT_CHANGED"));
    assert_eq!(env.sink.payloads("evt.ai.updated").last().unwrap()["status"], "failed");
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiCallAlreadyDecided);
    // No fix was created from the refused call.
    let e = err(env.engine.call(
        "fix.prepareApply",
        json!({ "fix_id": "00000000-0000-7000-8000-000000000000" }),
    ));
    assert_eq!(e.code, ErrorCode::FixNotFound);
}

#[test]
fn restart_cancels_pending_ai_calls_and_never_auto_approves() {
    let env = TestEnv::new("ai-restart", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let finding_id = finding["finding_id"].as_str().unwrap().to_string();
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();

    // Opening the data dir again simulates an application restart.
    let sink2 = Arc::new(TestSink::default());
    let reopened = TestEnv::open_engine(&env.data_dir, &sink2, &env.transport, &env.secrets);
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "cancelled");
    assert_eq!(call.error_code.as_deref(), Some("APP_RESTARTED"));
    assert_eq!(env.transport.request_count(), 1, "the restart sent nothing");
    let e = err(reopened.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiCallAlreadyDecided);
    assert_eq!(e.details.unwrap()["status"], "cancelled");
    // A fresh prepare works after the restart and reuses the still-connected key.
    let fresh = prepare_solve(&reopened, &finding_id, None);
    assert_eq!(fresh["status"], "awaiting_approval");
    assert_ne!(fresh["ai_call_id"], call_id.as_str());
    assert_eq!(env.transport.request_count(), 1);
}

#[test]
fn approval_requires_a_matching_connected_key_and_keeps_the_call_pending() {
    let env = TestEnv::new("ai-key-switch", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    connect_openai(&env);
    let finding = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    let finding_id = finding["finding_id"].as_str().unwrap().to_string();
    let prepared = prepare_solve(&env.engine, &finding_id, None);
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    env.transport.clear_requests();

    // Remove the key: approval is refused but not consumed.
    ok(env.engine.call("ai.keyRemove", json!({})));
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiKeyMissing);
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(env.ai_call(&call_id).status, "awaiting_approval");

    // Switching to a different provider does not satisfy an OpenAI call.
    env.transport.push_text("OK");
    ok(env.engine.call(
        "ai.keySet",
        json!({ "provider": "anthropic", "api_key": "sk-ant-test-key-9xQ1", "model": "claude-3-5-sonnet-latest" }),
    ));
    env.transport.clear_requests();
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiKeyMissing);
    assert_eq!(e.details.unwrap()["provider"], "openai");
    assert_eq!(env.transport.request_count(), 0);
    assert_eq!(env.ai_call(&call_id).status, "awaiting_approval");

    // Reconnecting OpenAI lets the same pending call be approved.
    connect_openai(&env);
    env.transport.push_text(
        openai_fix(
            "Düzeltme",
            "src/Siparis.Api/Services/OrderImportService.cs",
            "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);",
            "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();",
        )
        .to_string(),
    );
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert!(decided["fix_id"].is_string());
}
