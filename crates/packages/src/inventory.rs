//! Read-only package inventory extraction (#18): .NET target frameworks,
//! `global.json` pin, installed SDKs/runtimes (via the injectable
//! `DotnetProbe`), NuGet packages (direct `PackageReference`, central
//! `Directory.Packages.props`, transitive from `packages.lock.json`) and
//! Angular/npm packages (`package.json` + `package-lock.json`).
//!
//! Nothing here writes to the workspace; every read is bounded and an
//! unreadable manifest becomes a note (inventory state `partial`) instead of
//! an error.

use crate::version::is_valid_version;
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_WALK_ENTRIES: usize = 20_000;
const MAX_WALK_DEPTH: usize = 8;

/// Machine-level .NET SDK probe (production: `dotnet --list-sdks` /
/// `--list-runtimes`; tests inject fixed lines). Never installs or updates.
pub trait DotnetProbe: Send + Sync {
    fn list_sdks(&self) -> Result<Vec<String>, String>;
    fn list_runtimes(&self) -> Result<Vec<String>, String>;
}

/// Deterministic guidance for the machine-level SDK/runtime check (A7, D14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdkGuidanceResult {
    /// `ok` | `missing` | `mismatch`
    pub status: &'static str,
    pub message: String,
    pub guidance: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedItem {
    pub ecosystem: &'static str,
    pub name: String,
    pub installed_version: Option<String>,
    pub requested_range: Option<String>,
    pub is_direct: bool,
    pub is_dev: bool,
    pub source_file: Option<String>,
    pub dependency_kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedInventory {
    /// `ok` when nothing was skipped and no note was recorded.
    pub has_projects: bool,
    pub tfms: Vec<(String, Vec<String>)>,
    pub global_json_pin: Option<String>,
    pub installed_sdks: Vec<String>,
    pub installed_runtimes: Vec<String>,
    pub probe_error: Option<String>,
    pub angular_version: Option<String>,
    pub lockfiles: Vec<String>,
    pub items: Vec<ExtractedItem>,
    pub notes: Vec<String>,
    pub sdk_guidance: SdkGuidanceResult,
}

impl ExtractedInventory {
    /// `complete` | `partial` | `failed`
    pub fn state(&self) -> &'static str {
        if !self.has_projects {
            return "failed";
        }
        if !self.notes.is_empty() || self.sdk_guidance.status != "ok" {
            return "partial";
        }
        "complete"
    }
}

fn tfm_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<TargetFrameworks?\s*>\s*([^<]+?)\s*</TargetFrameworks?\s*>").unwrap())
}

fn package_ref_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?s)<PackageReference\b([^>]*?)(?:/>|>(.*?)</PackageReference\s*>)").unwrap()
    })
}

fn package_version_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?s)<PackageVersion\b([^>]*?)(?:/>|>(.*?)</PackageVersion\s*>)").unwrap()
    })
}

fn include_attr_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"\b(?:Include|Update)\s*=\s*"([^"]+)""#).unwrap())
}

fn version_attr_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"\bVersion\s*=\s*"([^"]+)""#).unwrap())
}

fn version_elem_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<Version\s*>\s*([^<]+?)\s*</Version\s*>").unwrap())
}

fn net_tfm_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^net(\d+)\.(\d+)$").unwrap())
}

fn attr_or_elem(attrs: &str, inner: Option<&str>) -> Option<String> {
    if let Some(m) = version_attr_re().captures(attrs) {
        return Some(m[1].trim().to_string());
    }
    inner
        .and_then(|text| version_elem_re().captures(text))
        .map(|m| m[1].trim().to_string())
}

/// Installed version when a NuGet `Version` value names an exact version
/// (`12.0.3` or `[12.0.3]`); ranges (`[1.0, 2.0)`, `1.*`) return `None`.
pub fn nuget_exact_version(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    if inner.contains(',') || inner.contains('*') || inner.contains('(') {
        return None;
    }
    if is_valid_version("nuget", inner) {
        Some(inner.to_string())
    } else {
        None
    }
}

