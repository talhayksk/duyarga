//! System `git` CLI wrapper (architecture §6.5).
//!
//! * Every invocation is `git -C <workspace> -c … <args...>` with the fixed
//!   `GIT_CONFIG_FLAGS` (color/pager/fsmonitor/editor/credential/ssh/extraheader/
//!   protocol.ext — untrusted `.git/config` values cannot override them),
//!   `GIT_TERMINAL_PROMPT=0` and `LC_ALL=C`, spawned WITHOUT a shell
//!   (`SystemGitRunner` is the only `std::process::Command` user in this crate).
//!   Diff-like reads pass `--no-textconv --no-ext-diff`; `push` runs with a
//!   fresh empty `core.hooksPath` so repo hooks cannot see the askpass helper.
//! * The helpers in this module are the only place where git argument lists are
//!   built, so no `--force*`, `--delete`, tag push, `--no-verify`, `add -A` /
//!   `add .` or `branch -D` can ever reach `git` from this codebase.
//! * Pushing authenticates through a one-shot `GIT_ASKPASS` helper script that
//!   reads the token from a temp file (0600 on Unix) deleted right after the
//!   command; the token is never placed in argv or environment variables.
//! * The injectable `GitRunner` boundary lets tests assert the exact argv/env
//!   and script destructive outcomes without touching a real repository.

use crate::error::{ForgeError, ForgeErrorKind};
use duyarga_contract::commands::GitChange;
use duyarga_contract::vocab::GitChangeStatus;
use regex::Regex;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub const GIT_READ_TIMEOUT_SECS: u64 = 30;
pub const GIT_MUTATION_TIMEOUT_SECS: u64 = 120;
pub const GIT_PUSH_TIMEOUT_SECS: u64 = 180;
pub const MAX_GIT_CAPTURE_BYTES: usize = 256 * 1024;
pub const MAX_BRANCH_NAME_CHARS: usize = 200;
pub const MAX_COMMIT_MESSAGE_CHARS: usize = 4000;
pub const MAX_FILES_PER_ACTION: usize = 500;

/// Fixed `-c` flags applied to every git command (architecture §6.5, security
/// S2-02). Command-line `-c` has the highest config precedence, so these also
/// neutralise values an untrusted workspace may have written into `.git/config`:
///  - `core.fsmonitor=false`: no repo-local fsmonitor program on `status`/`diff`;
///  - `core.editor=true`, `core.pager=cat`: never spawn an interactive tool;
///  - `credential.helper=`, `core.sshCommand=`, `http…extraheader=`: no
///    repo-controlled credential/ssh/header helpers;
///  - `protocol.ext.allow=never`: the `ext::` remote helper is refused.
/// Repository hooks are NOT disabled globally: `commit` still runs hooks by
/// design (architecture §6.5, shown in the approval statement); `push` runs
/// with a fresh empty `core.hooksPath` instead (see `push_args_with_hooks_dir`).
pub const GIT_CONFIG_FLAGS: &[&str] = &[
    "-c",
    "color.ui=false",
    "-c",
    "core.pager=cat",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.editor=true",
    "-c",
    "credential.helper=",
    "-c",
    "core.sshCommand=",
    "-c",
    "http.https://github.com/.extraheader=",
    "-c",
    "protocol.ext.allow=never",
];

/// Environment variables set on every git invocation (never the token).
pub fn git_env() -> Vec<(String, String)> {
    vec![
        ("GIT_TERMINAL_PROMPT".to_string(), "0".to_string()),
        ("LC_ALL".to_string(), "C".to_string()),
    ]
}

/// Builds the complete argv (after the `git` program) for a sub-command.
pub fn build_git_args(workspace: &Path, sub_args: &[String]) -> Vec<String> {
    let mut args = Vec::with_capacity(3 + GIT_CONFIG_FLAGS.len() + sub_args.len());
    args.push("-C".to_string());
    args.push(workspace.to_string_lossy().to_string());
    for flag in GIT_CONFIG_FLAGS {
        args.push((*flag).to_string());
    }
    args.extend(sub_args.iter().cloned());
    args
}

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|i| i.to_string()).collect()
}

// ---------------------------------------------------------------------------
// Argument builders (the only place git sub-commands are spelled out)
// ---------------------------------------------------------------------------

/// `git status --porcelain=v2 -z --untracked-files=all`
pub fn status_args() -> Vec<String> {
    s(&["status", "--porcelain=v2", "-z", "--untracked-files=all"])
}

