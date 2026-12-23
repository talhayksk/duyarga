//! duyarga-ai unit tests: canonical hash, key masking/validation, provider
//! request/response mapping, transport error mapping, context manifest.

use duyarga_ai::canonical::{canonical_json, hash_canonical, sha256_hex};
use duyarga_ai::context::{
    build_item, compute_hash, context_document, public_items, render_context, verify_manifest,
    StoredContext, CONTEXT_SCHEMA,
};
use duyarga_ai::provider::{
    auth_header, build_http_request, catalog, parse_response, validate_base_url, validate_model,
};
use duyarga_ai::secret::{mask_key, validate_api_key, MemorySecretStore, SecretStore};
use duyarga_ai::transport::{
    execute, AiHttpRequest, AiHttpResponse, AiTransport, AiTransportError, AiTransportErrorKind,
};
use duyarga_ai::{AiErrorKind, RenderedContext};
use duyarga_contract::vocab::AiProvider;
use serde_json::{json, Value};
use std::sync::Mutex;

#[test]
fn canonical_json_sorts_keys_and_rejects_floats() {
    let a = json!({ "b": 1, "a": { "z": [true, null, "x"], "m": "ğ" } });
    let b = json!({ "a": { "m": "ğ", "z": [true, null, "x"] }, "b": 1 });
    assert_eq!(canonical_json(&a).unwrap(), canonical_json(&b).unwrap());
    let canonical = canonical_json(&a).unwrap();
    assert_eq!(canonical, r#"{"a":{"m":"ğ","z":[true,null,"x"]},"b":1}"#);
    assert_eq!(hash_canonical(&a).unwrap(), sha256_hex(canonical.as_bytes()));
    assert_eq!(hash_canonical(&a).unwrap(), hash_canonical(&b).unwrap());
    // Arrays keep their order.
    assert_eq!(canonical_json(&json!([3, 1, 2])).unwrap(), "[3,1,2]");
    // Floats are outside the supported canonical subset.
    assert!(canonical_json(&json!({ "x": 1.5 })).is_err());
}

#[test]
fn key_masking_and_validation_never_echo_the_key() {
    assert_eq!(mask_key("sk-abcdefgh7kQ2"), "••••••••7kQ2");
    assert_eq!(mask_key("short"), "••••••••hort");
    assert_eq!(mask_key("abcd"), "••••••••");
    assert!(validate_api_key("sk-proj-12345678").is_ok());
    let err = validate_api_key("short").unwrap_err();
    assert_eq!(err.kind, AiErrorKind::Validation);
    assert!(!err.message.contains("short"));
    assert!(validate_api_key("sk-has space-1234").is_err());
    assert!(validate_api_key("sk-türkçe-key-1234").is_err());
}

#[test]
fn catalog_exposes_the_five_providers() {
    let specs = catalog();
    let ids: Vec<&str> = specs.iter().map(|s| s.provider.as_str()).collect();
    assert_eq!(ids, vec!["openai", "anthropic", "gemini", "azure_openai", "openai_compatible"]);
    assert_eq!(specs[0].display_name, "OpenAI");
    assert_eq!(specs[2].display_name, "Google Gemini");
    assert!(specs.iter().all(|s| s.needs_model));
    let base_required: Vec<&str> = specs.iter().filter(|s| s.needs_base_url).map(|s| s.provider.as_str()).collect();
    assert_eq!(base_required, vec!["azure_openai", "openai_compatible"]);
}

#[test]
fn base_url_and_model_validation() {
    assert!(validate_base_url(AiProvider::OpenAi, None).unwrap().is_none());
    assert!(validate_base_url(AiProvider::OpenAi, Some("https://api.openai.com/v1")).is_err());
    assert!(validate_base_url(AiProvider::AzureOpenAi, None).is_err());
    assert!(validate_base_url(AiProvider::AzureOpenAi, Some("http://x.openai.azure.com")).is_err());
    assert!(validate_base_url(AiProvider::OpenAiCompatible, Some("https://user:pw@host/v1")).is_err());
    assert!(validate_base_url(AiProvider::OpenAiCompatible, Some("https://host/v1?x=1")).is_err());
    assert_eq!(
        validate_base_url(AiProvider::OpenAiCompatible, Some("https://llm.example.com/v1/")).unwrap(),
        Some("https://llm.example.com/v1".to_string())
    );
    assert!(validate_model("gpt-4o-mini").is_ok());
    assert!(validate_model("models/gemini-2.0-flash").is_err());
    assert!(validate_model("").is_err());
    assert!(validate_model(&"a".repeat(201)).is_err());
}

fn rendered() -> RenderedContext {
    RenderedContext {
        system: "system rule".into(),
        user: "user body".into(),
    }
}

#[test]
fn provider_requests_use_documented_endpoints_and_auth_headers() {
    let openai = build_http_request(AiProvider::OpenAi, "gpt-4o-mini", None, &rendered()).unwrap();
    assert_eq!(openai.url, "https://api.openai.com/v1/chat/completions");
    let body: Value = serde_json::from_slice(&openai.body).unwrap();
    assert_eq!(body["model"], "gpt-4o-mini");
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][1]["content"], "user body");
    assert_eq!(openai.timeout_secs, 120);
    assert_eq!(openai.max_response_bytes, 128 * 1024);
    assert_eq!(auth_header(AiProvider::OpenAi, "k").0, "Authorization");

    let azure = build_http_request(
        AiProvider::AzureOpenAi,
        "deploy-1",
        Some("https://res.openai.azure.com"),
        &rendered(),
    )
    .unwrap();
    assert_eq!(
        azure.url,
        "https://res.openai.azure.com/openai/deployments/deploy-1/chat/completions?api-version=2024-10-21"
    );
    assert_eq!(auth_header(AiProvider::AzureOpenAi, "k"), ("api-key".to_string(), "k".to_string()));

    let compat = build_http_request(
        AiProvider::OpenAiCompatible,
        "local-model",
        Some("https://llm.internal.example/v1"),
        &rendered(),
    )
    .unwrap();
    assert_eq!(compat.url, "https://llm.internal.example/v1/chat/completions");

    let anthropic = build_http_request(AiProvider::Anthropic, "claude-3-5-sonnet-latest", None, &rendered()).unwrap();
    assert_eq!(anthropic.url, "https://api.anthropic.com/v1/messages");
    assert!(anthropic.headers.iter().any(|(n, v)| n == "anthropic-version" && v == "2023-06-01"));
    let body: Value = serde_json::from_slice(&anthropic.body).unwrap();
    assert_eq!(body["system"], "system rule");
    assert_eq!(body["max_tokens"], 4096);
    assert_eq!(body["messages"][0]["content"], "user body");
    assert_eq!(auth_header(AiProvider::Anthropic, "k").0, "x-api-key");

    let gemini = build_http_request(AiProvider::Gemini, "gemini-2.0-flash", None, &rendered()).unwrap();
    assert_eq!(
        gemini.url,
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:generateContent"
    );
    let body: Value = serde_json::from_slice(&gemini.body).unwrap();
    assert_eq!(body["contents"][0]["parts"][0]["text"], "user body");
    assert_eq!(body["systemInstruction"]["parts"][0]["text"], "system rule");
    assert_eq!(auth_header(AiProvider::Gemini, "k").0, "x-goog-api-key");
}

