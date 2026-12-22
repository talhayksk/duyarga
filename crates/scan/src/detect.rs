//! Project detection (architecture §6.3 A1): read-only, offline. Recognises
//! .NET and Angular workspaces from build signals, reports file counts,
//! unsupported languages, version notes and module availability.

use crate::deps::{parse_csproj, parse_package_json, parse_package_lock};
use crate::error::ScanError;
use crate::walk::{walk_workspace, FileLang, WalkOutput};
use duyarga_contract::commands::*;
use duyarga_contract::vocab::{ModuleStatus, WorkspaceKind};
use duyarga_contract::{ANGULAR_SUPPORTED_MAJORS, DOTNET_EOL_TFMS, DOTNET_SUPPORTED_TFMS};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const ANGULAR_SUPPORTED_LABEL: &str = "21–22";

#[derive(Debug, Clone, Default)]
struct GitInfo {
    is_git_repo: bool,
    remote_url: Option<String>,
    provider: Option<String>,
    default_branch: Option<String>,
}

/// Removes credentials embedded in a URL authority
/// (`https://user:token@host/path` -> `https://host/path`). `.git/config` is
/// untrusted workspace content; a remote URL's userinfo (PAT / x-access-token
/// clones) must never be stored, reported to the UI or written into findings.
fn sanitize_remote_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_string();
    };
    let authority_start = scheme_end + 3;
    let authority_end = url[authority_start..]
        .find('/')
        .map(|i| authority_start + i)
        .unwrap_or(url.len());
    match url[authority_start..authority_end].rfind('@') {
        Some(at) => {
            let mut out = String::with_capacity(url.len());
            out.push_str(&url[..authority_start]);
            out.push_str(&url[authority_start + at + 1..]);
            out
        }
        None => url.to_string(),
    }
}

fn read_git_info(root: &Path) -> GitInfo {
    let git = root.join(".git");
    let Ok(meta) = fs::metadata(&git) else {
        return GitInfo::default();
    };
    let mut info = GitInfo {
        is_git_repo: true,
        ..Default::default()
    };
    if !meta.is_dir() {
        // Worktree / submodule pointer file: treat as a git repo without parsing remotes.
        return info;
    }
    if let Ok(config) = fs::read_to_string(git.join("config")) {
        let mut in_origin = false;
        for raw in config.lines() {
            let line = raw.trim();
            if line.starts_with('[') {
                in_origin = line.to_ascii_lowercase().starts_with("[remote \"origin\"]");
                continue;
            }
            if in_origin {
                if let Some((key, value)) = line.split_once('=') {
                    if key.trim().eq_ignore_ascii_case("url") {
                        let url = sanitize_remote_url(value.trim());
                        if !url.is_empty() {
                            info.provider = Some(
                                if url.to_ascii_lowercase().contains("github.com") {
                                    "github".into()
                                } else {
                                    "other".into()
                                },
                            );
                            info.remote_url = Some(url);
                        }
                        break;
                    }
                }
            }
        }
    }
    if let Ok(head) = fs::read_to_string(git.join("HEAD")) {
        let head = head.trim();
        if let Some(branch) = head.strip_prefix("ref: refs/heads/") {
            if !branch.is_empty() {
                info.default_branch = Some(branch.to_string());
            }
        }
    }
    info
}

/// Extracts `owner/repo` from a GitHub remote URL.
pub fn github_repo_slug(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    let rest = if let Some(idx) = lower.find("github.com") {
        let after = &url[idx + "github.com".len()..];
        after.trim_start_matches([':', '/'])
    } else {
        return None;
    };
    let slug = rest.trim_end_matches(".git").trim_matches('/');
    let mut parts = slug.split('/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(owner), Some(repo), None) if !owner.is_empty() && !repo.is_empty() => {
            Some(format!("{owner}/{repo}"))
        }
        _ => None,
    }
}

