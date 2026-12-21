//! Read-only workspace tree walk with the architecture's skip rules
//! (§6.3 A1): excluded directories, basic `.gitignore` handling, binary /
//! minified / source-map / size limits. Every skipped file is reported, never
//! silently dropped.

use crate::error::ScanError;
use duyarga_contract::commands::SkippedFile;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_CODE_FILE_BYTES: u64 = 1024 * 1024; // 1 MB (architecture §7)
pub const MAX_SECRET_FILE_BYTES: u64 = 256 * 1024; // 256 KB

/// Directories excluded from the walk (lowercase comparison).
pub const EXCLUDED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "bin",
    "obj",
    "dist",
    ".angular",
    "testresults",
    "coverage",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileLang {
    CSharp,
    Razor,
    TypeScript,
    Tsx,
    JavaScript,
    WebAsset,
    DotnetProject,
    DotnetSolution,
    DotnetProps,
    PackageJson,
    PackageLock,
    PackagesLock,
    GlobalJson,
    AngularJson,
    Config,
    Doc,
    OtherText,
    Unsupported(&'static str),
}

impl FileLang {
    /// Counted in the ".NET/C#" bucket of E-03 / scan summary.
    pub fn is_dotnet_group(&self) -> bool {
        matches!(
            self,
            FileLang::CSharp
                | FileLang::Razor
                | FileLang::DotnetProject
                | FileLang::DotnetSolution
                | FileLang::DotnetProps
        )
    }

    /// Counted in the "Angular/TypeScript" bucket of E-03 / scan summary.
    pub fn is_angular_group(&self) -> bool {
        matches!(
            self,
            FileLang::TypeScript
                | FileLang::Tsx
                | FileLang::JavaScript
                | FileLang::WebAsset
        )
    }

    pub fn unsupported_language(&self) -> Option<&'static str> {
        match self {
            FileLang::Unsupported(lang) => Some(lang),
            _ => None,
        }
    }

    pub fn is_text_like(&self) -> bool {
        !matches!(self, FileLang::Unsupported(_))
    }

    /// Files the C# / TypeScript rule engine parses.
    pub fn is_code(&self) -> bool {
        matches!(
            self,
            FileLang::CSharp | FileLang::Razor | FileLang::TypeScript | FileLang::Tsx | FileLang::JavaScript
        )
    }
}

#[derive(Debug, Clone)]
pub struct WalkedFile {
    /// Workspace-relative path with `/` separators.
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub size: u64,
    pub lang: FileLang,
}

#[derive(Debug, Clone)]
pub struct WalkOutput {
    pub root: PathBuf,
    pub files: Vec<WalkedFile>,
    pub skipped: Vec<SkippedFile>,
    pub unreadable_dirs: Vec<String>,
}

#[derive(Debug, Clone)]
struct IgnoreRule {
    base_rel: String,
    pattern: String,
    dir_only: bool,
    negated: bool,
    anchored: bool,
}

fn unify_separators(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn strip_verbatim_prefix(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy().to_string();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p
    }
}

pub fn normalize_root(root: &Path) -> Result<PathBuf, ScanError> {
    let meta = fs::metadata(root).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            ScanError::unreadable_root("not_found", format!("workspace path does not exist: {}", root.display()))
        }
        std::io::ErrorKind::PermissionDenied => ScanError::unreadable_root(
            "permission_denied",
            format!("workspace path is not readable: {}", root.display()),
        ),
        _ => ScanError::unreadable_root("unreadable", format!("cannot read {}: {e}", root.display())),
    })?;
    if !meta.is_dir() {
        return Err(ScanError::unreadable_root(
            "not_a_directory",
            format!("workspace path is not a directory: {}", root.display()),
        ));
    }
    // Verify the directory can actually be listed.
    fs::read_dir(root).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => ScanError::unreadable_root(
            "permission_denied",
            format!("workspace directory cannot be listed: {e}"),
        ),
        _ => ScanError::unreadable_root("unreadable", format!("cannot list workspace: {e}")),
    })?;
    let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    Ok(strip_verbatim_prefix(canonical))
}

