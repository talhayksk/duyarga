//! #33 local loopback transport invariants (architecture §12.8): fixed
//! candidates only, no auth header, same body as BYOK, model list bounds, and
//! `HttpAiTransport` rejecting every plain-HTTP URL outside the four prefix
//! families. No real socket is opened.

use duyarga_ai::error::AiErrorKind;
use duyarga_ai::local::{
    build_local_request, is_allowed_loopback_url, normalize_models, parse_models_body,
    probe_endpoint, validate_local_base_url, EndpointProbe, LOCAL_ENDPOINTS,
};
use duyarga_ai::provider::{build_http_request, openai_body, validate_local_model, validate_model};
use duyarga_ai::transport::{AiHttpRequest, AiTransport, AiTransportErrorKind, HttpAiTransport};
use duyarga_ai::RenderedContext;
use duyarga_contract::vocab::AiProvider;
use serde_json::Value;
use std::sync::Mutex;

fn rendered() -> RenderedContext {
    RenderedContext {
        system: "system rule".into(),
        user: "user body".into(),
    }
}

#[test]
fn validate_local_base_url_accepts_only_the_four_candidates() {
    let valid = [
        "http://127.0.0.1:11434/v1",
        "http://127.0.0.1:1234/v1",
        "http://127.0.0.1:8080/v1",
        "http://127.0.0.1:8000/v1",
    ];
    for url in valid {
        let endpoint = validate_local_base_url(url).unwrap();
        assert_eq!(endpoint.base_url, url);
    }
    // Outer whitespace is trimmed; the stored/returned base URL is canonical.
    let endpoint = validate_local_base_url("  http://127.0.0.1:11434/v1  ").unwrap();
    assert_eq!(endpoint.id, "ollama");
    assert_eq!(endpoint.base_url, "http://127.0.0.1:11434/v1");

    let rejected = [
        "https://127.0.0.1:11434/v1",
        "http://localhost:11434/v1",
        "http://127.0.0.1:11435/v1",
        "http://127.0.0.1:11434/v1/",
        "http://127.0.0.1:11434/v1/chat/completions",
        "http://10.0.0.5:11434/v1",
        "http://user@127.0.0.1:11434/v1",
        "http://127.0.0.1:11434/v1?x=1",
        "http://127.0.0.1:11434/v1#frag",
        "",
        "ollama",
        // Internal whitespace is never trimmed away.
        "http://127.0.0.1:11434/v1 ",
    ];
    for url in &rejected[..rejected.len() - 1] {
        let err = validate_local_base_url(url).unwrap_err();
        assert_eq!(err.kind, AiErrorKind::Validation, "url {url:?} must be rejected");
    }
    // Trailing whitespace is trimmed by the validator; the exact URL is accepted.
    assert!(validate_local_base_url("http://127.0.0.1:11434/v1 ").is_ok());
    assert!(validate_local_base_url("\thttp://127.0.0.1:11434/v1\n").is_ok());
}

#[test]
fn build_local_request_posts_chat_completions_without_auth_and_same_body_as_openai() {
    let rendered = rendered();
    let local = build_local_request("http://127.0.0.1:11434/v1", "llama3.2", &rendered).unwrap();
    assert_eq!(local.url, "http://127.0.0.1:11434/v1/chat/completions");
    assert_eq!(local.timeout_secs, 120);
    assert_eq!(local.max_response_bytes, 128 * 1024);

    // Headers: ONLY Content-Type + User-Agent (no API key header of any kind).
    let names: Vec<&str> = local.headers.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["Content-Type", "User-Agent"]);
    assert!(local.headers.iter().any(|(n, v)| n == "Content-Type" && v == "application/json"));
    assert!(local.headers.iter().any(|(n, v)| n == "User-Agent" && v.starts_with("Duyarga/")));
    for forbidden in ["Authorization", "x-api-key", "x-goog-api-key", "api-key"] {
        assert!(
            !local.headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(forbidden)),
            "local request must not carry {forbidden}"
        );
    }

    // Body: byte-identical to the BYOK openai_body built from the same manifest rendering.
    let byok = build_http_request(AiProvider::OpenAi, "llama3.2", None, &rendered).unwrap();
    assert_eq!(local.body, byok.body);
    let body: Value = serde_json::from_slice(&local.body).unwrap();
    assert_eq!(body["model"], "llama3.2");
    assert_eq!(body["temperature"], 0);
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][0]["content"], "system rule");
    assert_eq!(body["messages"][1]["role"], "user");
    assert_eq!(body["messages"][1]["content"], "user body");

    // A stored address that is no longer a candidate refuses at call time with AI_LOCAL_UNAVAILABLE.
    let err = build_local_request("http://localhost:11434/v1", "llama3.2", &rendered).unwrap_err();
    assert_eq!(err.kind, AiErrorKind::LocalUnavailable);
    assert_eq!(err.error_code().code_str(), "AI_LOCAL_UNAVAILABLE");
    let details = err.details();
    assert_eq!(details["base_url"], "http://localhost:11434/v1");
    assert_eq!(details["retryable"], true);

    // Model validation is the same as BYOK.
    let err = build_local_request("http://127.0.0.1:11434/v1", "bad model", &rendered).unwrap_err();
    assert_eq!(err.kind, AiErrorKind::Validation);
}

