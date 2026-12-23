//! Provider catalog, request rendering and response parsing for the five BYOK
//! providers (architecture §5.9, §8.3).
//!
//! Endpoints:
//!  - OpenAI: `https://api.openai.com/v1/chat/completions` (Bearer)
//!  - Anthropic: `https://api.anthropic.com/v1/messages` (`x-api-key`, `anthropic-version`)
//!  - Gemini: `https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent` (`x-goog-api-key`)
//!  - Azure OpenAI: `{base}/openai/deployments/{model}/chat/completions?api-version=2024-10-21` (`api-key`)
//!  - OpenAI-compatible: `{base}/chat/completions` (Bearer, user-supplied HTTPS base)

use crate::context::RenderedContext;
use crate::error::{AiError, AiErrorKind};
use crate::transport::{AiHttpRequest, MAX_RESPONSE_BYTES, REQUEST_TIMEOUT_SECS};
use duyarga_contract::vocab::AiProvider;
use serde_json::{json, Value};

pub const ANTHROPIC_VERSION: &str = "2023-06-01";
pub const AZURE_API_VERSION: &str = "2024-10-21";
pub const MAX_MODEL_LEN: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderSpec {
    pub provider: AiProvider,
    pub display_name: &'static str,
    pub needs_model: bool,
    pub needs_base_url: bool,
    pub default_model: Option<&'static str>,
}

pub fn catalog() -> Vec<ProviderSpec> {
    AiProvider::ALL
        .iter()
        .map(|p| ProviderSpec {
            provider: *p,
            display_name: p.display_name(),
            needs_model: true,
            needs_base_url: p.needs_base_url(),
            default_model: p.default_model(),
        })
        .collect()
}

fn check_model_chars(model: &str, allow_local_chars: bool) -> Result<(), AiError> {
    if model.is_empty() || model.len() > MAX_MODEL_LEN {
        return Err(AiError::new(
            AiErrorKind::Validation,
            "model must be between 1 and 200 characters",
        ));
    }
    if !model.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(c, '.' | '_' | '-' | ':')
            || (allow_local_chars && matches!(c, '/' | '@' | '+'))
    }) {
        return Err(AiError::new(
            AiErrorKind::Validation,
            "model contains unsupported characters",
        ));
    }
    Ok(())
}

/// BYOK model id validation: 1..=200 chars, ASCII alphanumeric or `. _ - :`.
pub fn validate_model(model: &str) -> Result<(), AiError> {
    check_model_chars(model, false)
}

/// Local (OpenAI-compatible loopback) model id validation (#33, QA-R5-02):
/// same as [`validate_model`] plus `/`, `@` and `+`, because vLLM
/// (`meta-llama/Llama-3.1-8B-Instruct`), LM Studio (`org/model`) and other
/// local servers use ids that contain them. Whitespace, control characters,
/// quotes and backslashes stay rejected (allowlist). Deliberate deviation from
/// architecture §12.4 ("`validate_model` aynen"); BYOK stays strict.
pub fn validate_local_model(model: &str) -> Result<(), AiError> {
    check_model_chars(model, true)
}

/// Extracts the lowercase host from an `https://host[:port]/...` URL.
pub fn host_of_https(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = authority.split(':').next().unwrap_or("");
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

/// Validates the provider's base URL (required for Azure / OpenAI-compatible:
/// HTTPS, no userinfo/query/fragment/whitespace; trailing slashes trimmed).
pub fn validate_base_url(provider: AiProvider, base_url: Option<&str>) -> Result<Option<String>, AiError> {
    let trimmed = base_url.map(|s| s.trim()).filter(|s| !s.is_empty());
    if !provider.needs_base_url() {
        if trimmed.is_some() {
            return Err(AiError::new(
                AiErrorKind::Validation,
                "base_url is only valid for azure_openai and openai_compatible providers",
            ));
        }
        return Ok(None);
    }
    let Some(url) = trimmed else {
        return Err(AiError::new(
            AiErrorKind::Validation,
            format!("base_url is required for {}", provider.as_str()),
        ));
    };
    let invalid = |msg: &str| Err(AiError::new(AiErrorKind::Validation, msg));
    if !url.starts_with("https://") {
        return invalid("base_url must use https://");
    }
    if url.len() > 2048 {
        return invalid("base_url is too long");
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return invalid("base_url must not contain whitespace or control characters");
    }
    if url.contains('?') || url.contains('#') || url.contains('@') {
        return invalid("base_url must not contain userinfo, query or fragment");
    }
    if host_of_https(url).is_none() {
        return invalid("base_url host is invalid");
    }
    Ok(Some(url.trim_end_matches('/').to_string()))
}

fn static_hosts(provider: AiProvider) -> &'static [&'static str] {
    match provider {
        AiProvider::OpenAi => &["api.openai.com"],
        AiProvider::Anthropic => &["api.anthropic.com"],
        AiProvider::Gemini => &["generativelanguage.googleapis.com"],
        AiProvider::AzureOpenAi | AiProvider::OpenAiCompatible => &[],
    }
}