pub fn classify(rel_path: &str) -> FileLang {
    let name = rel_path.rsplit('/').next().unwrap_or(rel_path).to_ascii_lowercase();
    let ext = match name.rsplit_once('.') {
        Some((_, e)) => e.to_string(),
        None => String::new(),
    };
    match name.as_str() {
        "package.json" => return FileLang::PackageJson,
        "package-lock.json" => return FileLang::PackageLock,
        "packages.lock.json" => return FileLang::PackagesLock,
        "global.json" => return FileLang::GlobalJson,
        "angular.json" => return FileLang::AngularJson,
        _ => {}
    }
    match ext.as_str() {
        "cs" => FileLang::CSharp,
        "cshtml" | "razor" => FileLang::Razor,
        "ts" | "mts" | "cts" => FileLang::TypeScript,
        "tsx" | "jsx" => FileLang::Tsx,
        "js" | "mjs" | "cjs" => FileLang::JavaScript,
        "html" | "htm" | "css" | "scss" | "less" => FileLang::WebAsset,
        "csproj" => FileLang::DotnetProject,
        "sln" | "slnx" => FileLang::DotnetSolution,
        "props" | "targets" => FileLang::DotnetProps,
        "json" | "xml" | "config" | "yml" | "yaml" | "toml" | "ini" | "env" | "sh" | "ps1" | "bat"
        | "cmd" | "sql" | "svg" | "csv" | "editorconfig" => FileLang::Config,
        "md" | "txt" | "rst" => FileLang::Doc,
        "py" => FileLang::Unsupported("python"),
        "pyw" => FileLang::Unsupported("python"),
        "go" => FileLang::Unsupported("go"),
        "java" => FileLang::Unsupported("java"),
        "rb" => FileLang::Unsupported("ruby"),
        "php" => FileLang::Unsupported("php"),
        "rs" => FileLang::Unsupported("rust"),
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" => FileLang::Unsupported("c_cpp"),
        "kt" | "kts" => FileLang::Unsupported("kotlin"),
        "swift" => FileLang::Unsupported("swift"),
        "vue" => FileLang::Unsupported("vue"),
        "scala" => FileLang::Unsupported("scala"),
        "dart" => FileLang::Unsupported("dart"),
        "ex" | "exs" => FileLang::Unsupported("elixir"),
        _ => FileLang::OtherText,
    }
}

fn is_binary_extension(name_lower: &str) -> bool {
    let ext = name_lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "bmp" | "tif" | "tiff" | "avif"
            | "woff" | "woff2" | "ttf" | "eot" | "otf"
            | "pdf" | "zip" | "gz" | "tgz" | "bz2" | "7z" | "rar" | "tar"
            | "dll" | "exe" | "so" | "dylib" | "pdb" | "class" | "jar" | "wasm"
            | "mp3" | "mp4" | "wav" | "avi" | "mov" | "webm" | "ogg"
            | "bin" | "dat" | "sqlite" | "db"
            | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx"
            | "nupkg" | "snk" | "pfx"
    )
}

fn parse_gitignore(content: &str, base_rel: &str) -> Vec<IgnoreRule> {
    let mut rules = Vec::new();
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut pattern = line.to_string();
        let mut negated = false;
        if let Some(rest) = pattern.strip_prefix('!') {
            negated = true;
            pattern = rest.to_string();
        }
        let mut dir_only = false;
        if let Some(rest) = pattern.strip_suffix('/') {
            dir_only = true;
            pattern = rest.to_string();
        }
        let mut anchored = false;
        if let Some(rest) = pattern.strip_prefix('/') {
            anchored = true;
            pattern = rest.to_string();
        }
        if pattern.contains('/') {
            anchored = true;
        }
        if pattern.is_empty() {
            continue;
        }
        rules.push(IgnoreRule {
            base_rel: base_rel.to_string(),
            pattern,
            dir_only,
            negated,
            anchored,
        });
    }
    rules
}

fn seg_match(pattern: &[u8], text: &[u8]) -> bool {
    // Classic wildcard match with `*` (any run) and `?` (one char).
    let (mut p, mut t) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (usize::MAX, 0usize);
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == b'?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == b'*' {
            star_p = p;
            star_t = t;
            p += 1;
        } else if star_p != usize::MAX {
            p = star_p + 1;
            star_t += 1;
            t = star_t;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == b'*' {
        p += 1;
    }
    p == pattern.len()
}

/// Glob matching where `*` stays inside one path segment and `**` crosses segments.
fn glob_match(pattern: &str, text: &str) -> bool {
    let pat_segs: Vec<&str> = pattern.split('/').collect();
    let txt_segs: Vec<&str> = text.split('/').collect();
    let (pl, tl) = (pat_segs.len(), txt_segs.len());
    let mut dp = vec![vec![false; tl + 1]; pl + 1];
    dp[0][0] = true;
    for i in 1..=pl {
        if pat_segs[i - 1] == "**" {
            dp[i][0] = dp[i - 1][0];
        }
        for j in 1..=tl {
            if pat_segs[i - 1] == "**" {
                dp[i][j] = dp[i - 1][j] || dp[i][j - 1];
            } else {
                dp[i][j] = dp[i - 1][j - 1] && seg_match(pat_segs[i - 1].as_bytes(), txt_segs[j - 1].as_bytes());
            }
        }
    }
    dp[pl][tl]
}

fn rule_matches(rule: &IgnoreRule, rel_path: &str, is_dir: bool) -> bool {
    if rule.dir_only && !is_dir {
        return false;
    }
    let candidate = if rule.base_rel.is_empty() {
        rel_path
    } else if let Some(rest) = rel_path.strip_prefix(&(rule.base_rel.clone() + "/")) {
        rest
    } else {
        return false;
    };
    if rule.anchored {
        glob_match(&rule.pattern, candidate)
    } else {
        let basename = candidate.rsplit('/').next().unwrap_or(candidate);
        glob_match(&rule.pattern, basename)
    }
}