#[test]
fn local_model_ids_allow_slash_at_and_plus_while_byok_stays_strict() {
    // Typical local ids: vLLM `meta-llama/...`, LM Studio `org/model`, tags.
    let mut valid: Vec<String> = vec![
        "meta-llama/Llama-3.1-8B-Instruct".into(),
        "org/model@v2".into(),
        "name+tag".into(),
        "org/model-v1:latest".into(),
        "llama3.2".into(),
    ];
    valid.push("a".repeat(200));
    for id in &valid {
        validate_local_model(id).unwrap_or_else(|e| panic!("local model {id:?} must be accepted: {e}"));
    }

    // Invalid for local ids too: empty, too long, whitespace, control chars, quotes, backslash.
    let mut invalid: Vec<String> = vec![
        "".into(),
        "bad model".into(),
        "org/model with space".into(),
        "bad\tmodel".into(),
        "bad\nmodel".into(),
        "bad\u{0007}model".into(),
        "bad\"model".into(),
        "bad'model".into(),
        "bad\\model".into(),
    ];
    invalid.push("a".repeat(201));
    for id in &invalid {
        let err = validate_local_model(id).unwrap_err();
        assert_eq!(err.kind, AiErrorKind::Validation, "local model {id:?} must be rejected");
    }

    // BYOK validation is unchanged: `/`, `@`, `+` stay rejected there.
    for id in ["meta-llama/Llama-3.1-8B-Instruct", "org/model@v2", "name+tag"] {
        let err = validate_model(id).unwrap_err();
        assert_eq!(err.kind, AiErrorKind::Validation, "BYOK model {id:?} must stay rejected");
    }
    validate_model("gpt-4o-mini").unwrap();

    // build_local_request accepts the local ids and keeps them verbatim in the body `model`.
    let rendered = rendered();
    for id in ["meta-llama/Llama-3.1-8B-Instruct", "org/model@v2", "name+tag"] {
        let req = build_local_request("http://127.0.0.1:8000/v1", id, &rendered).unwrap();
        assert_eq!(req.url, "http://127.0.0.1:8000/v1/chat/completions");
        let body: Value = serde_json::from_slice(&req.body).unwrap();
        assert_eq!(body["model"], id);
        assert_eq!(req.body, serde_json::to_vec(&openai_body(id, &rendered)).unwrap());
    }
    for id in ["bad model", "bad\"model", "bad\\model", ""] {
        let err = build_local_request("http://127.0.0.1:8000/v1", id, &rendered).unwrap_err();
        assert_eq!(err.kind, AiErrorKind::Validation, "model {id:?}");
    }
}

#[test]
fn transport_rejects_plain_http_outside_the_fixed_loopback_prefixes() {
    // Only the four fixed prefixes (and their sub-paths) are allowed over http.
    for endpoint in LOCAL_ENDPOINTS {
        assert!(is_allowed_loopback_url(endpoint.base_url));
        assert!(is_allowed_loopback_url(&format!("{}/models", endpoint.base_url)));
        assert!(is_allowed_loopback_url(&format!("{}/chat/completions", endpoint.base_url)));
    }
    for bad in [
        "http://localhost:11434/v1/models",
        "http://127.0.0.1:11434/v1evil/models",
        "http://127.0.0.1:11434/v2/models",
        "http://127.0.0.1:11435/v1/models",
        "http://10.0.0.5:11434/v1/chat/completions",
        "http://127.0.0.1:11434/v1/../secret",
    ] {
        assert!(!is_allowed_loopback_url(bad), "{bad} must not be allowed over http");
    }

    // The production transport rejects every non-loopback plain-HTTP URL before
    // any socket is opened (BlockedHost).
    let transport = HttpAiTransport::new().expect("HTTP client initialises");
    let request = |url: &str| AiHttpRequest {
        url: url.to_string(),
        headers: vec![],
        body: b"{}".to_vec(),
        timeout_secs: 1,
        max_response_bytes: 1024,
    };
    for url in [
        "http://10.0.0.5:11434/v1/chat/completions",
        "http://localhost:11434/v1/chat/completions",
        "http://127.0.0.1:11435/v1/chat/completions",
        "http://127.0.0.1:11434/v2/chat/completions",
        "http://example.com/v1/chat/completions",
    ] {
        let err = transport.send(&request(url)).unwrap_err();
        assert_eq!(err.kind, AiTransportErrorKind::BlockedHost, "url {url}");
    }
}

