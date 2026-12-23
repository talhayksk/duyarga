//! Scope model of authorized active testing (architecture A6):
//! `target = { origin: "https://host[:port]", path_prefix: "/app" }`.
//!
//! Normalization rules (pinned by tests):
//!  - origin: parsed with a real URL parser; only `http`/`https`; no userinfo,
//!    query, fragment or path (a trailing `/` is tolerated); scheme and host are
//!    lowercased and default ports (80/443) are dropped;
//!  - path_prefix: starts with `/`, no `..`, no `?`/`#`, no whitespace/control;
//!    the empty string means `/`;
//!  - a request URL is in scope iff its origin equals a target origin exactly
//!    and its path is the target's `path_prefix` or below it on a segment
//!    boundary (`/app` covers `/app` and `/app/x`, never `/application`).
//!
//! `scope_hash` = lowercase hex SHA-256 of the canonical JSON of the normalized,
//! sorted targets: `[{"origin":"...","path_prefix":"..."},...]` — keys in
//! alphabetical order, no whitespace, entries sorted by `(origin, path_prefix)`,
//! duplicates removed (same canonical-JSON style as the approval payload hash).

use crate::error::{ActiveError, ActiveErrorKind};
use crate::MAX_TARGETS;
use crate::MAX_PATH_LEN;
use crate::MAX_PARAM_LEN;
use reqwest::Url;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Target {
    pub origin: String,
    pub path_prefix: String,
}

fn scope_err(field: &'static str, message: impl Into<String>) -> ActiveError {
    ActiveError::with_field(ActiveErrorKind::InvalidScope, field, message)
}

/// Normalizes and validates one target origin. Returns `scheme://host[:port]`.
pub fn normalize_origin(raw: &str) -> Result<String, ActiveError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(scope_err("targets", "target origin must not be empty"));
    }
    if raw.len() > 2048 {
        return Err(scope_err("targets", "target origin is too long"));
    }
    if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(scope_err("targets", "target origin contains whitespace or control characters"));
    }
    let url = Url::parse(raw).map_err(|e| scope_err("targets", format!("invalid target URL '{raw}': {e}")))?;
    let scheme = url.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(scope_err(
            "targets",
            format!("target URL must use http or https (got '{scheme}')"),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(scope_err("targets", "target URL must not contain user information"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(scope_err("targets", "target URL must not contain a query or fragment"));
    }
    if url.path() != "/" && !url.path().is_empty() {
        return Err(scope_err(
            "targets",
            "target origin must not contain a path (use path_prefix for a sub-path)",
        ));
    }
    if url.host_str().map(|h| h.is_empty()).unwrap_or(true) {
        return Err(scope_err("targets", "target URL has no host"));
    }
    // `Url::origin().ascii_serialization()` lowercases the host, drops a default
    // port (80 for http, 443 for https) and keeps IPv6 brackets / non-default ports.
    Ok(url.origin().ascii_serialization())
}

/// Validates a scope path (`path_prefix`, protected path or probe path):
/// absolute, no traversal, no query/fragment, bounded.
pub fn validate_scope_path(raw: &str) -> Result<String, ActiveError> {
    let path = raw.trim();
    if path.is_empty() {
        return Err(scope_err("path", "path must not be empty"));
    }
    if !path.starts_with('/') {
        return Err(scope_err("path", "path must start with '/'"));
    }
    if path.len() > MAX_PATH_LEN {
        return Err(scope_err("path", format!("path must be at most {MAX_PATH_LEN} characters")));
    }
    if path.contains("..") {
        return Err(scope_err("path", "path must not contain '..'"));
    }
    if path.contains('?') || path.contains('#') || path.contains('\\') {
        return Err(scope_err("path", "path must not contain '?', '#' or '\\'"));
    }
    if path.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"') {
        return Err(scope_err("path", "path must not contain whitespace, control characters or quotes"));
    }
    Ok(path.to_string())
}

/// Normalizes a `path_prefix`: empty means `/`; otherwise a valid scope path.
pub fn normalize_path_prefix(raw: &str) -> Result<String, ActiveError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok("/".to_string());
    }
    validate_scope_path(trimmed)
}