fn is_ignored(rules: &[IgnoreRule], rel_path: &str, is_dir: bool) -> bool {
    let mut ignored = false;
    for rule in rules {
        if rule_matches(rule, rel_path, is_dir) {
            ignored = !rule.negated;
        }
    }
    ignored
}

struct Walker {
    files: Vec<WalkedFile>,
    skipped: Vec<SkippedFile>,
    unreadable_dirs: Vec<String>,
    ignore_rules: Vec<IgnoreRule>,
}

impl Walker {
    fn run_dir(&mut self, dir: &Path, rel_prefix: &str) {
        // `.gitignore` in this directory applies relative to it.
        let gitignore_path = dir.join(".gitignore");
        let pushed_rules = if gitignore_path.is_file() {
            if let Ok(content) = fs::read_to_string(&gitignore_path) {
                let rules = parse_gitignore(&content, rel_prefix);
                let before = self.ignore_rules.len();
                self.ignore_rules.extend(rules);
                Some(before)
            } else {
                None
            }
        } else {
            None
        };

        let entries = match fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(_) => {
                self.unreadable_dirs.push(if rel_prefix.is_empty() {
                    ".".to_string()
                } else {
                    rel_prefix.to_string()
                });
                if let Some(before) = pushed_rules {
                    self.ignore_rules.truncate(before);
                }
                return;
            }
        };
        let mut items: Vec<(String, PathBuf, fs::FileType)> = Vec::new();
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else { continue };
            let name = entry.file_name().to_string_lossy().to_string();
            items.push((name, entry.path(), file_type));
        }
        items.sort_by(|a, b| a.0.cmp(&b.0));

        for (name, path, file_type) in items {
            let rel_path = if rel_prefix.is_empty() {
                name.clone()
            } else {
                format!("{rel_prefix}/{name}")
            };
            if file_type.is_symlink() {
                self.skipped.push(SkippedFile {
                    path: rel_path,
                    reason: "symlink".into(),
                    bytes: None,
                });
                continue;
            }
            if file_type.is_dir() {
                let lower = name.to_ascii_lowercase();
                if EXCLUDED_DIRS.contains(&lower.as_str()) {
                    continue;
                }
                if is_ignored(&self.ignore_rules, &rel_path, true) {
                    continue;
                }
                self.run_dir(&path, &rel_path);
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            // ignore rules: a file matches a `dir_only` rule when any parent dir matched;
            // parents were already pruned, so only non-dir rules apply here.
            if is_ignored(&self.ignore_rules, &rel_path, false) {
                self.skipped.push(SkippedFile {
                    path: rel_path,
                    reason: "gitignored".into(),
                    bytes: Some(size),
                });
                continue;
            }
            if lower.ends_with(".min.js") || lower.ends_with(".min.css") {
                self.skipped.push(SkippedFile {
                    path: rel_path,
                    reason: "minified".into(),
                    bytes: Some(size),
                });
                continue;
            }
            if lower.ends_with(".map") {
                self.skipped.push(SkippedFile {
                    path: rel_path,
                    reason: "source_map".into(),
                    bytes: Some(size),
                });
                continue;
            }
            if is_binary_extension(&lower) {
                self.skipped.push(SkippedFile {
                    path: rel_path,
                    reason: "binary".into(),
                    bytes: Some(size),
                });
                continue;
            }
            if size > MAX_CODE_FILE_BYTES {
                self.skipped.push(SkippedFile {
                    path: rel_path,
                    reason: "too_large".into(),
                    bytes: Some(size),
                });
                continue;
            }
            // Binary sniff: a NUL byte in the first 1024 bytes means binary.
            let mut probe = [0u8; 1024];
            let read = fs::File::open(&path)
                .and_then(|mut f| f.read(&mut probe))
                .unwrap_or(0);
            if probe[..read].contains(&0) {
                self.skipped.push(SkippedFile {
                    path: rel_path,
                    reason: "binary".into(),
                    bytes: Some(size),
                });
                continue;
            }
            let lang = classify(&rel_path);
            self.files.push(WalkedFile {
                rel_path,
                abs_path: path,
                size,
                lang,
            });
        }

        if let Some(before) = pushed_rules {
            self.ignore_rules.truncate(before);
        }
    }
}

/// Walks the workspace read-only and returns the classified file list plus the
/// skipped files. Fails only when the root itself cannot be read.
pub fn walk_workspace(root: &Path) -> Result<WalkOutput, ScanError> {
    let canonical = normalize_root(root)?;
    let mut walker = Walker {
        files: Vec::new(),
        skipped: Vec::new(),
        unreadable_dirs: Vec::new(),
        ignore_rules: Vec::new(),
    };
    walker.run_dir(&canonical, "");
    Ok(WalkOutput {
        root: canonical,
        files: walker.files,
        skipped: walker.skipped,
        unreadable_dirs: walker.unreadable_dirs,
    })
}

#[allow(dead_code)]
pub fn relative_display(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    unify_separators(rel)
}
