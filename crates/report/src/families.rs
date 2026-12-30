//! Finding-family table and group summary (architecture §14.1).
//!
//! The single source of truth shared with the UI: `fixtures/finding-families.json`
//! pins the input/output pairs; `crates/report/tests/report.rs` and the FE
//! `domain/findingFamilies.ts` test both read that file.
//!
//! Priority (first match wins):
//! 1. dependency finding with a package location → `dep-<eco>-<pkg>-<ver>`;
//! 2. active finding → `active-<check_class slug>` (class label, never a CWE);
//! 3. secret origin or CWE-798 → `cwe-798`;
//! 4. known code CWE map → `cwe-<n>`;
//! 5. unknown CWE with a title → `cwe-<n>` + `<title> (CWE-<n>)`;
//! 6. no CWE but a rule id → `rule-<rule slug>`;
//! 7. none → `origin-<origin>`.

use crate::model::{severity_label, status_label};
use duyarga_contract::commands::{ReportGroup, ReportSeverityCounts};
use duyarga_contract::finding::Location;
use duyarga_contract::vocab::{FindingStatus, Origin, Severity};

/// Input of `classify_family` (one finding).
#[derive(Debug, Clone)]
pub struct FamilyInput<'a> {
    pub origin: Origin,
    pub rule_id: Option<&'a str>,
    pub cwe_id: Option<&'a str>,
    pub cwe_title: Option<&'a str>,
    pub location: Option<&'a Location>,
    /// Explicit active check class when known (e.g. from `active_test_evidence`).
    pub check_class: Option<&'a str>,
}

/// Result of the family table: stable slug key + fixed title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Family {
    pub key: String,
    pub title: String,
}

pub const ACTIVE_SECURITY_HEADERS_CONFIG: &str = "security_headers_config";
pub const ACTIVE_TLS_BASICS: &str = "tls_basics";
pub const ACTIVE_AUTH_REQUIRED_PROBE: &str = "auth_required_probe";
pub const ACTIVE_INPUT_REFLECTION_PROBE: &str = "input_reflection_probe";
pub const ACTIVE_CLASS_LABEL_SECURITY_HEADERS_CONFIG: &str = "Güvenlik başlıkları ve yapılandırma";
pub const ACTIVE_CLASS_LABEL_TLS_BASICS: &str = "TLS temelleri";
pub const ACTIVE_CLASS_LABEL_AUTH_REQUIRED_PROBE: &str = "Giriş doğrulama (korumalı yollar)";
pub const ACTIVE_CLASS_LABEL_INPUT_REFLECTION_PROBE: &str = "Girdi yansıması (GET parametresi)";

/// Active check-class label shared by the run table and the family group
/// heading (must stay identical to the UI `ACTIVE_CHECK_CLASSES` labels).
pub fn active_check_class_label(class: &str) -> &str {
    match class {
        ACTIVE_SECURITY_HEADERS_CONFIG => ACTIVE_CLASS_LABEL_SECURITY_HEADERS_CONFIG,
        ACTIVE_TLS_BASICS => ACTIVE_CLASS_LABEL_TLS_BASICS,
        ACTIVE_AUTH_REQUIRED_PROBE => ACTIVE_CLASS_LABEL_AUTH_REQUIRED_PROBE,
        ACTIVE_INPUT_REFLECTION_PROBE => ACTIVE_CLASS_LABEL_INPUT_REFLECTION_PROBE,
        other => other,
    }
}

/// Derives the active check class from a DUY-ACT-<nnn> rule id.
pub fn active_check_class_for_rule(rule_id: &str) -> Option<&'static str> {
    let upper = rule_id.trim().to_ascii_uppercase();
    let number = upper.strip_prefix("DUY-ACT-")?;
    let n: u32 = number.parse().ok()?;
    match n {
        1..=9 => Some(ACTIVE_SECURITY_HEADERS_CONFIG),
        10..=12 => Some(ACTIVE_TLS_BASICS),
        20 => Some(ACTIVE_AUTH_REQUIRED_PROBE),
        21 => Some(ACTIVE_INPUT_REFLECTION_PROBE),
        _ => None,
    }
}

