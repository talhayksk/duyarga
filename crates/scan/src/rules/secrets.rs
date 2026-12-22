//! Secret value helpers: Shannon entropy, placeholder allowlist, 4+8+4 masking
//! (values shorter than 16 characters are fully masked) and the redaction
//! filter applied to every snippet before it is stored or emitted. Raw secret
//! values are never returned from this module.

use super::CompiledSecretRule;

/// Secrets shorter than this are masked completely instead of 4 + mask + 4:
/// revealing the first 4 and last 4 characters of a 9..15 character value
/// would expose most of the secret.
pub const MIN_PARTIAL_MASK_LEN: usize = 16;

/// Substrings (lowercase) that mark an obviously non-secret placeholder value.
pub const PLACEHOLDER_SUBSTRINGS: &[&str] = &[
    "changeme",
    "change_me",
    "change-me",
    "your-",
    "your_",
    "yourapi",
    "example",
    "sample",
    "placeholder",
    "dummy",
    "xxxx",
    "todo",
    "<",
    "${",
    "{{",
    "}}",
    "••",
    "...",
    "insert_here",
    "replace_me",
    "not_a_secret",
];

const PLACEHOLDER_EXACT: &[&str] = &[
    "password",
    "passwd",
    "pwd",
    "secret",
    "token",
    "apikey",
    "api_key",
    "null",
    "none",
    "true",
    "false",
];

/// True when `value` is obviously a placeholder/sample and must not be reported.
pub fn is_placeholder(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.chars().count() < 4 {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if PLACEHOLDER_SUBSTRINGS.iter().any(|p| lower.contains(p)) {
        return true;
    }
    if PLACEHOLDER_EXACT.contains(&lower.as_str()) {
        return true;
    }
    // a value made of a single repeated character (e.g. "aaaaaaaaaaaa")
    let first = lower.chars().next().unwrap_or(' ');
    if lower.chars().all(|c| c == first) {
        return true;
    }
    // path-like or template-only values
    if trimmed.starts_with('/') || trimmed.starts_with("~/") || trimmed.starts_with('%') {
        return true;
    }
    false
}

/// Shannon entropy in bits per character.
pub fn shannon_entropy(value: &str) -> f64 {
    if value.is_empty() {
        return 0.0;
    }
    let bytes = value.as_bytes();
    let mut counts = [0usize; 256];
    for b in bytes {
        counts[*b as usize] += 1;
    }
    let len = bytes.len() as f64;
    let mut entropy = 0.0f64;
    for c in counts.iter().filter(|c| **c > 0) {
        let p = *c as f64 / len;
        entropy -= p * p.log2();
    }
    entropy
}

/// Masks a secret: first 4 characters + `••••••••` + last 4 characters.
/// Values shorter than 16 characters, and multi-line blocks (PEM), are masked
/// completely: with 4 + 8 + 4 a 9..15 character secret would expose most of its
/// characters (first 4 + last 4 of 9 = 8 of 9 visible).
pub fn mask_secret(value: &str) -> String {
    if value.contains('\n') || value.contains('\r') {
        return "••••••••".to_string();
    }
    let chars: Vec<char> = value.chars().collect();
    if chars.len() < MIN_PARTIAL_MASK_LEN {
        return "••••••••".to_string();
    }
    let first: String = chars[..4].iter().collect();
    let last: String = chars[chars.len() - 4..].iter().collect();
    format!("{first}••••••••{last}")
}

/// Applies every secret rule's regex to `text` and replaces each matched
/// secret value with its mask. Used for code snippets, secret snippets and any
/// future log/error text that might contain a secret.
pub fn redact_with(rules: &[CompiledSecretRule], text: &str) -> String {
    let mut current = text.to_string();
    for rule in rules {
        let mut out = String::with_capacity(current.len());
        let mut last = 0usize;
        let mut changed = false;
        for caps in rule.regex.captures_iter(&current) {
            let Some(m) = caps
                .get(rule.capture_group as usize)
                .or_else(|| caps.get(0))
            else {
                continue;
            };
            if m.start() == m.end() || m.start() < last {
                continue;
            }
            out.push_str(&current[last..m.start()]);
            out.push_str(&mask_secret(m.as_str()));
            last = m.end();
            changed = true;
        }
        if changed {
            out.push_str(&current[last..]);
            current = out;
        }
    }
    // Safety net: a truncated PEM block (BEGIN marker without END inside this
    // text) has everything after the marker masked, so partial snippets can
    // never leak key material.
    if let Some(idx) = current.find("PRIVATE KEY-----") {
        let after_marker = idx + "PRIVATE KEY-----".len();
        if !current[after_marker..].contains("-----END") {
            let mut truncated = current[..after_marker].to_string();
            truncated.push_str("••••••••");
            current = truncated;
        }
    }
    current
}