fn validate_request_url(provider: AiProvider, url: &str, base_url: Option<&str>) -> Result<(), AiError> {
    if !url.starts_with("https://") {
        return Err(AiError::new(AiErrorKind::BlockedHost, "AI endpoint must be HTTPS"));
    }
    let host = host_of_https(url)
        .ok_or_else(|| AiError::new(AiErrorKind::BlockedHost, "AI endpoint host is invalid"))?;
    let allowed = if provider.needs_base_url() {
        let base_host = base_url
            .and_then(host_of_https)
            .ok_or_else(|| AiError::new(AiErrorKind::BlockedHost, "AI base_url host is invalid"))?;
        host == base_host
    } else {
        static_hosts(provider).contains(&host.as_str())
    };
    if !allowed {
        return Err(AiError::new(
            AiErrorKind::BlockedHost,
            format!("AI endpoint host is not allowlisted: {host}"),
        ));
    }
    Ok(())
}

fn url_encode_model(model: &str) -> String {
    model
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') {
                c.to_string()
            } else {
                format!("%{:02X}", c as u32)
            }
        })
        .collect()
}

/// Builds the provider-specific HTTP request from the approved context only.
/// The API key is passed as a header (never in the URL) and never enters `body`.
pub fn build_http_request(
    provider: AiProvider,
    model: &str,
    base_url: Option<&str>,
    rendered: &RenderedContext,
) -> Result<AiHttpRequest, AiError> {
    validate_model(model)?;
    let base_url = validate_base_url(provider, base_url)?;
    let user_agent = concat!("Duyarga/", env!("CARGO_PKG_VERSION"));
    let (url, headers, body) = match provider {
        AiProvider::OpenAi => {
            let url = "https://api.openai.com/v1/chat/completions".to_string();
            let headers = vec![
                ("Content-Type".to_string(), "application/json".to_string()),
                ("User-Agent".to_string(), user_agent.to_string()),
            ];
            (url, headers, openai_body(model, rendered))
        }
        AiProvider::AzureOpenAi => {
            let base = base_url.as_deref().unwrap_or_default();
            let url = format!(
                "{base}/openai/deployments/{model}/chat/completions?api-version={AZURE_API_VERSION}"
            );
            let headers = vec![
                ("Content-Type".to_string(), "application/json".to_string()),
                ("User-Agent".to_string(), user_agent.to_string()),
            ];
            (url, headers, openai_body(model, rendered))
        }
        AiProvider::OpenAiCompatible => {
            let base = base_url.as_deref().unwrap_or_default();
            let url = format!("{base}/chat/completions");
            let headers = vec![
                ("Content-Type".to_string(), "application/json".to_string()),
                ("User-Agent".to_string(), user_agent.to_string()),
            ];
            (url, headers, openai_body(model, rendered))
        }
        AiProvider::Anthropic => {
            let url = "https://api.anthropic.com/v1/messages".to_string();
            let headers = vec![
                ("Content-Type".to_string(), "application/json".to_string()),
                ("User-Agent".to_string(), user_agent.to_string()),
                ("anthropic-version".to_string(), ANTHROPIC_VERSION.to_string()),
            ];
            let mut body = json!({
                "max_tokens": 4096,
                "messages": [{ "role": "user", "content": rendered.user }],
                "model": model,
            });
            if !rendered.system.is_empty() {
                body["system"] = json!(rendered.system);
            }
            (url, headers, body)
        }
        AiProvider::Gemini => {
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
                url_encode_model(model)
            );
            let headers = vec![
                ("Content-Type".to_string(), "application/json".to_string()),
                ("User-Agent".to_string(), user_agent.to_string()),
            ];
            let mut body = json!({
                "contents": [{ "parts": [{ "text": rendered.user }], "role": "user" }],
                "generationConfig": { "temperature": 0 },
            });
            if !rendered.system.is_empty() {
                body["systemInstruction"] = json!({ "parts": [{ "text": rendered.system }] });
            }
            (url, headers, body)
        }
    };
    validate_request_url(provider, &url, base_url.as_deref())?;
    let body = serde_json::to_vec(&body)
        .map_err(|e| AiError::new(AiErrorKind::BadResponse, format!("request serialization failed: {e}")))?;
    Ok(AiHttpRequest {
        url,
        headers,
        body,
        timeout_secs: REQUEST_TIMEOUT_SECS,
        max_response_bytes: MAX_RESPONSE_BYTES,
    })
}