/// ASCII lowercase slug: non-alphanumeric characters collapse into single
/// `-`, leading/trailing `-` trimmed. Empty input yields `unknown`.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "unknown".to_string()
    } else {
        trimmed
    }
}

fn ecosystem_label(ecosystem: &str) -> &str {
    if ecosystem.eq_ignore_ascii_case("nuget") {
        "NuGet"
    } else if ecosystem.eq_ignore_ascii_case("npm") {
        "npm"
    } else {
        ecosystem
    }
}

fn parse_cwe_number(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let upper = trimmed.to_ascii_uppercase();
    let digits = upper.strip_prefix("CWE-").unwrap_or(&upper);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok()
}

/// Known code CWE labels (architecture §14.1 row 4).
pub fn known_cwe_title(n: u32) -> Option<&'static str> {
    match n {
        79 => Some("XSS (CWE-79)"),
        89 => Some("SQL enjeksiyonu (CWE-89)"),
        502 => Some("Güvenli olmayan deserialization (CWE-502)"),
        918 => Some("SSRF (CWE-918)"),
        95 => Some("Dinamik kod çalıştırma (CWE-95)"),
        922 => Some("Hassas veri saklama (CWE-922)"),
        321 => Some("Sabit kodlanmış kriptografik anahtar (CWE-321)"),
        352 => Some("CSRF (CWE-352)"),
        915 => Some("Aşırı bağlama (overposting) (CWE-915)"),
        1321 => Some("Prototype pollution (CWE-1321)"),
        _ => None,
    }
}

fn origin_other(origin: Origin) -> Family {
    match origin {
        Origin::Secret => Family {
            key: "origin-secret".to_string(),
            title: "Diğer sır bulguları".to_string(),
        },
        Origin::Code => Family {
            key: "origin-code".to_string(),
            title: "Diğer kod bulguları".to_string(),
        },
        Origin::Dependency | Origin::Active => Family {
            key: format!("origin-{}", origin.as_str()),
            title: "Diğer bulgular".to_string(),
        },
    }
}

/// Classifies one finding into its family (key + fixed title).
pub fn classify_family(input: &FamilyInput<'_>) -> Family {
    // 1. Dependency finding with a package location.
    if input.origin == Origin::Dependency {
        if let Some(Location::Package {
            package,
            ecosystem,
            version,
        }) = input.location
        {
            let eco_label = ecosystem_label(ecosystem);
            let key = format!(
                "dep-{}-{}-{}",
                slug(eco_label),
                slug(package),
                slug(version)
            );
            let title = format!(
                "Bağımlılık açığı — {} {} ({})",
                package.trim(),
                version.trim(),
                eco_label
            );
            return Family { key, title };
        }
    }

    // 2. Active-test finding: the control-class label, never a single CWE.
    if input.origin == Origin::Active {
        let class = input
            .check_class
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                input
                    .rule_id
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .and_then(active_check_class_for_rule)
            })
            .unwrap_or("unknown");
        return Family {
            key: format!("active-{}", slug(class)),
            title: active_check_class_label(class).to_string(),
        };
    }

    // 3. Embedded secret origin or explicit CWE-798.
    let cwe_number = input.cwe_id.and_then(parse_cwe_number);
    if input.origin == Origin::Secret || cwe_number == Some(798) {
        return Family {
            key: "cwe-798".to_string(),
            title: "Gömülü sırlar (CWE-798)".to_string(),
        };
    }

    // 4./5. Known CWE title, then unknown CWE with a title.
    if let Some(n) = cwe_number {
        if let Some(title) = known_cwe_title(n) {
            return Family {
                key: format!("cwe-{n}"),
                title: title.to_string(),
            };
        }
        if let Some(cwe_title) = input.cwe_title.map(str::trim).filter(|s| !s.is_empty()) {
            return Family {
                key: format!("cwe-{n}"),
                title: format!("{cwe_title} (CWE-{n})"),
            };
        }
    }

    // 6. No CWE but a rule id.
    if let Some(rule_id) = input.rule_id.map(str::trim).filter(|s| !s.is_empty()) {
        return Family {
            key: format!("rule-{}", slug(rule_id)),
            title: rule_id.to_string(),
        };
    }

    // 7. Nothing else: origin fallback.
    origin_other(input.origin)
}

