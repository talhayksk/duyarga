//! Fixed loopback OpenAI-compatible local endpoints (#33, architecture §12.4-B).
//!
//! Plain HTTP is allowed only for the four fixed candidates below, all on the
//! literal loopback address `127.0.0.1`. This module is the ONLY place in the
//! workspace that contains that literal (enforced by the e2e boundary test).
//! Discovery and connection probing use `GET <base_url>/models` with no auth
//! header; project data is never sent by discovery or connection commands.

use crate::context::RenderedContext;
use crate::error::{AiError, AiErrorKind};
use crate::provider::{openai_body, validate_local_model};
use crate::transport::{AiHttpRequest, MAX_RESPONSE_BYTES, REQUEST_TIMEOUT_SECS};
use serde_json::Value;
use std::io::Read;
use std::time::Duration;

/// One fixed local candidate endpoint (closed list; no user-supplied URLs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalEndpoint {
    pub id: &'static str,
    pub display_name: &'static str,
    pub base_url: &'static str,
}

pub const LOCAL_ENDPOINTS: [LocalEndpoint; 4] = [
    LocalEndpoint {
        id: "ollama",
        display_name: "Ollama",
        base_url: "http://127.0.0.1:11434/v1",
    },
    LocalEndpoint {
        id: "lmstudio",
        display_name: "LM Studio",
        base_url: "http://127.0.0.1:1234/v1",
    },
    LocalEndpoint {
        id: "llamacpp",
        display_name: "llama.cpp",
        base_url: "http://127.0.0.1:8080/v1",
    },
    LocalEndpoint {
        id: "vllm",
        display_name: "vLLM",
        base_url: "http://127.0.0.1:8000/v1",
    },
];

/// Probe timeout / response cap (architecture §12.4-B).
pub const PROBE_TIMEOUT_MS: u64 = 1500;
pub const MAX_MODELS_BYTES: u64 = 64 * 1024;
/// Model list limits: at most 50 ids, each at most 128 characters.
pub const MAX_MODELS: usize = 50;
pub const MAX_MODEL_CHARS: usize = 128;

/// Exact candidate lookup after trimming outer whitespace. A trailing `/`,
/// `https://`, `localhost`, another port/path, userinfo, query or fragment
/// never matches (the comparison is against the four fixed base URLs).
pub fn local_endpoint_for(base_url: &str) -> Option<LocalEndpoint> {
    let trimmed = base_url.trim();
    LOCAL_ENDPOINTS
        .iter()
        .copied()
        .find(|endpoint| endpoint.base_url == trimmed)
}

/// Strict validation used by `ai.connectLocal`: only the four fixed candidates
/// are accepted (architecture §12.4-B). Returns a `Validation` error otherwise
/// (`INVALID_PARAMS` at the command boundary).
pub fn validate_local_base_url(base_url: &str) -> Result<LocalEndpoint, AiError> {
    local_endpoint_for(base_url).ok_or_else(|| {
        AiError::new(
            AiErrorKind::Validation,
            "base_url must be exactly one of the fixed loopback candidates (http://127.0.0.1:<port>/v1)",
        )
    })
}

/// True when `url` is one of the four fixed candidates or a sub-path of one
/// (`<base_url>/...`). Used by `HttpAiTransport` to allow plain HTTP only for
/// these exact prefixes and to reject every other `http://` URL.
pub fn is_allowed_loopback_url(url: &str) -> bool {
    LOCAL_ENDPOINTS.iter().any(|endpoint| {
        if url == endpoint.base_url {
            return true;
        }
        match url.strip_prefix(endpoint.base_url) {
            Some(rest) => {
                rest.starts_with('/')
                    && !rest.contains("..")
                    && !rest.contains("//")
                    && rest
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '~'))
            }
            None => false,
        }
    })
}

fn local_unavailable(base_url: &str) -> AiError {
    AiError::new(
        AiErrorKind::LocalUnavailable,
        "The local model server could not be reached.",
    )
    .with_detail("base_url", Value::String(base_url.to_string()))
}

/// Builds the local chat request from the approved manifest rendering:
/// `POST <base_url>/chat/completions`, the SAME `openai_body` as BYOK and ONLY
/// `Content-Type` + `User-Agent` headers (never an API key header).
pub fn build_local_request(
    base_url: &str,
    model: &str,
    rendered: &RenderedContext,
) -> Result<AiHttpRequest, AiError> {
    let Some(endpoint) = local_endpoint_for(base_url) else {
        // At call time a stored non-candidate address refuses with AI_LOCAL_UNAVAILABLE.
        return Err(local_unavailable(base_url));
    };
    // Local model ids allow `/`, `@` and `+` (QA-R5-02); BYOK stays on `validate_model`.
    validate_local_model(model)?;
    let url = format!("{}/chat/completions", endpoint.base_url);
    let body = openai_body(model, rendered);
    let body = serde_json::to_vec(&body)
        .map_err(|e| AiError::new(AiErrorKind::BadResponse, format!("request serialization failed: {e}")))?;
    let headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        (
            "User-Agent".to_string(),
            concat!("Duyarga/", env!("CARGO_PKG_VERSION")).to_string(),
        ),
    ];
    Ok(AiHttpRequest {
        url,
        headers,
        body,
        timeout_secs: REQUEST_TIMEOUT_SECS,
        max_response_bytes: MAX_RESPONSE_BYTES,
    })
}