struct Walk {
    csproj: Vec<String>,
    central_props: Vec<String>,
    lock_json: Vec<String>,
    global_json: Vec<String>,
    package_json: Vec<String>,
    package_lock: Vec<String>,
    entries: usize,
    truncated: bool,
}

fn walk(root: &Path) -> Walk {
    let mut out = Walk {
        csproj: Vec::new(),
        central_props: Vec::new(),
        lock_json: Vec::new(),
        global_json: Vec::new(),
        package_json: Vec::new(),
        package_lock: Vec::new(),
        entries: 0,
        truncated: false,
    };
    fn visit(root: &Path, dir: &Path, depth: usize, out: &mut Walk) {
        if depth > MAX_WALK_DEPTH || out.truncated {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if out.entries >= MAX_WALK_ENTRIES {
                out.truncated = true;
                return;
            }
            out.entries += 1;
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if matches!(
                    name.as_str(),
                    "node_modules" | "bin" | "obj" | ".git" | "dist" | ".angular" | ".vs" | "packages"
                ) {
                    continue;
                }
                visit(root, &path, depth + 1, out);
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| name.clone());
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".csproj") {
                out.csproj.push(rel);
            } else if lower == "directory.packages.props" {
                out.central_props.push(rel);
            } else if lower == "packages.lock.json" {
                out.lock_json.push(rel);
            } else if lower == "global.json" {
                out.global_json.push(rel);
            } else if lower == "package.json" {
                out.package_json.push(rel);
            } else if lower == "package-lock.json" {
                out.package_lock.push(rel);
            }
        }
    }
    visit(root, root, 0, &mut out);
    out.csproj.sort();
    out.central_props.sort();
    out.lock_json.sort();
    out.global_json.sort();
    out.package_json.sort();
    out.package_lock.sort();
    out
}

fn read_manifest(root: &Path, rel: &str, notes: &mut Vec<String>) -> Option<String> {
    let path = root.join(rel);
    match fs::metadata(&path) {
        Ok(meta) if meta.len() > MAX_MANIFEST_BYTES => {
            notes.push(format!("{rel}: dosya çok büyük (>{MAX_MANIFEST_BYTES} bayt), atlandı."));
            None
        }
        Ok(_) => match fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) => {
                notes.push(format!("{rel}: okunamadı ({e})."));
                None
            }
        },
        Err(e) => {
            notes.push(format!("{rel}: okunamadı ({e})."));
            None
        }
    }
}

fn parent_dir(rel: &str) -> String {
    match rel.rfind('/') {
        Some(idx) => rel[..idx].to_string(),
        None => String::new(),
    }
}

struct LockEntry {
    resolved: String,
    is_transitive: bool,
    requested: Option<String>,
}

fn parse_packages_lock(text: &str) -> HashMap<String, LockEntry> {
    let mut out: HashMap<String, LockEntry> = HashMap::new();
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return out;
    };
    let Some(deps) = value.get("dependencies").and_then(|d| d.as_object()) else {
        return out;
    };
    for (_tfm, packages) in deps {
        let Some(packages) = packages.as_object() else { continue };
        for (name, info) in packages {
            let Some(obj) = info.as_object() else { continue };
            let kind = obj.get("type").and_then(|v| v.as_str()).unwrap_or("Transitive");
            if kind == "Project" {
                continue;
            }
            let Some(resolved) = obj.get("resolved").and_then(|v| v.as_str()) else {
                continue;
            };
            let requested = obj
                .get("requested")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let entry = LockEntry {
                resolved: resolved.to_string(),
                is_transitive: kind == "Transitive",
                requested,
            };
            out.entry(name.to_ascii_lowercase()).or_insert(entry);
        }
    }
    out
}

