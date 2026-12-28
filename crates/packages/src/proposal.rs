//! Version proposal rules (#18).
//!
//! * `latest_version` / `latest_source`: the registry's latest stable version
//!   when the online lookup succeeded (`registry`); otherwise the nearest KB
//!   advisory `fixed_versions` entry above the installed version (`kb`);
//!   otherwise absent (`unknown`).
//! * `proposed_version`: **safe version preferred** — when the installed
//!   version is affected by an advisory and a fixed version above it exists,
//!   the nearest fixed version; else the latest version when it is newer than
//!   the installed one; else no proposal.
//! * `update_type`: component diff from installed to proposed (A7 `0.x` rule);
//!   when there is no proposal it is computed against the latest version
//!   (`none` when up to date, `unknown` when it cannot be computed).
//! * `is_outdated`: proposed or latest is strictly greater than installed.

use crate::version::{compare, max_version, nearest_higher, update_type, UpdateType};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub latest_version: Option<String>,
    pub latest_source: &'static str,
    pub proposed_version: Option<String>,
    pub update_type: &'static str,
    pub is_outdated: bool,
}

/// `fixed_versions` = union of the matched advisories' fixed versions.
pub fn propose(
    ecosystem: &str,
    installed: Option<&str>,
    registry_latest: Option<&str>,
    fixed_versions: &[String],
) -> Proposal {
    let registry_latest = registry_latest
        .map(str::trim)
        .filter(|v| crate::version::is_valid_version(ecosystem, v))
        .map(|v| v.to_string());

    let (latest_version, latest_source) = match &registry_latest {
        Some(v) => (Some(v.clone()), "registry"),
        None => match installed.and_then(|inst| nearest_higher(ecosystem, inst, fixed_versions)) {
            Some(v) => (Some(v), "kb"),
            None => (None, "unknown"),
        },
    };

    let Some(installed) = installed.filter(|v| crate::version::is_valid_version(ecosystem, v)) else {
        return Proposal {
            latest_version,
            latest_source,
            proposed_version: None,
            update_type: UpdateType::Unknown.as_str(),
            is_outdated: false,
        };
    };

    let safe = nearest_higher(ecosystem, installed, fixed_versions);
    let newer_latest = latest_version
        .as_ref()
        .filter(|v| compare(ecosystem, v, installed) == Some(std::cmp::Ordering::Greater))
        .cloned();
    let proposed_version = safe.or(newer_latest);
    let is_outdated = proposed_version.is_some()
        || latest_version
            .as_ref()
            .map(|v| compare(ecosystem, v, installed) == Some(std::cmp::Ordering::Greater))
            .unwrap_or(false);
    let update_type = match &proposed_version {
        Some(proposed) => update_type(ecosystem, installed, proposed).as_str(),
        None => match &latest_version {
            Some(latest) => {
                let t = update_type(ecosystem, installed, latest);
                if t == UpdateType::Unknown {
                    UpdateType::Unknown.as_str()
                } else {
                    // latest <= installed (or neither newer): up to date.
                    UpdateType::None.as_str()
                }
            }
            None => UpdateType::Unknown.as_str(),
        },
    };
    Proposal {
        latest_version,
        latest_source,
        proposed_version,
        update_type,
        is_outdated,
    }
}

/// Registry values are reduced to the ecosystem's max stable version by the
/// fetcher; this helper is exposed for tests and callers holding a version list.
pub fn latest_from_list(ecosystem: &str, versions: &[String]) -> Option<String> {
    max_version(ecosystem, versions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn registry_latest_wins_and_is_preferred_when_no_advisory() {
        let p = propose("npm", Some("4.17.15"), Some("4.17.21"), &[]);
        assert_eq!(p.latest_version.as_deref(), Some("4.17.21"));
        assert_eq!(p.latest_source, "registry");
        assert_eq!(p.proposed_version.as_deref(), Some("4.17.21"));
        assert_eq!(p.update_type, "patch");
        assert!(p.is_outdated);
    }

    #[test]
    fn safe_fixed_version_is_preferred_over_latest() {
        // Installed is vulnerable; the nearest fixed version is preferred over a major latest.
        let p = propose("npm", Some("4.17.15"), Some("5.0.0"), &s(&["4.17.19", "4.17.21"]));
        assert_eq!(p.latest_version.as_deref(), Some("5.0.0"));
        assert_eq!(p.latest_source, "registry");
        assert_eq!(p.proposed_version.as_deref(), Some("4.17.19"));
        assert_eq!(p.update_type, "patch");
        assert!(p.is_outdated);
    }

    #[test]
    fn offline_falls_back_to_kb_fixed_versions_then_unknown() {
        let p = propose("nuget", Some("12.0.3"), None, &s(&["13.0.1", "13.0.3"]));
        assert_eq!(p.latest_version.as_deref(), Some("13.0.1"));
        assert_eq!(p.latest_source, "kb");
        assert_eq!(p.proposed_version.as_deref(), Some("13.0.1"));
        assert_eq!(p.update_type, "major");
        assert!(p.is_outdated);

        let p = propose("nuget", Some("13.0.3"), None, &[]);
        assert_eq!(p.latest_version, None);
        assert_eq!(p.latest_source, "unknown");
        assert_eq!(p.proposed_version, None);
        assert_eq!(p.update_type, "unknown");
        assert!(!p.is_outdated);

        // Fixed versions not above installed -> no proposal, unknown.
        let p = propose("nuget", Some("13.0.3"), None, &s(&["13.0.1"]));
        assert_eq!(p.latest_source, "unknown");
        assert_eq!(p.proposed_version, None);
        assert!(!p.is_outdated);
    }

    #[test]
    fn up_to_date_and_zero_x_rules() {
        let p = propose("npm", Some("4.17.21"), Some("4.17.21"), &[]);
        assert_eq!(p.proposed_version, None);
        assert_eq!(p.update_type, "none");
        assert!(!p.is_outdated);

        let p = propose("npm", Some("0.4.1"), Some("0.5.0"), &[]);
        assert_eq!(p.update_type, "major", "0.x minor bump carries a major warning (A7)");
        assert_eq!(p.latest_source, "registry");

        let p = propose("npm", Some("4.17.21"), Some("4.17.20"), &[]);
        assert_eq!(p.proposed_version, None, "a lower registry version is never proposed");
        assert_eq!(p.update_type, "none");
        assert!(!p.is_outdated);
    }

    #[test]
    fn unknown_installed_version_yields_no_proposal() {
        let p = propose("nuget", None, Some("13.0.3"), &[]);
        assert_eq!(p.latest_version.as_deref(), Some("13.0.3"));
        assert_eq!(p.proposed_version, None);
        assert_eq!(p.update_type, "unknown");
        assert!(!p.is_outdated);
    }
}
