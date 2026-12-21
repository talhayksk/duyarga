//! Version comparison and advisory range matching (architecture §6.3 A4).
//!
//! Two ecosystems with two schemes:
//!  - npm: semver subset (`major.minor.patch[-prerelease][+build]`, optional `v`)
//!  - NuGet: up to four numeric parts (`major.minor.patch.revision[-prerelease][+build]`)
//!
//! Ranges use the OSV event list (`introduced`, `fixed`, `last_affected`, `limit`).

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion {
    core: Vec<u64>,
    pre: Vec<String>,
}

fn parse(version: &str, parts: usize, strip_v: bool) -> Option<ParsedVersion> {
    let mut v = version.trim();
    if strip_v {
        if let Some(rest) = v.strip_prefix('v').or_else(|| v.strip_prefix('V')) {
            v = rest;
        }
    }
    if v.is_empty() {
        return None;
    }
    let without_build = v.split_once('+').map(|(a, _)| a).unwrap_or(v);
    let (core_str, pre_str) = match without_build.split_once('-') {
        Some((a, b)) => (a, Some(b)),
        None => (without_build, None),
    };
    if core_str.is_empty() {
        return None;
    }
    let mut core: Vec<u64> = Vec::new();
    for part in core_str.split('.') {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        core.push(part.parse::<u64>().ok()?);
    }
    if core.len() > parts {
        return None;
    }
    while core.len() < parts {
        core.push(0);
    }
    let pre: Vec<String> = match pre_str {
        Some(p) if !p.is_empty() => p.split('.').map(|s| s.to_string()).collect(),
        Some(_) => return None,
        None => Vec::new(),
    };
    Some(ParsedVersion { core, pre })
}

fn is_numeric(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

fn cmp_numeric_str(a: &str, b: &str) -> Ordering {
    let a_trim = a.trim_start_matches('0');
    let b_trim = b.trim_start_matches('0');
    a_trim.len().cmp(&b_trim.len()).then_with(|| a_trim.cmp(b_trim))
}

fn cmp_pre(a: &[String], b: &[String], case_insensitive: bool) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater, // release > prerelease
        (false, true) => return Ordering::Less,
        _ => {}
    }
    for (x, y) in a.iter().zip(b.iter()) {
        let (xn, yn) = (is_numeric(x), is_numeric(y));
        let ord = match (xn, yn) {
            (true, true) => cmp_numeric_str(x, y),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => {
                if case_insensitive {
                    let xl = x.to_ascii_lowercase();
                    let yl = y.to_ascii_lowercase();
                    xl.cmp(&yl)
                } else {
                    x.cmp(y)
                }
            }
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

fn compare_parsed(a: &ParsedVersion, b: &ParsedVersion, case_insensitive: bool) -> Ordering {
    for (x, y) in a.core.iter().zip(b.core.iter()) {
        match x.cmp(y) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    cmp_pre(&a.pre, &b.pre, case_insensitive)
}

/// npm semver subset comparison. Returns `None` when either side is not a version.
pub fn compare_npm(a: &str, b: &str) -> Option<Ordering> {
    let pa = parse(a, 3, true)?;
    let pb = parse(b, 3, true)?;
    Some(compare_parsed(&pa, &pb, false))
}

/// NuGet 4-part version comparison. Returns `None` when either side is not a version.
pub fn compare_nuget(a: &str, b: &str) -> Option<Ordering> {
    let pa = parse(a, 4, false)?;
    let pb = parse(b, 4, false)?;
    Some(compare_parsed(&pa, &pb, true))
}

/// Compares two versions using the scheme of `ecosystem` (`nuget` or `npm`).
pub fn compare(ecosystem: &str, a: &str, b: &str) -> Option<Ordering> {
    if ecosystem.eq_ignore_ascii_case("nuget") {
        compare_nuget(a, b)
    } else {
        compare_npm(a, b)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RangeEvent {
    #[serde(default)]
    pub introduced: Option<String>,
    #[serde(default)]
    pub fixed: Option<String>,
    #[serde(default)]
    pub last_affected: Option<String>,
    #[serde(default)]
    pub limit: Option<String>,
}

#[derive(Clone)]
enum EventKind {
    Introduced(String),
    Fixed(String),
    LastAffected(String),
    Limit(String),
}

/// Evaluates an OSV-style event list against `version`.
///
/// Returns `false` when `version` is not parseable for the ecosystem (an
/// unknown version can never be proven affected).
pub fn range_matches(ecosystem: &str, version: &str, events: &[RangeEvent]) -> bool {
    if compare(ecosystem, version, "0").is_none() {
        return false;
    }
    let mut flat: Vec<(String, u8, EventKind)> = Vec::new();
    for ev in events {
        if let Some(v) = &ev.introduced {
            flat.push((v.clone(), 0, EventKind::Introduced(v.clone())));
        }
        if let Some(v) = &ev.last_affected {
            flat.push((v.clone(), 1, EventKind::LastAffected(v.clone())));
        }
        if let Some(v) = &ev.fixed {
            flat.push((v.clone(), 2, EventKind::Fixed(v.clone())));
        }
        if let Some(v) = &ev.limit {
            flat.push((v.clone(), 3, EventKind::Limit(v.clone())));
        }
    }
    flat.sort_by(|a, b| {
        compare(ecosystem, &a.0, &b.0)
            .unwrap_or(Ordering::Equal)
            .then(a.1.cmp(&b.1))
    });

    let mut affected = false;
    for (_, _, kind) in flat {
        match kind {
            EventKind::Introduced(v) => {
                if v == "0" || v == "0.0.0" || v == "0.0.0.0" {
                    affected = true;
                } else if let Some(ord) = compare(ecosystem, version, &v) {
                    if ord != Ordering::Less {
                        affected = true;
                    }
                }
            }
            EventKind::Fixed(v) => {
                if let Some(ord) = compare(ecosystem, version, &v) {
                    if ord != Ordering::Less {
                        affected = false;
                    }
                }
            }
            EventKind::LastAffected(v) => {
                if let Some(ord) = compare(ecosystem, version, &v) {
                    if ord == Ordering::Greater {
                        affected = false;
                    }
                }
            }
            EventKind::Limit(v) => {
                if let Some(ord) = compare(ecosystem, version, &v) {
                    if ord != Ordering::Less {
                        affected = false;
                    }
                }
            }
        }
    }
    affected
}