fn extract_dotnet(
    root: &Path,
    walk: &Walk,
    notes: &mut Vec<String>,
) -> (Vec<(String, Vec<String>)>, Vec<ExtractedItem>, Vec<String>) {
    let mut tfms: Vec<(String, Vec<String>)> = Vec::new();
    let mut direct: Vec<ExtractedItem> = Vec::new();
    let mut lockfiles: Vec<String> = Vec::new();

    // Central package versions first (referenced by csproj files without Version).
    let mut central: BTreeMap<String, (String, String, String)> = BTreeMap::new(); // lower name -> (name, version, source)
    for rel in &walk.central_props {
        let Some(text) = read_manifest(root, rel, notes) else { continue };
        for cap in package_version_re().captures_iter(&text) {
            let attrs = &cap[1];
            let inner = cap.get(2).map(|m| m.as_str());
            let Some(name) = include_attr_re().captures(attrs).map(|m| m[1].trim().to_string())
            else {
                continue;
            };
            let Some(version) = attr_or_elem(attrs, inner) else {
                continue;
            };
            if name.is_empty() || version.is_empty() {
                continue;
            }
            central
                .entry(name.to_ascii_lowercase())
                .or_insert_with(|| (name, version, rel.clone()));
        }
    }

    // Lock files: map per directory.
    let mut lock_by_dir: HashMap<String, (String, HashMap<String, LockEntry>)> = HashMap::new();
    for rel in &walk.lock_json {
        let Some(text) = read_manifest(root, rel, notes) else { continue };
        lockfiles.push(rel.clone());
        lock_by_dir.insert(parent_dir(rel), (rel.clone(), parse_packages_lock(&text)));
    }

    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut dirs_with_projects: Vec<String> = Vec::new();
    for rel in &walk.csproj {
        let Some(text) = read_manifest(root, rel, notes) else { continue };
        let dir = parent_dir(rel);
        dirs_with_projects.push(dir.clone());
        let mut file_tfms: Vec<String> = Vec::new();
        for cap in tfm_re().captures_iter(&text) {
            for part in cap[1].split(';') {
                let t = part.trim();
                if !t.is_empty() && !file_tfms.iter().any(|x| x == t) {
                    file_tfms.push(t.to_string());
                }
            }
        }
        tfms.push((rel.clone(), file_tfms));

        for cap in package_ref_re().captures_iter(&text) {
            let attrs = &cap[1];
            let inner = cap.get(2).map(|m| m.as_str());
            let Some(name) = include_attr_re().captures(attrs).map(|m| m[1].trim().to_string())
            else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let version = attr_or_elem(attrs, inner);
            match version {
                Some(v) => {
                    let installed = nuget_exact_version(&v);
                    let item = ExtractedItem {
                        ecosystem: "nuget",
                        name,
                        installed_version: installed,
                        requested_range: Some(v),
                        is_direct: true,
                        is_dev: false,
                        source_file: Some(rel.clone()),
                        dependency_kind: Some("package_reference".to_string()),
                    };
                    if let Some(&idx) = seen.get(&lower) {
                        // Same package referenced by several projects: keep the first direct entry.
                        let _ = idx;
                    } else {
                        seen.insert(lower, direct.len());
                        direct.push(item);
                    }
                }
                None => {
                    // No version on the reference: the central props entry represents it.
                    if !central.contains_key(&lower) && !seen.contains_key(&lower) {
                        seen.insert(lower.clone(), direct.len());
                        direct.push(ExtractedItem {
                            ecosystem: "nuget",
                            name,
                            installed_version: None,
                            requested_range: None,
                            is_direct: true,
                            is_dev: false,
                            source_file: Some(rel.clone()),
                            dependency_kind: Some("package_reference".to_string()),
                        });
                    }
                }
            }
        }
    }

    // Central package versions that no csproj referenced directly still count as direct.
    for (lower, (name, version, source)) in &central {
        if seen.contains_key(lower) {
            continue;
        }
        seen.insert(lower.clone(), direct.len());
        direct.push(ExtractedItem {
            ecosystem: "nuget",
            name: name.clone(),
            installed_version: nuget_exact_version(version),
            requested_range: Some(version.clone()),
            is_direct: true,
            is_dev: false,
            source_file: Some(source.clone()),
            dependency_kind: Some("central_package".to_string()),
        });
    }

    // Apply lock-file resolved versions to direct items and add transitive items.
    let mut transitive: Vec<ExtractedItem> = Vec::new();
    for dir in &dirs_with_projects {
        let Some((lock_rel, lock)) = lock_by_dir.get(dir) else {
            let where_dir = if dir.is_empty() { "." } else { dir.as_str() };
            notes.push(format!(
                "{where_dir}: packages.lock.json yok; geçişli NuGet bağımlılıkları listelenmedi."
            ));
            continue;
        };
        for (lower, entry) in lock {
            if let Some(&idx) = seen.get(lower) {
                let item = &mut direct[idx];
                if item.installed_version.is_none() {
                    item.installed_version = Some(entry.resolved.clone());
                }
                if item.requested_range.is_none() {
                    item.requested_range = entry.requested.clone();
                }
                continue;
            }
            if !entry.is_transitive {
                continue;
            }
            if let Some(t) = transitive.iter().find(|t| t.name.eq_ignore_ascii_case(lower)) {
                let _ = t;
                continue;
            }
            transitive.push(ExtractedItem {
                ecosystem: "nuget",
                name: lower.clone(),
                installed_version: Some(entry.resolved.clone()),
                requested_range: entry.requested.clone(),
                is_direct: false,
                is_dev: false,
                source_file: Some(lock_rel.clone()),
                dependency_kind: Some("lockfile_transitive".to_string()),
            });
        }
    }
    direct.extend(transitive);
    (tfms, direct, lockfiles)
}