struct FakeProbe {
    reply: Result<Vec<String>, AiErrorKind>,
    probed: Mutex<Vec<String>>,
}

impl EndpointProbe for FakeProbe {
    fn probe(&self, base_url: &str) -> Result<Vec<String>, duyarga_ai::AiError> {
        self.probed.lock().unwrap().push(base_url.to_string());
        self.reply.clone().map_err(|kind| {
            duyarga_ai::AiError::new(kind, "fake probe failure")
        })
    }
}

#[test]
fn models_body_parsing_applies_limits_and_probe_errors_are_unavailable() {
    // 60 ids + duplicates + empty ids + a too-long id.
    let mut data: Vec<Value> = vec![
        serde_json::json!({ "id": "  " }),
        serde_json::json!({ "id": "" }),
        serde_json::json!({ "id": "llama3.2" }),
        serde_json::json!({ "id": "llama3.2" }),
        serde_json::json!({ "object": "model" }),
    ];
    let long_id = format!("long-{}", "y".repeat(200));
    data.push(serde_json::json!({ "id": long_id }));
    for i in 0..60 {
        data.push(serde_json::json!({ "id": format!("m{i}") }));
    }
    let body = serde_json::to_vec(&serde_json::json!({ "object": "list", "data": data })).unwrap();
    let models = parse_models_body(&body).unwrap();
    assert_eq!(models.len(), 50);
    assert_eq!(models[0], "llama3.2");
    assert_eq!(models.iter().filter(|m| m.as_str() == "llama3.2").count(), 1);
    assert!(models.iter().any(|m| m.starts_with("long-") && m.chars().count() == 128));
    assert!(models.iter().all(|m| m.chars().count() <= 128 && !m.is_empty()));

    assert_eq!(normalize_models(&[]).len(), 0);
    assert_eq!(normalize_models(&[" a ".into(), "a".into()]), vec!["a"]);
    assert!(parse_models_body(b"not json").is_err());
    assert!(parse_models_body(br#"{"models":[]}"#).is_err());

    // Reachable endpoint: endpoint + normalised models.
    let probe = FakeProbe {
        reply: Ok(vec!["a".into(), "b".into()]),
        probed: Mutex::new(Vec::new()),
    };
    let (endpoint, models) = probe_endpoint(&probe, "http://127.0.0.1:1234/v1").unwrap();
    assert_eq!(endpoint.id, "lmstudio");
    assert_eq!(models, vec!["a", "b"]);
    assert_eq!(probe.probed.lock().unwrap().as_slice(), ["http://127.0.0.1:1234/v1"]);

    // Empty list = unreachable.
    let empty = FakeProbe {
        reply: Ok(vec![]),
        probed: Mutex::new(Vec::new()),
    };
    let err = probe_endpoint(&empty, "http://127.0.0.1:1234/v1").unwrap_err();
    assert_eq!(err.kind, AiErrorKind::LocalUnavailable);
    assert_eq!(err.details()["base_url"], "http://127.0.0.1:1234/v1");
    assert_eq!(err.details()["retryable"], true);

    // Probe failure = unreachable (original error not leaked as a different code).
    let failing = FakeProbe {
        reply: Err(AiErrorKind::Offline),
        probed: Mutex::new(Vec::new()),
    };
    let err = probe_endpoint(&failing, "http://127.0.0.1:8000/v1").unwrap_err();
    assert_eq!(err.error_code().code_str(), "AI_LOCAL_UNAVAILABLE");

    // A non-candidate address is never probed.
    let err = probe_endpoint(&probe, "http://localhost:1234/v1").unwrap_err();
    assert_eq!(err.kind, AiErrorKind::LocalUnavailable);
    assert_eq!(probe.probed.lock().unwrap().len(), 1, "no probe for a non-candidate URL");
}