/// Injectable `/models` prober (tests inject a fake; no real socket is opened).
pub trait EndpointProbe: Send + Sync {
    /// Performs `GET <base_url>/models` (no auth header, redirects off,
    /// 1.5 s timeout, <= 64 KiB) and returns the raw `data[].id` strings.
    fn probe(&self, base_url: &str) -> Result<Vec<String>, AiError>;
}

/// Normalises a raw `/models` id list: trims, drops empties, caps each id at
/// 128 characters, removes duplicates preserving server order and keeps at
/// most 50 ids (architecture §12.2).
pub fn normalize_models(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for candidate in raw {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            continue;
        }
        let capped: String = trimmed.chars().take(MAX_MODEL_CHARS).collect();
        if capped.is_empty() || out.iter().any(|m| m == &capped) {
            continue;
        }
        out.push(capped);
        if out.len() >= MAX_MODELS {
            break;
        }
    }
    out
}

/// Parses the OpenAI-style `{ "data": [ { "id": "..." } ] }` models body.
pub fn parse_models_body(body: &[u8]) -> Result<Vec<String>, AiError> {
    let value: Value = serde_json::from_slice(body).map_err(|e| {
        AiError::new(
            AiErrorKind::LocalUnavailable,
            format!("local /models response is not valid JSON: {e}"),
        )
    })?;
    let data = value.get("data").and_then(|d| d.as_array()).ok_or_else(|| {
        AiError::new(
            AiErrorKind::LocalUnavailable,
            "local /models response has no data array",
        )
    })?;
    let ids: Vec<String> = data
        .iter()
        .filter_map(|entry| entry.get("id").and_then(|id| id.as_str()).map(str::to_string))
        .collect();
    Ok(normalize_models(&ids))
}

/// Probes one candidate endpoint and returns its normalised model list. Any
/// transport/parse failure or an empty list means "unreachable"
/// (`AI_LOCAL_UNAVAILABLE`, details `{ base_url, retryable: true }`).
pub fn probe_endpoint(
    probe: &dyn EndpointProbe,
    base_url: &str,
) -> Result<(LocalEndpoint, Vec<String>), AiError> {
    let Some(endpoint) = local_endpoint_for(base_url) else {
        return Err(local_unavailable(base_url));
    };
    let raw = probe
        .probe(endpoint.base_url)
        .map_err(|_| local_unavailable(endpoint.base_url))?;
    let models = normalize_models(&raw);
    if models.is_empty() {
        return Err(local_unavailable(endpoint.base_url));
    }
    Ok((endpoint, models))
}

/// Production prober: blocking `reqwest` + rustls, redirects off, 1.5 s
/// timeout, 64 KiB response cap, no authentication header.
pub struct ReqwestEndpointProbe {
    client: reqwest::blocking::Client,
}

impl ReqwestEndpointProbe {
    pub fn new() -> Result<Self, AiError> {
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_millis(PROBE_TIMEOUT_MS))
            .connect_timeout(Duration::from_millis(PROBE_TIMEOUT_MS))
            .user_agent(concat!("Duyarga/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| {
                AiError::new(
                    AiErrorKind::LocalUnavailable,
                    format!("local probe HTTP client init failed: {e}"),
                )
            })?;
        Ok(Self { client })
    }
}

impl EndpointProbe for ReqwestEndpointProbe {
    fn probe(&self, base_url: &str) -> Result<Vec<String>, AiError> {
        let Some(endpoint) = local_endpoint_for(base_url) else {
            return Err(local_unavailable(base_url));
        };
        let url = format!("{}/models", endpoint.base_url);
        // GET only: no request body, no auth header, no project data.
        let response = self
            .client
            .get(&url)
            .send()
            .map_err(|_| local_unavailable(endpoint.base_url))?;
        if !response.status().is_success() {
            return Err(local_unavailable(endpoint.base_url));
        }
        let mut body = Vec::new();
        response
            .take(MAX_MODELS_BYTES + 1)
            .read_to_end(&mut body)
            .map_err(|_| local_unavailable(endpoint.base_url))?;
        if body.len() as u64 > MAX_MODELS_BYTES {
            return Err(local_unavailable(endpoint.base_url));
        }
        parse_models_body(&body).map_err(|_| local_unavailable(endpoint.base_url))
    }
}

/// Fallback prober when the HTTP client cannot start: every probe is unavailable.
pub struct UnavailableEndpointProbe;

impl EndpointProbe for UnavailableEndpointProbe {
    fn probe(&self, base_url: &str) -> Result<Vec<String>, AiError> {
        Err(local_unavailable(base_url))
    }
}
