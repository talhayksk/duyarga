//! Single masking layer of the evidence report (architecture §8.5).
//!
//! Secret patterns mirror the bundled seed rule packs (`DUY-SEC-*` rules in
//! `kb/seed/rules/*.rulepack.json`); the `report.rs` test asserts that every
//! bundled secret pattern is listed here. Two extra AI-provider key shapes
//! (`sk-…`, `AIza…`) are added because users may paste an API key into a free
//! text note; the AI key itself never exists in the database.
//!
//! Mask format: first 4 + `••••••••` + last 4 for secrets of at least 16
//! characters; shorter values and multi-line blocks are masked completely.

use regex::Regex;
use std::sync::OnceLock;

pub const MIN_PARTIAL_MASK_LEN: usize = 16;
pub const MASK: &str = "••••••••";

pub struct SecretPattern {
    pub pattern: &'static str,
    pub capture_group: usize,
}

/// Mirrors `kb/seed/rules/dotnet_csharp.rulepack.json` secret rules (class `secret`).
pub const SECRET_PATTERNS: &[SecretPattern] = &[
    // DUY-SEC-AWSKEY
    SecretPattern { pattern: r"\bAKIA[0-9A-Z]{16}\b", capture_group: 0 },
    // DUY-SEC-PRIVATEKEY
    SecretPattern {
        pattern: r"-----BEGIN (?:RSA |EC |OPENSSH |DSA |PGP )?PRIVATE KEY-----[\s\S]*?-----END (?:RSA |EC |OPENSSH |DSA |PGP )?PRIVATE KEY-----",
        capture_group: 0,
    },
    // DUY-SEC-CONNSTR
    SecretPattern { pattern: r#"(?i)(?:^|[;"'\s])(?:Password|Pwd)\s*=\s*([^;"'\s]{4,})"#, capture_group: 1 },
    // DUY-SEC-JWT
    SecretPattern {
        pattern: r#"(?i)"?jwt[_.:-]?(?:signing[_.:-]?)?(?:secret|key)"?\s*[:=]\s*["']([^"'\s]{12,})["']"#,
        capture_group: 1,
    },
    // DUY-SEC-GITHUB
    SecretPattern { pattern: r"\b(?:ghp_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{30,})\b", capture_group: 0 },
    // DUY-SEC-GOOGLE
    SecretPattern { pattern: r"\bAIza[0-9A-Za-z_\-]{35}\b", capture_group: 0 },
    // DUY-SEC-AZURE
    SecretPattern { pattern: r"AccountKey=([A-Za-z0-9+/]{40,}={0,2})", capture_group: 1 },
    // DUY-SEC-STRIPE
    SecretPattern { pattern: r"\bsk_live_[0-9A-Za-z]{16,}\b", capture_group: 0 },
    // Extra (not in the seed packs): provider API key shapes that a user could
    // paste into a free-text instruction/note (OpenAI/Anthropic `sk-…`,
    // Google `AIza…` of any length >= 20).
    SecretPattern { pattern: r"\bsk-(?:ant-|proj-)?[A-Za-z0-9_\-]{16,}\b", capture_group: 0 },
    SecretPattern { pattern: r"\bAIza[0-9A-Za-z_\-]{20,}\b", capture_group: 0 },
];

struct CompiledPattern {
    regex: Regex,
    capture_group: usize,
}

fn compiled() -> &'static [CompiledPattern] {
    static COMPILED: OnceLock<Vec<CompiledPattern>> = OnceLock::new();
    COMPILED.get_or_init(|| {
        SECRET_PATTERNS
            .iter()
            .map(|p| CompiledPattern {
                regex: Regex::new(p.pattern).expect("report secret pattern compiles"),
                capture_group: p.capture_group,
            })
            .collect()
    })
}

/// Masks a secret value (4 + mask + 4; shorter or multi-line values fully masked).
pub fn mask_secret(value: &str) -> String {
    if value.contains('\n') || value.contains('\r') {
        return MASK.to_string();
    }
    let chars: Vec<char> = value.chars().collect();
    if chars.len() < MIN_PARTIAL_MASK_LEN {
        return MASK.to_string();
    }
    let first: String = chars[..4].iter().collect();
    let last: String = chars[chars.len() - 4..].iter().collect();
    format!("{first}{MASK}{last}")
}

/// Applies every secret pattern to `text` and replaces each matched secret with its mask.
pub fn redact(text: &str) -> String {
    let mut current = text.to_string();
    for compiled in compiled() {
        let mut out = String::with_capacity(current.len());
        let mut last = 0usize;
        let mut changed = false;
        for caps in compiled.regex.captures_iter(&current) {
            let Some(m) = caps.get(compiled.capture_group).or_else(|| caps.get(0)) else {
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
    // Safety net: a truncated PEM block (BEGIN marker without END) has
    // everything after the marker masked.
    if let Some(idx) = current.find("PRIVATE KEY-----") {
        let after_marker = idx + "PRIVATE KEY-----".len();
        if !current[after_marker..].contains("-----END") {
            let mut truncated = current[..after_marker].to_string();
            truncated.push_str(MASK);
            current = truncated;
        }
    }
    current
}
