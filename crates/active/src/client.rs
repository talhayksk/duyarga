//! `ScopedClient` — the single enforcement point of the active-testing
//! security boundary (architecture A6, invariant M12):
//!
//! 1. only `GET`, `HEAD`, `OPTIONS` exist as methods ([`HttpMethod`]);
//! 2. the request URL is parsed and must be inside the authorized scope
//!    (exact target origin + path under that target's `path_prefix`);
//! 3. the host is resolved **once** per request and the connection is pinned
//!    to the resolved IP (no re-resolution → DNS rebinding is closed);
//! 4. only safe headers are sent: `Accept`, `User-Agent: Duyarga-ActiveTest/1.0`,
//!    `Accept-Encoding: identity`; there is no request body and no
//!    `Authorization` / `Cookie` header;
//! 5. response bodies are capped at 64 KiB.
//!
//! Redirects are never followed by the transport (`Policy::none()`); the engine
//! follows them manually (max 3) by calling `prepare` again for each `Location`,
//! so an out-of-scope redirect target is refused before anything is sent to it.

use crate::cancel::CancellationToken;
use crate::error::{ActiveError, ActiveErrorKind};
use crate::scope::{host_and_port, scope_contains, Target};
use crate::transport::{
    HttpMethod, Resolver, ScopedTransport, TransportError, TransportErrorKind, TransportRequest, TransportResponse,
};
use crate::{MAX_RESPONSE_BYTES, REQUEST_TIMEOUT_MS, USER_AGENT};
use reqwest::Url;
use std::net::IpAddr;
use std::sync::Arc;

/// Fixed safe request headers (order deterministic). Never `Authorization`/`Cookie`.
pub const SAFE_ACCEPT: &str = "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8";
pub const SAFE_ACCEPT_ENCODING: &str = "identity";

pub fn safe_headers() -> Vec<(String, String)> {
    vec![
        ("Accept".to_string(), SAFE_ACCEPT.to_string()),
        ("User-Agent".to_string(), USER_AGENT.to_string()),
        ("Accept-Encoding".to_string(), SAFE_ACCEPT_ENCODING.to_string()),
    ]
}

#[derive(Debug, Clone)]
pub struct ScopedRequest {
    pub method: HttpMethod,
    pub url: Url,
    pub url_string: String,
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub pinned_ip: IpAddr,
    pub headers: Vec<(String, String)>,
}

impl ScopedRequest {
    /// Safe request summary stored in `active_test_requests.request_summary_json`.
    pub fn summary(&self) -> crate::engine::RequestSummary {
        crate::engine::RequestSummary {
            method: self.method.as_str().to_string(),
            path: match self.url.query() {
                Some(q) => format!("{}?{}", self.url.path(), q),
                None => self.url.path().to_string(),
            },
            headers: self
                .headers
                .iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub truncated: bool,
    pub duration_ms: u64,
}

impl ClientResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        let want = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| *k == want)
            .map(|(_, v)| v.as_str())
    }

    pub fn header_values(&self, name: &str) -> Vec<&str> {
        let want = name.to_ascii_lowercase();
        self.headers
            .iter()
            .filter(|(k, _)| *k == want)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
}

pub struct ScopedClient {
    targets: Vec<Target>,
    resolver: Arc<dyn Resolver>,
    transport: Arc<dyn ScopedTransport>,
}

impl ScopedClient {
    pub fn new(targets: Vec<Target>, resolver: Arc<dyn Resolver>, transport: Arc<dyn ScopedTransport>) -> Self {
        Self {
            targets,
            resolver,
            transport,
        }
    }

    pub fn targets(&self) -> &[Target] {
        &self.targets
    }

    pub fn in_scope(&self, url: &Url) -> bool {
        scope_contains(&self.targets, url)
    }

    /// Parses `raw` and returns the resolved URL when it is inside the scope.
    pub fn parse_in_scope(&self, raw: &str) -> Option<Url> {
        let url = Url::parse(raw).ok()?;
        if self.in_scope(&url) {
            Some(url)
        } else {
            None
        }
    }

    /// Resolves the host once. Used by the HTTP path and the TLS prober.
    pub fn resolve_host(&self, host: &str, port: u16) -> Result<IpAddr, ActiveError> {
        let ips = self.resolver.resolve(host, port)?;
        ips.first()
            .copied()
            .ok_or_else(|| ActiveError::new(ActiveErrorKind::Network, format!("DNS lookup for {host} returned no addresses")))
    }