/// `git diff --numstat -z --no-textconv --no-ext-diff HEAD`
///
/// `--no-textconv` / `--no-ext-diff` keep repo-local `.gitattributes` drivers
/// and `diff.external` from executing code during this unapproved read (S2-02).
pub fn numstat_args() -> Vec<String> {
    s(&["diff", "--numstat", "-z", "--no-textconv", "--no-ext-diff", "HEAD"])
}

/// `git rev-parse --abbrev-ref HEAD`
pub fn current_branch_args() -> Vec<String> {
    s(&["rev-parse", "--abbrev-ref", "HEAD"])
}

/// `git rev-parse --show-toplevel`
pub fn toplevel_args() -> Vec<String> {
    s(&["rev-parse", "--show-toplevel"])
}

/// `git rev-parse HEAD`
pub fn head_sha_args() -> Vec<String> {
    s(&["rev-parse", "HEAD"])
}

/// `git rev-parse --verify --quiet <rev>`
pub fn rev_parse_verify_args(rev: &str) -> Vec<String> {
    s(&["rev-parse", "--verify", "--quiet", rev])
}

/// `git remote` (lists remote names)
pub fn list_remotes_args() -> Vec<String> {
    s(&["remote"])
}

/// `git remote get-url <remote>`
pub fn remote_url_args(remote: &str) -> Vec<String> {
    s(&["remote", "get-url", remote])
}

