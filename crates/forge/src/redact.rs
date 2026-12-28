//! Token redaction and bounded output summaries for git/GitHub output.
//! No token value, `ghp_...` / `github_pat_...` shaped literal or `x-access-token`
//! secret may survive into stored summaries, error messages, events or reports.

use regex::Regex;
use std::sync::OnceLock;

/// Replacement used for every redacted secret.
pub const REDACTED: &str = "***";

fn token_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{16,})").expect("token regex")
    })
}

/// Redacts every GitHub-token-shaped literal in `text`.
pub fn redact_tokens(text: &str) -> String {
    token_pattern().replace_all(text, REDACTED).into_owned()
}

/// Redacts `secret` verbatim (when known) and any token-shaped literal.
pub fn redact_with_secret(text: &str, secret: Option<&str>) -> String {
    let mut out = text.to_string();
    if let Some(secret) = secret {
        if !secret.is_empty() {
            out = out.replace(secret, REDACTED);
        }
    }
    redact_tokens(&out)
}

/// Bounds `text` to `max_chars` characters (appends an ellipsis when cut).
pub fn bound_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Builds a bounded, redacted single summary of git stdout/stderr.
/// The last non-empty lines win because git prints its diagnostic last.
pub fn summarize_output(stdout: &str, stderr: &str, secret: Option<&str>, max_chars: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (label, text) in [("stdout", stdout), ("stderr", stderr)] {
        let cleaned: Vec<&str> = text
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .collect();
        if cleaned.is_empty() {
            continue;
        }
        // Keep the tail lines (diagnostics come last) to stay bounded.
        let tail: Vec<&str> = cleaned.iter().rev().take(8).rev().copied().collect();
        let joined = tail.join("\n");
        let redacted = redact_with_secret(&joined, secret);
        parts.push(format!("{label}: {}", bound_text(&redacted, max_chars / 2)));
    }
    let summary = parts.join("\n");
    bound_text(&summary, max_chars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_shapes_and_known_secret_are_redacted() {
        let raw = "fatal: unable to access https://x-access-token:ghp_abcdefghijklmnopqrstuvwxyz0123@github.com/o/r.git\n\
                   remote: github_pat_11ABCDEFG_abcdefghijklmnop rejected";
        let out = redact_tokens(raw);
        assert!(!out.contains("ghp_"));
        assert!(!out.contains("github_pat_"));
        assert!(out.contains(REDACTED));

        let secret = "my-raw-secret-value";
        let out = redact_with_secret("echo my-raw-secret-value here", Some(secret));
        assert_eq!(out, "echo *** here");
    }

    #[test]
    fn output_summary_is_bounded_and_redacted() {
        let big = "x".repeat(5000);
        let out = summarize_output(&big, "fatal: ghp_abcdefghijklmnopqrstuvwxyz0123\nsecond", Some("token-123"), 200);
        assert!(out.chars().count() <= 200);
        assert!(!out.contains("ghp_"));
        assert!(out.contains("stderr:"));
    }
}