/// Normalizes and validates the authorized targets: 1..=20 targets; duplicates
/// are removed; the result is sorted by `(origin, path_prefix)`.
pub fn normalize_targets(raw: &[(String, String)]) -> Result<Vec<Target>, ActiveError> {
    if raw.is_empty() {
        return Err(scope_err("targets", "at least one target is required"));
    }
    if raw.len() > MAX_TARGETS {
        return Err(scope_err(
            "targets",
            format!("at most {MAX_TARGETS} targets may be authorized"),
        ));
    }
    let mut out: Vec<Target> = Vec::with_capacity(raw.len());
    for (origin_raw, prefix_raw) in raw {
        let origin = normalize_origin(origin_raw)?;
        let path_prefix = normalize_path_prefix(prefix_raw).map_err(|e| {
            ActiveError::with_field(
                ActiveErrorKind::InvalidScope,
                "targets",
                format!("invalid path_prefix '{prefix_raw}': {}", e.message),
            )
        })?;
        out.push(Target { origin, path_prefix });
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// Validates a reflection probe parameter name: `^[A-Za-z0-9_.-]{1,32}$`.
pub fn validate_param_name(raw: &str) -> Result<String, ActiveError> {
    let param = raw.trim();
    if param.is_empty() || param.len() > MAX_PARAM_LEN {
        return Err(scope_err(
            "param",
            format!("parameter name must be between 1 and {MAX_PARAM_LEN} characters"),
        ));
    }
    if !param
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
    {
        return Err(scope_err(
            "param",
            "parameter name may contain only ASCII letters, digits, '_', '.' and '-'",
        ));
    }
    Ok(param.to_string())
}

/// True when `path` is `prefix` itself or below it on a segment boundary.
/// `/` covers every path.
pub fn path_in_prefix(path: &str, prefix: &str) -> bool {
    if prefix == "/" {
        return path.starts_with('/');
    }
    if path == prefix {
        return true;
    }
    match path.strip_prefix(prefix) {
        Some(rest) => rest.starts_with('/'),
        None => false,
    }
}

/// True when at least one authorized target covers `path`.
pub fn scope_covers_path(targets: &[Target], path: &str) -> bool {
    targets.iter().any(|t| path_in_prefix(path, &t.path_prefix))
}

/// True when `url` is inside the authorized scope: exact origin match and path
/// under that target's `path_prefix` (query strings do not affect scope).
pub fn scope_contains(targets: &[Target], url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let origin = url.origin().ascii_serialization();
    let path = url.path();
    targets
        .iter()
        .any(|t| t.origin == origin && path_in_prefix(path, &t.path_prefix))
}

/// Canonical JSON of the normalized, sorted, deduplicated targets.
pub fn canonical_targets_json(targets: &[Target]) -> String {
    let mut sorted: Vec<&Target> = targets.iter().collect();
    sorted.sort();
    sorted.dedup();
    let items: Vec<String> = sorted
        .iter()
        .map(|t| {
            format!(
                "{{\"origin\":{},\"path_prefix\":{}}}",
                serde_json::to_string(&t.origin).unwrap_or_else(|_| "\"\"".to_string()),
                serde_json::to_string(&t.path_prefix).unwrap_or_else(|_| "\"\"".to_string())
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// Lowercase hex SHA-256 of [`canonical_targets_json`].
pub fn scope_hash(targets: &[Target]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical_targets_json(targets).as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Parses a JSON targets array (`authorizations.targets_json` /
/// `active_runs` payloads) back into normalized targets.
pub fn targets_from_json(raw: &str) -> Result<Vec<Target>, ActiveError> {
    #[derive(serde::Deserialize)]
    struct RawTarget {
        origin: String,
        path_prefix: String,
    }
    let raw_targets: Vec<RawTarget> = serde_json::from_str(raw)
        .map_err(|e| scope_err("targets", format!("stored targets are invalid: {e}")))?;
    let pairs: Vec<(String, String)> = raw_targets
        .into_iter()
        .map(|t| (t.origin, t.path_prefix))
        .collect();
    normalize_targets(&pairs)
}

/// Target origin as a `Url`-compatible string with a trailing `/`.
pub fn origin_base(origin: &str) -> String {
    format!("{origin}/")
}

/// True when the normalized origin is plain `http://` (E-23 shows the "şifresiz" warning).
pub fn is_plain_http_origin(origin: &str) -> bool {
    origin.starts_with("http://")
}

/// Parses a `host[:port]` header-safe string into host and port for a scheme.
pub fn host_and_port(url: &Url) -> Option<(String, u16)> {
    let host = url.host_str()?.to_string();
    let port = url.port_or_known_default()?;
    Some((host, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_hash_is_sha256_of_canonical_sorted_targets() {
        let t = vec![
            Target { origin: "https://b.example".into(), path_prefix: "/app".into() },
            Target { origin: "https://a.example".into(), path_prefix: "/".into() },
        ];
        let canonical = canonical_targets_json(&t);
        assert_eq!(
            canonical,
            r#"[{"origin":"https://a.example","path_prefix":"/"},{"origin":"https://b.example","path_prefix":"/app"}]"#
        );
        let mut hasher = Sha256::new();
        hasher.update(canonical.as_bytes());
        assert_eq!(scope_hash(&t), format!("{:x}", hasher.finalize()));

        // Order and duplicates do not change the hash.
        let mut reordered = t.clone();
        reordered.reverse();
        reordered.push(t[0].clone());
        assert_eq!(scope_hash(&reordered), scope_hash(&t));
    }
}