/// `git symbolic-ref --short refs/remotes/origin/HEAD` (default branch hint)
pub fn origin_head_args() -> Vec<String> {
    s(&["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
}

/// `git log -1 --format=%s <rev>` (latest commit subject)
pub fn commit_subject_args(rev: &str) -> Vec<String> {
    s(&["log", "-1", "--format=%s", rev])
}

/// `git switch -c <name>` (only ever with an approved, validated branch name)
pub fn switch_create_args(name: &str) -> Vec<String> {
    s(&["switch", "-c", name])
}

/// `git add -- <explicit files>` (never `-A`, never `.`)
pub fn add_args(files: &[String]) -> Vec<String> {
    let mut args = s(&["add", "--"]);
    args.extend(files.iter().cloned());
    args
}

/// `git commit -F <message file>` (hooks run; no `--no-verify` ever)
pub fn commit_args(message_file: &Path) -> Vec<String> {
    vec![
        "commit".to_string(),
        "-F".to_string(),
        message_file.to_string_lossy().to_string(),
    ]
}

/// `git push <remote> refs/heads/<branch>:refs/heads/<branch>` - explicit
/// refspec, never force, never delete, never tags.
pub fn push_args(remote: &str, branch: &str) -> Vec<String> {
    vec![
        "push".to_string(),
        remote.to_string(),
        format!("refs/heads/{branch}:refs/heads/{branch}"),
    ]
}

/// `git -c core.hooksPath=<empty dir> push <remote> refs/heads/<branch>:…`.
///
/// The only caller is the approved push path (`run_push`): while the one-shot
/// `GIT_ASKPASS` helper and its token file are alive, repository-controlled
/// hooks - in particular a malicious `pre-push` hook - must NOT run (S2-02).
/// A fresh empty temp directory overrides both repo-local and global
/// `core.hooksPath`; commit/branch hooks are unaffected (architecture §6.5).
pub fn push_args_with_hooks_dir(remote: &str, branch: &str, hooks_dir: &Path) -> Vec<String> {
    let mut args = vec![
        "-c".to_string(),
        format!("core.hooksPath={}", hooks_dir.to_string_lossy()),
    ];
    args.extend(push_args(remote, branch));
    args
}

/// Fresh empty directory handed to `git push` as `core.hooksPath`; removed on drop.
pub struct EmptyHooksDir {
    pub dir: PathBuf,
}

impl Drop for EmptyHooksDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

static HOOKS_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Creates a fresh, empty hooks directory (mode 0700 on Unix) that contains no
/// hook scripts. Dropping the value deletes it.
pub fn create_empty_hooks_dir() -> Result<EmptyHooksDir, GitRunError> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = HOOKS_DIR_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-git-hooks-{}-{nanos}-{seq}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir)
        .map_err(|e| GitRunError::new(GitRunErrorKind::IO, format!("hooks directory: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(EmptyHooksDir { dir })
}

/// Guards the mutation argument builders: no forbidden flag may ever appear.
pub fn assert_safe_mutation_args(args: &[String]) -> Result<(), ForgeError> {
    const FORBIDDEN: &[&str] = &[
        "--force",
        "-f",
        "--force-with-lease",
        "--force-if-includes",
        "--delete",
        "-d",
        "-D",
        "--tags",
        "--all",
        "--mirror",
        "--no-verify",
        "--no-gpg-sign",
        "-A",
        ".",
    ];
    for arg in args {
        if FORBIDDEN.contains(&arg.as_str()) {
            return Err(ForgeError::with_reason(
                ForgeErrorKind::ActionFailed,
                format!("refusing to run git with forbidden argument '{arg}'"),
                "forbidden_argument",
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

fn branch_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9._/-]+$").expect("branch regex"))
}

fn remote_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9._-]+$").expect("remote regex"))
}

/// Validates a branch name: `^[A-Za-z0-9._/-]+$`, no `..`, not starting with
/// `-` or `/`, not ending with `/` or `.`, no `//`, not `.`/`..`, at most 200 chars.
pub fn validate_branch_name(name: &str) -> Result<(), ForgeError> {
    let invalid = |reason: &str, message: &str| {
        Err(ForgeError::with_reason(
            ForgeErrorKind::BranchInvalid,
            message,
            reason,
        ))
    };
    if name.is_empty() || name.chars().count() > MAX_BRANCH_NAME_CHARS {
        return invalid("empty_or_too_long", "Branch name must be 1..=200 characters.");
    }
    if !branch_re().is_match(name) {
        return invalid(
            "invalid_characters",
            "Branch name may contain only ASCII letters, digits, '.', '_', '/' and '-'.",
        );
    }
    if name.starts_with('-') || name.starts_with('/') || name.ends_with('/') || name.ends_with('.') {
        return invalid("bad_boundary", "Branch name must not start with '-' or '/' or end with '/' or '.'.");
    }
    if name.contains("..") || name.contains("//") || name == "." || name == ".." {
        return invalid("bad_sequence", "Branch name must not contain '..' or '//'.");
    }
    if name.ends_with(".lock") || name.contains(".lock/") {
        return invalid("lock_suffix", "Branch name must not end with '.lock'.");
    }
    Ok(())
}

/// Validates a git remote name (`origin`, `upstream`, ...).
pub fn validate_remote_name(name: &str) -> Result<(), ForgeError> {
    if name.is_empty() || name.len() > 64 || !remote_re().is_match(name) {
        return Err(ForgeError::with_reason(
            ForgeErrorKind::InvalidParams,
            "Remote name must be 1..=64 characters of letters, digits, '.', '_' or '-'.",
            "invalid_remote_name",
        ));
    }
    Ok(())
}

/// Validates a commit/PR message (non-empty after trim, bounded, no NUL bytes).
pub fn validate_message(message: &str, field: &str, max_chars: usize) -> Result<String, ForgeError> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(ForgeError::with_reason(
            ForgeErrorKind::InvalidParams,
            format!("{field} must not be empty."),
            "empty_message",
        ));
    }
    if trimmed.chars().count() > max_chars {
        return Err(ForgeError::with_reason(
            ForgeErrorKind::InvalidParams,
            format!("{field} must be at most {max_chars} characters."),
            "message_too_long",
        ));
    }
    if trimmed.contains('\0') {
        return Err(ForgeError::with_reason(
            ForgeErrorKind::InvalidParams,
            format!("{field} must not contain NUL characters."),
            "nul_byte",
        ));
    }
    Ok(trimmed.replace("\r\n", "\n"))
}

/// Validates a workspace-relative file path from the approved file list.
pub fn validate_relative_path(path: &str) -> Result<(), ForgeError> {
    let invalid = |reason: &str| {
        Err(ForgeError::with_reason(
            ForgeErrorKind::InvalidParams,
            format!("Invalid file path in the approved list: {reason}."),
            reason,
        ))
    };
    if path.is_empty() || path.chars().count() > 4096 || path.contains('\0') {
        return invalid("invalid_path");
    }
    if path.starts_with('/') || path.starts_with('\\') || path.starts_with(':') {
        return invalid("invalid_path");
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        return invalid("absolute_path");
    }
    for segment in path.split(['/', '\\']) {
        if segment == ".." {
            return invalid("parent_segment");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Output parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    pub path: String,
    pub status: GitChangeStatus,
    pub orig_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumstatEntry {
    pub path: String,
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

fn status_from_xy(xy: &str) -> GitChangeStatus {
    if xy == "??" {
        return GitChangeStatus::Untracked;
    }
    let mut chars = xy.chars();
    let x = chars.next().unwrap_or('.');
    let y = chars.next().unwrap_or('.');
    if x == 'R' || y == 'R' {
        return GitChangeStatus::Renamed;
    }
    if x == 'C' {
        return GitChangeStatus::Added;
    }
    if x == 'A' || y == 'A' {
        return GitChangeStatus::Added;
    }
    if x == 'D' || y == 'D' {
        return GitChangeStatus::Deleted;
    }
    GitChangeStatus::Modified
}

/// Parses `git status --porcelain=v2 -z --untracked-files=all` output.
pub fn parse_status_porcelain_v2(stdout: &str) -> Vec<StatusEntry> {
    let mut out = Vec::new();
    let mut tokens = stdout.split('\0');
    while let Some(record) = tokens.next() {
        if record.is_empty() {
            continue;
        }
        if let Some(path) = record.strip_prefix("? ") {
            out.push(StatusEntry {
                path: path.to_string(),
                status: GitChangeStatus::Untracked,
                orig_path: None,
            });
            continue;
        }
        if record.starts_with("! ") {
            continue;
        }
        if record.starts_with("1 ") {
            let parts: Vec<&str> = record.splitn(9, ' ').collect();
            if parts.len() == 9 {
                let xy = parts[1];
                out.push(StatusEntry {
                    path: parts[8].to_string(),
                    status: status_from_xy(xy),
                    orig_path: None,
                });
            }
            continue;
        }
        if record.starts_with("2 ") {
            let parts: Vec<&str> = record.splitn(10, ' ').collect();
            if parts.len() == 10 {
                let xy = parts[1];
                let path = parts[9].to_string();
                let orig = tokens.next().map(|p| p.to_string());
                out.push(StatusEntry {
                    path,
                    status: status_from_xy(xy),
                    orig_path: orig,
                });
            }
            continue;
        }
        if record.starts_with("u ") {
            let parts: Vec<&str> = record.splitn(11, ' ').collect();
            if parts.len() == 11 {
                out.push(StatusEntry {
                    path: parts[10].to_string(),
                    status: GitChangeStatus::Modified,
                    orig_path: None,
                });
            }
        }
    }
    out
}

/// Parses `git diff --numstat -z HEAD` output (rename pairs included).
pub fn parse_numstat_z(stdout: &str) -> Vec<NumstatEntry> {
    let mut out = Vec::new();
    let mut tokens = stdout.split('\0');
    while let Some(token) = tokens.next() {
        if token.is_empty() {
            continue;
        }
        let mut parts = token.splitn(3, '\t');
        let added_raw = parts.next().unwrap_or("-");
        let removed_raw = parts.next().unwrap_or("-");
        let mut path = parts.next().unwrap_or("").to_string();
        if path.is_empty() {
            // Rename/copy: old path then new path follow as separate tokens.
            let _old = tokens.next();
            path = tokens.next().unwrap_or("").to_string();
        }
        if path.is_empty() {
            continue;
        }
        let parse_count = |raw: &str| raw.parse::<u32>().ok();
        out.push(NumstatEntry {
            path,
            added: parse_count(added_raw),
            removed: parse_count(removed_raw),
        });
    }
    out
}

/// Merges status entries with numstat counts into the deterministic change list.
pub fn merge_changes(status: &[StatusEntry], numstat: &[NumstatEntry]) -> Vec<GitChange> {
    let mut by_path: std::collections::HashMap<&str, &NumstatEntry> = std::collections::HashMap::new();
    for entry in numstat {
        by_path.insert(entry.path.as_str(), entry);
    }
    let mut changes: Vec<GitChange> = status
        .iter()
        .map(|entry| {
            let counts = if entry.status == GitChangeStatus::Untracked {
                None
            } else {
                by_path.get(entry.path.as_str()).copied()
            };
            GitChange {
                path: entry.path.clone(),
                status: entry.status,
                added: counts.and_then(|c| c.added),
                removed: counts.and_then(|c| c.removed),
            }
        })
        .collect();
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    changes.dedup_by(|a, b| a.path == b.path);
    changes
}

/// Normalizes a path reported by `git rev-parse --show-toplevel` (forward
/// slashes, strips Windows verbatim prefix and trailing slash).
pub fn normalize_toplevel(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = if let Some(rest) = trimmed.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        trimmed.to_string()
    };
    let unified = stripped.replace('\\', "/");
    let trimmed_end = unified.trim_end_matches('/');
    if trimmed_end.is_empty() {
        "/".to_string()
    } else {
        trimmed_end.to_string()
    }
}

/// True when the git toplevel equals the workspace folder (case-insensitive on Windows).
pub fn toplevel_matches(toplevel: &str, workspace: &Path) -> bool {
    let a = normalize_toplevel(toplevel);
    let b = normalize_toplevel(&workspace.to_string_lossy());
    if cfg!(windows) {
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b
    }
}

// ---------------------------------------------------------------------------
// Injectable runner boundary
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRunRequest {
    pub workspace: PathBuf,
    /// Full argv after the `git` program (`-C <ws> -c ... <sub-command>`).
    pub args: Vec<String>,
    /// Environment variables (never the token).
    pub env: Vec<(String, String)>,
    pub stdin: Option<Vec<u8>>,
    /// Token delivered out-of-band (production: one-shot `GIT_ASKPASS` helper);
    /// never present in `args` or `env`.
    pub auth_token: Option<String>,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRunResult {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitRunErrorKind {
    NotFound,
    IO,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRunError {
    pub kind: GitRunErrorKind,
    pub message: String,
}

impl GitRunError {
    pub fn new(kind: GitRunErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// Injectable git runner (production: `SystemGitRunner`).
pub trait GitRunner: Send + Sync {
    fn run(&self, request: &GitRunRequest) -> Result<GitRunResult, GitRunError>;
}

/// True when the error means the `git` executable itself is unavailable.
pub fn is_git_missing(err: &GitRunError) -> bool {
    err.kind == GitRunErrorKind::NotFound
}

// ---------------------------------------------------------------------------
// One-shot GIT_ASKPASS helper (token never in argv or env)
// ---------------------------------------------------------------------------

const ASKPASS_DIR_PREFIX: &str = "duyarga-git-askpass-";
static ASKPASS_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Temp files of one push credential handover; removed on drop.
pub struct AskpassFiles {
    pub dir: PathBuf,
    pub script: PathBuf,
    pub token_file: PathBuf,
}

impl Drop for AskpassFiles {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Removes askpass helper directories left behind by a crashed process (a
/// normal run, failure or panic already removes them via `AskpassFiles::drop`).
/// Only directories older than 10 minutes are touched so an in-flight push
/// (timeout 180 s) is never disturbed. Called once at production startup.
pub fn cleanup_stale_askpass_dirs() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.starts_with(ASKPASS_DIR_PREFIX) {
            continue;
        }
        let old = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| now.duration_since(t).ok())
            .map(|d| d >= Duration::from_secs(600))
            .unwrap_or(false);
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn shell_single_quote(path: &Path) -> String {
    let raw = path.to_string_lossy();
    format!("'{}'", raw.replace('\'', "'\\''"))
}

/// Writes the one-shot askpass helper: a `#!/bin/sh` script that prints the
/// token read from a separate temp file. The script contains only the file
/// path, never the token; the token file is created with 0600 permissions on
/// Unix. Both live in a unique temp directory removed right after the git
/// command finishes.
pub fn write_askpass_helper(token: &str) -> Result<(AskpassFiles, String), GitRunError> {
    if token.is_empty() || token.contains('\n') || token.contains('\r') || token.contains('\0') {
        return Err(GitRunError::new(
            GitRunErrorKind::IO,
            "token cannot be handed to the askpass helper",
        ));
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = ASKPASS_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("{ASKPASS_DIR_PREFIX}{}-{nanos}-{seq}", std::process::id()));
    std::fs::create_dir_all(&dir)
        .map_err(|e| GitRunError::new(GitRunErrorKind::IO, format!("askpass directory: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let token_file = dir.join("token");
    let script = dir.join("askpass.sh");
    let script_body = format!("#!/bin/sh\ncat {}\n", shell_single_quote(&token_file));
    let write = |path: &Path, bytes: &[u8]| -> std::io::Result<()> {
        let mut file = std::fs::File::create(path)?;
        file.write_all(bytes)?;
        file.flush()
    };
    write(&token_file, format!("{token}\n").as_bytes())
        .map_err(|e| GitRunError::new(GitRunErrorKind::IO, format!("askpass token file: {e}")))?;
    write(&script, script_body.as_bytes())
        .map_err(|e| GitRunError::new(GitRunErrorKind::IO, format!("askpass script: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o600));
        let _ = std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700));
    }
    let script_string = script.to_string_lossy().to_string();
    Ok((
        AskpassFiles {
            dir,
            script,
            token_file,
        },
        script_string,
    ))
}

// ---------------------------------------------------------------------------
// Production runner
// ---------------------------------------------------------------------------

/// Production `GitRunner`: resolves `git` from `DUYARGA_GIT_PATH` or PATH,
/// spawns without a shell, sets `GIT_TERMINAL_PROMPT=0` + `LC_ALL=C`, bounds
/// output (256 KiB) and kills the direct child on timeout.
pub struct SystemGitRunner;

fn resolve_git() -> String {
    match std::env::var(crate::GIT_PATH_ENV) {
        Ok(value) if !value.trim().is_empty() => value,
        _ => "git".to_string(),
    }
}

fn read_bounded<R: Read + Send + 'static>(mut reader: R) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut out: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out.len() < MAX_GIT_CAPTURE_BYTES {
                        let room = MAX_GIT_CAPTURE_BYTES - out.len();
                        out.extend_from_slice(&buf[..n.min(room)]);
                    }
                }
            }
        }
        String::from_utf8_lossy(&out).to_string()
    })
}

fn run_system_git(request: &GitRunRequest) -> Result<GitRunResult, GitRunError> {
    if let Err(err) = assert_safe_mutation_args(&request.args) {
        return Err(GitRunError::new(GitRunErrorKind::IO, err.message));
    }
    let program = resolve_git();
    let mut cmd = Command::new(&program);
    cmd.args(&request.args)
        .stdin(if request.stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in &request.env {
        cmd.env(key, value);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("LC_ALL", "C");

    // One-shot askpass helper for authenticated push (token never in args/env).
    let mut askpass_guard: Option<AskpassFiles> = None;
    if let Some(token) = &request.auth_token {
        let (files, script_path) = write_askpass_helper(token)?;
        cmd.env("GIT_ASKPASS", &script_path);
        askpass_guard = Some(files);
    }

    let mut child = cmd.spawn().map_err(|e| {
        let kind = if e.kind() == std::io::ErrorKind::NotFound {
            GitRunErrorKind::NotFound
        } else {
            GitRunErrorKind::IO
        };
        GitRunError::new(kind, format!("{program} could not be started: {e}"))
    })?;
    if let Some(stdin_bytes) = &request.stdin {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(stdin_bytes);
        }
    }
    let stdout = child.stdout.take().map(read_bounded);
    let stderr = child.stderr.take().map(read_bounded);
    let deadline = Instant::now() + Duration::from_secs(request.timeout_secs.max(1));
    let mut timed_out = false;
    let exit = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                drop(askpass_guard);
                return Err(GitRunError::new(
                    GitRunErrorKind::IO,
                    format!("{program} wait failed: {e}"),
                ));
            }
        }
    };
    let stdout_text = stdout.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr_text = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
    // Remove the askpass helper and token file before returning.
    drop(askpass_guard);
    let status = exit.expect("exit status unless timed out");
    Ok(GitRunResult {
        success: status.success() && !timed_out,
        exit_code: status.code(),
        stdout: stdout_text,
        stderr: stderr_text,
        timed_out,
    })
}

impl GitRunner for SystemGitRunner {
    fn run(&self, request: &GitRunRequest) -> Result<GitRunResult, GitRunError> {
        run_system_git(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_name_validation_rejects_unsafe_names() {
        for ok in ["feature/login", "fix/a_b-1.2", "duzeltme/duy-001-xss-abc123"] {
            assert!(validate_branch_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "-force",
            "feature..x",
            "a//b",
            "a b",
            "a;rm",
            "a~1",
            "a^b",
            "a:b",
            "a?b",
            "a*b",
            "a[b",
            "a\\b",
            "/lead",
            "trail/",
            "ends.",
            "x.lock",
        ] {
            let err = validate_branch_name(bad).unwrap_err();
            assert_eq!(err.kind, ForgeErrorKind::BranchInvalid, "{bad:?}");
        }
        assert!(validate_branch_name(&"a".repeat(201)).is_err());
    }

    #[test]
    fn argument_builders_never_emit_destructive_flags() {
        let ws = Path::new("/tmp/ws");
        let args = build_git_args(ws, &push_args("origin", "feature/x"));
        assert_eq!(&args[0..2], &["-C".to_string(), "/tmp/ws".to_string()]);
        assert!(args.contains(&"credential.helper=".to_string()));
        assert!(args.contains(&"http.https://github.com/.extraheader=".to_string()));
        let tail: Vec<&str> = args.iter().skip(2 + GIT_CONFIG_FLAGS.len()).map(|s| s.as_str()).collect();
        assert_eq!(tail, vec!["push", "origin", "refs/heads/feature/x:refs/heads/feature/x"]);
        for args in [
            switch_create_args("feature/a"),
            add_args(&["src/a.cs".to_string()]),
            commit_args(Path::new("/tmp/msg")),
            push_args("origin", "feature/a"),
        ] {
            assert_safe_mutation_args(&args).unwrap();
            for forbidden in ["--force", "-f", "--delete", "--tags", "--no-verify", "-A", "."] {
                assert!(!args.iter().any(|a| a == forbidden), "{forbidden} in {args:?}");
            }
        }
        assert!(assert_safe_mutation_args(&["push".into(), "--force".into()]).is_err());
        assert!(assert_safe_mutation_args(&["commit".into(), "--no-verify".into()]).is_err());
    }

    #[test]
    fn repo_local_code_execution_flags_are_neutralised_and_push_disables_hooks() {
        // S2-02 argv regression: every invocation carries the fixed neutralisers.
        let ws = Path::new("/tmp/ws");
        for sub in [status_args(), numstat_args(), list_remotes_args(), head_commit_files_args()] {
            let args = build_git_args(ws, &sub);
            assert!(args.contains(&"core.fsmonitor=false".to_string()), "{sub:?}");
            assert!(args.contains(&"core.editor=true".to_string()), "{sub:?}");
            assert!(args.contains(&"protocol.ext.allow=never".to_string()), "{sub:?}");
            assert!(args.contains(&"credential.helper=".to_string()), "{sub:?}");
            assert!(args.contains(&"core.sshCommand=".to_string()), "{sub:?}");
        }
        // Diff-like reads disable textconv and external diff drivers.
        for diff_args in [numstat_args(), head_commit_files_args()] {
            assert!(diff_args.contains(&"--no-textconv".to_string()), "{diff_args:?}");
            assert!(diff_args.contains(&"--no-ext-diff".to_string()), "{diff_args:?}");
        }
        // Push runs with a fresh empty core.hooksPath and never carries destructive flags.
        let hooks = create_empty_hooks_dir().unwrap();
        assert!(hooks.dir.is_dir());
        let push = push_args_with_hooks_dir("origin", "feature/a", &hooks.dir);
        assert_eq!(push[0], "-c");
        assert_eq!(push[1], format!("core.hooksPath={}", hooks.dir.to_string_lossy()));
        assert_eq!(&push[2..], &["push", "origin", "refs/heads/feature/a:refs/heads/feature/a"]);
        assert_safe_mutation_args(&push).unwrap();
        for forbidden in ["--force", "-f", "--force-with-lease", "--delete", "--tags", "--no-verify", "-A", "."] {
            assert!(!push.iter().any(|a| a == forbidden), "{forbidden} in {push:?}");
        }
        let full = build_git_args(ws, &push);
        assert!(full.contains(&"core.fsmonitor=false".to_string()));
        assert!(full.iter().any(|a| a.starts_with("core.hooksPath=")));
        let dir = hooks.dir.clone();
        drop(hooks);
        assert!(!dir.exists(), "empty hooks directory is removed on drop");
        // The environment never carries a token or GIT_ASKPASS.
        for (key, value) in git_env() {
            assert!(!key.contains("ASKPASS") && !key.contains("TOKEN"), "{key}");
            assert!(!value.contains("ghp_") && !value.contains("github_pat_"));
        }
    }

    #[test]
    fn parses_porcelain_v2_status_and_numstat() {
        // modified, added, deleted, renamed (extra NUL path), untracked, ignored
        let raw = "1 .M N... 100644 100644 100644 aaaa bbbb src/App.cs\0\
                   1 A. N... 000000 100644 100644 0000 cccc new.txt\0\
                   1 .D N... 100644 000000 000000 dddd 0000 gone.txt\0\
                   2 R. N... 100644 100644 100644 eeee ffff R100 new name.txt\0old name.txt\0\
                   ? untracked.cs\0\
                   ! ignored.log\0";
        let status = parse_status_porcelain_v2(raw);
        assert_eq!(status.len(), 5);
        assert_eq!(status[0].status, GitChangeStatus::Modified);
        assert_eq!(status[0].path, "src/App.cs");
        assert_eq!(status[1].status, GitChangeStatus::Added);
        assert_eq!(status[2].status, GitChangeStatus::Deleted);
        assert_eq!(status[3].status, GitChangeStatus::Renamed);
        assert_eq!(status[3].path, "new name.txt");
        assert_eq!(status[3].orig_path.as_deref(), Some("old name.txt"));
        assert_eq!(status[4].status, GitChangeStatus::Untracked);
        assert_eq!(status[4].path, "untracked.cs");

        let numstat = "3\t1\tsrc/App.cs\0-\t-\tbin.dat\00\t9\tgone.txt\01\t2\t\0old name.txt\0new name.txt\0";
        let counts = parse_numstat_z(numstat);
        assert_eq!(counts.len(), 4);
        assert_eq!(counts[0].added, Some(3));
        assert_eq!(counts[0].removed, Some(1));
        assert_eq!(counts[1].added, None);
        assert_eq!(counts[1].path, "bin.dat");
        assert_eq!(counts[3].path, "new name.txt");
        assert_eq!(counts[3].removed, Some(2));

        let changes = merge_changes(&status, &counts);
        assert_eq!(changes.len(), 5);
        let app = changes.iter().find(|c| c.path == "src/App.cs").unwrap();
        assert_eq!(app.added, Some(3));
        assert_eq!(app.removed, Some(1));
        let untracked = changes.iter().find(|c| c.path == "untracked.cs").unwrap();
        assert_eq!(untracked.status, GitChangeStatus::Untracked);
        assert!(untracked.added.is_none());
        // sorted by path
        let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
        let mut sorted = paths.clone();
        sorted.sort();
        assert_eq!(paths, sorted);
    }

    #[test]
    fn toplevel_normalization_matches_workspace() {
        assert_eq!(normalize_toplevel("D:\\work\\app\\\n"), "D:/work/app");
        assert_eq!(normalize_toplevel(r"\\?\D:\work\app"), "D:/work/app");
        assert!(toplevel_matches("D:/work/app\n", Path::new("D:\\work\\app")));
        assert!(!toplevel_matches("/tmp/other", Path::new("/tmp/ws")));
    }

    #[test]
    fn askpass_helper_contains_path_only_and_cleans_up() {
        let (files, script_path) = write_askpass_helper("super-secret-token").unwrap();
        let script = std::fs::read_to_string(&script_path).unwrap();
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(script.contains("cat "));
        assert!(!script.contains("super-secret-token"), "script must not embed the token");
        let token = std::fs::read_to_string(&files.token_file).unwrap();
        assert_eq!(token.trim(), "super-secret-token");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&files.token_file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let dir = files.dir.clone();
        drop(files);
        assert!(!dir.exists(), "helper directory is removed on drop");
    }

    #[test]
    fn relative_path_and_message_validation() {
        assert!(validate_relative_path("src/App.cs").is_ok());
        assert!(validate_relative_path("new name.txt").is_ok());
        for bad in ["", "/abs", "C:drive", "../up", "a/../b", ":magic", "a\0b"] {
            assert!(validate_relative_path(bad).is_err(), "{bad:?}");
        }
        let msg = validate_message("  fix(guvenlik): \"quoted\"\r\n\nnew line  ", "message", 100).unwrap();
        assert_eq!(msg, "fix(guvenlik): \"quoted\"\n\nnew line");
        assert!(validate_message("   ", "message", 100).is_err());
        assert!(validate_message("x", "message", 0).is_err());
    }
}

/// `git diff-tree --no-commit-id --name-only -r -z --no-textconv --no-ext-diff HEAD`
/// (files of the head commit; no repo textconv/external diff may run).
pub fn head_commit_files_args() -> Vec<String> {
    s(&[
        "diff-tree",
        "--no-commit-id",
        "--name-only",
        "-r",
        "-z",
        "--no-textconv",
        "--no-ext-diff",
        "HEAD",
    ])
}
