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

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decodes every valid `%XX` escape once (invalid escapes are left untouched).
fn percent_decode_once(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn has_traversal_shape(path: &str) -> bool {
    if path.contains('\\') {
        return true;
    }
    path.split('/').any(|seg| seg == "." || seg == "..")
}

fn has_encoded_dot_or_separator(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c")
}

/// True when `path` hides a dot segment, backslash or encoded `/`, `.` or `\`
/// (`%2e`, `%2f`, `%5c`), including double encoding (`%252e`) (S2-06). Scope
/// checks treat such a path as out of scope so a server that percent-decodes
/// can never be sent a path that resolves outside the authorized `path_prefix`.
pub fn path_has_encoded_traversal(path: &str) -> bool {
    let mut current = path.to_string();
    for _ in 0..4 {
        if has_traversal_shape(&current) || has_encoded_dot_or_separator(&current) {
            return true;
        }
        let decoded = percent_decode_once(&current);
        if decoded == current {
            return false;
        }
        current = decoded;
    }
    has_traversal_shape(&current) || has_encoded_dot_or_separator(&current)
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
    if path_has_encoded_traversal(path) {
        return Err(scope_err(
            "path",
            "path must not contain encoded dot segments, slashes or backslashes",
        ));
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
/// `/` covers every path. A path or prefix with hidden encoded traversal
/// (`%2e%2e`, `%2f`, `%5c`, double-encoded forms) never matches (S2-06).
pub fn path_in_prefix(path: &str, prefix: &str) -> bool {
    if path_has_encoded_traversal(path) || path_has_encoded_traversal(prefix) {
        return false;
    }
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

    #[test]
    fn encoded_traversal_and_separators_never_match_the_prefix() {
        let targets = normalize_targets(&[("https://app.example".into(), "/app".into())]).unwrap();
        // Direct prefix checks (no URL normalisation in between) - S2-06.
        for path in [
            "/app/%2e%2e/admin",
            "/app/%2E%2E/admin",
            "/app/..%2fadmin",
            "/app/%2e/admin",
            "/app/%252e%252e/admin",
            "/app/x%2f..%2f..%2fadmin",
            "/app/%5c..%5cadmin",
            "/app/x%5c",
        ] {
            assert!(
                !path_in_prefix(path, "/app"),
                "{path} must not be inside /app"
            );
        }
        assert!(path_in_prefix("/app", "/app"));
        assert!(path_in_prefix("/app/items", "/app"));
        assert!(path_in_prefix("/app/a%20b", "/app"));
        assert!(!path_in_prefix("/application", "/app"));

        // Full URL scope check: the encoded forms are out of scope, normal ones stay in.
        for raw in [
            "https://app.example/app/%2e%2e/admin",
            "https://app.example/app/%2E%2E/admin",
            "https://app.example/app/..%2fadmin",
            "https://app.example/app/%252e%252e/admin",
            "https://app.example/app/%5c..%5cadmin",
        ] {
            let url = Url::parse(raw).unwrap();
            assert!(!scope_contains(&targets, &url), "{raw} -> {:?}", url.path());
        }
        assert!(scope_contains(
            &targets,
            &Url::parse("https://app.example/app/items").unwrap()
        ));
        assert!(scope_contains(
            &targets,
            &Url::parse("https://app.example/app/a%20b").unwrap()
        ));

        // Helper and scope-path validation reject encoded traversal/separators.
        assert!(path_has_encoded_traversal("/app/%2e%2e"));
        assert!(path_has_encoded_traversal("/app/%252e%252e/x"));
        assert!(path_has_encoded_traversal("/app/a%2fb"));
        assert!(path_has_encoded_traversal("/app/a%5cb"));
        assert!(!path_has_encoded_traversal("/app/a%20b"));
        assert!(!path_has_encoded_traversal("/app/items"));
        for bad in [
            "/app/%2e%2e",
            "/app/%2E%2E/x",
            "/app/%2f",
            "/app/%5c",
            "/app/%252e%252e",
            "/app/x%2e",
        ] {
            assert!(validate_scope_path(bad).is_err(), "{bad} must be rejected");
        }
        assert!(validate_scope_path("/app/items").is_ok());
        assert!(validate_scope_path("/api/v2/items").is_ok());
    }
}