fn npm_installed_from_lock(
    packages: &serde_json::Map<String, Value>,
    name: &str,
) -> Option<String> {
    let direct_key = format!("node_modules/{name}");
    if let Some(v) = packages.get(&direct_key).and_then(|e| e.get("version")).and_then(|v| v.as_str()) {
        return Some(v.to_string());
    }
    for (key, entry) in packages {
        if key.ends_with(&format!("/node_modules/{name}")) {
            if let Some(v) = entry.get("version").and_then(|v| v.as_str()) {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn strip_range_prefix(raw: &str) -> &str {
    raw.trim().trim_start_matches(['^', '~', '=', '>', '<', ' ', 'v'])
}

fn extract_npm(
    root: &Path,
    walk: &Walk,
    notes: &mut Vec<String>,
) -> (Vec<ExtractedItem>, Option<String>, Vec<String>) {
    let mut items: Vec<ExtractedItem> = Vec::new();
    let mut angular_version: Option<String> = None;
    let mut lockfiles: Vec<String> = Vec::new();
    let mut seen: HashMap<String, ()> = HashMap::new();

    for rel in &walk.package_json {
        let Some(text) = read_manifest(root, rel, notes) else { continue };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            notes.push(format!("{rel}: geçersiz JSON, atlandı."));
            continue;
        };
        let dir = parent_dir(rel);
        let lock_rel = walk
            .package_lock
            .iter()
            .find(|l| parent_dir(l) == dir)
            .cloned();
        let lock_packages: Option<serde_json::Map<String, Value>> = lock_rel.as_ref().and_then(|l| {
            let lock_text = read_manifest(root, l, notes)?;
            let lock_value = serde_json::from_str::<Value>(&lock_text).ok()?;
            lock_value.get("packages").and_then(|p| p.as_object()).cloned()
        });
        if let Some(lock_rel) = &lock_rel {
            if !lockfiles.contains(lock_rel) {
                lockfiles.push(lock_rel.clone());
            }
        }
        let mut declared: Vec<(String, String, bool)> = Vec::new();
        for (key, is_dev) in [("dependencies", false), ("devDependencies", true)] {
            let Some(map) = value.get(key).and_then(|d| d.as_object()) else { continue };
            for (name, range) in map {
                if let Some(range) = range.as_str() {
                    if !declared.iter().any(|(n, _, _)| n == name) {
                        declared.push((name.clone(), range.to_string(), is_dev));
                    }
                }
            }
        }
        declared.sort_by(|a, b| a.0.cmp(&b.0));
        let direct_names: Vec<String> = declared.iter().map(|(n, _, _)| n.clone()).collect();
        for (name, range, is_dev) in &declared {
            let installed = lock_packages
                .as_ref()
                .and_then(|p| npm_installed_from_lock(p, name))
                .or_else(|| {
                    let stripped = strip_range_prefix(range);
                    if is_valid_version("npm", stripped) {
                        Some(stripped.to_string())
                    } else {
                        None
                    }
                });
            if name == "@angular/core" && angular_version.is_none() {
                angular_version = installed.clone();
            }
            let key = format!("npm:{}", name.to_ascii_lowercase());
            if seen.contains_key(&key) {
                continue;
            }
            seen.insert(key, ());
            items.push(ExtractedItem {
                ecosystem: "npm",
                name: name.clone(),
                installed_version: installed,
                requested_range: Some(range.clone()),
                is_direct: true,
                is_dev: *is_dev,
                source_file: Some(rel.clone()),
                dependency_kind: Some("npm_dependency".to_string()),
            });
        }
        // Transitive packages from the lock file's `packages` map.
        if let Some(packages) = &lock_packages {
            let mut keys: Vec<&String> = packages.keys().collect();
            keys.sort();
            for key in keys {
                if key.is_empty() || !key.contains("node_modules/") {
                    continue;
                }
                let entry = &packages[key];
                if entry.get("link").and_then(|v| v.as_bool()) == Some(true) {
                    continue;
                }
                let Some(version) = entry.get("version").and_then(|v| v.as_str()) else {
                    continue;
                };
                let name = match key.rsplit_once("node_modules/") {
                    Some((_, rest)) => rest,
                    None => continue,
                };
                if name.is_empty() || direct_names.iter().any(|d| d == name) {
                    continue;
                }
                let lower_key = format!("npm:{}", name.to_ascii_lowercase());
                if seen.contains_key(&lower_key) {
                    continue;
                }
                if name == "@angular/core" && angular_version.is_none() {
                    angular_version = Some(version.to_string());
                }
                seen.insert(lower_key, ());
                items.push(ExtractedItem {
                    ecosystem: "npm",
                    name: name.to_string(),
                    installed_version: Some(version.to_string()),
                    requested_range: None,
                    is_direct: false,
                    is_dev: entry.get("dev").and_then(|v| v.as_bool()) == Some(true),
                    source_file: lock_rel.clone(),
                    dependency_kind: Some("lockfile_transitive".to_string()),
                });
            }
        }
    }
    (items, angular_version, lockfiles)
}

/// Parses the SDK version lines (`10.0.405 [C:\Program Files\dotnet\sdk]`).
pub fn parse_sdk_lines(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter_map(|line| line.split_whitespace().next().map(|s| s.to_string()))
        .filter(|v| !v.is_empty())
        .collect()
}

/// Parses runtime lines (`Microsoft.NETCore.App 10.0.0 [C:\Program Files\dotnet]`)
/// into `(name, version)` pairs.
pub fn parse_runtime_lines(lines: &[String]) -> Vec<(String, String)> {
    lines
        .iter()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let name = parts.next()?.to_string();
            let version = parts.next()?.to_string();
            Some((name, version))
        })
        .collect()
}

fn sdk_major_installed(sdks: &[String], major: &str) -> bool {
    sdks.iter().any(|sdk| {
        parse_sdk_lines(&[sdk.clone()])
            .first()
            .map(|v| v.starts_with(&format!("{major}.")))
            .unwrap_or(false)
    })
}

fn runtime_installed(runtimes: &[String], major: &str, minor: &str) -> bool {
    parse_runtime_lines(runtimes).iter().any(|(name, version)| {
        name == "Microsoft.NETCore.App" && version.starts_with(&format!("{major}.{minor}."))
    })
}

const NO_INSTALL_NOTE: &str = "Duyarga makine düzeyinde .NET SDK/çalışma zamanı kurmaz veya güncellemez; kurulumu siz yapmalısınız.";

/// Deterministic SDK/runtime guidance (A7): `ok` when every requested TFM's
/// SDK major and runtime are installed and the `global.json` pin major.minor
/// exists; `missing` when a required SDK/runtime is absent; `mismatch` when an
/// installed SDK exists but the runtime or pin does not match.
pub fn sdk_guidance(
    tfms: &[(String, Vec<String>)],
    pin: Option<&str>,
    sdks: &[String],
    runtimes: &[String],
    probe_error: Option<&str>,
) -> SdkGuidanceResult {
    let all_tfms: Vec<String> = tfms.iter().flat_map(|(_, list)| list.iter().cloned()).collect();
    if all_tfms.is_empty() && pin.is_none() {
        return SdkGuidanceResult {
            status: "ok",
            message: "Proje .NET içermiyor; SDK/çalışma zamanı denetimi gerekmiyor.".to_string(),
            guidance: None,
        };
    }
    let installed_versions: Vec<String> = parse_sdk_lines(sdks);
    let summary = if installed_versions.is_empty() {
        "kurulu SDK yok".to_string()
    } else {
        format!("kurulu SDK: {}", installed_versions.join(", "))
    };
    if let Some(err) = probe_error {
        return SdkGuidanceResult {
            status: "missing",
            message: format!(".NET SDK durumu okunamadı ({err})."),
            guidance: Some(format!(
                "Gerekli SDK'yı kurun ve `dotnet --list-sdks` çalıştığından emin olun. {NO_INSTALL_NOTE}"
            )),
        };
    }
    if sdks.is_empty() {
        let required = if all_tfms.is_empty() {
            "proje gereksinimi".to_string()
        } else {
            format!("gerekli: {}", all_tfms.join(", "))
        };
        return SdkGuidanceResult {
            status: "missing",
            message: format!("Makinede .NET SDK bulunamadı ({required})."),
            guidance: Some(format!(
                "Projenin istediği SDK'yı (ör. .NET 10 LTS) kurun; `dotnet --list-sdks` boş dönüyor. {NO_INSTALL_NOTE}"
            )),
        };
    }
    // global.json pin: same major.minor must be installed.
    if let Some(pin) = pin {
        let parts: Vec<&str> = pin.split('.').collect();
        let prefix = if parts.len() >= 2 {
            format!("{}.{}.", parts[0], parts[1])
        } else {
            format!("{}.", parts[0])
        };
        if !installed_versions.iter().any(|v| v.starts_with(&prefix)) {
            return SdkGuidanceResult {
                status: "mismatch",
                message: format!(
                    "global.json {pin} SDK sürümünü istiyor; makinede bu sürüm yok ({summary})."
                ),
                guidance: Some(format!(
                    "global.json'daki SDK sürümüyle uyumlu .NET SDK'yı kurun veya global.json'u güncelleyin. {NO_INSTALL_NOTE}"
                )),
            };
        }
    }
    let mut missing_sdk: Vec<String> = Vec::new();
    let mut missing_rt: Vec<String> = Vec::new();
    for tfm in &all_tfms {
        let Some(caps) = net_tfm_re().captures(tfm.trim()) else {
            // Legacy TFM (netstandard/netcoreapp): cannot verify against .NET SDK lines.
            continue;
        };
        let major = &caps[1];
        let minor = &caps[2];
        if !sdk_major_installed(&installed_versions, major) && !missing_sdk.contains(tfm) {
            missing_sdk.push(tfm.clone());
        }
        if !runtime_installed(runtimes, major, minor) && !missing_rt.contains(tfm) {
            missing_rt.push(tfm.clone());
        }
    }
    if !missing_sdk.is_empty() {
        return SdkGuidanceResult {
            status: "missing",
            message: format!(
                "{} için .NET SDK eksik ({summary}).",
                missing_sdk.join(", ")
            ),
            guidance: Some(format!(
                "{} hedefi için .NET SDK kurun (ör. .NET 10 LTS). {NO_INSTALL_NOTE}",
                missing_sdk.join(", ")
            )),
        };
    }
    if !missing_rt.is_empty() {
        let wanted: Vec<String> = parse_runtime_lines(runtimes)
            .into_iter()
            .filter(|(n, _)| n == "Microsoft.NETCore.App")
            .map(|(n, v)| format!("{n} {v}"))
            .collect();
        let installed_text = if wanted.is_empty() {
            "Microsoft.NETCore.App çalışma zamanı yok".to_string()
        } else {
            format!("kurulu: {}", wanted.join(", "))
        };
        return SdkGuidanceResult {
            status: "mismatch",
            message: format!(
                "{} için Microsoft.NETCore.App çalışma zamanı uyuşmuyor ({installed_text}).",
                missing_rt.join(", ")
            ),
            guidance: Some(format!(
                "{} hedefiyle uyumlu .NET çalışma zamanını kurun veya projeyi kurulu SDK ile uyumlu bir TFM'e taşıyın. {}",
                missing_rt.join(", "),
                NO_INSTALL_NOTE
            )),
        };
    }
    SdkGuidanceResult {
        status: "ok",
        message: format!("SDK ve çalışma zamanı istekleri karşılanıyor ({summary})."),
        guidance: None,
    }
}

/// Extracts the full read-only inventory of a workspace. Never writes files.
pub fn extract(root: &Path, probe: &dyn DotnetProbe) -> ExtractedInventory {
    let walk = walk(root);
    let mut notes: Vec<String> = Vec::new();
    if walk.truncated {
        notes.push("Çalışma klasörü çok büyük; bazı dosyalar taranmadı.".to_string());
    }
    let (tfms, mut items, dotnet_lockfiles) = extract_dotnet(root, &walk, &mut notes);
    let (npm_items, angular_version, npm_lockfiles) = extract_npm(root, &walk, &mut notes);
    items.extend(npm_items);

    // Deterministic order: NuGet first, then npm; by name then source file.
    items.sort_by(|a, b| {
        (a.ecosystem, a.name.to_ascii_lowercase(), a.source_file.clone())
            .cmp(&(b.ecosystem, b.name.to_ascii_lowercase(), b.source_file.clone()))
    });

    let mut global_json_pin: Option<String> = None;
    for rel in &walk.global_json {
        let Some(text) = read_manifest(root, rel, &mut notes) else { continue };
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            if let Some(version) = value
                .get("sdk")
                .and_then(|s| s.get("version"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                global_json_pin = Some(version.to_string());
                break;
            }
        } else {
            notes.push(format!("{rel}: geçersiz JSON, atlandı."));
        }
    }

    let mut installed_sdks: Vec<String> = Vec::new();
    let mut installed_runtimes: Vec<String> = Vec::new();
    let mut probe_error: Option<String> = None;
    if !tfms.is_empty() || global_json_pin.is_some() {
        match probe.list_sdks() {
            Ok(lines) => installed_sdks = lines,
            Err(err) => probe_error = Some(err),
        }
        match probe.list_runtimes() {
            Ok(lines) => installed_runtimes = lines,
            Err(err) => {
                if probe_error.is_none() {
                    probe_error = Some(err);
                }
            }
        }
    }

    let guidance = sdk_guidance(
        &tfms,
        global_json_pin.as_deref(),
        &installed_sdks,
        &installed_runtimes,
        probe_error.as_deref(),
    );
    let has_projects = !walk.csproj.is_empty() || !walk.package_json.is_empty();
    if !has_projects {
        notes.push("Desteklenen proje dosyası bulunamadı (.csproj veya package.json).".to_string());
    }
    let mut lockfiles = dotnet_lockfiles;
    lockfiles.extend(npm_lockfiles);
    lockfiles.sort();
    lockfiles.dedup();

    ExtractedInventory {
        has_projects,
        tfms,
        global_json_pin,
        installed_sdks,
        installed_runtimes,
        probe_error,
        angular_version,
        lockfiles,
        items,
        notes,
        sdk_guidance: guidance,
    }
}

/// A test-friendly probe returning fixed lines (used by the inventory tests).
#[derive(Debug, Clone, Default)]
pub struct FixedDotnetProbe {
    pub sdks: Vec<String>,
    pub runtimes: Vec<String>,
    pub error: Option<String>,
}

impl DotnetProbe for FixedDotnetProbe {
    fn list_sdks(&self) -> Result<Vec<String>, String> {
        match &self.error {
            Some(err) => Err(err.clone()),
            None => Ok(self.sdks.clone()),
        }
    }

    fn list_runtimes(&self) -> Result<Vec<String>, String> {
        match &self.error {
            Some(err) => Err(err.clone()),
            None => Ok(self.runtimes.clone()),
        }
    }
}