#[test]
fn provider_responses_parse_and_content_filters_are_detected() {
    let openai = br#"{"choices":[{"message":{"role":"assistant","content":"hello"},"finish_reason":"stop"}]}"#;
    assert_eq!(parse_response(AiProvider::OpenAi, openai).unwrap(), "hello");
    let filtered = br#"{"choices":[{"finish_reason":"content_filter","message":{"content":""}}]}"#;
    assert_eq!(parse_response(AiProvider::OpenAi, filtered).unwrap_err().kind, AiErrorKind::ContentFilter);
    let anthropic = br#"{"content":[{"type":"text","text":"part1"},{"type":"text","text":" part2"}],"stop_reason":"end_turn"}"#;
    assert_eq!(parse_response(AiProvider::Anthropic, anthropic).unwrap(), "part1 part2");
    let refusal = br#"{"content":[],"stop_reason":"refusal"}"#;
    assert_eq!(parse_response(AiProvider::Anthropic, refusal).unwrap_err().kind, AiErrorKind::ContentFilter);
    let gemini = br#"{"candidates":[{"content":{"parts":[{"text":"ok"}]},"finishReason":"STOP"}]}"#;
    assert_eq!(parse_response(AiProvider::Gemini, gemini).unwrap(), "ok");
    let blocked = br#"{"promptFeedback":{"blockReason":"SAFETY"}}"#;
    assert_eq!(parse_response(AiProvider::Gemini, blocked).unwrap_err().kind, AiErrorKind::ContentFilter);
    let safety = br#"{"candidates":[{"finishReason":"SAFETY"}]}"#;
    assert_eq!(parse_response(AiProvider::Gemini, safety).unwrap_err().kind, AiErrorKind::ContentFilter);
    assert_eq!(parse_response(AiProvider::OpenAi, b"not json").unwrap_err().kind, AiErrorKind::BadResponse);
    assert_eq!(
        parse_response(AiProvider::OpenAi, br#"{"choices":[]}"#).unwrap_err().kind,
        AiErrorKind::BadResponse
    );
}

#[derive(Debug, Clone, PartialEq)]
enum Reply {
    Response(u16, Vec<u8>),
    Error(AiTransportErrorKind, String),
}

struct FakeTransport {
    reply: Mutex<Reply>,
    requests: Mutex<Vec<AiHttpRequest>>,
}

impl FakeTransport {
    fn new(reply: Reply) -> Self {
        Self {
            reply: Mutex::new(reply),
            requests: Mutex::new(Vec::new()),
        }
    }
}

impl AiTransport for FakeTransport {
    fn send(&self, request: &AiHttpRequest) -> Result<AiHttpResponse, AiTransportError> {
        self.requests.lock().unwrap().push(request.clone());
        match self.reply.lock().unwrap().clone() {
            Reply::Response(status, body) => Ok(AiHttpResponse { status, body }),
            Reply::Error(kind, message) => Err(AiTransportError::new(kind, message)),
        }
    }
}

fn request() -> AiHttpRequest {
    build_http_request(AiProvider::OpenAi, "gpt-4o-mini", None, &rendered()).unwrap()
}

#[test]
fn execute_maps_provider_and_transport_failures_to_typed_errors() {
    let ok_body = br#"{"choices":[{"message":{"content":"hi"},"finish_reason":"stop"}]}"#.to_vec();
    let t = FakeTransport::new(Reply::Response(200, ok_body.clone()));
    let sent = execute(&t, &request(), AiProvider::OpenAi, "sk-secret-key").unwrap();
    assert_eq!(sent.http_status, Some(200));
    assert_eq!(sent.text, "hi");
    assert_eq!(sent.body_sha256, sha256_hex(&ok_body));

    let t = FakeTransport::new(Reply::Response(401, b"{}".to_vec()));
    let err = execute(&t, &request(), AiProvider::OpenAi, "sk-secret-key").unwrap_err();
    assert_eq!(err.kind, AiErrorKind::AuthFailed);
    assert_eq!(err.provider_status, Some(401));
    assert!(!err.message.contains("sk-secret-key"));

    let t = FakeTransport::new(Reply::Response(429, b"{}".to_vec()));
    let err = execute(&t, &request(), AiProvider::OpenAi, "sk-secret-key").unwrap_err();
    assert_eq!(err.kind, AiErrorKind::RateLimited);
    assert!(err.retryable);

    let t = FakeTransport::new(Reply::Response(503, b"down".to_vec()));
    let err = execute(&t, &request(), AiProvider::OpenAi, "sk-secret-key").unwrap_err();
    assert_eq!(err.kind, AiErrorKind::BadResponse);
    assert_eq!(err.provider_status, Some(503));
    assert!(err.retryable);

    let t = FakeTransport::new(Reply::Error(AiTransportErrorKind::Timeout, "timed out".into()));
    let err = execute(&t, &request(), AiProvider::OpenAi, "sk-secret-key").unwrap_err();
    assert_eq!(err.kind, AiErrorKind::Timeout);

    let t = FakeTransport::new(Reply::Error(
        AiTransportErrorKind::Offline,
        "connect failed with header sk-secret-key".into(),
    ));
    let err = execute(&t, &request(), AiProvider::OpenAi, "sk-secret-key").unwrap_err();
    assert_eq!(err.kind, AiErrorKind::Offline);
    assert!(!err.message.contains("sk-secret-key"), "the API key must be redacted from errors");
    assert!(err.message.contains("••••••••"));

    let t = FakeTransport::new(Reply::Response(200, b"{}".to_vec()));
    let err = execute(&t, &request(), AiProvider::OpenAi, "sk-secret-key").unwrap_err();
    assert_eq!(err.kind, AiErrorKind::BadResponse);
}

fn sample_context() -> StoredContext {
    StoredContext {
        schema: CONTEXT_SCHEMA.to_string(),
        provider: "openai".to_string(),
        model: "gpt-4o-mini".to_string(),
        request_kind: "finding_fix".to_string(),
        items: vec![
            build_item("instruction", "Talimat", "system", "only json"),
            build_item("finding", "Bulgu bilgisi", "finding", "{\"rule_id\":\"DUY-NET-001\"}"),
            build_item("file", "Dosya içeriği: src/a.cs", "file", "class A {}"),
        ],
        not_sent: vec!["projenin geri kalanı".to_string()],
    }
}

#[test]
fn context_hash_is_stable_and_tampering_is_detected() {
    let ctx = sample_context();
    let (hash, bytes) = compute_hash(&ctx).unwrap();
    assert_eq!(hash.len(), 64);
    assert_eq!(compute_hash(&ctx).unwrap().0, hash);
    assert!(bytes > 0);
    assert!(verify_manifest(&ctx, &hash).is_ok());

    // Tampered content with a stale item hash fails item verification.
    let mut tampered = ctx.clone();
    tampered.items[2].content.push_str("// evil");
    assert!(verify_manifest(&tampered, &hash).is_err());

    // Tampered content with recomputed item hash still fails the context hash.
    tampered.items[2].sha256 = sha256_hex(tampered.items[2].content.as_bytes());
    tampered.items[2].bytes = tampered.items[2].content.len() as u32;
    assert!(verify_manifest(&tampered, &hash).is_err());

    // Wrong approved hash is refused.
    assert!(verify_manifest(&ctx, &"0".repeat(64)).is_err());
}

#[test]
fn byok_manifest_hash_is_unchanged_by_the_string_provider_type() {
    // #33: `StoredContext.provider` is now a wire string. This digest was
    // computed from the pre-change manifest (provider serialized as "openai");
    // it must stay byte-identical so existing BYOK `context_hash` values
    // (and approvals tied to them) remain valid.
    let ctx = sample_context();
    let (hash, bytes) = compute_hash(&ctx).unwrap();
    assert_eq!(hash, "0c36e8dc28de624043b7a71a9036f2ba1f28bf6adcc3f14da4176b075e8f60f4");
    assert!(bytes > 0);
    let doc = context_document(&ctx);
    assert_eq!(doc["provider"], "openai");
}

#[test]
fn context_rendering_contains_only_manifest_items_and_hides_content_in_public_view() {
    let ctx = sample_context();
    let rendered = render_context(&ctx).unwrap();
    assert_eq!(rendered.system, "only json");
    assert!(rendered.user.contains("[Bulgu bilgisi]\n{\"rule_id\":\"DUY-NET-001\"}"));
    assert!(rendered.user.contains("[Dosya içeriği: src/a.cs]\nclass A {}"));
    assert!(!rendered.user.contains("only json"));

    let public = public_items(&ctx);
    assert_eq!(public.len(), 3);
    assert_eq!(public[2].key, "file");
    assert_eq!(public[2].label, "Dosya içeriği: src/a.cs");
    // Long content is previewed only (public view never carries the full body field).
    let long = build_item("file", "Dosya", "file", &"x".repeat(1000));
    assert!(long.preview.chars().count() <= 401);
    assert_eq!(long.bytes, 1000);
    let public_long = public_items(&StoredContext {
        items: vec![long],
        ..sample_context()
    });
    assert!(public_long[0].truncated);
}

#[test]
fn memory_secret_store_is_used_for_tests() {
    let store = MemorySecretStore::new();
    assert_eq!(store.get("ai:openai").unwrap(), None);
    store.set("ai:openai", "sk-test-123456").unwrap();
    assert_eq!(store.get("ai:openai").unwrap().as_deref(), Some("sk-test-123456"));
    assert!(store.contains("ai:openai"));
    store.delete("ai:openai").unwrap();
    assert_eq!(store.get("ai:openai").unwrap(), None);
}
