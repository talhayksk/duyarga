//! Advisory matching helpers (#18).
//!
//! Matching rule (documented in the build report): a KB advisory matches an
//! inventory item when the package (ecosystem + case-insensitive name) is the
//! advisory's package and the item's installed version falls inside the OSV
//! affected ranges stored in the KB (`knowledge::range_match`). An advisory
//! without stored ranges never matches — we never guess. When the KB has no
//! record for the package, the item stays `knowledge = "unknown"` with no
//! advisory rows (honest "bilinmiyor").

use crate::version::advisory_matches;
use duyarga_knowledge::kb::Advisory;

/// One KB advisory that affects the installed version, plus its per-advisory
/// knowledge level (computed after KEV/EPSS enrichment).
#[derive(Debug, Clone, PartialEq)]
pub struct MatchedAdvisory {
    pub advisory: Advisory,
    /// `known` | `partial` | `unknown`
    pub knowledge: &'static str,
}

/// Per-advisory knowledge level from the data actually present:
/// `known` when a severity and a CVSS score are both known, `partial` when
/// some field is known, `unknown` when nothing but the OSV id is known.
pub fn advisory_knowledge(
    severity_label: &str,
    cvss_score: Option<f64>,
    kev: Option<bool>,
    epss_score: Option<f64>,
) -> &'static str {
    if severity_label != "unknown" && cvss_score.is_some() {
        "known"
    } else if severity_label != "unknown" || cvss_score.is_some() || kev.is_some() || epss_score.is_some() {
        "partial"
    } else {
        "unknown"
    }
}

/// Item-level knowledge from the KB lookup outcome: `known` when at least one
/// advisory matches the installed version, `partial` when the KB knows the
/// package but no stored range matches (or the installed version is unknown),
/// `unknown` when the KB has no record of the package at all.
pub fn item_knowledge(
    kb_advisory_count: usize,
    matched_count: usize,
    installed_known: bool,
) -> &'static str {
    if matched_count > 0 {
        "known"
    } else if kb_advisory_count > 0 && installed_known {
        "partial"
    } else {
        "unknown"
    }
}

/// Filters the KB advisories of a package to the ones affecting `installed`.
/// A `knowledge` value is attached per matched advisory.
pub fn match_advisories(
    ecosystem: &str,
    installed: Option<&str>,
    kb_advisories: &[Advisory],
    mut enrichment: impl FnMut(&Advisory) -> (Option<bool>, Option<f64>),
) -> (Vec<MatchedAdvisory>, usize) {
    let mut matched = Vec::new();
    if let Some(installed) = installed {
        for advisory in kb_advisories {
            if !advisory_matches(ecosystem, installed, &advisory.ranges) {
                continue;
            }
            let (kev, epss) = enrichment(advisory);
            let knowledge = advisory_knowledge(
                advisory.severity.as_str(),
                advisory.cvss_score,
                kev,
                epss,
            );
            matched.push(MatchedAdvisory {
                advisory: advisory.clone(),
                knowledge,
            });
        }
        matched.sort_by(|a, b| a.advisory.osv_id.cmp(&b.advisory.osv_id));
    }
    (matched, kb_advisories.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use duyarga_contract::vocab::Severity;

    fn advisory(id: &str, ranges_json: &str, severity: Severity, cvss: Option<f64>) -> Advisory {
        Advisory {
            osv_id: id.into(),
            ecosystem: "npm".into(),
            package: "lodash".into(),
            ranges: serde_json::from_str(ranges_json).unwrap(),
            aliases: vec!["CVE-2020-8203".into()],
            cve_ids: vec!["CVE-2020-8203".into()],
            cwe_ids: vec![],
            severity,
            severity_source: "cvss_v3".into(),
            cvss_score: cvss,
            cvss_vector: None,
            fixed_versions: vec!["4.17.19".into()],
            summary: "Prototype pollution".into(),
            published: None,
            withdrawn: None,
            source_url: None,
        }
    }

    #[test]
    fn matching_uses_affected_ranges_and_never_guesses() {
        let kb = vec![
            advisory("GHSA-a", r#"[{"introduced":"0"},{"fixed":"4.17.19"}]"#, Severity::High, Some(7.4)),
            advisory("GHSA-b", "[]", Severity::Unknown, None),
            advisory("GHSA-c", r#"[{"introduced":"5.0.0"}]"#, Severity::Medium, None),
        ];
        // 4.17.15 is affected by GHSA-a only; GHSA-b has no stored ranges.
        let (matched, total) = match_advisories("npm", Some("4.17.15"), &kb, |_| (Some(false), None));
        assert_eq!(total, 3);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].advisory.osv_id, "GHSA-a");
        assert_eq!(matched[0].knowledge, "known");

        // Already fixed: KB knows the package but nothing matches -> partial.
        let (matched, total) = match_advisories("npm", Some("4.17.21"), &kb, |_| (None, None));
        assert!(matched.is_empty());
        assert_eq!(item_knowledge(total, matched.len(), true), "partial");

        // Unknown installed version -> never matched, unknown knowledge.
        let (matched, total) = match_advisories("npm", None, &kb, |_| (None, None));
        assert!(matched.is_empty());
        assert_eq!(item_knowledge(total, matched.len(), false), "unknown");

        // KB has no record of the package -> unknown.
        let (matched, total) = match_advisories("npm", Some("1.0.0"), &[], |_| (None, None));
        assert!(matched.is_empty());
        assert_eq!(item_knowledge(total, matched.len(), true), "unknown");
    }

    #[test]
    fn advisory_knowledge_levels() {
        assert_eq!(advisory_knowledge("high", Some(7.4), Some(false), None), "known");
        assert_eq!(advisory_knowledge("high", None, Some(false), Some(0.2)), "partial");
        assert_eq!(advisory_knowledge("unknown", None, Some(true), None), "partial");
        assert_eq!(advisory_knowledge("unknown", None, None, None), "unknown");
    }
}