fn tfm_notes(tfms: &[String]) -> Vec<DetectionNote> {
    let mut notes = Vec::new();
    for tfm in tfms {
        if DOTNET_SUPPORTED_TFMS.contains(&tfm.as_str()) {
            continue;
        }
        if let Some((_, eol_date)) = DOTNET_EOL_TFMS.iter().find(|(name, _)| name == tfm) {
            notes.push(DetectionNote {
                code: "DOTNET_EOL".into(),
                message: format!(
                    "{tfm} desteği {eol_date}'da sona erdi; net10.0'a yükseltin. Tarama yine yapılır."
                ),
            });
        } else {
            notes.push(DetectionNote {
                code: "DOTNET_UNSUPPORTED_TFM".into(),
                message: format!(
                    "{tfm} bu sürümün desteklediği aralık dışında (desteklenen: net10.0, net11.0); tarama yine yapılır, test üretimi yapılmaz."
                ),
            });
        }
    }
    notes
}

fn major_of(version: &str) -> Option<u32> {
    let trimmed = version.trim().trim_start_matches(['^', '~', '=', 'v', 'V', ' ']);
    let first = trimmed.split('.').next()?;
    first.parse::<u32>().ok()
}

/// Computes the detection result from an already completed walk plus the root.
pub fn detect_from_walk(root: &Path, walk: &WalkOutput) -> WorkspaceDetection {
    let git = read_git_info(root);
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| root.display().to_string());

    // --- file buckets -------------------------------------------------------
    let mut unsupported_map: BTreeMap<&'static str, (Vec<String>, u32)> = BTreeMap::new();
    let mut counts = FileCounts {
        total: (walk.files.len() + walk.skipped.len()) as u32,
        scanned: walk.files.len() as u32,
        skipped: walk.skipped.len() as u32,
        ..Default::default()
    };
    for file in &walk.files {
        if file.lang.is_dotnet_group() {
            counts.dotnet += 1;
        } else if file.lang.is_angular_group() {
            counts.angular += 1;
        } else if let Some(lang) = file.lang.unsupported_language() {
            counts.unsupported += 1;
            let ext = file
                .rel_path
                .rsplit_once('.')
                .map(|(_, e)| format!(".{}", e.to_ascii_lowercase()))
                .unwrap_or_default();
            let entry = unsupported_map.entry(lang).or_insert_with(|| (Vec::new(), 0));
            if !ext.is_empty() && !entry.0.contains(&ext) {
                entry.0.push(ext);
            }
            entry.1 += 1;
        } else {
            counts.other += 1;
        }
    }
    let unsupported: Vec<UnsupportedGroup> = unsupported_map
        .into_iter()
        .map(|(language, (mut extensions, file_count))| {
            extensions.sort();
            UnsupportedGroup {
                language: language.to_string(),
                extensions,
                file_count,
                label: "desteklenmiyor".into(),
            }
        })
        .collect();

    // --- signals ------------------------------------------------------------
    let mut signals: Vec<String> = Vec::new();
    let mut dotnet_projects: Vec<String> = Vec::new();
    let mut dotnet_tfms: Vec<String> = Vec::new();
    let mut dotnet_package_count: u32 = 0;
    let mut web_sdk = false;
    let mut has_sln = false;
    let mut has_global_json = false;
    let mut sdk_pin: Option<String> = None;
    let mut has_central_props = false;
    let mut has_packages_lock = false;
    let mut package_json_files: Vec<(String, crate::deps::PackageJsonInfo, String)> = Vec::new();
    let mut has_angular_json = false;
    let mut has_package_lock = false;
    let mut package_lock_angular: Option<String> = None;

    for file in &walk.files {
        match file.lang {
            FileLang::DotnetSolution => {
                has_sln = true;
                signals.push(file.rel_path.clone());
            }
            FileLang::DotnetProject => {
                dotnet_projects.push(file.rel_path.clone());
                if let Ok(contents) = fs::read_to_string(&file.abs_path) {
                    let info = parse_csproj(&contents);
                    dotnet_package_count += info.package_references.len() as u32;
                    web_sdk |= info.web_sdk;
                    for tfm in info.tfms {
                        if !dotnet_tfms.contains(&tfm) {
                            dotnet_tfms.push(tfm);
                        }
                    }
                }
            }
            FileLang::GlobalJson => {
                has_global_json = true;
                signals.push(file.rel_path.clone());
                if let Ok(contents) = fs::read_to_string(&file.abs_path) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&contents) {
                        sdk_pin = v
                            .get("sdk")
                            .and_then(|s| s.get("version"))
                            .and_then(|s| s.as_str())
                            .map(|s| s.to_string());
                    }
                }
            }
            FileLang::DotnetProps => {
                if file
                    .rel_path
                    .rsplit('/')
                    .next()
                    .map(|n| n.eq_ignore_ascii_case("Directory.Packages.props"))
                    .unwrap_or(false)
                {
                    has_central_props = true;
                    signals.push(file.rel_path.clone());
                }
            }
            FileLang::PackagesLock => {
                has_packages_lock = true;
                signals.push(file.rel_path.clone());
            }
            FileLang::AngularJson => {
                has_angular_json = true;
                signals.push(file.rel_path.clone());
            }
            FileLang::PackageJson => {
                if let Ok(contents) = fs::read_to_string(&file.abs_path) {
                    if let Some(info) = parse_package_json(&contents) {
                        package_json_files.push((file.rel_path.clone(), info, contents));
                    }
                }
            }
            FileLang::PackageLock => {
                has_package_lock = true;
                signals.push(file.rel_path.clone());
                if let Ok(contents) = fs::read_to_string(&file.abs_path) {
                    for dep in parse_package_lock(&contents) {
                        if dep.name == "@angular/core" && package_lock_angular.is_none() {
                            package_lock_angular = Some(dep.version);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    dotnet_tfms.sort();
    dotnet_projects.sort();

    // --- dotnet -------------------------------------------------------------
    let dotnet_detected =
        has_sln || !dotnet_projects.is_empty() || has_global_json || has_central_props || has_packages_lock;
    let dotnet = if dotnet_detected {
        signals.push(format!("dotnet:{} projects", dotnet_projects.len()));
        if web_sdk {
            signals.push("sdk:Microsoft.NET.Sdk.Web".into());
        }
        for p in &dotnet_projects {
            signals.push(p.clone());
        }
        Some(DotnetDetection {
            tfms: dotnet_tfms.clone(),
            sdk_pin: sdk_pin.clone(),
            project_count: dotnet_projects.len() as u32,
            project_paths: dotnet_projects.clone(),
            web_sdk,
            package_count: dotnet_package_count,
        })
    } else {
        None
    };

    // --- angular ------------------------------------------------------------
    let mut angular_core_version: Option<String> = None;
    let mut package_count = 0u32;
    let mut package_json_hint = false;
    for (index, (rel, info, _contents)) in package_json_files.iter().enumerate() {
        package_count += info.dependencies.len() as u32;
        if let Some(version) = &info.angular_core_version {
            angular_core_version = Some(version.clone());
            signals.push(format!("{rel} (@angular/core {version})"));
            package_json_hint = true;
            let _ = index;
            break;
        }
    }
    let angular_version = angular_core_version
        .clone()
        .or_else(|| package_lock_angular.clone())
        .map(|v| v.trim_start_matches(['^', '~', '=']).to_string());
    let angular_detected = package_json_hint || has_angular_json || package_lock_angular.is_some();
    let angular = if angular_detected {
        let major = angular_version.as_deref().and_then(major_of);
        Some(AngularDetection {
            angular_version: angular_version.clone(),
            major,
            has_angular_json,
            has_lockfile: has_package_lock,
            package_count,
        })
    } else {
        None
    };

    let kind = match (&dotnet, &angular) {
        (Some(_), Some(_)) => WorkspaceKind::DotnetAngular,
        (Some(_), None) => WorkspaceKind::Dotnet,
        (None, Some(_)) => WorkspaceKind::Angular,
        (None, None) => WorkspaceKind::Unsupported,
    };

    // --- notes --------------------------------------------------------------
    let mut notes: Vec<DetectionNote> = Vec::new();
    if let Some(d) = &dotnet {
        let tfm_notes = tfm_notes(&d.tfms);
        notes.extend(tfm_notes);
        if d.tfms.is_empty() {
            notes.push(DetectionNote {
                code: "DOTNET_TFM_UNKNOWN".into(),
                message: "Proje dosyalarında TargetFramework bilgisi bulunamadı; .NET sürümü belirlenemedi.".into(),
            });
        }
    }
    if let Some(a) = &angular {
        match (&a.angular_version, a.major) {
            (Some(version), Some(major)) => {
                if !ANGULAR_SUPPORTED_MAJORS.contains(&major) {
                    notes.push(DetectionNote {
                        code: "ANGULAR_UNSUPPORTED_VERSION".into(),
                        message: format!(
                            "Angular {version} desteklenen sürüm dışı (desteklenen: Angular {ANGULAR_SUPPORTED_LABEL}); tarama yine yapılır, test üretimi yapılmaz."
                        ),
                    });
                }
            }
            _ => notes.push(DetectionNote {
                code: "ANGULAR_VERSION_UNKNOWN".into(),
                message: "@angular/core sürümü package.json içinde okunamadı.".into(),
            }),
        }
    }
    if counts.unsupported > 0 {
        let parts: Vec<String> = unsupported
            .iter()
            .map(|g| format!("{} {}", g.file_count, g.extensions.join("/")))
            .collect();
        notes.push(DetectionNote {
            code: "UNSUPPORTED_FILES".into(),
            message: format!("Desteklenmeyen dosyalar ({}) — desteklenmiyor.", parts.join(", ")),
        });
    }
    if walk.unreadable_dirs.len() > 0 {
        notes.push(DetectionNote {
            code: "PARTIAL_READ".into(),
            message: format!(
                "Klasörün bir kısmı okunamadı ({}); tarama bu dosyaları atlayacak.",
                walk.unreadable_dirs.join(", ")
            ),
        });
    }
    if kind == WorkspaceKind::Unsupported {
        notes.push(DetectionNote {
            code: "NOT_A_PROJECT_ROOT".into(),
            message: "Bu klasör bir .NET veya Angular proje kökü gibi görünmüyor (ne .csproj/.sln ne package.json/angular.json bulundu)."
                .into(),
        });
    }

    // --- module availability ------------------------------------------------
    let supported = kind != WorkspaceKind::Unsupported;
    let github_slug = git
        .remote_url
        .as_deref()
        .filter(|_| git.provider.as_deref() == Some("github"))
        .and_then(github_repo_slug);
    let modules = ModulesAvailability {
        a: ModuleCard {
            status: if supported { ModuleStatus::Ready } else { ModuleStatus::Unavailable },
            detail: if supported { None } else { Some("unsupported_language".into()) },
        },
        b: ModuleCard {
            status: if supported { ModuleStatus::Ready } else { ModuleStatus::Unavailable },
            detail: if supported {
                Some("test_discovery_pending_ticket_13_15".into())
            } else {
                Some("unsupported_language".into())
            },
        },
        c: ModuleCard {
            // Module C needs GitHub connectivity; not part of this build pass.
            status: ModuleStatus::NotConnected,
            detail: github_slug.clone(),
        },
        d: ModuleCard {
            status: ModuleStatus::DeviceLevel,
            detail: Some("disabled_by_default".into()),
        },
    };

    WorkspaceDetection {
        path: root.to_string_lossy().replace('\\', "/"),
        name,
        kind,
        signals,
        dotnet,
        angular,
        counts,
        unsupported,
        notes,
        skipped: walk.skipped.clone(),
        is_git_repo: git.is_git_repo,
        git_remote_url: git.remote_url,
        git_remote_provider: git.provider,
        git_default_branch: git.default_branch,
        modules,
        saved_workspace_id: None,
    }
}

/// Read-only detection for a workspace path (E-02/E-03).
pub fn detect(root: &Path) -> Result<WorkspaceDetection, ScanError> {
    let walk = walk_workspace(root)?;
    Ok(detect_from_walk(&walk.root.clone(), &walk))
}
