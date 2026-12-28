//! Version helpers for package updates (#18/#19).
//!
//! Ordering reuses the knowledge crate's ecosystem-specific comparison
//! (`knowledge::range`: npm semver subset, NuGet 4-part). The update-type rule
//! follows architecture A7: the first differing component decides; a `0.x`
//! minor bump is a `major` (breaking-risk warning).

pub use duyarga_knowledge::range::compare;
use duyarga_knowledge::range::{range_matches, RangeEvent};
use std::cmp::Ordering;

pub const UPDATE_NONE: &str = "none";
pub const UPDATE_PATCH: &str = "patch";
pub const UPDATE_MINOR: &str = "minor";
pub const UPDATE_MAJOR: &str = "major";
pub const UPDATE_UNKNOWN: &str = "unknown";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateType {
    None,
    Patch,
    Minor,
    Major,
    Unknown,
}

impl UpdateType {
    pub fn as_str(self) -> &'static str {
        match self {
            UpdateType::None => UPDATE_NONE,
            UpdateType::Patch => UPDATE_PATCH,
            UpdateType::Minor => UPDATE_MINOR,
            UpdateType::Major => UPDATE_MAJOR,
            UpdateType::Unknown => UPDATE_UNKNOWN,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Components {
    core: Vec<u64>,
    has_pre: bool,
}

fn digits(part: &str) -> Option<u64> {
    if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    part.parse::<u64>().ok()
}

/// Parses the numeric components of a version (npm: exactly 3 parts; NuGet:
/// 1..=4 parts) plus whether a prerelease suffix is present.
fn parse_components(ecosystem: &str, raw: &str) -> Option<Components> {
    let mut v = raw.trim();
    if ecosystem.eq_ignore_ascii_case("npm") {
        if let Some(rest) = v.strip_prefix('v').or_else(|| v.strip_prefix('V')) {
            v = rest;
        }
    } else if v.starts_with('v') || v.starts_with('V') || v.starts_with('[') || v.starts_with('(') {
        return None;
    }
    let without_build = v.split_once('+').map(|(a, _)| a).unwrap_or(v);
    let (core_str, pre) = match without_build.split_once('-') {
        Some((a, b)) => {
            if b.is_empty() {
                return None;
            }
            (a, Some(b))
        }
        None => (without_build, None),
    };
    let parts: Vec<&str> = core_str.split('.').collect();
    let is_npm = ecosystem.eq_ignore_ascii_case("npm");
    if is_npm {
        if parts.len() != 3 {
            return None;
        }
    } else if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let mut core = Vec::with_capacity(4);
    for part in &parts {
        let n = digits(part)?;
        // semver forbids leading zeros; NuGet tolerates them.
        if is_npm && part.len() > 1 && part.starts_with('0') {
            return None;
        }
        core.push(n);
    }
    while core.len() < 3 {
        core.push(0);
    }
    while core.len() < 4 && !is_npm {
        core.push(0);
    }
    if is_npm {
        core.truncate(3);
    }
    if let Some(pre) = pre {
        if pre.chars().any(|c| c.is_whitespace()) {
            return None;
        }
        for ident in pre.split('.') {
            if ident.is_empty() || !ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return None;
            }
        }
    }
    Some(Components {
        core,
        has_pre: pre.is_some(),
    })
}

/// Validates a target version and returns its normalized form: npm exact
/// `major.minor.patch[-pre]`; NuGet `major.minor.patch[.revision][-pre]`
/// (padded to at least three parts, trailing `.0` fourth part dropped).
pub fn normalize_target(ecosystem: &str, raw: &str) -> Option<String> {
    let comps = parse_components(ecosystem, raw)?;
    let is_npm = ecosystem.eq_ignore_ascii_case("npm");
    let mut out = if is_npm {
        format!("{}.{}.{}", comps.core[0], comps.core[1], comps.core[2])
    } else if comps.core[3] != 0 {
        format!("{}.{}.{}.{}", comps.core[0], comps.core[1], comps.core[2], comps.core[3])
    } else {
        format!("{}.{}.{}", comps.core[0], comps.core[1], comps.core[2])
    };
    // Preserve a prerelease suffix byte-for-byte (trimmed).
    let trimmed = raw.trim();
    let trimmed = if is_npm {
        trimmed.strip_prefix('v').or_else(|| trimmed.strip_prefix('V')).unwrap_or(trimmed)
    } else {
        trimmed
    };
    let without_build = trimmed.split_once('+').map(|(a, _)| a).unwrap_or(trimmed);
    if let Some((_, pre)) = without_build.split_once('-') {
        out.push('-');
        out.push_str(pre);
    }
    Some(out)
}

/// True when `raw` is a valid installable version for the ecosystem.
pub fn is_valid_version(ecosystem: &str, raw: &str) -> bool {
    parse_components(ecosystem, raw).is_some()
}

/// Computes the update type from `from` to `to` for the ecosystem. Returns
/// `None` when either side is unparseable; when `to` is not greater than
/// `from` the result is `UpdateType::None`.
pub fn update_type(ecosystem: &str, from: &str, to: &str) -> UpdateType {
    let (Some(a), Some(b)) = (
        parse_components(ecosystem, from),
        parse_components(ecosystem, to),
    ) else {
        return UpdateType::Unknown;
    };
    let Some(ord) = compare(ecosystem, from, to) else {
        return UpdateType::Unknown;
    };
    if ord != Ordering::Less {
        return UpdateType::None;
    }
    if b.core[0] != a.core[0] {
        return UpdateType::Major;
    }
    // 0.x rule (A7): while the major is 0, a minor bump carries the same
    // breaking-change risk as a major bump.
    if a.core[0] == 0 && b.core[1] != a.core[1] {
        return UpdateType::Major;
    }
    if b.core[1] != a.core[1] {
        return UpdateType::Minor;
    }
    if b.core[2] != a.core[2] || (b.core.len() > 3 && a.core.len() > 3 && b.core[3] != a.core[3]) {
        return UpdateType::Patch;
    }
    if a.has_pre != b.has_pre || from.trim() != to.trim() {
        // Prerelease-only change with the same numeric core.
        return UpdateType::Patch;
    }
    UpdateType::None
}

/// Highest stable (non-prerelease) version of `versions` for the ecosystem;
/// falls back to the highest prerelease when no stable version exists.
pub fn max_version(ecosystem: &str, versions: &[String]) -> Option<String> {
    let mut stable: Option<&String> = None;
    let mut any: Option<&String> = None;
    for v in versions {
        let Some(comps) = parse_components(ecosystem, v) else {
            continue;
        };
        if any.map(|cur| compare(ecosystem, v, cur) == Some(Ordering::Greater)).unwrap_or(true) {
            any = Some(v);
        }
        if comps.has_pre {
            continue;
        }
        if stable.map(|cur| compare(ecosystem, v, cur) == Some(Ordering::Greater)).unwrap_or(true) {
            stable = Some(v);
        }
    }
    stable.or(any).map(|v| v.trim().to_string())
}

/// Nearest version strictly greater than `installed` among `candidates`
/// (used for the offline KB `fixed_versions` fallback).
pub fn nearest_higher(ecosystem: &str, installed: &str, candidates: &[String]) -> Option<String> {
    let mut best: Option<&String> = None;
    for v in candidates {
        if compare(ecosystem, v, installed) != Some(Ordering::Greater) {
            continue;
        }
        if best.map(|cur| compare(ecosystem, v, cur) == Some(Ordering::Less)).unwrap_or(true) {
            best = Some(v);
        }
    }
    best.map(|v| v.trim().to_string())
}

/// True when `installed` falls inside one of the advisory's OSV ranges.
/// An advisory without stored ranges never matches (never guess): only
/// version ranges stored in the KB are used for matching.
pub fn advisory_matches(ecosystem: &str, installed: &str, ranges: &[RangeEvent]) -> bool {
    if ranges.is_empty() {
        return false;
    }
    range_matches(ecosystem, installed, ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn npm_and_nuget_target_validation_and_normalization() {
        assert_eq!(normalize_target("npm", " 4.17.21 ").as_deref(), Some("4.17.21"));
        assert_eq!(normalize_target("npm", "v1.2.3").as_deref(), Some("1.2.3"));
        assert_eq!(normalize_target("npm", "1.2").as_deref(), None);
        assert_eq!(normalize_target("npm", "^4.17.21").as_deref(), None);
        assert_eq!(normalize_target("npm", "1.2.3-beta.1").as_deref(), Some("1.2.3-beta.1"));
        assert_eq!(normalize_target("npm", "1.2.3+meta").as_deref(), Some("1.2.3"));
        assert_eq!(normalize_target("npm", "01.2.3").is_some(), false);
        assert_eq!(normalize_target("nuget", "13.0.3").as_deref(), Some("13.0.3"));
        assert_eq!(normalize_target("nuget", "13.0").as_deref(), Some("13.0.0"));
        assert_eq!(normalize_target("nuget", "13").as_deref(), Some("13.0.0"));
        assert_eq!(normalize_target("nuget", "13.0.3.0").as_deref(), Some("13.0.3"));
        assert_eq!(normalize_target("nuget", "13.0.3.1").as_deref(), Some("13.0.3.1"));
        assert_eq!(normalize_target("nuget", "13.0.3-preview.1").as_deref(), Some("13.0.3-preview.1"));
        assert_eq!(normalize_target("nuget", "[13.0.3]").as_deref(), None);
        assert_eq!(normalize_target("nuget", "1.2.3.4.5").as_deref(), None);
        assert_eq!(normalize_target("nuget", "v13.0.3").as_deref(), None);
    }

    #[test]
    fn update_type_follows_component_diff_and_zero_x_rule() {
        assert_eq!(update_type("nuget", "12.0.3", "13.0.3"), UpdateType::Major);
        assert_eq!(update_type("nuget", "13.0.1", "13.0.3"), UpdateType::Patch);
        assert_eq!(update_type("nuget", "13.0.1", "13.1.0"), UpdateType::Minor);
        assert_eq!(update_type("nuget", "13.0.1", "13.0.1"), UpdateType::None);
        assert_eq!(update_type("nuget", "13.0.3", "12.0.3"), UpdateType::None);
        assert_eq!(update_type("nuget", "1.2.3.4", "1.2.3.5"), UpdateType::Patch);
        assert_eq!(update_type("nuget", "1.2.3.4", "1.2.4.1"), UpdateType::Patch);
        assert_eq!(update_type("nuget", "1.2.3.4", "1.3.0.0"), UpdateType::Minor);
        // 0.x: minor bump is treated as major (A7 breaking-risk warning).
        assert_eq!(update_type("npm", "0.4.1", "0.5.0"), UpdateType::Major);
        assert_eq!(update_type("npm", "0.4.1", "0.4.3"), UpdateType::Patch);
        assert_eq!(update_type("npm", "1.2.3", "1.2.4"), UpdateType::Patch);
        assert_eq!(update_type("npm", "1.2.3", "2.0.0"), UpdateType::Major);
        assert_eq!(update_type("npm", "4.17.15", "4.17.21"), UpdateType::Patch);
        assert_eq!(update_type("npm", "not-a-version", "1.0.0"), UpdateType::Unknown);
    }

    #[test]
    fn max_and_nearest_higher_versions() {
        let versions = s(&["4.17.15", "4.17.21", "5.0.0-beta.1", "garbage"]);
        assert_eq!(max_version("npm", &versions).as_deref(), Some("4.17.21"));
        let prerelease_only = s(&["1.0.0-alpha.1", "1.0.0-alpha.2"]);
        assert_eq!(max_version("npm", &prerelease_only).as_deref(), Some("1.0.0-alpha.2"));
        assert_eq!(max_version("npm", &[]), None);

        let fixed = s(&["4.17.21", "4.17.19", "5.1.0"]);
        assert_eq!(nearest_higher("npm", "4.17.15", &fixed).as_deref(), Some("4.17.19"));
        assert_eq!(nearest_higher("npm", "4.17.21", &fixed).as_deref(), Some("5.1.0"));
        assert_eq!(nearest_higher("npm", "5.1.0", &fixed), None);
        let nuget_fixed = s(&["13.0.1", "13.0.3"]);
        assert_eq!(nearest_higher("nuget", "12.0.3", &nuget_fixed).as_deref(), Some("13.0.1"));
    }

    #[test]
    fn advisories_without_stored_ranges_never_match() {
        let none: Vec<RangeEvent> = vec![];
        assert!(!advisory_matches("npm", "4.17.15", &none));
        let ranges: Vec<RangeEvent> = serde_json::from_str(
            r#"[{"introduced":"0"},{"fixed":"4.17.19"}]"#,
        )
        .unwrap();
        assert!(advisory_matches("npm", "4.17.15", &ranges));
        assert!(!advisory_matches("npm", "4.17.21", &ranges));
    }
}
