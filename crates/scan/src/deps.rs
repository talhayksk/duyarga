//! Dependency parsing (NuGet + npm) and advisory mapping (architecture §6.3 A4).
//! Reads only files already found by the walker; no network.

use crate::walk::{FileLang, WalkOutput};
use duyarga_contract::finding::{DependencyInfo, FindingDraft, FixGuidance, Location};
use duyarga_contract::vocab::{Confidence, Origin};
use duyarga_knowledge::kb::{Advisory, Kb};
use duyarga_knowledge::version::compare;
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::sync::OnceLock;

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    format!("{:x}", hasher.finalize())
}

// ---------------------------------------------------------------------------
// NuGet parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CsprojInfo {
    pub tfms: Vec<String>,
    pub web_sdk: bool,
    pub package_references: Vec<CsprojPackageRef>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CsprojPackageRef {
    pub name: String,
    pub version: Option<String>,
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("static regex compiles"))
}

pub fn parse_csproj(contents: &str) -> CsprojInfo {
    static TFM: OnceLock<Regex> = OnceLock::new();
    static PKG: OnceLock<Regex> = OnceLock::new();
    static ATTR_INCLUDE: OnceLock<Regex> = OnceLock::new();
    static ATTR_VERSION: OnceLock<Regex> = OnceLock::new();
    static INNER_VERSION: OnceLock<Regex> = OnceLock::new();

    let mut tfms: Vec<String> = Vec::new();
    let tfm_re = re(&TFM, r"<TargetFrameworks?>\s*([^<]+?)\s*</TargetFrameworks?>");
    for cap in tfm_re.captures_iter(contents) {
        for part in cap[1].split(';') {
            let t = part.trim().to_string();
            if !t.is_empty() && !tfms.contains(&t) {
                tfms.push(t);
            }
        }
    }
    // SDK-less <TargetFramework> inside a PropertyGroup is covered by the regex above.

    let mut package_references = Vec::new();
    let pkg_re = re(
        &PKG,
        r"(?s)<PackageReference\s+([^>]*?)(?:/>|>(.*?)</PackageReference>)",
    );
    let inc_re = re(&ATTR_INCLUDE, r#"Include\s*=\s*"([^"]+)""#);
    let ver_re = re(&ATTR_VERSION, r#"(?:Version|VersionOverride)\s*=\s*"([^"]+)""#);
    let inner_ver_re = re(&INNER_VERSION, r"<Version>\s*([^<]+?)\s*</Version>");
    for cap in pkg_re.captures_iter(contents) {
        let attrs = &cap[1];
        let Some(name) = inc_re.captures(attrs).map(|c| c[1].trim().to_string()) else {
            continue;
        };
        let version = ver_re
            .captures(attrs)
            .map(|c| c[1].trim().to_string())
            .or_else(|| {
                cap.get(2)
                    .and_then(|inner| inner_ver_re.captures(inner.as_str()))
                    .map(|c| c[1].trim().to_string())
            });
        package_references.push(CsprojPackageRef { name, version });
    }

    CsprojInfo {
        tfms,
        web_sdk: contents.contains("Microsoft.NET.Sdk.Web"),
        package_references,
    }
}

/// `Directory.Packages.props`: `<PackageVersion Include="X" Version="Y" />`.
pub fn parse_central_package_versions(contents: &str) -> BTreeMap<String, String> {
    static PV: OnceLock<Regex> = OnceLock::new();
    static INC: OnceLock<Regex> = OnceLock::new();
    static VER: OnceLock<Regex> = OnceLock::new();
    let mut out = BTreeMap::new();
    let pv = re(&PV, r"<PackageVersion\s+([^>]*?)/?>");
    let inc = re(&INC, r#"Include\s*=\s*"([^"]+)""#);
    let ver = re(&VER, r#"Version\s*=\s*"([^"]+)""#);
    for cap in pv.captures_iter(contents) {
        let attrs = &cap[1];
        if let (Some(name), Some(version)) = (inc.captures(attrs), ver.captures(attrs)) {
            out.insert(name[1].trim().to_string(), version[1].trim().to_string());
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct LockDep {
    pub name: String,
    pub version: String,
    pub is_direct: bool,
}

/// `packages.lock.json`: `dependencies.<tfm>.<Package>` with `type` and `resolved`.
pub fn parse_packages_lock(contents: &str) -> Vec<LockDep> {
    let Ok(value) = serde_json::from_str::<Value>(contents) else {
        return Vec::new();
    };
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    let mut out = Vec::new();
    let Some(deps) = value.get("dependencies").and_then(|d| d.as_object()) else {
        return Vec::new();
    };
    let mut tfms: Vec<&String> = deps.keys().collect();
    tfms.sort();
    for tfm in tfms {
        let Some(pkgs) = deps[tfm].as_object() else {
            continue;
        };
        let mut names: Vec<&String> = pkgs.keys().collect();
        names.sort();
        for name in names {
            let entry = &pkgs[name];
            let kind = entry.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if kind == "Project" {
                continue;
            }
            let Some(resolved) = entry.get("resolved").and_then(|v| v.as_str()) else {
                continue;
            };
            let key = (name.clone(), resolved.to_string());
            if !seen.insert(key) {
                continue;
            }
            out.push(LockDep {
                name: name.clone(),
                version: resolved.to_string(),
                is_direct: kind == "Direct",
            });
        }
    }
    out.sort_by(|a, b| (a.name.as_str(), a.version.as_str()).cmp(&(b.name.as_str(), b.version.as_str())));
    out
}

// ---------------------------------------------------------------------------
// npm parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PackageJsonInfo {
    pub name: Option<String>,
    pub angular_core_version: Option<String>,
    pub dependencies: Vec<NpmDep>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NpmDep {
    pub name: String,
    pub requested: String,
    pub is_dev: bool,
}

/// Normalizes a requested npm range (`^22.1.0`, `~4.17.15`, `>=1.2.3`) to a plain
/// version when the range is a simple one; returns `None` for complex ranges.
pub fn plain_version_from_range(requested: &str) -> Option<String> {
    let trimmed = requested.trim();
    let stripped = trimmed.trim_start_matches(['^', '~', '=', ' ']);
    if stripped.starts_with('<') || stripped.starts_with('>') || stripped.contains("||") || stripped.contains(' ') {
        let lowered = stripped.to_ascii_lowercase();
        if lowered.starts_with(">=") {
            let rest = trimmed.trim_start_matches([' ', '>', '=']);
            return is_plain_semver(rest).then(|| rest.to_string());
        }
        return None;
    }
    let candidate = stripped.strip_prefix('v').unwrap_or(stripped);
    is_plain_semver(candidate).then(|| candidate.to_string())
}

fn is_plain_semver(v: &str) -> bool {
    let core = v.split(['-', '+']).next().unwrap_or(v);
    let parts: Vec<&str> = core.split('.').collect();
    (2..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

pub fn parse_package_json(contents: &str) -> Option<PackageJsonInfo> {
    let value: Value = serde_json::from_str(contents).ok()?;
    let name = value.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
    let mut dependencies = Vec::new();
    for (field, is_dev) in [("dependencies", false), ("devDependencies", true)] {
        if let Some(map) = value.get(field).and_then(|v| v.as_object()) {
            let mut names: Vec<&String> = map.keys().collect();
            names.sort();
            for dep_name in names {
                let requested = map[dep_name].as_str().unwrap_or("").to_string();
                dependencies.push(NpmDep {
                    name: dep_name.clone(),
                    requested,
                    is_dev,
                });
            }
        }
    }
    let angular_core_version = dependencies
        .iter()
        .find(|d| d.name == "@angular/core")
        .and_then(|d| plain_version_from_range(&d.requested).or_else(|| Some(d.requested.clone())))
        .map(|v| v.trim_start_matches(['^', '~', '=']).to_string());
    Some(PackageJsonInfo {
        name,
        angular_core_version,
        dependencies,
    })
}

/// `package-lock.json` v2/v3 `packages` map, including transitive entries.
pub fn parse_package_lock(contents: &str) -> Vec<LockDep> {
    let Ok(value) = serde_json::from_str::<Value>(contents) else {
        return Vec::new();
    };
    let Some(packages) = value.get("packages").and_then(|p| p.as_object()) else {
        return Vec::new();
    };
    let mut out: Vec<LockDep> = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    let mut keys: Vec<&String> = packages.keys().collect();
    keys.sort();
    for key in keys {
        if key.is_empty() {
            continue; // root project
        }
        let entry = &packages[key];
        if entry.get("link").and_then(|v| v.as_bool()) == Some(true) {
            continue;
        }
        let Some(marker) = key.rfind("node_modules/") else {
            continue;
        };
        let name = key[marker + "node_modules/".len()..].to_string();
        if name.is_empty() || name.contains('/') && name.starts_with('@') && name.matches('/').count() > 1 {
            continue;
        }
        let Some(version) = entry.get("version").and_then(|v| v.as_str()) else {
            continue;
        };
        // only top-level node_modules or nested duplicates; dedupe by (name, version)
        if !seen.insert((name.clone(), version.to_string())) {
            continue;
        }
        out.push(LockDep {
            name,
            version: version.to_string(),
            is_direct: false, // refined against package.json below
        });
    }
    out.sort_by(|a, b| (a.name.as_str(), a.version.as_str()).cmp(&(b.name.as_str(), b.version.as_str())));
    out
}

// ---------------------------------------------------------------------------
// Dependency collection
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Dependency {
    /// Lowercase ecosystem: `nuget` or `npm`.
    pub ecosystem: String,
    pub name: String,
    pub installed_version: String,
    pub requested_range: Option<String>,
    pub is_direct: bool,
    pub is_dev: bool,
    pub source_file: String,
    pub dependency_kind: String,
}

/// Collects direct and (when lock files exist) transitive dependencies from the
/// files found by the walker.
pub fn collect_dependencies(walk: &WalkOutput) -> Vec<Dependency> {
    let mut out: Vec<Dependency> = Vec::new();
    let mut seen: BTreeSet<(String, String, String)> = BTreeSet::new();
    let mut push = |dep: Dependency| {
        if seen.insert((
            dep.ecosystem.clone(),
            dep.name.clone(),
            dep.installed_version.clone(),
        )) {
            out.push(dep);
        }
    };

    // --- NuGet -------------------------------------------------------------
    let mut central: BTreeMap<String, String> = BTreeMap::new();
    for file in &walk.files {
        if matches!(file.lang, FileLang::DotnetProps) {
            if let Ok(contents) = fs::read_to_string(&file.abs_path) {
                if file.rel_path.to_ascii_lowercase().ends_with("directory.packages.props") {
                    central.extend(parse_central_package_versions(&contents));
                }
            }
        }
    }
    let mut nuget_lock_found = false;
    for file in &walk.files {
        if file.lang == FileLang::PackagesLock {
            if let Ok(contents) = fs::read_to_string(&file.abs_path) {
                let lock = parse_packages_lock(&contents);
                if !lock.is_empty() {
                    nuget_lock_found = true;
                }
                for dep in lock {
                    push(Dependency {
                        ecosystem: "nuget".into(),
                        name: dep.name,
                        installed_version: dep.version,
                        requested_range: None,
                        is_direct: dep.is_direct,
                        is_dev: false,
                        source_file: file.rel_path.clone(),
                        dependency_kind: if dep.is_direct {
                            "package_reference".into()
                        } else {
                            "lockfile_transitive".into()
                        },
                    });
                }
            }
        }
    }
    if !nuget_lock_found {
        for file in &walk.files {
            if file.lang != FileLang::DotnetProject {
                continue;
            }
            let Ok(contents) = fs::read_to_string(&file.abs_path) else {
                continue;
            };
            for r in parse_csproj(&contents).package_references {
                let (version, kind) = match &r.version {
                    Some(v) if !v.trim().is_empty() => {
                        let plain = plain_nuget_version(v);
                        (plain, if plain_is_exact(v) { "package_reference" } else { "package_reference" })
                    }
                    _ => match central.get(&r.name) {
                        Some(v) => (Some(v.clone()), "central_package"),
                        None => (None, "package_reference"),
                    },
                };
                let Some(version) = version else { continue };
                let is_central = central.contains_key(&r.name) && r.version.is_none();
                push(Dependency {
                    ecosystem: "nuget".into(),
                    name: r.name,
                    installed_version: version,
                    requested_range: r.version.clone(),
                    is_direct: true,
                    is_dev: false,
                    source_file: file.rel_path.clone(),
                    dependency_kind: if is_central {
                        "central_package".into()
                    } else {
                        kind.to_string()
                    },
                });
            }
        }
    }

    // --- npm ---------------------------------------------------------------
    let mut package_json_direct: BTreeSet<String> = BTreeSet::new();
    let mut package_json_files: Vec<(String, PackageJsonInfo)> = Vec::new();
    for file in &walk.files {
        if file.lang == FileLang::PackageJson {
            if let Ok(contents) = fs::read_to_string(&file.abs_path) {
                if let Some(info) = parse_package_json(&contents) {
                    for d in &info.dependencies {
                        package_json_direct.insert(d.name.clone());
                    }
                    package_json_files.push((file.rel_path.clone(), info));
                }
            }
        }
    }
    let mut npm_lock_found = false;
    for file in &walk.files {
        if file.lang == FileLang::PackageLock {
            if let Ok(contents) = fs::read_to_string(&file.abs_path) {
                let lock = parse_package_lock(&contents);
                if !lock.is_empty() {
                    npm_lock_found = true;
                }
                for dep in lock {
                    let is_direct = package_json_direct.contains(&dep.name);
                    push(Dependency {
                        ecosystem: "npm".into(),
                        name: dep.name,
                        installed_version: dep.version,
                        requested_range: None,
                        is_direct,
                        is_dev: false,
                        source_file: file.rel_path.clone(),
                        dependency_kind: if is_direct {
                            "npm_dependency".into()
                        } else {
                            "lockfile_transitive".into()
                        },
                    });
                }
            }
        }
    }
    if !npm_lock_found {
        for (rel, info) in &package_json_files {
            for d in &info.dependencies {
                let Some(version) = plain_version_from_range(&d.requested) else {
                    continue;
                };
                push(Dependency {
                    ecosystem: "npm".into(),
                    name: d.name.clone(),
                    installed_version: version,
                    requested_range: Some(d.requested.clone()),
                    is_direct: true,
                    is_dev: d.is_dev,
                    source_file: rel.clone(),
                    dependency_kind: "npm_dependency".into(),
                });
            }
        }
    }

    out.sort_by(|a, b| {
        (a.ecosystem.as_str(), a.name.as_str(), a.installed_version.as_str()).cmp(&(
            b.ecosystem.as_str(),
            b.name.as_str(),
            b.installed_version.as_str(),
        ))
    });
    out
}

fn plain_is_exact(v: &str) -> bool {
    let t = v.trim();
    is_plain_semver(t) && !t.contains('*')
}

/// NuGet version from a `Version` attribute: exact versions pass through,
/// simple range bounds (`[12.0.3, )`, `[12.0.3]`) use their lower bound.
fn plain_nuget_version(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if is_plain_semver(t) {
        let core = t.split(['-', '+']).next().unwrap_or(t);
        return (core.split('.').count() <= 4).then(|| t.to_string());
    }
    let inner = t.trim_start_matches('[').trim_start_matches('(').trim_end_matches(']').trim_end_matches(')');
    let lower = inner.split(',').next().unwrap_or("").trim();
    if is_plain_semver(lower) {
        Some(lower.to_string())
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Advisory mapping
// ---------------------------------------------------------------------------

fn pick_recommended(ecosystem: &str, installed: &str, fixed: &[String]) -> Option<String> {
    let mut candidates: Vec<&String> = fixed
        .iter()
        .filter(|f| matches!(compare(ecosystem, installed, f), Some(Ordering::Less)))
        .collect();
    candidates.sort_by(|a, b| compare(ecosystem, a, b).unwrap_or(Ordering::Equal));
    candidates.first().map(|s| (*s).clone())
}

/// Maps one dependency + advisory pair to a deterministic dependency finding.
pub fn dependency_finding(dep: &Dependency, adv: &Advisory, kb: &Kb) -> FindingDraft {
    let mut cves: Vec<String> = Vec::new();
    for c in adv.cve_ids.iter().chain(adv.aliases.iter()) {
        if c.starts_with("CVE-") && !cves.contains(c) {
            cves.push(c.clone());
        }
    }

    // KEV: true when the CVE is listed; when the snapshot carries KEV data and
    // the CVE is absent -> false; when the snapshot carries no KEV data at all
    // -> NULL (unknown), never a fabricated false.
    let kev_data_present = kb.meta().counts.kev > 0;
    let mut kev: Option<bool> = None;
    let mut kev_due_date: Option<String> = None;
    for cve in &cves {
        if let Ok(Some(entry)) = kb.kev(cve) {
            kev = Some(true);
            kev_due_date = entry.due_date;
            break;
        }
    }
    if kev.is_none() && kev_data_present {
        kev = Some(false);
    }

    let mut epss: Option<f64> = None;
    let mut epss_percentile: Option<f64> = None;
    for cve in &cves {
        if let Ok(Some(entry)) = kb.epss(cve) {
            if epss.map(|current| entry.epss > current).unwrap_or(true) {
                epss = Some(entry.epss);
                epss_percentile = entry.percentile;
            }
        }
    }

    let recommended = pick_recommended(&dep.ecosystem, &dep.installed_version, &adv.fixed_versions);
    let info = DependencyInfo {
        ecosystem: dep.ecosystem.clone(),
        name: dep.name.clone(),
        installed_version: dep.installed_version.clone(),
        osv_id: adv.osv_id.clone(),
        aliases: adv.aliases.clone(),
        cve_ids: adv.cve_ids.clone(),
        kev,
        kev_due_date,
        epss,
        epss_percentile,
        fixed_versions: adv.fixed_versions.clone(),
        recommended_version: recommended.clone(),
        summary: Some(adv.summary.clone()),
        cvss_score: adv.cvss_score,
        cvss_vector: adv.cvss_vector.clone(),
    };

    let fix_summary = match &recommended {
        Some(v) => format!("{} paketini {} veya üzeri bir sürüme güncelleyin.", dep.name, v),
        None => format!("{} paketini bilinen açıktan etkilenmeyen bir sürüme güncelleyin.", dep.name),
    };
    let mut steps = Vec::new();
    if let Some(v) = &recommended {
        steps.push(format!("{} bağımlılığını {} sürümüne yükseltin.", dep.name, v));
    } else {
        steps.push(format!("{} bağımlılığını güncel bir sürüme yükseltin.", dep.name));
    }
    steps.push("Bağımlılık dosyasını güncelleyip derlemeyi ve testleri çalıştırın.".into());
    steps.push("Bilinen açık kimliği ve düzeltme sürümünü (fixed_versions) doğrulayın.".into());

    let fingerprint = sha256_hex(&format!(
        "dependency|{}|{}|{}|{}",
        adv.osv_id, dep.ecosystem, dep.name, dep.installed_version
    ));

    FindingDraft {
        origin: Origin::Dependency,
        rule_id: adv.osv_id.clone(),
        rule_pack_version: None,
        title: format!("Zafiyetli bağımlılık: {} {}", dep.name, dep.installed_version),
        description: format!(
            "{} {} bilinen bir güvenlik açığından etkileniyor ({}). {}",
            dep.name, dep.installed_version, adv.osv_id, adv.summary
        ),
        why: Some(
            "Bağımlılıktaki bilinen açık saldırganlar tarafından kullanılabilir; düzeltilmiş sürüm bilinen açığı kapatır (CWE-1104 ile ilişkili)."
                .to_string(),
        ),
        cwe_id: adv.cwe_ids.first().cloned(),
        cwe_title: None,
        category: Some("dependency".into()),
        severity: adv.severity,
        severity_source: Some(adv.severity_source.clone()),
        confidence: Some(Confidence::High),
        location: Location::Package {
            package: dep.name.clone(),
            ecosystem: dep.ecosystem.clone(),
            version: dep.installed_version.clone(),
        },
        snippet_masked: None,
        dependency: Some(info),
        fix_guidance: Some(FixGuidance {
            summary: fix_summary,
            steps,
            safe_example: None,
        }),
        fingerprint,
    }
}

/// Evaluates every collected dependency against the knowledge base.
pub fn scan_dependencies(deps: &[Dependency], kb: &Kb) -> Vec<FindingDraft> {
    let mut out = Vec::new();
    for dep in deps {
        let Ok(advisories) = kb.lookup(&dep.ecosystem, &dep.name) else {
            continue;
        };
        for adv in advisories {
            if Kb::advisory_affects(&adv, &dep.installed_version) {
                out.push(dependency_finding(dep, &adv, kb));
            }
        }
    }
    out
}
