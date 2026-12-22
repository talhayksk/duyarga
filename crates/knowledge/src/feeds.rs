//! One-way public feed fetching for the knowledge-base / rule-pack update path
//! (architecture §6.3 A5, §5.9). This is the ONLY module in the product that
//! performs network I/O.
//!
//! Rules enforced here (and pinned by tests):
//!  - HTTPS only, GET only, no request body;
//!  - host allowlist: `storage.googleapis.com` (OSV bulk), `www.cisa.gov` (KEV),
//!    `api.first.org` (EPSS) and the rule-pack channel host;
//!  - redirects are not followed (3xx → error);
//!  - every response is size-limited and time-limited;
//!  - no cookies, no proxy config, fixed User-Agent.

use std::io::Read;
use std::time::Duration;

pub const OSV_NUGET_ALL_URL: &str =
    "https://storage.googleapis.com/osv-vulnerabilities/NuGet/all.zip";
pub const OSV_NPM_ALL_URL: &str =
    "https://storage.googleapis.com/osv-vulnerabilities/npm/all.zip";
pub const OSV_NUGET_MODIFIED_URL: &str =
    "https://storage.googleapis.com/osv-vulnerabilities/NuGet/modified_id.csv";
pub const OSV_NPM_MODIFIED_URL: &str =
    "https://storage.googleapis.com/osv-vulnerabilities/npm/modified_id.csv";
pub const KEV_URL: &str =
    "https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json";
pub const EPSS_API_BASE_URL: &str = "https://api.first.org/data/v1/epss";

/// Rule-pack channel base URL.
///
/// PLACEHOLDER: no real rule-pack host exists yet. The channel layout is
/// `{base}/manifest.json` (`duyarga.rulechannel/v1`) with pack URLs relative to
/// this base (or absolute HTTPS URLs on an allowlisted host). Replace this one
/// constant (and the embedded public key in `signing.rs`) when the real release
/// channel is set up.
pub const RULE_PACK_CHANNEL_BASE_URL: &str = "https://rules.duyarga.invalid/v1";

/// Fixed feed hosts (plus the host of the configured rule-pack channel base).
pub const STATIC_ALLOWED_HOSTS: &[&str] = &[
    "storage.googleapis.com",
    "www.cisa.gov",
    "api.first.org",
    "rules.duyarga.invalid",
];

pub const USER_AGENT: &str = concat!("Duyarga/", env!("CARGO_PKG_VERSION"));

// Size limits (bytes).
pub const MAX_OSV_ZIP_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_KEV_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_EPSS_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_MODIFIED_CSV_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_RULE_CHANNEL_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_RULE_PACK_BYTES: u64 = 4 * 1024 * 1024;

pub const CONNECT_TIMEOUT_SECS: u64 = 10;
pub const REQUEST_TIMEOUT_SECS: u64 = 120;

/// One GET request. There is deliberately no method/body/header field: the
/// update path can only download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchRequest {
    pub url: String,
    pub max_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedBytes {
    pub bytes: Vec<u8>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchErrorKind {
    /// Cannot reach the network / connect (offline, DNS failure, connect timeout).
    Offline,
    /// Transfer failed or timed out after connecting.
    Network,
    /// Non-2xx HTTP status (3xx included: redirects are not followed).
    HttpStatus(u16),
    /// Response exceeded `max_bytes`.
    TooLarge,
    /// URL is not an allowlisted HTTPS URL.
    BlockedHost,
    /// Client could not be constructed.
    Io,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchError {
    pub kind: FetchErrorKind,
    pub message: String,
}

impl FetchError {
    pub fn new(kind: FetchErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// Injectable feed transport (tests use an in-memory implementation; the
/// application uses `HttpFeedFetcher`).
pub trait FeedFetcher: Send + Sync {
    fn get(&self, request: &FetchRequest) -> Result<FetchedBytes, FetchError>;
}

/// Extracts the lowercase host from an `https://host[:port]/...` URL.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.split('@').next_back()?.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

/// True when `url` is HTTPS and its host is in the static allowlist or equals
/// the host of `channel_base`.
pub fn url_allowed(url: &str, channel_base: &str) -> bool {
    if !url.starts_with("https://") {
        return false;
    }
    let Some(host) = host_of(url) else {
        return false;
    };
    if STATIC_ALLOWED_HOSTS.contains(&host.as_str()) {
        return true;
    }
    match host_of(channel_base) {
        Some(channel_host) => host == channel_host,
        None => false,
    }
}

/// Checks the allowlist and delegates to `fetcher`, then re-verifies the size
/// limit so a misbehaving fetcher cannot bypass it.
pub fn checked_get(
    fetcher: &dyn FeedFetcher,
    url: &str,
    max_bytes: u64,
    channel_base: &str,
) -> Result<FetchedBytes, FetchError> {
    if !url_allowed(url, channel_base) {
        return Err(FetchError::new(
            FetchErrorKind::BlockedHost,
            format!("URL is not an allowlisted HTTPS feed: {url}"),
        ));
    }
    let fetched = fetcher.get(&FetchRequest {
        url: url.to_string(),
        max_bytes,
    })?;
    if fetched.bytes.len() as u64 > max_bytes {
        return Err(FetchError::new(
            FetchErrorKind::TooLarge,
            format!("feed response from {url} exceeded {max_bytes} bytes"),
        ));
    }
    Ok(fetched)
}

/// Production fetcher: blocking `reqwest` + rustls, redirects disabled, no
/// cookies/proxy, bounded read.
pub struct HttpFeedFetcher {
    client: reqwest::blocking::Client,
}

impl HttpFeedFetcher {
    pub fn new() -> Result<Self, FetchError> {
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .user_agent(USER_AGENT)
            .build()
            .map_err(|e| FetchError::new(FetchErrorKind::Io, format!("HTTP client init failed: {e}")))?;
        Ok(Self { client })
    }
}

impl FeedFetcher for HttpFeedFetcher {
    fn get(&self, request: &FetchRequest) -> Result<FetchedBytes, FetchError> {
        if !request.url.starts_with("https://") {
            return Err(FetchError::new(
                FetchErrorKind::BlockedHost,
                format!("only HTTPS URLs are allowed: {}", request.url),
            ));
        }
        let response = self
            .client
            .get(&request.url)
            .send()
            .map_err(|e| {
                let kind = if e.is_connect() || e.is_timeout() {
                    FetchErrorKind::Offline
                } else {
                    FetchErrorKind::Network
                };
                FetchError::new(kind, format!("GET {} failed: {e}", request.url))
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(FetchError::new(
                FetchErrorKind::HttpStatus(status.as_u16()),
                format!("GET {} returned HTTP {}", request.url, status.as_u16()),
            ));
        }
        if let Some(len) = response.content_length() {
            if len > request.max_bytes {
                return Err(FetchError::new(
                    FetchErrorKind::TooLarge,
                    format!("GET {} announced {len} bytes (limit {})", request.url, request.max_bytes),
                ));
            }
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let last_modified = response
            .headers()
            .get("last-modified")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let mut bytes = Vec::new();
        response
            .take(request.max_bytes + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| FetchError::new(FetchErrorKind::Network, format!("GET {} read failed: {e}", request.url)))?;
        if bytes.len() as u64 > request.max_bytes {
            return Err(FetchError::new(
                FetchErrorKind::TooLarge,
                format!("GET {} exceeded {} bytes", request.url, request.max_bytes),
            ));
        }
        Ok(FetchedBytes {
            bytes,
            etag,
            last_modified,
        })
    }
}