/// OpenAI-compatible chat body shared by BYOK (`openai`, `azure_openai`,
/// `openai_compatible`) and the fixed local loopback endpoints: `temperature: 0`,
/// system message only when non-empty, user message always last.
pub fn openai_body(model: &str, rendered: &RenderedContext) -> Value {
    let mut messages = Vec::new();
    if !rendered.system.is_empty() {
        messages.push(json!({ "content": rendered.system, "role": "system" }));
    }
    messages.push(json!({ "content": rendered.user, "role": "user" }));
    json!({
        "messages": messages,
        "model": model,
        "temperature": 0,
    })
}

/// Builds the single Authorization header for the provider (kept out of the
/// request body and error diagnostics).
pub fn auth_header(provider: AiProvider, api_key: &str) -> (String, String) {
    match provider {
        AiProvider::Anthropic => ("x-api-key".to_string(), api_key.to_string()),
        AiProvider::Gemini => ("x-goog-api-key".to_string(), api_key.to_string()),
        AiProvider::AzureOpenAi => ("api-key".to_string(), api_key.to_string()),
        AiProvider::OpenAi | AiProvider::OpenAiCompatible => {
            ("Authorization".to_string(), format!("Bearer {api_key}"))
        }
    }
}

fn bad_response(message: &str) -> AiError {
    AiError::new(AiErrorKind::BadResponse, message)
}

fn content_filter(message: &str) -> AiError {
    AiError::new(AiErrorKind::ContentFilter, message)
}

fn parse_openai_like(body: &[u8]) -> Result<String, AiError> {
    let value: Value = serde_json::from_slice(body).map_err(|e| bad_response(&format!("invalid provider JSON: {e}")))?;
    let choice = value
        .get("choices")
        .and_then(|c| c.get(0))
        .ok_or_else(|| bad_response("provider response has no choices"))?;
    if choice.get("finish_reason").and_then(|r| r.as_str()) == Some("content_filter") {
        return Err(content_filter("The AI provider filtered the content."));
    }
    let content = choice
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .ok_or_else(|| bad_response("provider response has no message content"))?;
    if content.trim().is_empty() {
        return Err(bad_response("provider returned empty content"));
    }
    Ok(content.to_string())
}

fn parse_anthropic(body: &[u8]) -> Result<String, AiError> {
    let value: Value = serde_json::from_slice(body).map_err(|e| bad_response(&format!("invalid provider JSON: {e}")))?;
    if matches!(
        value.get("stop_reason").and_then(|r| r.as_str()),
        Some("refusal") | Some("content_filter")
    ) {
        return Err(content_filter("The AI provider filtered the content."));
    }
    let parts = value
        .get("content")
        .and_then(|c| c.as_array())
        .ok_or_else(|| bad_response("provider response has no content blocks"))?;
    let mut text = String::new();
    for part in parts {
        if part.get("type").and_then(|t| t.as_str()) == Some("text") {
            if let Some(chunk) = part.get("text").and_then(|t| t.as_str()) {
                text.push_str(chunk);
            }
        }
    }
    if text.trim().is_empty() {
        return Err(bad_response("provider returned no text content"));
    }
    Ok(text)
}

fn parse_gemini(body: &[u8]) -> Result<String, AiError> {
    let value: Value = serde_json::from_slice(body).map_err(|e| bad_response(&format!("invalid provider JSON: {e}")))?;
    if value
        .get("promptFeedback")
        .and_then(|f| f.get("blockReason"))
        .and_then(|r| r.as_str())
        .is_some()
    {
        return Err(content_filter("The AI provider blocked the prompt."));
    }
    let candidate = value
        .get("candidates")
        .and_then(|c| c.get(0))
        .ok_or_else(|| bad_response("provider response has no candidates"))?;
    if matches!(
        candidate.get("finishReason").and_then(|r| r.as_str()),
        Some("SAFETY") | Some("RECITATION") | Some("BLOCKLIST") | Some("PROHIBITED_CONTENT")
    ) {
        return Err(content_filter("The AI provider filtered the content."));
    }
    let mut text = String::new();
    if let Some(parts) = candidate
        .get("content")
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_array())
    {
        for part in parts {
            if let Some(chunk) = part.get("text").and_then(|t| t.as_str()) {
                text.push_str(chunk);
            }
        }
    }
    if text.trim().is_empty() {
        return Err(bad_response("provider returned no text content"));
    }
    Ok(text)
}

/// Extracts the assistant text from the provider's JSON response.
pub fn parse_response(provider: AiProvider, body: &[u8]) -> Result<String, AiError> {
    match provider {
        AiProvider::OpenAi | AiProvider::AzureOpenAi | AiProvider::OpenAiCompatible => parse_openai_like(body),
        AiProvider::Anthropic => parse_anthropic(body),
        AiProvider::Gemini => parse_gemini(body),
    }
}
