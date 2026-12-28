//! Registry latest-version lookup (#18, architecture §5.9).
//!
//! Only two public registry origins are ever contacted, with HTTPS GET, the
//! package name as the only outbound data, redirects disabled, a 10 s timeout
//! and a 2 MiB body bound:
//!
//! * NuGet: `https://api.nuget.org/v3-flatcontainer/{id-lowercase}/index.json`
//! * npm:   `https://registry.npmjs.org/{name}` (scope `/` encoded as `%2F`)
//!
//! No authorization, cookie, API-key or user-agent identity header is sent.
//! Tests inject a fake `RegistryFetcher`; the real HTTP client lives only in
//! this module.

use crate::version::{is_valid_version, max_version};
use regex::Regex;
use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

pub const NUGET_REGISTRY_HOST: &str = "api.nuget.org";
pub const NPM_REGISTRY_HOST: &str = "registry.npmjs.org";
pub const REGISTRY_HOSTS: &[&str] = &[NUGET_REGISTRY_HOST, NPM_REGISTRY_HOST];

pub const REGISTRY_TIMEOUT_SECS: u64 = 10;
pub const MAX_REGISTRY_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryErrorKind {
    InvalidName,
    Network,
    HttpStatus,
    BadFormat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryError {
    pub kind: RegistryErrorKind,
    pub message: String,
}

impl RegistryError {
    pub fn new(kind: RegistryErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// Injectable latest-version lookup (production: `ReqwestRegistryFetcher`).
pub trait RegistryFetcher: Send + Sync {
    fn latest_version(&self, ecosystem: &str, name: &str) -> Result<String, RegistryError>;
}

/// Always fails with `Network` (fallback when the HTTP client cannot be built).
pub struct UnavailableRegistryFetcher;

impl RegistryFetcher for UnavailableRegistryFetcher {
    fn latest_version(&self, _ecosystem: &str, _name: &str) -> Result<String, RegistryError> {
        Err(RegistryError::new(
            RegistryErrorKind::Network,
            "registry client is unavailable in this environment",
        ))
    }
}

fn nuget_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$").unwrap())
}

fn npm_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(@[a-z0-9][a-z0-9._~-]{0,79}/)?[a-z0-9][a-z0-9._~-]{0,99}$").unwrap()
    })
}

/// Builds the single allowlisted registry URL for a package. The package name
/// is validated strictly so no other host, path or scheme can be reached.
pub fn registry_url(ecosystem: &str, name: &str) -> Result<String, RegistryError> {
    match ecosystem {
        "nuget" => {
            if !nuget_name_re().is_match(name) {
                return Err(RegistryError::new(
                    RegistryErrorKind::InvalidName,
                    "invalid NuGet package name",
                ));
            }
            Ok(format!(
                "https://{NUGET_REGISTRY_HOST}/v3-flatcontainer/{}/index.json",
                name.to_ascii_lowercase()
            ))
        }
        "npm" => {
            if !npm_name_re().is_match(name) {
                return Err(RegistryError::new(
                    RegistryErrorKind::InvalidName,
                    "invalid npm package name",
                ));
            }
            let path = name.replace('/', "%2F");
            Ok(format!("https://{NPM_REGISTRY_HOST}/{path}"))
        }
        _ => Err(RegistryError::new(
            RegistryErrorKind::InvalidName,
            "unsupported ecosystem",
        )),
    }
}

/// True when `url` points at one of the two allowlisted registry hosts with HTTPS.
pub fn is_allowlisted_registry_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    REGISTRY_HOSTS.contains(&host)
}

fn parse_nuget_body(body: &[u8]) -> Result<String, RegistryError> {
    let value: serde_json::Value = serde_json::from_slice(body)
        .map_err(|e| RegistryError::new(RegistryErrorKind::BadFormat, format!("nuget index: {e}")))?;
    let versions: Vec<String> = value
        .get("versions")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    max_version("nuget", &versions)
        .ok_or_else(|| RegistryError::new(RegistryErrorKind::BadFormat, "nuget index has no versions"))
}

