//! Injectable HTTP transport for provider calls + the production blocking
//! `reqwest` implementation (rustls, HTTPS only, redirects off, 120 s timeout,
//! 128 KiB response cap). Host allowlisting is enforced before every send.

use crate::error::{AiError, AiErrorKind};
use crate::provider::parse_response;
use duyarga_contract::vocab::AiProvider;
use std::io::Read;
use std::time::Duration;

pub const MAX_RESPONSE_BYTES: u64 = 128 * 1024;
pub const REQUEST_TIMEOUT_SECS: u64 = 120;
pub const CONNECT_TIMEOUT_SECS: u64 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiHttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub timeout_secs: u64,
    pub max_response_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiHttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiTransportErrorKind {
    Offline,
    Timeout,
    BlockedHost,
    TooLarge,
    Io,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiTransportError {
    pub kind: AiTransportErrorKind,
    pub message: String,
}

impl AiTransportError {
    pub fn new(kind: AiTransportErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// Injectable transport (tests record requests and return canned responses).
pub trait AiTransport: Send + Sync {
    fn send(&self, request: &AiHttpRequest) -> Result<AiHttpResponse, AiTransportError>;
}

/// Production transport: blocking `reqwest` + rustls.
pub struct HttpAiTransport {
    client: reqwest::blocking::Client,
}

impl HttpAiTransport {
    pub fn new() -> Result<Self, AiTransportError> {
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .user_agent(concat!("Duyarga/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| AiTransportError::new(AiTransportErrorKind::Io, format!("AI HTTP client init failed: {e}")))?;
        Ok(Self { client })
    }
}

impl AiTransport for HttpAiTransport {
    fn send(&self, request: &AiHttpRequest) -> Result<AiHttpResponse, AiTransportError> {
        // Plain HTTP is allowed only for the four fixed loopback candidates
        // (the literal lives in `local.rs`); everything else must be HTTPS.
        if !(request.url.starts_with("https://") || crate::local::is_allowed_loopback_url(&request.url)) {
            return Err(AiTransportError::new(
                AiTransportErrorKind::BlockedHost,
                "AI endpoint is not allowlisted (HTTPS or a fixed loopback candidate only)",
            ));
        }
        let mut builder = self
            .client
            .post(&request.url)
            .timeout(Duration::from_secs(request.timeout_secs));
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        let response = builder.body(request.body.clone()).send().map_err(|e| {
            let kind = if e.is_timeout() {
                AiTransportErrorKind::Timeout
            } else if e.is_connect() {
                AiTransportErrorKind::Offline
            } else {
                AiTransportErrorKind::Io
            };
            AiTransportError::new(kind, format!("AI provider request failed: {e}"))
        })?;
        let status = response.status().as_u16();
        let mut body = Vec::new();
        response
            .take(request.max_response_bytes + 1)
            .read_to_end(&mut body)
            .map_err(|e| AiTransportError::new(AiTransportErrorKind::Io, format!("AI response read failed: {e}")))?;
        if body.len() as u64 > request.max_response_bytes {
            return Err(AiTransportError::new(
                AiTransportErrorKind::TooLarge,
                format!("AI response exceeded {} bytes", request.max_response_bytes),
            ));
        }
        Ok(AiHttpResponse { status, body })
    }
}

/// Transport that always fails as offline (fallback when the HTTP client cannot start).
pub struct UnavailableAiTransport;

impl AiTransport for UnavailableAiTransport {
    fn send(&self, _request: &AiHttpRequest) -> Result<AiHttpResponse, AiTransportError> {
        Err(AiTransportError::new(
            AiTransportErrorKind::Offline,
            "AI HTTP client could not be initialised in this environment",
        ))
    }
}

/// Result of a completed provider/local call (raw response body is never persisted).
/// `http_status` is `None` for CLI calls (no HTTP involved; `ai_calls.http_status` NULL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportOutcome {
    pub http_status: Option<u16>,
    pub text: String,
    pub body_sha256: String,
}

/// Sends a prepared request through the transport and maps the provider
/// response to text or a canonical typed error. The API key is never included
/// in any error message (transport messages omit headers).
pub fn execute(
    transport: &dyn AiTransport,
    request: &AiHttpRequest,
    provider: AiProvider,
    api_key_for_redaction: &str,
) -> Result<TransportOutcome, AiError> {
    let response = transport.send(request).map_err(|e| {
        let kind = match e.kind {
            AiTransportErrorKind::Offline => AiErrorKind::Offline,
            AiTransportErrorKind::Timeout => AiErrorKind::Timeout,
            AiTransportErrorKind::BlockedHost => AiErrorKind::BlockedHost,
            AiTransportErrorKind::TooLarge => AiErrorKind::BadResponse,
            AiTransportErrorKind::Io => AiErrorKind::Offline,
        };
        let mut err = AiError::new(kind, crate::secret::redact_secret(&e.message, api_key_for_redaction));
        if kind == AiErrorKind::BadResponse {
            err.retryable = false;
        }
        err
    })?;
    let body_sha256 = crate::canonical::sha256_hex(&response.body);
    let status = response.status;
    if (401..=403).contains(&status) {
        return Err(AiError::new(
            AiErrorKind::AuthFailed,
            "The AI provider rejected the API key (HTTP 401/403).",
        )
        .with_status(status));
    }
    if status == 429 {
        return Err(AiError::new(AiErrorKind::RateLimited, "The AI provider rate-limited the request (HTTP 429).")
            .with_status(status));
    }
    if !(200..=299).contains(&status) {
        let retryable = status >= 500;
        let mut err = AiError::new(
            AiErrorKind::BadResponse,
            format!("The AI provider returned an unexpected status (HTTP {status})."),
        )
        .with_status(status);
        err.retryable = retryable;
        return Err(err);
    }
    let text = parse_response(provider, &response.body).map_err(|mut e| {
        if e.provider_status.is_none() {
            e.provider_status = Some(status);
        }
        e
    })?;
    let text = crate::secret::redact_secret(&text, api_key_for_redaction);
    Ok(TransportOutcome {
        http_status: Some(status),
        text,
        body_sha256,
    })
}