/// Turkish alphabetical rank for tr-TR A–Z collation (case-insensitive).
pub fn tr_rank(ch: char) -> u16 {
    let lower = match ch {
        'I' => 'ı'.to_string(),
        'İ' => 'i'.to_string(),
        other => other.to_lowercase().collect::<String>(),
    };
    let c = lower.chars().next().unwrap_or(' ');
    const ORDER: &[char] = &[
        'a', 'b', 'c', 'ç', 'd', 'e', 'f', 'g', 'ğ', 'h', 'ı', 'i', 'j', 'k', 'l', 'm', 'n', 'o',
        'ö', 'p', 'r', 's', 'ş', 't', 'u', 'ü', 'v', 'y', 'z',
    ];
    ORDER
        .iter()
        .position(|x| *x == c)
        .map(|p| p as u16)
        .unwrap_or(1000 + c as u16)
}

/// Compares two titles using Turkish alphabetical order (uppercase/lowercase
/// folded; ties broken by the raw strings).
pub fn tr_collate(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.chars();
    let mut bi = b.chars();
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => break,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) => {
                let (rx, ry) = (tr_rank(x), tr_rank(y));
                if rx != ry {
                    return rx.cmp(&ry);
                }
            }
        }
    }
    a.cmp(b)
}

/// Severity ordering rank for group sorting: `None` sorts last.
pub fn severity_sort_rank(severity: Option<Severity>) -> i16 {
    match severity {
        Some(s) => s.rank() as i16,
        None => -1,
    }
}

/// Deterministic group order: (1) highest severity (Kritik→Bilinmiyor; None
/// last), (2) count descending, (3) title tr-TR A–Z, (4) key.
pub fn compare_groups(a: &ReportGroup, b: &ReportGroup) -> std::cmp::Ordering {
    severity_sort_rank(b.highest_severity)
        .cmp(&severity_sort_rank(a.highest_severity))
        .then_with(|| b.count.cmp(&a.count))
        .then_with(|| tr_collate(&a.title, &b.title))
        .then_with(|| a.key.cmp(&b.key))
}

fn severity_counts_text(c: &ReportSeverityCounts) -> String {
    format!(
        "Kritik {} · Yüksek {} · Orta {} · Düşük {} · Bilgi {} · Bilinmiyor {}",
        c.critical, c.high, c.medium, c.low, c.info, c.unknown
    )
}

fn status_counts_text(counts: &std::collections::BTreeMap<String, u32>) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for status in FindingStatus::UI_ORDER {
        let n = counts.get(status.as_str()).copied().unwrap_or(0);
        if n > 0 {
            parts.push(format!("{n} {}", status_label(*status)));
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(", "))
    }
}

/// Shared group summary line (architecture §14.1):
/// `[En yüksek: <Önem> • ]Kritik <c> · Yüksek <h> · Orta <m> · Düşük <l> · Bilgi <i> · Bilinmiyor <u>[ • Durum: <n> açık, …]`.
pub fn group_summary(group: &ReportGroup) -> String {
    let mut out = String::new();
    if let Some(sev) = group.highest_severity {
        out.push_str(&format!("En yüksek: {} • ", severity_label(sev)));
    }
    out.push_str(&severity_counts_text(&group.severity_counts));
    if let Some(status_counts) = &group.status_counts {
        if let Some(text) = status_counts_text(status_counts) {
            out.push_str(&format!(" • Durum: {text}"));
        }
    }
    out
}