fn parse_npm_body(body: &[u8]) -> Result<String, RegistryError> {
    let value: serde_json::Value = serde_json::from_slice(body)
        .map_err(|e| RegistryError::new(RegistryErrorKind::BadFormat, format!("npm document: {e}")))?;
    if let Some(latest) = value
        .get("dist-tags")
        .and_then(|t| t.get("latest"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| is_valid_version("npm", v))
    {
        return Ok(latest.to_string());
    }
    let versions: Vec<String> = value
        .get("versions")
        .and_then(|v| v.as_object())
        .map(|obj| obj.keys().cloned().collect())
        .unwrap_or_default();
    max_version("npm", &versions)
        .ok_or_else(|| RegistryError::new(RegistryErrorKind::BadFormat, "npm document has no versions"))
}

/// Parses a registry response body for the ecosystem into the latest stable version.
pub fn parse_latest(ecosystem: &str, body: &[u8]) -> Result<String, RegistryError> {
    match ecosystem {
        "nuget" => parse_nuget_body(body),
        "npm" => parse_npm_body(body),
        _ => Err(RegistryError::new(
            RegistryErrorKind::InvalidName,
            "unsupported ecosystem",
        )),
    }
}

/// Production registry client (HTTPS GET only, redirects off, bounded body).
pub struct ReqwestRegistryFetcher {
    client: reqwest::blocking::Client,
}

impl ReqwestRegistryFetcher {
    pub fn new() -> Result<Self, RegistryError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(REGISTRY_TIMEOUT_SECS))
            .connect_timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| RegistryError::new(RegistryErrorKind::Network, format!("http client: {e}")))?;
        Ok(Self { client })
    }

    fn fetch(&self, url: &str) -> Result<Vec<u8>, RegistryError> {
        if !is_allowlisted_registry_url(url) {
            return Err(RegistryError::new(
                RegistryErrorKind::InvalidName,
                "registry URL is not one of the two allowlisted hosts",
            ));
        }
        let mut response = self
            .client
            .get(url)
            .header("Accept", "application/json")
            .send()
            .map_err(|e| RegistryError::new(RegistryErrorKind::Network, format!("registry request failed: {e}")))?;
        if !response.status().is_success() {
            return Err(RegistryError::new(
                RegistryErrorKind::HttpStatus,
                format!("registry returned HTTP {}", response.status().as_u16()),
            ));
        }
        if let Some(len) = response.content_length() {
            if len > MAX_REGISTRY_BODY_BYTES as u64 {
                return Err(RegistryError::new(
                    RegistryErrorKind::BadFormat,
                    "registry response exceeds the 2 MiB bound",
                ));
            }
        }
        let mut body = Vec::new();
        let mut limited = response.by_ref().take((MAX_REGISTRY_BODY_BYTES + 1) as u64);
        limited
            .read_to_end(&mut body)
            .map_err(|e| RegistryError::new(RegistryErrorKind::Network, format!("registry read failed: {e}")))?;
        if body.len() > MAX_REGISTRY_BODY_BYTES {
            return Err(RegistryError::new(
                RegistryErrorKind::BadFormat,
                "registry response exceeds the 2 MiB bound",
            ));
        }
        Ok(body)
    }
}

impl RegistryFetcher for ReqwestRegistryFetcher {
    fn latest_version(&self, ecosystem: &str, name: &str) -> Result<String, RegistryError> {
        let url = registry_url(ecosystem, name)?;
        let body = self.fetch(&url)?;
        parse_latest(ecosystem, &body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_limited_to_the_two_registry_hosts_and_https() {
        assert_eq!(
            registry_url("nuget", "Newtonsoft.Json").unwrap(),
            "https://api.nuget.org/v3-flatcontainer/newtonsoft.json/index.json"
        );
        assert_eq!(
            registry_url("npm", "lodash").unwrap(),
            "https://registry.npmjs.org/lodash"
        );
        assert_eq!(
            registry_url("npm", "@angular/core").unwrap(),
            "https://registry.npmjs.org/@angular%2Fcore"
        );
        for bad in ["../evil", "a/b", "pkg?x=1", "pkg#frag", "", "pkg space", "pkg@1.0.0", "http://evil"] {
            assert!(registry_url("npm", bad).is_err(), "npm {bad:?} rejected");
            assert!(registry_url("nuget", bad).is_err(), "nuget {bad:?} rejected");
        }
        assert!(registry_url("pypi", "requests").is_err());
        for (eco, name) in [("nuget", "Newtonsoft.Json"), ("npm", "lodash"), ("npm", "@angular/core")] {
            assert!(is_allowlisted_registry_url(&registry_url(eco, name).unwrap()));
        }
        assert!(!is_allowlisted_registry_url("http://api.nuget.org/x"));
        assert!(!is_allowlisted_registry_url("https://evil.example/api.nuget.org"));
        assert!(!is_allowlisted_registry_url("https://api.nuget.org.evil.example/x"));
        assert!(!is_allowlisted_registry_url("https://registry.npmjs.org:444/x"));
    }

    #[test]
    fn parses_nuget_index_npm_doc_and_skips_prereleases() {
        let nuget = br#"{"versions":["12.0.1","13.0.1","13.0.3","14.0.0-beta.1"]}"#;
        assert_eq!(parse_latest("nuget", nuget).unwrap(), "13.0.3");
        assert!(parse_latest("nuget", b"{}").is_err());
        assert!(parse_latest("nuget", b"not json").is_err());

        let npm = br#"{"dist-tags":{"latest":"4.17.21"},"versions":{"4.17.20":{},"4.17.21":{}}}"#;
        assert_eq!(parse_latest("npm", npm).unwrap(), "4.17.21");
        let npm2 = br#"{"dist-tags":{"latest":"4.17.21"},"versions":{"4.17.20":{}}}"#;
        assert_eq!(parse_latest("npm", npm2).unwrap(), "4.17.21");
        let npm3 = br#"{"dist-tags":{"next":"5.0.0-rc.1"},"versions":{"4.17.20":{},"4.17.21":{},"5.0.0-rc.1":{}}}"#;
        assert_eq!(parse_latest("npm", npm3).unwrap(), "4.17.21");
        assert!(parse_latest("npm", b"{}").is_err());
    }

    #[test]
    fn unavailable_fetcher_always_reports_network() {
        let err = UnavailableRegistryFetcher.latest_version("npm", "lodash").unwrap_err();
        assert_eq!(err.kind, RegistryErrorKind::Network);
    }
}