    /// Validates method + scope + resolves the host and produces the pinned
    /// request. NEVER touches the transport; an out-of-scope URL fails with
    /// [`ActiveErrorKind::OutOfScope`] before any resolver or transport call.
    pub fn prepare(&self, method: HttpMethod, raw_url: &str) -> Result<ScopedRequest, ActiveError> {
        // Method allowlist is the closed `HttpMethod` enum; assert the invariant
        // explicitly as well so the rule is visible at the enforcement point.
        if !HttpMethod::ALL.contains(&method) {
            return Err(ActiveError::with_field(
                ActiveErrorKind::OutOfScope,
                "method",
                "method is not in the active-testing allowlist",
            ));
        }
        let mut url = Url::parse(raw_url)
            .map_err(|e| ActiveError::new(ActiveErrorKind::OutOfScope, format!("request URL is not in scope: {e}")))?;
        url.set_fragment(None);
        if !matches!(url.scheme(), "http" | "https") {
            return Err(ActiveError::new(
                ActiveErrorKind::OutOfScope,
                "only http and https targets are authorized",
            ));
        }
        if !self.in_scope(&url) {
            return Err(ActiveError::new(
                ActiveErrorKind::OutOfScope,
                "request URL is outside the authorized target scope",
            ));
        }
        let (host, port) = host_and_port(&url)
            .ok_or_else(|| ActiveError::new(ActiveErrorKind::OutOfScope, "request URL has no host/port"))?;
        let pinned_ip = self.resolve_host(&host, port)?;
        let scheme = url.scheme().to_string();
        Ok(ScopedRequest {
            method,
            url_string: url.to_string(),
            url,
            scheme,
            host,
            port,
            pinned_ip,
            headers: safe_headers(),
        })
    }

    /// Sends one prepared request through the transport and enforces the
    /// response cap. Re-checks scope and headers as defense in depth.
    pub fn send(&self, request: &ScopedRequest) -> Result<ClientResponse, ActiveError> {
        if !self.in_scope(&request.url) {
            return Err(ActiveError::new(
                ActiveErrorKind::OutOfScope,
                "request URL is outside the authorized target scope",
            ));
        }
        for (name, _) in &request.headers {
            let lower = name.to_ascii_lowercase();
            if lower == "authorization" || lower == "cookie" || lower == "proxy-authorization" {
                return Err(ActiveError::new(
                    ActiveErrorKind::OutOfScope,
                    "credential-bearing headers are never sent by active testing",
                ));
            }
        }
        let transport_request = TransportRequest {
            method: request.method,
            url: request.url_string.clone(),
            scheme: request.scheme.clone(),
            host: request.host.clone(),
            port: request.port,
            pinned_ip: request.pinned_ip,
            headers: request.headers.clone(),
            timeout_ms: REQUEST_TIMEOUT_MS,
            max_response_bytes: MAX_RESPONSE_BYTES,
        };
        let response = self
            .transport
            .send(&transport_request)
            .map_err(|e| map_transport_error(&transport_request, e))?;
        let mut response: TransportResponse = response;
        let mut truncated = response.truncated;
        if response.body.len() > MAX_RESPONSE_BYTES {
            response.body.truncate(MAX_RESPONSE_BYTES);
            truncated = true;
        }
        Ok(ClientResponse {
            status: response.status,
            headers: response
                .headers
                .into_iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v))
                .collect(),
            body: response.body,
            truncated,
            duration_ms: response.duration_ms,
        })
    }

    /// Convenience: `prepare` + `send`.
    pub fn send_once(&self, method: HttpMethod, raw_url: &str) -> Result<(ScopedRequest, ClientResponse), ActiveError> {
        let prepared = self.prepare(method, raw_url)?;
        let response = self.send(&prepared)?;
        Ok((prepared, response))
    }
}

/// Maps a transport failure to a typed `ActiveError` without leaking body/headers.
/// Query values of the URL are stripped even when the transport message embeds
/// the raw URL (reflection probes put a marker there; other queries may carry data).
pub fn map_transport_error(request: &TransportRequest, err: TransportError) -> ActiveError {
    let kind = match err.kind {
        TransportErrorKind::Timeout => ActiveErrorKind::Timeout,
        TransportErrorKind::Network | TransportErrorKind::Io => ActiveErrorKind::Network,
    };
    let redacted = redact_url_for_message(&request.url);
    let message = if request.url != redacted {
        err.message.replace(&request.url, &redacted)
    } else {
        err.message
    };
    ActiveError::new(
        kind,
        format!("{} {} failed: {}", request.method.as_str(), redacted, message),
    )
}

/// Strips query string values from a URL for error messages (queries may carry data).
pub fn redact_url_for_message(raw: &str) -> String {
    match Url::parse(raw) {
        Ok(mut url) => {
            if url.query().is_some() {
                url.set_query(Some("…"));
            }
            url.to_string()
        }
        Err(_) => "<invalid url>".to_string(),
    }
}

/// No-op stop check helper so callers that hold only a token keep one import.
pub fn is_stopped(cancel: &CancellationToken) -> bool {
    cancel.is_cancelled()
}
