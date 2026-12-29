//! `git.*` commands (#21/#22): GitHub connection (device flow + PAT), the
//! workspace changes view, approved branch / commit / push and approved pull
//! request creation with CI watching.
//!
//! * Every HTTP call goes through the injected `duyarga_forge` transport; every
//!   git command goes through the injected `GitRunner`. This module (and
//!   `auto_plan_cmd.rs`) keeps the offline guarantee: no direct HTTP client,
//!   no keychain crate use - tokens live in the injected OS secret store under
//!   `duyarga.github.token` / `duyarga.github.refresh` and never appear in
//!   responses, SQLite, events, output summaries or errors.
//! * Every mutating git/PR action is prepared as a pending approval row
//!   (`git_branch_create`, `git_commit`, `git_push`, `git_pr_create`) with a
//!   hashed payload holding everything the approval screen shows. The action
//!   runs only in `approvals.decide approve` after the workspace state is
//!   re-verified (`APPROVAL_CONTEXT_CHANGED` otherwise) and is recorded as a
//!   `git_actions` row; results are also stored as the approval's `result`.
//! * Pushes are blocked for the default / protected branch
//!   (`GITHUB_PROTECTED_BRANCH`), never force, never delete, never push tags,
//!   and hand the token to git through a one-shot `GIT_ASKPASS` helper.

use crate::auto_plan_cmd;
use crate::engine::{
    new_id, normalize_client_request_id, now_utc, parse_params, session_not_found, to_value, Engine,
    LOCAL_USER,
};
use crate::mapping::{map_store_error, map_write_error};
use duyarga_ai::secret::KeyringSecretStore;
use duyarga_ai::SecretStore;
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{CiUpdatedEvent, Event, GitUpdatedEvent};
use duyarga_contract::vocab::{
    CiStatus, DeviceFlowState as DeviceFlowPollState, GitActionKind, GitActionStatus, GitAuthMethod,
    GitRemoteKind, SessionStatus,
};
use duyarga_forge::ci::{evaluate_checks, RawCheck};
use duyarga_forge::error::{ForgeError, ForgeErrorKind};
use duyarga_forge::github::{
    CreatePrRequest, DeviceTokenPoll, ForgeClock, GitHubClient, GitHubTransport, ProtectionStatus,
    ReqwestGitHubTransport, SystemClock, UnavailableGitHubTransport,
};
use duyarga_forge::gitcli::{
    self, build_git_args, commit_args, commit_subject_args, current_branch_args, git_env,
    is_git_missing, parse_numstat_z, parse_status_porcelain_v2, remote_url_args,
    rev_parse_verify_args, switch_create_args, toplevel_args, toplevel_matches, validate_branch_name,
    validate_message, validate_relative_path, validate_remote_name, GitRunner, GitRunRequest,
    GitRunResult, GIT_MUTATION_TIMEOUT_SECS, GIT_PUSH_TIMEOUT_SECS, GIT_READ_TIMEOUT_SECS,
    MAX_FILES_PER_ACTION,
};
use duyarga_forge::redact::{bound_text, summarize_output};
use duyarga_forge::remote::{parse_remote_url, ParsedRemote};
use duyarga_forge::{GITHUB_CLIENT_ID_ENV, GITHUB_REFRESH_ACCOUNT, GITHUB_TOKEN_ACCOUNT};
use duyarga_report::redact;
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{
    approvals, reports as reports_repo, sessions, settings as settings_repo, workspaces,
};
use duyarga_store::rows::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Settings key holding the GitHub auth metadata (`method`, `login`); never a token.
pub(crate) const GITHUB_AUTH_META_KEY: &str = "internal.github_auth";
pub(crate) const GIT_SESSION_PREFIX: &str = "Git oturumu";
pub(crate) const DEFAULT_COMMIT_MESSAGE: &str = "chore: Duyarga değişiklikleri";
const MAX_OUTPUT_SUMMARY_CHARS: usize = 2000;
const MAX_PR_TITLE_CHARS: usize = 256;
const MAX_PR_BODY_CHARS: usize = 60_000;
const MAX_EVIDENCE_CHARS: usize = 50_000;
const CI_POLLS_KEEP: u32 = 100;
const EVIDENCE_HEADING: &str = "## Kanıt Raporu (Markdown)";

// ---------------------------------------------------------------------------
// Injectable forge runtime
// ---------------------------------------------------------------------------

/// Injectable dependencies of module C (#21/#22/#23): GitHub transport, git
/// runner, OS secret store, GitHub App client id and millisecond clock.
/// Production uses the allowlisted HTTP transport, the system `git` runner,
/// the OS secret store, `DUYARGA_GITHUB_CLIENT_ID` and the wall clock.
pub struct ForgeRuntime {
    pub transport: Arc<dyn GitHubTransport>,
    pub git: Arc<dyn GitRunner>,
    pub secrets: Arc<dyn SecretStore>,
    pub client_id: Option<String>,
    pub clock: Arc<dyn ForgeClock>,
}

impl ForgeRuntime {
    pub fn production() -> Self {
        let transport: Arc<dyn GitHubTransport> = match ReqwestGitHubTransport::new() {
            Ok(t) => Arc::new(t),
            Err(_) => Arc::new(UnavailableGitHubTransport),
        };
        let client_id = duyarga_forge::github_client_id_from_env();
        gitcli::cleanup_stale_askpass_dirs();
        Self {
            transport,
            git: Arc::new(gitcli::SystemGitRunner),
            secrets: Arc::new(KeyringSecretStore::new()),
            client_id,
            clock: Arc::new(SystemClock),
        }
    }
}

impl Default for ForgeRuntime {
    fn default() -> Self {
        Self::production()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct DeviceFlowSession {
    pub device_code: String,
    pub interval_secs: u64,
    pub expires_at_ms: u64,
    pub next_poll_at_ms: u64,
}

// ---------------------------------------------------------------------------
// Error mapping
// ---------------------------------------------------------------------------

pub(crate) fn map_forge_error(err: ForgeError) -> ApiError {
    let code = match err.kind {
        ForgeErrorKind::NotConnected => ErrorCode::GithubNotConnected,
        ForgeErrorKind::AuthFailed => ErrorCode::GithubAuthFailed,
        ForgeErrorKind::AppNotConfigured => ErrorCode::GithubAppNotConfigured,
        ForgeErrorKind::ApiError => ErrorCode::GithubApiError,
        ForgeErrorKind::ProtectedBranch => ErrorCode::GithubProtectedBranch,
        ForgeErrorKind::PrExists => ErrorCode::GithubPrExists,
        ForgeErrorKind::NotAGitRepo => ErrorCode::NotAGitRepo,
        ForgeErrorKind::BranchInvalid => ErrorCode::GitBranchInvalid,
        ForgeErrorKind::CommitFailed => ErrorCode::GitCommitFailed,
        ForgeErrorKind::PushFailed => ErrorCode::GitPushFailed,
        ForgeErrorKind::NothingToCommit => ErrorCode::GitNothingToCommit,
        ForgeErrorKind::ActionFailed => ErrorCode::GitActionFailed,
        ForgeErrorKind::InvalidParams => ErrorCode::InvalidParams,
    };
    let mut details = Map::new();
    if let Some(status) = err.status {
        details.insert("status".into(), json!(status));
    }
    if let Some(reason) = &err.reason {
        details.insert("reason".into(), json!(reason));
    }
    details.insert("retryable".into(), json!(err.retryable));
    ApiError::with_details(code, err.message, Value::Object(details))
}

pub(crate) fn map_validation(err: ForgeError, field: &str) -> ApiError {
    let kind = err.kind;
    let mut api = map_forge_error(err);
    if kind == ForgeErrorKind::InvalidParams || kind == ForgeErrorKind::BranchInvalid {
        if let Some(details) = api.details.as_mut() {
            if let Some(obj) = details.as_object_mut() {
                obj.insert("field".into(), json!(field));
            }
        }
    }
    api
}

fn not_a_git_repo(workspace: &WorkspaceRow) -> ApiError {
    ApiError::with_details(
        ErrorCode::NotAGitRepo,
        "The workspace is not the root of a git repository (git rev-parse --show-toplevel does not match).",
        json!({ "workspace_id": workspace.id, "retryable": false }),
    )
}

fn context_changed_reason(reason: &str, message: &str) -> ForgeError {
    ForgeError::with_reason(ForgeErrorKind::ActionFailed, message, reason)
}

// ---------------------------------------------------------------------------
// Auth / token helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct GitHubAuthMeta {
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    login: Option<String>,
}

fn secret_store_error(message: impl Into<String>) -> ApiError {
    ApiError::with_details(
        ErrorCode::GitActionFailed,
        message,
        json!({ "reason": "secret_store_failed", "retryable": false }),
    )
}

pub(crate) fn stored_github_token(engine: &Engine) -> Result<Option<String>, ApiError> {
    engine
        .forge_runtime
        .secrets
        .get(GITHUB_TOKEN_ACCOUNT)
        .map_err(|e| secret_store_error(format!("GitHub token could not be read from the OS secret store: {}", e.message)))
        .map(|token| token.filter(|t| !t.trim().is_empty()))
}

pub(crate) fn require_github_token(engine: &Engine) -> Result<String, ApiError> {
    stored_github_token(engine)?.ok_or_else(|| {
        ApiError::with_details(
            ErrorCode::GithubNotConnected,
            "GitHub is not connected. Connect through the GitHub App device flow or set a fine-grained PAT (git.auth.setPat).",
            json!({ "reason": "not_connected", "retryable": false }),
        )
    })
}

pub(crate) fn github_connected(engine: &Engine) -> Result<bool, ApiError> {
    Ok(stored_github_token(engine)?.is_some())
}

fn read_auth_meta(engine: &Engine) -> Result<GitHubAuthMeta, ApiError> {
    let conn = engine.db.conn();
    match settings_repo::get(&conn, GITHUB_AUTH_META_KEY).map_err(map_store_error)? {
        Some(v) => Ok(serde_json::from_value::<GitHubAuthMeta>(v).unwrap_or_default()),
        None => Ok(GitHubAuthMeta::default()),
    }
}

fn write_auth_meta(engine: &Engine, meta: &GitHubAuthMeta, now: &str) -> Result<(), ApiError> {
    let value = serde_json::to_value(meta).map_err(|e| ApiError::internal(e.to_string()))?;
    let conn = engine.db.conn();
    settings_repo::set(&conn, GITHUB_AUTH_META_KEY, &value, now).map_err(map_write_error)
}

fn store_github_token(
    engine: &Engine,
    token: &str,
    refresh: Option<&str>,
    method: GitAuthMethod,
    login: Option<&str>,
    now: &str,
) -> Result<(), ApiError> {
    let secrets = &engine.forge_runtime.secrets;
    secrets
        .set(GITHUB_TOKEN_ACCOUNT, token)
        .map_err(|e| secret_store_error(format!("GitHub token could not be stored in the OS secret store: {}", e.message)))?;
    match refresh {
        Some(r) if !r.is_empty() => secrets
            .set(GITHUB_REFRESH_ACCOUNT, r)
            .map_err(|e| secret_store_error(format!("GitHub refresh token could not be stored: {}", e.message)))?,
        _ => {
            let _ = secrets.delete(GITHUB_REFRESH_ACCOUNT);
        }
    }
    let meta = GitHubAuthMeta {
        method: Some(method.as_str().to_string()),
        login: login.map(|l| l.to_string()),
    };
    write_auth_meta(engine, &meta, now)
}

fn clear_github_auth(engine: &Engine, now: &str) -> Result<(), ApiError> {
    let secrets = &engine.forge_runtime.secrets;
    secrets
        .delete(GITHUB_TOKEN_ACCOUNT)
        .map_err(|e| secret_store_error(format!("GitHub token could not be removed from the OS secret store: {}", e.message)))?;
    let _ = secrets.delete(GITHUB_REFRESH_ACCOUNT);
    write_auth_meta(engine, &GitHubAuthMeta::default(), now)
}

pub(crate) fn github_auth_status(engine: &Engine) -> Result<GitAuthStatus, ApiError> {
    let connected = github_connected(engine)?;
    let meta = read_auth_meta(engine)?;
    let method = if connected {
        meta.method.as_deref().and_then(|m| m.parse::<GitAuthMethod>().ok())
    } else {
        None
    };
    Ok(GitAuthStatus {
        connected,
        method,
        login: if connected { meta.login.clone() } else { None },
        app_configured: engine.forge_runtime.client_id.is_some(),
    })
}

pub(crate) fn client(engine: &Engine) -> GitHubClient<'_> {
    GitHubClient::new(engine.forge_runtime.transport.as_ref())
}

// ---------------------------------------------------------------------------
// Workspace / session / snapshot helpers
// ---------------------------------------------------------------------------

pub(crate) fn resolve_workspace(engine: &Engine, workspace_id: Option<&str>) -> Result<WorkspaceRow, ApiError> {
    match workspace_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => {
            let conn = engine.db.conn();
            workspaces::get(&conn, id).map_err(map_store_error)?.ok_or_else(|| {
                ApiError::with_details(
                    ErrorCode::WorkspaceNotFound,
                    format!("No workspace with id {id}"),
                    json!({ "workspace_id": id }),
                )
            })
        }
        None => engine.active_workspace_row()?.ok_or_else(|| {
            ApiError::with_details(
                ErrorCode::NoActiveWorkspace,
                "No active workspace is selected.",
                json!({ "reason": "no_active_workspace" }),
            )
        }),
    }
}

pub(crate) fn resolve_git_session(
    engine: &Engine,
    workspace: &WorkspaceRow,
    session_id: Option<&str>,
    now: &str,
) -> Result<String, ApiError> {
    if let Some(id) = session_id.map(str::trim).filter(|s| !s.is_empty()) {
        let conn = engine.db.conn();
        let session = sessions::get(&conn, id).map_err(map_store_error)?.ok_or_else(|| session_not_found(id))?;
        if session.workspace_id != workspace.id {
            return Err(ApiError::param(
                "session_id",
                "session_id belongs to a different workspace than the git operation",
            ));
        }
        return Ok(session.id);
    }
    ensure_git_session(engine, &workspace.id, now)
}

fn ensure_git_session(engine: &Engine, workspace_id: &str, now: &str) -> Result<String, ApiError> {
    let conn = engine.db.conn();
    match sessions::find_latest_active(&conn, workspace_id).map_err(map_store_error)? {
        Some(session) if session.status == SessionStatus::Active => Ok(session.id),
        _ => {
            let sid = new_id();
            let date = &now[..10.min(now.len())];
            let title = format!("{GIT_SESSION_PREFIX} - {date}");
            let kb = engine.kb_snapshot();
            let rule_pack_versions: std::collections::BTreeMap<String, String> = engine
                .rules_snapshot()
                .packs
                .iter()
                .map(|(pack_id, version, _)| (pack_id.clone(), version.clone()))
                .collect();
            let rule_pack_versions_json =
                serde_json::to_string(&rule_pack_versions).unwrap_or_else(|_| "{}".to_string());
            sessions::insert(
                &conn,
                &sessions::NewSession {
                    id: &sid,
                    workspace_id,
                    title: &title,
                    started_at: now,
                    app_version: &engine.app_version,
                    kb_snapshot_version: Some(kb.version()),
                    rule_pack_versions_json: Some(&rule_pack_versions_json),
                },
            )
            .map_err(map_write_error)?;
            Ok(sid)
        }
    }
}

pub(crate) fn run_git(
    engine: &Engine,
    workspace_root: &Path,
    sub_args: Vec<String>,
    timeout_secs: u64,
    auth_token: Option<String>,
) -> Result<GitRunResult, ApiError> {
    let request = GitRunRequest {
        workspace: workspace_root.to_path_buf(),
        args: build_git_args(workspace_root, &sub_args),
        env: git_env(),
        stdin: None,
        auth_token,
        timeout_secs,
    };
    engine.forge_runtime.git.run(&request).map_err(|e| {
        let reason = if is_git_missing(&e) { "git_not_found" } else { "git_io" };
        ApiError::with_details(
            ErrorCode::GitActionFailed,
            e.message,
            json!({ "reason": reason, "retryable": false }),
        )
    })
}

fn stdout_trim(result: &GitRunResult) -> String {
    result.stdout.trim().trim_end_matches(['\r', '\n']).to_string()
}

fn empty_remote() -> GitRemote {
    GitRemote {
        name: None,
        url_sanitized: None,
        kind: GitRemoteKind::None,
        owner: None,
        repo: None,
        host: None,
    }
}

fn remote_from_parsed(name: String, parsed: &ParsedRemote) -> GitRemote {
    GitRemote {
        name: Some(name),
        url_sanitized: if parsed.url_sanitized.is_empty() { None } else { Some(parsed.url_sanitized.clone()) },
        kind: parsed.kind,
        owner: parsed.owner.clone(),
        repo: parsed.repo.clone(),
        host: parsed.host.clone(),
    }
}

/// Read-only snapshot of the workspace git state (toplevel, branch, HEAD,
/// remote, changes). `Ok(None)` when the folder is not the root of a git repo.
pub(crate) struct GitSnapshot {
    pub workspace_root: PathBuf,
    pub branch: Option<String>,
    pub head_sha: Option<String>,
    pub default_branch: Option<String>,
    pub remote: GitRemote,
    pub changes: Vec<GitChange>,
    pub diff_summary: GitDiffSummary,
}

pub(crate) fn git_snapshot(engine: &Engine, workspace: &WorkspaceRow) -> Result<Option<GitSnapshot>, ApiError> {
    let root = PathBuf::from(&workspace.path);
    let top = run_git(engine, &root, toplevel_args(), GIT_READ_TIMEOUT_SECS, None)?;
    if !top.success || !toplevel_matches(&top.stdout, &root) {
        return Ok(None);
    }

    // Current branch (None for detached HEAD or an unborn branch).
    let branch_out = run_git(engine, &root, current_branch_args(), GIT_READ_TIMEOUT_SECS, None)?;
    let branch = if branch_out.success {
        let name = stdout_trim(&branch_out);
        if name.is_empty() || name == "HEAD" {
            None
        } else {
            Some(name)
        }
    } else {
        None
    };

    // HEAD commit (absent on an unborn branch).
    let head_out = run_git(engine, &root, gitcli::head_sha_args(), GIT_READ_TIMEOUT_SECS, None)?;
    let head_sha = if head_out.success {
        let sha = stdout_trim(&head_out);
        if sha.len() >= 7 { Some(sha) } else { None }
    } else {
        None
    };

    // Remote: prefer `origin`, else the first remote name.
    let remotes_out = run_git(engine, &root, gitcli::list_remotes_args(), GIT_READ_TIMEOUT_SECS, None)?;
    let mut remote_names: Vec<String> = if remotes_out.success {
        remotes_out
            .stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect()
    } else {
        Vec::new()
    };
    remote_names.sort();
    let chosen_remote = if remote_names.iter().any(|n| n == "origin") {
        Some("origin".to_string())
    } else {
        remote_names.first().cloned()
    };
    let remote = match &chosen_remote {
        Some(name) => {
            let url_out = run_git(engine, &root, remote_url_args(name), GIT_READ_TIMEOUT_SECS, None)?;
            if url_out.success {
                let raw = stdout_trim(&url_out);
                let parsed = parse_remote_url(&raw);
                remote_from_parsed(name.clone(), &parsed)
            } else {
                empty_remote()
            }
        }
        None => empty_remote(),
    };

    // Default branch: `origin/HEAD` hint first, workspace detection as fallback.
    let origin_head = run_git(engine, &root, gitcli::origin_head_args(), GIT_READ_TIMEOUT_SECS, None)?;
    let mut default_branch: Option<String> = None;
    if origin_head.success {
        let text = stdout_trim(&origin_head);
        if let Some(rest) = text.strip_prefix("origin/") {
            if !rest.is_empty() {
                default_branch = Some(rest.to_string());
            }
        }
    }
    if default_branch.is_none() {
        default_branch = workspace.git_default_branch.clone().filter(|s| !s.is_empty());
    }

    // Changes: porcelain v2 status + numstat vs HEAD (skipped on an unborn branch).
    let status_out = run_git(engine, &root, gitcli::status_args(), GIT_READ_TIMEOUT_SECS, None)?;
    let status_entries = if status_out.success {
        parse_status_porcelain_v2(&status_out.stdout)
    } else {
        Vec::new()
    };
    let numstat_entries = if head_sha.is_some() {
        let numstat_out = run_git(engine, &root, gitcli::numstat_args(), GIT_READ_TIMEOUT_SECS, None)?;
        if numstat_out.success {
            parse_numstat_z(&numstat_out.stdout)
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    let changes = gitcli::merge_changes(&status_entries, &numstat_entries);
    let added: u32 = changes.iter().filter_map(|c| c.added).sum();
    let removed: u32 = changes.iter().filter_map(|c| c.removed).sum();
    let diff_summary = GitDiffSummary {
        files_changed: changes.len() as u32,
        added,
        removed,
    };

    Ok(Some(GitSnapshot {
        workspace_root: root,
        branch,
        head_sha,
        default_branch,
        remote,
        changes,
        diff_summary,
    }))
}

pub(crate) fn require_snapshot(engine: &Engine, workspace: &WorkspaceRow) -> Result<GitSnapshot, ApiError> {
    git_snapshot(engine, workspace)?.ok_or_else(|| not_a_git_repo(workspace))
}

// ---------------------------------------------------------------------------
// Deterministic suggestions (#21 / #23, no AI)
// ---------------------------------------------------------------------------

pub(crate) fn slugify_title(text: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in text.chars() {
        let mapped = match ch {
            'ç' | 'Ç' => 'c',
            'ğ' | 'Ğ' => 'g',
            'ı' | 'İ' | 'I' | 'i' => 'i',
            'ö' | 'Ö' => 'o',
            'ş' | 'Ş' => 's',
            'ü' | 'Ü' => 'u',
            other => other.to_ascii_lowercase(),
        };
        if mapped.is_ascii_alphanumeric() {
            out.push(mapped);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    bound_text(&trimmed, 32).trim_matches('-').to_string()
}

pub(crate) fn latest_verified_fix(
    engine: &Engine,
    session_id: &str,
) -> Result<Option<FindingRow>, ApiError> {
    let conn = engine.db.conn();
    let findings = duyarga_store::repos::git::verified_fix_findings_for_session(&conn, session_id)
        .map_err(map_store_error)?;
    Ok(findings.into_iter().next())
}

pub(crate) fn commit_message_for(fix: Option<&FindingRow>) -> String {
    match fix {
        Some(finding) => {
            let title = bound_text(finding.title.trim(), 72);
            let title = title.trim();
            let cwe = finding
                .cwe_id
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty());
            match cwe {
                Some(cwe) => format!("fix(guvenlik): {title} ({cwe})"),
                None => format!("fix(guvenlik): {title}"),
            }
        }
        None => DEFAULT_COMMIT_MESSAGE.to_string(),
    }
}

pub(crate) fn branch_name_for(fix: Option<&FindingRow>, now: &str) -> String {
    match fix {
        Some(finding) => {
            let rule_raw = finding
                .rule_id
                .as_deref()
                .unwrap_or("bulgu")
                .to_ascii_lowercase();
            let rule: String = rule_raw
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect();
            let rule = rule.trim_matches('-').to_string();
            let rule = if rule.is_empty() { "bulgu".to_string() } else { rule };
            let slug = slugify_title(&finding.title);
            let slug = if slug.is_empty() { "duzeltme".to_string() } else { slug };
            let mut name = format!("duzeltme/{rule}-{slug}");
            if name.chars().count() > 200 {
                name = name.chars().take(200).collect();
                name = name.trim_end_matches(['-', '.', '/']).to_string();
            }
            if validate_branch_name(&name).is_ok() {
                name
            } else {
                format!("duzeltme/duyarga-{}", now[..10.min(now.len())].replace('-', ""))
            }
        }
        None => format!("duzeltme/duyarga-{}", now[..10.min(now.len())].replace('-', "")),
    }
}

// ---------------------------------------------------------------------------
// Approval payload helpers
// ---------------------------------------------------------------------------

pub(crate) fn branch_statements() -> Vec<String> {
    vec![
        "Yalnız onaylanan adla yeni bir yerel dal oluşturulur (git switch -c); başka bir dal silinmez veya değiştirilmez.".to_string(),
        "Uzak depoya bu adımda hiçbir şey gönderilmez; mevcut çalışma ağacı korunur.".to_string(),
    ]
}

pub(crate) fn commit_statements() -> Vec<String> {
    vec![
        "Yalnız bu ekranda listelenen dosyalar açıkça eklenir (git add -- <dosyalar>); git add -A veya '.' kullanılmaz.".to_string(),
        "Hook'lar çalışır (--no-verify yoktur); onaydan sonra dosyalar değiştiyse commit yapılmaz (APPROVAL_CONTEXT_CHANGED).".to_string(),
        "Uzak depoya bu adımda hiçbir şey gönderilmez.".to_string(),
    ]
}

pub(crate) fn push_statements() -> Vec<String> {
    vec![
        "Yalnız onaylanan dal ve uzak depoya açık refspec ile push yapılır; kuvvetli push (--force*), dal silme (--delete) ve etiket push yoktur.".to_string(),
        "Hedef dal depo varsayılan dalıysa veya GitHub koruma API'si korumalı derse push yapılmaz (GITHUB_PROTECTED_BRANCH).".to_string(),
        "Belirteç komut satırına veya ortam değişkenlerine yazılmaz; tek kullanımlık GIT_ASKPASS yardımcısıyla verilir ve hemen silinir.".to_string(),
    ]
}

pub(crate) fn pr_statements() -> Vec<String> {
    vec![
        "Yalnız onaylanan başlık, açıklama, kaynak dal ve hedef dal ile PR açılır; kuvvetli push, dal silme ve etiket push yapılmaz.".to_string(),
        "Aynı kaynak dal için açık PR varsa yeni PR açılmaz (GITHUB_PR_EXISTS).".to_string(),
        "Kanıt raporu yalnız PR açıklamasına Markdown olarak eklenir; depoya dosya eklenmez.".to_string(),
    ]
}

pub(crate) fn validate_relative_path_core(path: &str) -> Result<(), ApiError> {
    validate_relative_path(path).map_err(|e| map_validation(e, "files"))
}

pub(crate) fn validate_message_core(message: &str, field: &str) -> Result<String, ApiError> {
    validate_message(message, field, gitcli::MAX_COMMIT_MESSAGE_CHARS).map_err(|e| map_validation(e, field))
}

pub(crate) fn validate_pr_title_core(title: &str) -> Result<String, ApiError> {
    validate_message(title, "title", MAX_PR_TITLE_CHARS).map_err(|e| map_validation(e, "title"))
}

fn payload_value<T: Serialize>(value: &T) -> Result<Value, ApiError> {
    serde_json::to_value(value).map_err(|e| ApiError::internal(e.to_string()))
}

pub(crate) struct BuiltPayload {
    pub kind: &'static str,
    pub payload: Value,
}

pub(crate) fn build_branch_payload(
    engine: &Engine,
    workspace: &WorkspaceRow,
    session_id: &str,
    name: &str,
) -> Result<BuiltPayload, ApiError> {
    let name = name.trim();
    validate_branch_name(name).map_err(|e| map_validation(e, "name"))?;
    let snapshot = require_snapshot(engine, workspace)?;
    let from_branch = snapshot.branch.clone().ok_or_else(|| {
        map_forge_error(context_changed_reason(
            "detached_or_unborn_head",
            "The workspace is not on a named branch; create a branch manually from a branch first.",
        ))
    })?;
    let exists = run_git(
        engine,
        &snapshot.workspace_root,
        rev_parse_verify_args(&format!("refs/heads/{name}")),
        GIT_READ_TIMEOUT_SECS,
        None,
    )?;
    if exists.success {
        return Err(map_forge_error(ForgeError::with_reason(
            ForgeErrorKind::BranchInvalid,
            format!("A local branch named '{name}' already exists."),
            "branch_already_exists",
        )));
    }
    let payload = GitBranchApprovalPayload {
        kind: "git_branch_create".into(),
        workspace_id: workspace.id.clone(),
        workspace_name: workspace.name.clone(),
        session_id: session_id.to_string(),
        name: name.to_string(),
        from_branch,
        remote: snapshot.remote.clone(),
        statements: branch_statements(),
    };
    Ok(BuiltPayload {
        kind: "git_branch_create",
        payload: payload_value(&payload)?,
    })
}

pub(crate) fn build_commit_payload(
    engine: &Engine,
    workspace: &WorkspaceRow,
    session_id: &str,
    files: &[String],
    message: &str,
) -> Result<BuiltPayload, ApiError> {
    let message = validate_message(message, "message", gitcli::MAX_COMMIT_MESSAGE_CHARS)
        .map_err(|e| map_validation(e, "message"))?;
    let snapshot = require_snapshot(engine, workspace)?;
    let branch = snapshot.branch.clone().ok_or_else(|| {
        map_forge_error(context_changed_reason(
            "detached_head",
            "The workspace is on a detached HEAD; check out a branch before committing.",
        ))
    })?;
    if files.is_empty() {
        return Err(map_forge_error(ForgeError::with_reason(
            ForgeErrorKind::NothingToCommit,
            "No files were selected for the commit.",
            "no_files",
        )));
    }
    if files.len() > MAX_FILES_PER_ACTION {
        return Err(ApiError::param(
            "files",
            format!("At most {MAX_FILES_PER_ACTION} files can be committed in one action"),
        ));
    }
    if snapshot.changes.is_empty() {
        return Err(map_forge_error(ForgeError::with_reason(
            ForgeErrorKind::NothingToCommit,
            "The working tree has no changes to commit.",
            "working_tree_clean",
        )));
    }
    let mut approved: Vec<String> = Vec::new();
    for raw in files {
        let path = raw.trim().to_string();
        validate_relative_path(&path).map_err(|e| map_validation(e, "files"))?;
        if approved.iter().any(|p| p == &path) {
            continue;
        }
        if !snapshot.changes.iter().any(|c| c.path == path) {
            return Err(ApiError::with_details(
                ErrorCode::InvalidParams,
                format!("File '{path}' is not among the current workspace changes."),
                json!({ "field": "files", "reason": "file_not_changed", "file": path }),
            ));
        }
        approved.push(path);
    }
    let mut changes: Vec<GitChange> = snapshot
        .changes
        .iter()
        .filter(|c| approved.iter().any(|p| p == &c.path))
        .cloned()
        .collect();
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    let added: u32 = changes.iter().filter_map(|c| c.added).sum();
    let removed: u32 = changes.iter().filter_map(|c| c.removed).sum();
    let diff_summary = GitDiffSummary {
        files_changed: approved.len() as u32,
        added,
        removed,
    };
    let payload = GitCommitApprovalPayload {
        kind: "git_commit".into(),
        workspace_id: workspace.id.clone(),
        workspace_name: workspace.name.clone(),
        session_id: session_id.to_string(),
        files: approved,
        changes,
        branch,
        message,
        remote: snapshot.remote.clone(),
        diff_summary,
        statements: commit_statements(),
    };
    Ok(BuiltPayload {
        kind: "git_commit",
        payload: payload_value(&payload)?,
    })
}

/// Resolves the GitHub owner/repo of a snapshot remote (validated by the API).
pub(crate) struct GitHubRepoRef {
    pub owner: String,
    pub repo: String,
    pub remote_name: String,
    pub remote: GitRemote,
}

pub(crate) fn require_github_remote(snapshot: &GitSnapshot) -> Result<GitHubRepoRef, ApiError> {
    match snapshot.remote.kind {
        GitRemoteKind::Github => {
            let owner = snapshot.remote.owner.clone().unwrap_or_default();
            let repo = snapshot.remote.repo.clone().unwrap_or_default();
            let remote_name = snapshot.remote.name.clone().unwrap_or_else(|| "origin".to_string());
            if owner.is_empty() || repo.is_empty() || remote_name.is_empty() {
                return Err(map_forge_error(ForgeError::with_reason(
                    ForgeErrorKind::ActionFailed,
                    "The GitHub remote URL could not be parsed into owner/repo.",
                    "bad_remote_url",
                )));
            }
            Ok(GitHubRepoRef {
                owner,
                repo,
                remote_name,
                remote: snapshot.remote.clone(),
            })
        }
        GitRemoteKind::None => Err(map_forge_error(ForgeError::with_reason(
            ForgeErrorKind::ActionFailed,
            "The workspace has no git remote; add a GitHub remote (origin) first.",
            "no_remote",
        ))),
        GitRemoteKind::Other => Err(ApiError::with_details(
            ErrorCode::Unsupported,
            "v1.0 supports GitHub remotes only; this workspace's remote is another host (GitLab/Bitbucket/Azure DevOps are out of scope).",
            json!({
                "reason": "unsupported_remote_host",
                "host": snapshot.remote.host,
                "remote": snapshot.remote.url_sanitized,
            }),
        )),
    }
}

/// Authoritative protected-branch rule (§6.5): default branch is always
/// protected; otherwise the protection API decides (404 = not protected,
/// 403 = cannot read protection -> allowed for a non-default branch).
pub(crate) fn ensure_branch_pushable(
    engine: &Engine,
    token: &str,
    owner: &str,
    repo: &str,
    branch: &str,
    default_branch: &str,
) -> Result<(), ApiError> {
    if branch == default_branch {
        return Err(ApiError::with_details(
            ErrorCode::GithubProtectedBranch,
            "The default branch is protected; Duyarga never pushes to it directly. Create a branch and open a pull request instead.",
            json!({ "branch": branch, "reason": "default_branch", "retryable": false }),
        ));
    }
    let api = client(engine);
    match api.branch_protection(token, owner, repo, branch).map_err(map_forge_error)? {
        ProtectionStatus::Protected => Err(ApiError::with_details(
            ErrorCode::GithubProtectedBranch,
            "GitHub reports this branch as protected; Duyarga never pushes to a protected branch.",
            json!({ "branch": branch, "reason": "protected_branch", "retryable": false }),
        )),
        ProtectionStatus::NotProtected | ProtectionStatus::Forbidden => Ok(()),
    }
}

pub(crate) fn build_push_payload(
    engine: &Engine,
    workspace: &WorkspaceRow,
    session_id: &str,
    branch: &str,
    remote_name: &str,
) -> Result<BuiltPayload, ApiError> {
    let branch = branch.trim();
    validate_branch_name(branch).map_err(|e| map_validation(e, "branch"))?;
    validate_remote_name(remote_name).map_err(|e| map_validation(e, "remote"))?;
    let snapshot = require_snapshot(engine, workspace)?;
    let current_branch = snapshot.branch.clone().ok_or_else(|| {
        map_forge_error(context_changed_reason("detached_head", "The workspace is on a detached HEAD."))
    })?;
    if current_branch != branch {
        return Err(map_forge_error(context_changed_reason(
            "branch_mismatch",
            &format!("The current branch is '{current_branch}', not the approved branch '{branch}'."),
        )));
    }
    let commit_sha = snapshot.head_sha.clone().ok_or_else(|| {
        map_forge_error(ForgeError::with_reason(
            ForgeErrorKind::NothingToCommit,
            "The branch has no commits to push.",
            "no_commits",
        ))
    })?;
    let repo_ref = require_github_remote(&snapshot)?;
    if repo_ref.remote.name.as_deref() != Some(remote_name) {
        return Err(ApiError::with_details(
            ErrorCode::InvalidParams,
            format!("Remote '{remote_name}' is not the workspace's GitHub remote."),
            json!({ "field": "remote", "reason": "unknown_remote", "remote": remote_name }),
        ));
    }
    let token = require_github_token(engine)?;
    let api = client(engine);
    let info = api
        .get_repo(&token, &repo_ref.owner, &repo_ref.repo)
        .map_err(map_forge_error)?;
    if !info.can_push {
        return Err(map_forge_error(ForgeError::with_reason(
            ForgeErrorKind::AuthFailed,
            "The connected GitHub account cannot push to this repository.",
            "no_push_permission",
        )));
    }
    ensure_branch_pushable(engine, &token, &repo_ref.owner, &repo_ref.repo, branch, &info.default_branch)?;
    let subject_out = run_git(
        engine,
        &snapshot.workspace_root,
        commit_subject_args(&commit_sha),
        GIT_READ_TIMEOUT_SECS,
        None,
    )?;
    let commit_subject = if subject_out.success {
        bound_text(&redact(&stdout_trim(&subject_out)), 200)
    } else {
        String::new()
    };
    let payload = GitPushApprovalPayload {
        kind: "git_push".into(),
        workspace_id: workspace.id.clone(),
        workspace_name: workspace.name.clone(),
        session_id: session_id.to_string(),
        branch: branch.to_string(),
        remote: repo_ref.remote.clone(),
        commit_sha,
        commit_subject,
        statements: push_statements(),
    };
    Ok(BuiltPayload {
        kind: "git_push",
        payload: payload_value(&payload)?,
    })
}

pub(crate) fn build_pr_payload(
    engine: &Engine,
    workspace: &WorkspaceRow,
    session_id: &str,
    title: &str,
    body: &str,
    include_evidence: bool,
    now: &str,
) -> Result<BuiltPayload, ApiError> {
    let title = validate_message(title, "title", MAX_PR_TITLE_CHARS).map_err(|e| map_validation(e, "title"))?;
    if body.contains('\0') {
        return Err(ApiError::param("body", "body must not contain NUL characters"));
    }
    let snapshot = require_snapshot(engine, workspace)?;
    let head = snapshot.branch.clone().ok_or_else(|| {
        map_forge_error(context_changed_reason("detached_head", "The workspace is on a detached HEAD."))
    })?;
    let commit_sha = snapshot.head_sha.clone().ok_or_else(|| {
        map_forge_error(ForgeError::with_reason(
            ForgeErrorKind::NothingToCommit,
            "The branch has no commits.",
            "no_commits",
        ))
    })?;
    let repo_ref = require_github_remote(&snapshot)?;
    let token = require_github_token(engine)?;

    // The head branch must be pushed: remote-tracking ref exists and equals HEAD.
    let tracking = run_git(
        engine,
        &snapshot.workspace_root,
        rev_parse_verify_args(&format!("refs/remotes/{}/{head}", repo_ref.remote_name)),
        GIT_READ_TIMEOUT_SECS,
        None,
    )?;
    let tracking_sha = if tracking.success { stdout_trim(&tracking) } else { String::new() };
    if tracking_sha != commit_sha {
        return Err(map_forge_error(ForgeError::with_reason(
            ForgeErrorKind::ActionFailed,
            "The head branch is not pushed to the remote (or the remote branch differs from HEAD); push it before opening a pull request.",
            "branch_not_pushed",
        )));
    }

    let api = client(engine);
    let info = api
        .get_repo(&token, &repo_ref.owner, &repo_ref.repo)
        .map_err(map_forge_error)?;
    let base = info.default_branch.clone();
    if head == base {
        return Err(map_forge_error(ForgeError::with_reason(
            ForgeErrorKind::ActionFailed,
            "The head branch is the repository default branch; switch to a feature branch before opening a pull request.",
            "head_is_base_branch",
        )));
    }
    let existing = api
        .list_open_prs(&token, &repo_ref.owner, &repo_ref.repo, &head)
        .map_err(map_forge_error)?;
    if let Some(first) = existing.first() {
        return Err(ApiError::with_details(
            ErrorCode::GithubPrExists,
            "An open pull request already exists for this head branch.",
            json!({
                "existing_pr_number": first.number,
                "existing_pr_url": first.url,
                "existing_prs": existing.iter().map(|p| json!({ "number": p.number, "url": p.url })).collect::<Vec<_>>(),
                "retryable": false,
            }),
        ));
    }

    // Evidence report markdown summary (same report generator, masked).
    let mut evidence_summary: Option<String> = None;
    let mut final_body = redact(body.trim());
    if include_evidence {
        let now_for_report = if now.is_empty() { now_utc() } else { now.to_string() };
        let data = {
            let conn = engine.db.conn();
            reports_repo::load_session_report(&conn, session_id).map_err(map_store_error)?
        };
        let evidence = match data {
            Some(data) => {
                let (rendered, _content) =
                    duyarga_report::render_session(&data, &now_for_report, duyarga_contract::vocab::ReportFormat::Markdown)
                        .map_err(|e| ApiError::internal(e.message))?;
                let bounded = if rendered.chars().count() > MAX_EVIDENCE_CHARS {
                    format!(
                        "{}\n\n_(Kanıt raporu {MAX_EVIDENCE_CHARS} karakterde kısaltıldı.)_",
                        rendered.chars().take(MAX_EVIDENCE_CHARS).collect::<String>()
                    )
                } else {
                    rendered
                };
                bounded
            }
            None => "_Bu oturum için kanıt raporu verisi bulunamadı._".to_string(),
        };
        let evidence = bound_text(&redact(&evidence), MAX_EVIDENCE_CHARS + 200);
        evidence_summary = Some(evidence.clone());
        let base_len = final_body.chars().count();
        let budget = MAX_PR_BODY_CHARS.saturating_sub(base_len + EVIDENCE_HEADING.len() + 20);
        let included = if evidence.chars().count() > budget {
            format!("{}\n_(Kanıt raporu uzunluk sınırı nedeniyle kısaltıldı.)_", evidence.chars().take(budget).collect::<String>())
        } else {
            evidence
        };
        final_body = if final_body.is_empty() {
            format!("{EVIDENCE_HEADING}\n\n{included}")
        } else {
            format!("{final_body}\n\n---\n\n{EVIDENCE_HEADING}\n\n{included}")
        };
    }
    if final_body.chars().count() > MAX_PR_BODY_CHARS {
        return Err(ApiError::with_details(
            ErrorCode::InvalidParams,
            format!("PR body exceeds {MAX_PR_BODY_CHARS} characters."),
            json!({ "field": "body", "reason": "body_too_long" }),
        ));
    }
    if !include_evidence && final_body.trim().is_empty() && body.trim().is_empty() {
        // An empty body is valid for GitHub; keep it empty.
    }

    // Files of the head commit (deterministic, local).
    let files_out = run_git(
        engine,
        &snapshot.workspace_root,
        gitcli::head_commit_files_args(),
        GIT_READ_TIMEOUT_SECS,
        None,
    )?;
    let mut files: Vec<String> = if files_out.success {
        files_out
            .stdout
            .split('\0')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(|p| p.to_string())
            .collect()
    } else {
        Vec::new()
    };
    files.sort();
    files.dedup();

    let payload = GitPrApprovalPayload {
        kind: "git_pr_create".into(),
        workspace_id: workspace.id.clone(),
        workspace_name: workspace.name.clone(),
        session_id: session_id.to_string(),
        title,
        body: final_body,
        head: head.clone(),
        base,
        remote: repo_ref.remote.clone(),
        files,
        commit_sha,
        include_evidence,
        evidence_summary,
        statements: pr_statements(),
    };
    Ok(BuiltPayload {
        kind: "git_pr_create",
        payload: payload_value(&payload)?,
    })
}

pub(crate) fn create_git_approval(
    engine: &Engine,
    session_id: &str,
    kind: &str,
    subject_type: &str,
    subject_id: &str,
    payload: &Value,
    client_request_id: Option<&str>,
    now: &str,
) -> Result<(String, String, Value), ApiError> {
    let cid = normalize_client_request_id(client_request_id)?;
    if let Some(cid) = &cid {
        let existing = {
            let conn = engine.db.conn();
            approvals::get_by_client_request(&conn, cid).map_err(map_store_error)?
        };
        if let Some(existing) = existing {
            if existing.kind != kind {
                return Err(ApiError::with_details(
                    ErrorCode::InvalidParams,
                    "client_request_id was already used for a different action.",
                    json!({ "field": "client_request_id", "reason": "client_request_id_reused", "approval_id": existing.id }),
                ));
            }
            if existing.status != "pending" {
                return Err(crate::approval_cmd::approval_already_decided(&existing));
            }
            let stored: Value =
                serde_json::from_str(&existing.payload_json).map_err(|e| ApiError::internal(e.to_string()))?;
            return Ok((existing.id, existing.payload_hash, stored));
        }
    }
    let payload_hash = duyarga_ai::canonical::hash_canonical(payload)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let payload_json = serde_json::to_string(payload).map_err(|e| ApiError::internal(e.to_string()))?;
    let approval_id = new_id();
    let conn = engine.db.conn();
    approvals::insert(
        &conn,
        &NewApprovalRow {
            id: &approval_id,
            session_id: Some(session_id),
            kind,
            subject_type,
            subject_id,
            payload_json: &payload_json,
            payload_hash: &payload_hash,
            confirmations_json: None,
            client_request_id: cid.as_deref(),
            requested_at: now,
        },
    )
    .map_err(map_write_error)?;
    Ok((approval_id, payload_hash, payload.clone()))
}

// ---------------------------------------------------------------------------
// DTO mapping
// ---------------------------------------------------------------------------

pub(crate) fn git_action_to_dto(row: &GitActionRow) -> Result<GitAction, ApiError> {
    let kind: GitActionKind = row.kind.parse().map_err(ApiError::internal)?;
    let status: GitActionStatus = row.status.parse().map_err(ApiError::internal)?;
    let files: Option<Vec<String>> = match &row.files_json {
        Some(raw) => Some(serde_json::from_str(raw).map_err(|e| ApiError::internal(format!("git_actions.files_json: {e}")))?),
        None => None,
    };
    Ok(GitAction {
        id: row.id.clone(),
        session_id: row.session_id.clone(),
        kind,
        status,
        files,
        branch: row.branch.clone(),
        remote: row.remote.clone(),
        commit_sha: row.commit_sha.clone(),
        pr_number: row.pr_number.map(|n| n as u32),
        pr_url: row.pr_url.clone(),
        output_summary: row.output_summary.clone(),
        error_code: row.error_code.clone(),
        error_message: row.error_message.clone(),
        started_at: row.started_at.clone(),
        finished_at: row.finished_at.clone(),
    })
}

pub(crate) fn pr_record_to_dto(row: &PrRecordRow) -> Result<PullRequestRecord, ApiError> {
    let last_ci_status: CiStatus = row.last_ci_status.parse().map_err(ApiError::internal)?;
    let last_ci_summary: Option<CiSummary> = match &row.last_ci_summary_json {
        Some(raw) => Some(serde_json::from_str(raw).map_err(|e| ApiError::internal(format!("pr_records.last_ci_summary_json: {e}")))?),
        None => None,
    };
    Ok(PullRequestRecord {
        id: row.id.clone(),
        workspace_id: row.workspace_id.clone(),
        session_id: row.session_id.clone(),
        number: row.number as u32,
        url: row.url.clone(),
        title: row.title.clone(),
        head_branch: row.head_branch.clone(),
        base_branch: row.base_branch.clone(),
        state: row.state.clone(),
        last_ci_status,
        last_ci_checked_at: row.last_ci_checked_at.clone(),
        last_ci_summary,
    })
}

pub(crate) fn emit_git_updated(engine: &Engine, workspace_id: &str) {
    engine.emit(Event::GitUpdated(GitUpdatedEvent {
        workspace_id: workspace_id.to_string(),
    }));
}

pub(crate) fn emit_ci_updated(engine: &Engine, pr_id: &str, status: CiStatus) {
    engine.emit(Event::CiUpdated(CiUpdatedEvent {
        pr_id: pr_id.to_string(),
        last_ci_status: status,
    }));
}

pub(crate) fn auto_select_enabled(engine: &Engine) -> Result<bool, ApiError> {
    let conn = engine.db.conn();
    let value = settings_repo::get(&conn, "auto_select_enabled").map_err(map_store_error)?;
    Ok(value.and_then(|v| v.as_bool()).unwrap_or(false))
}

// ---------------------------------------------------------------------------
// Engine commands
// ---------------------------------------------------------------------------

impl Engine {
    // ----- git.status ------------------------------------------------------

    pub(crate) fn cmd_git_status(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: GitStatusParams = parse_params(params)?;
        let workspace = resolve_workspace(self, Some(&p.workspace_id))?;
        let connected = github_connected(self)?;
        let auto_select = auto_select_enabled(self)?;
        let snapshot = git_snapshot(self, &workspace)?;
        let status = match snapshot {
            None => GitStatus {
                is_repo: false,
                workspace_id: workspace.id.clone(),
                remote: empty_remote(),
                branch: None,
                default_branch: None,
                is_protected_branch: None,
                changes: Vec::new(),
                diff_summary: None,
                suggested_commit_message: None,
                github_connected: connected,
                auto_select_enabled: auto_select,
                blocked_reason: Some("not_a_git_repo".into()),
            },
            Some(snap) => {
                let blocked_reason = match snap.remote.kind {
                    GitRemoteKind::Other => Some("unsupported_remote_host".to_string()),
                    GitRemoteKind::None => Some("no_remote".to_string()),
                    GitRemoteKind::Github => {
                        if connected {
                            None
                        } else {
                            Some("github_not_connected".to_string())
                        }
                    }
                };
                let is_protected_branch = snap.branch.as_ref().map(|b| {
                    snap.default_branch.as_deref().map(|d| d == b.as_str()).unwrap_or(false)
                });
                let session_id = {
                    let conn = self.db.conn();
                    sessions::find_latest_active(&conn, &workspace.id)
                        .map_err(map_store_error)?
                        .map(|s| s.id)
                };
                let fix = match &session_id {
                    Some(sid) => latest_verified_fix(self, sid)?,
                    None => None,
                };
                let suggested_commit_message = if snap.changes.is_empty() {
                    None
                } else {
                    Some(commit_message_for(fix.as_ref()))
                };
                GitStatus {
                    is_repo: true,
                    workspace_id: workspace.id.clone(),
                    remote: snap.remote.clone(),
                    branch: snap.branch.clone(),
                    default_branch: snap.default_branch.clone(),
                    is_protected_branch,
                    changes: snap.changes.clone(),
                    diff_summary: Some(snap.diff_summary.clone()),
                    suggested_commit_message,
                    github_connected: connected,
                    auto_select_enabled: auto_select,
                    blocked_reason,
                }
            }
        };
        to_value(status)
    }

    // ----- git.auth.* ------------------------------------------------------

    pub(crate) fn cmd_git_auth_status(&self, _params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let status = github_auth_status(self)?;
        to_value(status)
    }

    pub(crate) fn cmd_git_auth_start_device_flow(&self, _params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let Some(client_id) = self.forge_runtime.client_id.clone().filter(|c| !c.is_empty()) else {
            return Err(ApiError::with_details(
                ErrorCode::GithubAppNotConfigured,
                "The GitHub App client id is not configured; set DUYARGA_GITHUB_CLIENT_ID or use a fine-grained PAT (git.auth.setPat).",
                json!({ "env": GITHUB_CLIENT_ID_ENV, "reason": "client_id_missing", "retryable": false }),
            ));
        };
        let api = client(self);
        let start = api.start_device_flow(&client_id).map_err(map_forge_error)?;
        let now_ms = self.forge_runtime.clock.now_ms();
        let interval = start.interval.max(1) as u64;
        {
            let mut guard = self.device_flow.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(DeviceFlowSession {
                device_code: start.device_code.clone(),
                interval_secs: interval,
                expires_at_ms: now_ms + start.expires_in as u64 * 1000,
                next_poll_at_ms: now_ms + interval * 1000,
            });
        }
        to_value(DeviceFlowStart {
            user_code: start.user_code,
            verification_uri: start.verification_uri,
            expires_in: start.expires_in,
            interval: start.interval.max(1),
        })
    }

    pub(crate) fn cmd_git_auth_poll_device_flow(&self, _params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let state = {
            let guard = self.device_flow.lock().unwrap_or_else(|e| e.into_inner());
            guard.clone()
        };
        let Some(state) = state else {
            return Err(ApiError::with_details(
                ErrorCode::InvalidParams,
                "No device flow is active; call git.auth.startDeviceFlow first.",
                json!({ "field": "flow", "reason": "no_active_flow" }),
            ));
        };
        let Some(client_id) = self.forge_runtime.client_id.clone().filter(|c| !c.is_empty()) else {
            return Err(ApiError::with_details(
                ErrorCode::GithubAppNotConfigured,
                "The GitHub App client id is not configured; set DUYARGA_GITHUB_CLIENT_ID or use a fine-grained PAT (git.auth.setPat).",
                json!({ "env": GITHUB_CLIENT_ID_ENV, "reason": "client_id_missing", "retryable": false }),
            ));
        };
        let now_ms = self.forge_runtime.clock.now_ms();
        if now_ms >= state.expires_at_ms {
            self.clear_device_flow();
            return to_value(DeviceFlowPoll {
                state: DeviceFlowPollState::Expired,
                login: None,
                error_code: None,
            });
        }
        if now_ms < state.next_poll_at_ms {
            // Polled before the server interval elapsed: honor the interval locally.
            return to_value(DeviceFlowPoll {
                state: DeviceFlowPollState::SlowDown,
                login: None,
                error_code: Some("poll_too_early".into()),
            });
        }
        let api = client(self);
        let outcome = api
            .poll_device_token(&client_id, &state.device_code)
            .map_err(map_forge_error)?;
        match outcome {
            DeviceTokenPoll::Pending => {
                self.set_device_flow(DeviceFlowSession {
                    next_poll_at_ms: now_ms + state.interval_secs * 1000,
                    ..state
                });
                to_value(DeviceFlowPoll {
                    state: DeviceFlowPollState::Pending,
                    login: None,
                    error_code: None,
                })
            }
            DeviceTokenPoll::SlowDown => {
                let interval = state.interval_secs + 5;
                self.set_device_flow(DeviceFlowSession {
                    interval_secs: interval,
                    next_poll_at_ms: now_ms + interval * 1000,
                    ..state
                });
                to_value(DeviceFlowPoll {
                    state: DeviceFlowPollState::SlowDown,
                    login: None,
                    error_code: Some("slow_down".into()),
                })
            }
            DeviceTokenPoll::Expired => {
                self.clear_device_flow();
                to_value(DeviceFlowPoll {
                    state: DeviceFlowPollState::Expired,
                    login: None,
                    error_code: None,
                })
            }
            DeviceTokenPoll::Denied => {
                self.clear_device_flow();
                to_value(DeviceFlowPoll {
                    state: DeviceFlowPollState::Denied,
                    login: None,
                    error_code: None,
                })
            }
            DeviceTokenPoll::Error(code) => {
                self.clear_device_flow();
                to_value(DeviceFlowPoll {
                    state: DeviceFlowPollState::Error,
                    login: None,
                    error_code: Some(bound_text(&redact(&code), 80)),
                })
            }
            DeviceTokenPoll::Authorized {
                access_token,
                refresh_token,
            } => {
                self.clear_device_flow();
                // Best effort login lookup; the token is stored either way.
                let login = api.get_user(&access_token).ok().map(|u| u.login);
                let now = now_utc();
                store_github_token(
                    self,
                    &access_token,
                    refresh_token.as_deref(),
                    GitAuthMethod::App,
                    login.as_deref(),
                    &now,
                )?;
                to_value(DeviceFlowPoll {
                    state: DeviceFlowPollState::Authorized,
                    login,
                    error_code: None,
                })
            }
        }
    }

    pub(crate) fn cmd_git_auth_set_pat(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: GitAuthSetPatParams = parse_params(params)?;
        let token = p.token.trim();
        if token.len() < 8 || token.len() > 512 || !token.chars().all(|c| c.is_ascii_graphic()) {
            return Err(ApiError::with_details(
                ErrorCode::InvalidParams,
                "token must be 8..=512 printable ASCII characters (no whitespace)",
                json!({ "field": "token", "reason": "invalid_token_format" }),
            ));
        }
        let api = client(self);
        let user = api.get_user(token).map_err(map_forge_error)?;
        let now = now_utc();
        store_github_token(self, token, None, GitAuthMethod::Pat, Some(&user.login), &now)?;
        let status = github_auth_status(self)?;
        to_value(status)
    }

    pub(crate) fn cmd_git_auth_sign_out(&self, _params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let now = now_utc();
        self.clear_device_flow();
        clear_github_auth(self, &now)?;
        let status = github_auth_status(self)?;
        to_value(status)
    }

    fn set_device_flow(&self, state: DeviceFlowSession) {
        let mut guard = self.device_flow.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(state);
    }

    fn clear_device_flow(&self) {
        let mut guard = self.device_flow.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }

    // ----- git.prepare* ----------------------------------------------------

    pub(crate) fn cmd_git_prepare_branch(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: GitPrepareBranchParams = parse_params(params)?;
        let workspace = resolve_workspace(self, p.workspace_id.as_deref())?;
        let now = now_utc();
        let session_id = resolve_git_session(self, &workspace, p.session_id.as_deref(), &now)?;
        let built = build_branch_payload(self, &workspace, &session_id, &p.name)?;
        let (approval_id, payload_hash, payload) = create_git_approval(
            self,
            &session_id,
            built.kind,
            "workspace",
            &workspace.id,
            &built.payload,
            p.client_request_id.as_deref(),
            &now,
        )?;
        to_value(GitPrepareResult {
            approval_id,
            payload_hash,
            payload,
        })
    }

    pub(crate) fn cmd_git_prepare_commit(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: GitPrepareCommitParams = parse_params(params)?;
        let workspace = resolve_workspace(self, p.workspace_id.as_deref())?;
        let now = now_utc();
        let session_id = resolve_git_session(self, &workspace, p.session_id.as_deref(), &now)?;
        let built = build_commit_payload(self, &workspace, &session_id, &p.files, &p.message)?;
        let (approval_id, payload_hash, payload) = create_git_approval(
            self,
            &session_id,
            built.kind,
            "workspace",
            &workspace.id,
            &built.payload,
            p.client_request_id.as_deref(),
            &now,
        )?;
        to_value(GitPrepareResult {
            approval_id,
            payload_hash,
            payload,
        })
    }

    pub(crate) fn cmd_git_prepare_push(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: GitPreparePushParams = parse_params(params)?;
        let workspace = resolve_workspace(self, p.workspace_id.as_deref())?;
        let now = now_utc();
        let session_id = resolve_git_session(self, &workspace, p.session_id.as_deref(), &now)?;
        let snapshot = require_snapshot(self, &workspace)?;
        let branch = snapshot.branch.clone().ok_or_else(|| {
            map_forge_error(context_changed_reason("detached_head", "The workspace is on a detached HEAD."))
        })?;
        let remote_name = snapshot.remote.name.clone().unwrap_or_else(|| "origin".to_string());
        let built = build_push_payload(self, &workspace, &session_id, &branch, &remote_name)?;
        let (approval_id, payload_hash, payload) = create_git_approval(
            self,
            &session_id,
            built.kind,
            "workspace",
            &workspace.id,
            &built.payload,
            p.client_request_id.as_deref(),
            &now,
        )?;
        to_value(GitPrepareResult {
            approval_id,
            payload_hash,
            payload,
        })
    }

    pub(crate) fn cmd_git_prepare_pr(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: GitPreparePrParams = parse_params(params)?;
        let workspace = resolve_workspace(self, p.workspace_id.as_deref())?;
        let now = now_utc();
        let session_id = resolve_git_session(self, &workspace, p.session_id.as_deref(), &now)?;
        let built = build_pr_payload(
            self,
            &workspace,
            &session_id,
            &p.title,
            &p.body,
            p.include_evidence,
            &now,
        )?;
        let (approval_id, payload_hash, payload) = create_git_approval(
            self,
            &session_id,
            built.kind,
            "workspace",
            &workspace.id,
            &built.payload,
            p.client_request_id.as_deref(),
            &now,
        )?;
        to_value(GitPrepareResult {
            approval_id,
            payload_hash,
            payload,
        })
    }

    // ----- git.prs.list / git.pr.refreshCi ---------------------------------

    pub(crate) fn cmd_git_prs_list(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: GitPrsListParams = parse_params(params)?;
        let workspace = resolve_workspace(self, Some(&p.workspace_id))?;
        let rows = {
            let conn = self.db.conn();
            duyarga_store::repos::git::list_prs_for_workspace(&conn, &workspace.id).map_err(map_store_error)?
        };
        let prs = rows
            .iter()
            .map(pr_record_to_dto)
            .collect::<Result<Vec<_>, _>>()?;
        to_value(GitPrsListResult { prs })
    }

    pub(crate) fn cmd_git_pr_refresh_ci(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: GitPrRefreshCiParams = parse_params(params)?;
        let pr = {
            let conn = self.db.conn();
            duyarga_store::repos::git::get_pr_record(&conn, &p.pr_id).map_err(map_store_error)?
        }
        .ok_or_else(|| {
            ApiError::with_details(
                ErrorCode::NotFound,
                format!("No pull request record with id {}", p.pr_id),
                json!({ "pr_id": p.pr_id }),
            )
        })?;
        let now = now_utc();
        let outcome = poll_and_record_ci(self, &pr, &now)?;
        let updated = {
            let conn = self.db.conn();
            duyarga_store::repos::git::get_pr_record(&conn, &pr.id).map_err(map_store_error)?
        }
        .unwrap_or(pr.clone());
        match outcome {
            CiPollOutcome::Evaluated(summary) => {
                auto_plan_cmd::update_ci_watch_for_pr(self, &updated, &summary, &now)?;
                to_value(pr_record_to_dto(&updated)?)
            }
            CiPollOutcome::Failed { error, summary } => {
                auto_plan_cmd::update_ci_watch_for_pr(self, &updated, &summary, &now)?;
                Err(error)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// CI polling
// ---------------------------------------------------------------------------

pub(crate) enum CiPollOutcome {
    Evaluated(CiSummary),
    Failed { error: ApiError, summary: CiSummary },
}

fn previous_summary(pr: &PrRecordRow) -> Option<CiSummary> {
    pr.last_ci_summary_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<CiSummary>(raw).ok())
}

fn record_ci_failure(
    engine: &Engine,
    pr: &PrRecordRow,
    error: ApiError,
    now: &str,
) -> Result<CiPollOutcome, ApiError> {
    let message = bound_text(&redact(&format!("{}: {}", error.code_str(), error.message)), 500);
    let mut summary = previous_summary(pr).unwrap_or_else(|| CiSummary {
        overall: CiStatus::Unknown,
        failed_step_name: None,
        failed_step_url: None,
        failed_step_summary: None,
        checks: Vec::new(),
        error: None,
    });
    // Last known status + checks are preserved; the error is attached.
    summary.error = Some(message.clone());
    let summary_json = serde_json::to_string(&summary).map_err(|e| ApiError::internal(e.to_string()))?;
    {
        let conn = engine.db.conn();
        duyarga_store::repos::git::update_pr_ci(&conn, &pr.id, &pr.last_ci_status, now, &summary_json)
            .map_err(map_write_error)?;
        duyarga_store::repos::git::insert_ci_poll(
            &conn,
            &NewCiPollRow {
                id: &new_id(),
                pr_id: &pr.id,
                polled_at: now,
                overall: "unknown",
                failed_step_name: None,
                failed_step_url: None,
                failed_step_summary: None,
                checks_json: None,
                error: Some(&message),
            },
        )
        .map_err(map_write_error)?;
        duyarga_store::repos::git::prune_ci_polls(&conn, &pr.id, CI_POLLS_KEEP).map_err(map_write_error)?;
    }
    let status: CiStatus = pr.last_ci_status.parse().map_err(ApiError::internal)?;
    emit_ci_updated(engine, &pr.id, status);
    Ok(CiPollOutcome::Failed { error, summary })
}

/// Polls GitHub CI checks for a PR head commit, records a `ci_polls` row
/// (keeping the last 100), updates `pr_records` and emits `evt.ci.updated`.
/// On any failure the last known status is preserved and the error is stored
/// in `last_ci_summary.error` + the poll row; the typed error is returned.
pub(crate) fn poll_and_record_ci(
    engine: &Engine,
    pr: &PrRecordRow,
    now: &str,
) -> Result<CiPollOutcome, ApiError> {
    let owner = pr.repo_owner.clone().unwrap_or_default();
    let repo = pr.repo_name.clone().unwrap_or_default();
    let sha = pr.head_sha.clone().unwrap_or_default();
    if owner.is_empty() || repo.is_empty() || sha.is_empty() {
        let err = ApiError::with_details(
            ErrorCode::GithubApiError,
            "The pull request record has no repository/head commit information to poll CI for.",
            json!({ "pr_id": pr.id, "reason": "bad_response", "retryable": false }),
        );
        return record_ci_failure(engine, pr, err, now);
    }
    let token = match require_github_token(engine) {
        Ok(t) => t,
        Err(err) => return record_ci_failure(engine, pr, err, now),
    };
    let api = client(engine);
    let checks: Vec<RawCheck> = match api.fetch_ci_checks(&token, &owner, &repo, &sha) {
        Ok(checks) => checks,
        Err(err) => return record_ci_failure(engine, pr, map_forge_error(err), now),
    };
    let summary = evaluate_checks(&checks);
    let summary_json = serde_json::to_string(&summary).map_err(|e| ApiError::internal(e.to_string()))?;
    let checks_json = serde_json::to_string(&summary.checks).map_err(|e| ApiError::internal(e.to_string()))?;
    let status = summary.overall;
    {
        let conn = engine.db.conn();
        duyarga_store::repos::git::update_pr_ci(&conn, &pr.id, status.as_str(), now, &summary_json)
            .map_err(map_write_error)?;
        duyarga_store::repos::git::insert_ci_poll(
            &conn,
            &NewCiPollRow {
                id: &new_id(),
                pr_id: &pr.id,
                polled_at: now,
                overall: status.as_str(),
                failed_step_name: summary.failed_step_name.as_deref(),
                failed_step_url: summary.failed_step_url.as_deref(),
                failed_step_summary: summary.failed_step_summary.as_deref(),
                checks_json: Some(&checks_json),
                error: summary.error.as_deref(),
            },
        )
        .map_err(map_write_error)?;
        duyarga_store::repos::git::prune_ci_polls(&conn, &pr.id, CI_POLLS_KEEP).map_err(map_write_error)?;
    }
    emit_ci_updated(engine, &pr.id, status);
    Ok(CiPollOutcome::Evaluated(summary))
}

// ---------------------------------------------------------------------------
// Approved git action execution (called from approvals.decide approve)
// ---------------------------------------------------------------------------

pub(crate) struct GitApprovalOutcome {
    pub git_action_id: String,
    pub pr_id: Option<String>,
    pub commit_sha: Option<String>,
    pub pr_number: Option<u32>,
    pub pr_url: Option<String>,
    pub plan_id: Option<String>,
    pub step_id: Option<String>,
}

struct OpResult {
    status: &'static str,
    files: Option<Vec<String>>,
    branch: Option<String>,
    remote_name: Option<String>,
    remote_url: Option<String>,
    commit_sha: Option<String>,
    pr_number: Option<u32>,
    pr_url: Option<String>,
    output_summary: Option<String>,
    error_code: Option<String>,
    error_message: Option<String>,
    created_pr: Option<CreatedPrRecord>,
    failure: Option<ApiError>,
}

impl OpResult {
    fn success() -> Self {
        Self {
            status: "succeeded",
            files: None,
            branch: None,
            remote_name: None,
            remote_url: None,
            commit_sha: None,
            pr_number: None,
            pr_url: None,
            output_summary: None,
            error_code: None,
            error_message: None,
            created_pr: None,
            failure: None,
        }
    }

    fn failed(status: &'static str, code: ErrorCode, error: ApiError) -> Self {
        let mut out = Self::success();
        out.status = status;
        out.error_code = Some(code.code_str().to_string());
        out.error_message = Some(bound_text(&redact(&error.message), 1000));
        out.failure = Some(error);
        out
    }
}

struct CreatedPrRecord {
    id: String,
    number: u32,
    url: String,
    title: String,
    head: String,
    base: String,
    owner: String,
    repo: String,
    remote_name: String,
    head_sha: String,
}

fn context_changed(
    engine: &Engine,
    approval: &ApprovalRow,
    step: Option<&auto_plan_cmd::StepContext>,
    reason: &str,
    message: &str,
    now: &str,
) -> ApiError {
    {
        let conn = engine.db.conn();
        let _ = approvals::invalidate(&conn, &approval.id, now, reason);
    }
    if let Some(ctx) = step {
        let error_message = format!("APPROVAL_CONTEXT_CHANGED: {reason}");
        let _ = auto_plan_cmd::fail_step_and_stop_plan(
            engine,
            &ctx.plan.id,
            &ctx.step.id,
            ctx.step.git_action_id.as_deref(),
            &error_message,
            now,
        );
    }
    let mut details = json!({
        "approval_id": approval.id,
        "reason": reason,
        "retryable": true,
    });
    if let Some(ctx) = step {
        details["plan_id"] = json!(ctx.plan.id);
        details["step_id"] = json!(ctx.step.id);
    }
    ApiError::with_details(ErrorCode::ApprovalContextChanged, message, details)
}

fn git_status_signature(changes: &[GitChange]) -> Vec<(String, String, Option<u32>, Option<u32>)> {
    let mut out: Vec<(String, String, Option<u32>, Option<u32>)> = changes
        .iter()
        .map(|c| (c.path.clone(), c.status.as_str().to_string(), c.added, c.removed))
        .collect();
    out.sort();
    out
}

fn write_commit_message_file(message: &str) -> Result<PathBuf, ApiError> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "duyarga-commit-msg-{}-{nanos}-{seq}.txt",
        std::process::id()
    ));
    std::fs::write(&path, format!("{message}\n")).map_err(|e| {
        ApiError::new(
            ErrorCode::GitActionFailed,
            format!("commit message file could not be written: {e}"),
        )
    })?;
    Ok(path)
}

pub(crate) fn output_summary_of(result: &GitRunResult, secret: Option<&str>) -> String {
    let raw = summarize_output(&result.stdout, &result.stderr, secret, MAX_OUTPUT_SUMMARY_CHARS);
    bound_text(&redact(&raw), MAX_OUTPUT_SUMMARY_CHARS)
}

fn masked_git_failure(result: &GitRunResult, secret: Option<&str>) -> (String, String) {
    let summary = output_summary_of(result, secret);
    let message = if result.timed_out {
        format!("git command timed out after {} seconds. {}", result.exit_code.unwrap_or(-1), bound_text(&summary, 800))
    } else {
        format!("git command exited with {:?}. {}", result.exit_code, bound_text(&summary, 800))
    };
    (message, summary)
}

/// Executes an approved `git_*` approval row (manual or auto-plan step).
/// Called only from `approvals.decide approve` after the generic payload-hash
/// integrity check. On success marks the approval `executed`; on context
/// change invalidates it (`APPROVAL_CONTEXT_CHANGED`); on failure/block marks
/// it `failed` and records the `git_actions` row.
pub(crate) fn execute_git_approval(
    engine: &Engine,
    approval: &ApprovalRow,
    payload: &Value,
    now: &str,
) -> Result<GitApprovalOutcome, ApiError> {
    let is_step = approval.subject_type == "auto_plan_step";
    let step_ctx = if is_step {
        Some(auto_plan_cmd::load_step_context(engine, &approval.subject_id)?)
    } else {
        None
    };
    if let Some(ctx) = &step_ctx {
        if ctx.step.approval_id.as_deref() != Some(approval.id.as_str()) {
            return Err(context_changed(
                engine,
                approval,
                Some(ctx),
                "step_approval_mismatch",
                "The auto-plan step was re-prepared; this approval is stale.",
                now,
            ));
        }
        if !matches!(ctx.plan.state.as_str(), "proposed" | "in_progress") {
            {
                let conn = engine.db.conn();
                let _ = approvals::invalidate(&conn, &approval.id, now, "plan_not_active");
            }
            return Err(ApiError::with_details(
                ErrorCode::AutoPlanInvalidState,
                format!("Auto plan {} is no longer active (state '{}').", ctx.plan.id, ctx.plan.state),
                json!({ "plan_id": ctx.plan.id, "state": ctx.plan.state, "action": "approve" }),
            ));
        }
        if ctx.step.state != "awaiting_approval" {
            return Err(context_changed(
                engine,
                approval,
                Some(ctx),
                "step_not_awaiting_approval",
                "The auto-plan step is no longer awaiting approval.",
                now,
            ));
        }
    }

    let kind = approval.kind.as_str();
    let plan_id = step_ctx.as_ref().map(|c| c.plan.id.clone());
    let step_id = step_ctx.as_ref().map(|c| c.step.id.clone());

    // ----- payload parsing + step-param consistency -------------------------
    let workspace_id = payload.get("workspace_id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let session_id = payload.get("session_id").and_then(|v| v.as_str()).unwrap_or_default().to_string();

    // Step params must still match the payload (editStep invalidates pending
    // approvals, this is a second line of defense).
    if let Some(ctx) = &step_ctx {
        let params = auto_plan_cmd::step_params(&ctx.step)?;
        let mismatch: Option<&str> = match kind {
            "git_branch_create" => {
                let p: Result<GitBranchApprovalPayload, _> = serde_json::from_value(payload.clone());
                match p {
                    Ok(p) if Some(p.name.as_str()) == params.branch.as_deref() => None,
                    _ => Some("step_params_changed"),
                }
            }
            "git_commit" => {
                let p: Result<GitCommitApprovalPayload, _> = serde_json::from_value(payload.clone());
                match p {
                    Ok(p) if Some(&p.files) == params.files.as_ref() && Some(p.message.as_str()) == params.message.as_deref() => None,
                    _ => Some("step_params_changed"),
                }
            }
            "git_push" => {
                let p: Result<GitPushApprovalPayload, _> = serde_json::from_value(payload.clone());
                match p {
                    Ok(p) if Some(p.branch.as_str()) == params.branch.as_deref()
                        && p.remote.name.as_deref() == params.remote.as_deref() => None,
                    _ => Some("step_params_changed"),
                }
            }
            "git_pr_create" => {
                let p: Result<GitPrApprovalPayload, _> = serde_json::from_value(payload.clone());
                match p {
                    Ok(p) if Some(p.title.as_str()) == params.title.as_deref()
                        && Some(p.body.as_str()) == params.body.as_deref() => None,
                    _ => Some("step_params_changed"),
                }
            }
            _ => Some("step_params_changed"),
        };
        if let Some(reason) = mismatch {
            return Err(context_changed(
                engine,
                approval,
                Some(ctx),
                reason,
                "The auto-plan step parameters changed after this approval was prepared.",
                now,
            ));
        }
    }

    let workspace = {
        let conn = engine.db.conn();
        match workspaces::get(&conn, &workspace_id).map_err(map_store_error)? {
            Some(w) => w,
            None => {
                return Err(ApiError::with_details(
                    ErrorCode::WorkspaceNotFound,
                    format!("No workspace with id {workspace_id}"),
                    json!({ "workspace_id": workspace_id }),
                ))
            }
        }
    };
    let session_exists = {
        let conn = engine.db.conn();
        sessions::get(&conn, &session_id).map_err(map_store_error)?.is_some()
    };
    if !session_exists {
        return Err(session_not_found(&session_id));
    }

    // ----- action kind + payload parse --------------------------------------
    let action_kind: GitActionKind = match kind {
        "git_branch_create" => GitActionKind::BranchCreate,
        "git_commit" => GitActionKind::Commit,
        "git_push" => GitActionKind::Push,
        "git_pr_create" => GitActionKind::PrCreate,
        other => {
            return Err(ApiError::with_details(
                ErrorCode::Unsupported,
                format!("Approval kind '{other}' is not a git action."),
                json!({ "approval_id": approval.id, "kind": other }),
            ))
        }
    };
    let branch_payload: Option<GitBranchApprovalPayload> = if kind == "git_branch_create" {
        Some(serde_json::from_value(payload.clone()).map_err(|e| ApiError::internal(format!("branch payload: {e}")))?)
    } else {
        None
    };
    let commit_payload: Option<GitCommitApprovalPayload> = if kind == "git_commit" {
        Some(serde_json::from_value(payload.clone()).map_err(|e| ApiError::internal(format!("commit payload: {e}")))?)
    } else {
        None
    };
    let push_payload: Option<GitPushApprovalPayload> = if kind == "git_push" {
        Some(serde_json::from_value(payload.clone()).map_err(|e| ApiError::internal(format!("push payload: {e}")))?)
    } else {
        None
    };
    let pr_payload: Option<GitPrApprovalPayload> = if kind == "git_pr_create" {
        Some(serde_json::from_value(payload.clone()).map_err(|e| ApiError::internal(format!("pr payload: {e}")))?)
    } else {
        None
    };

    // ----- pre-approval context verification (read-only) --------------------
    let snapshot = match git_snapshot(engine, &workspace)? {
        Some(s) => s,
        None => {
            return Err(context_changed(
                engine,
                approval,
                step_ctx.as_ref(),
                "not_a_git_repo",
                "The workspace is no longer a git repository root.",
                now,
            ))
        }
    };

    // Token/connectivity requirements: if GitHub is not connected the approval
    // stays pending (nothing is consumed, no git action is recorded).
    let mut token: Option<String> = None;
    if matches!(action_kind, GitActionKind::Push | GitActionKind::PrCreate) {
        token = Some(require_github_token(engine)?);
    }

    // Context check per kind (before consuming the approval).
    match action_kind {
        GitActionKind::BranchCreate => {
            let p = branch_payload.as_ref().expect("branch payload");
            if snapshot.branch.as_deref() != Some(p.from_branch.as_str()) {
                return Err(context_changed(
                    engine,
                    approval,
                    step_ctx.as_ref(),
                    "branch_changed",
                    &format!(
                        "The current branch changed after the approval was prepared (expected '{}').",
                        p.from_branch
                    ),
                    now,
                ));
            }
            if validate_branch_name(&p.name).is_err() {
                return Err(context_changed(
                    engine,
                    approval,
                    step_ctx.as_ref(),
                    "branch_name_invalid",
                    "The approved branch name is not valid.",
                    now,
                ));
            }
        }
        GitActionKind::Commit => {
            let p = commit_payload.as_ref().expect("commit payload");
            if snapshot.branch.as_deref() != Some(p.branch.as_str()) {
                return Err(context_changed(
                    engine,
                    approval,
                    step_ctx.as_ref(),
                    "branch_changed",
                    &format!("The current branch is no longer '{}'.", p.branch),
                    now,
                ));
            }
            // Only the approved files are compared: an unapproved file is never added
            // (git add -- <approved files>), so it cannot leak into the commit.
            let current_sig = git_status_signature(
                &snapshot
                    .changes
                    .iter()
                    .filter(|c| p.files.iter().any(|f| f == &c.path))
                    .cloned()
                    .collect::<Vec<_>>(),
            );
            let approved_sig = git_status_signature(&p.changes);
            if current_sig != approved_sig {
                return Err(context_changed(
                    engine,
                    approval,
                    step_ctx.as_ref(),
                    "files_changed",
                    "The working tree changes differ from the approved file list; nothing was committed.",
                    now,
                ));
            }
            if p.files.is_empty() {
                return Err(context_changed(
                    engine,
                    approval,
                    step_ctx.as_ref(),
                    "no_files",
                    "The approved file list is empty.",
                    now,
                ));
            }
        }
        GitActionKind::Push => {
            let p = push_payload.as_ref().expect("push payload");
            if snapshot.branch.as_deref() != Some(p.branch.as_str()) {
                return Err(context_changed(
                    engine,
                    approval,
                    step_ctx.as_ref(),
                    "branch_changed",
                    &format!("The current branch is no longer '{}'.", p.branch),
                    now,
                ));
            }
            if snapshot.head_sha.as_deref() != Some(p.commit_sha.as_str()) {
                return Err(context_changed(
                    engine,
                    approval,
                    step_ctx.as_ref(),
                    "commit_sha_changed",
                    "The branch HEAD changed after the push was approved.",
                    now,
                ));
            }
            let repo_ref = require_github_remote(&snapshot)?;
            if Some(&repo_ref.remote_name) != p.remote.name.as_ref()
                || repo_ref.remote.url_sanitized != p.remote.url_sanitized
            {
                return Err(context_changed(
                    engine,
                    approval,
                    step_ctx.as_ref(),
                    "remote_changed",
                    "The workspace git remote changed after the push was approved.",
                    now,
                ));
            }
        }
        GitActionKind::PrCreate => {
            let p = pr_payload.as_ref().expect("pr payload");
            if snapshot.branch.as_deref() != Some(p.head.as_str()) {
                return Err(context_changed(
                    engine,
                    approval,
                    step_ctx.as_ref(),
                    "branch_changed",
                    &format!("The current branch is no longer '{}'.", p.head),
                    now,
                ));
            }
            if snapshot.head_sha.as_deref() != Some(p.commit_sha.as_str()) {
                return Err(context_changed(
                    engine,
                    approval,
                    step_ctx.as_ref(),
                    "commit_sha_changed",
                    "The branch HEAD changed after the pull request was approved.",
                    now,
                ));
            }
        }
    }

    // Blocking GitHub checks that consume the approval when they fail
    // (protected branch / existing PR); transport errors keep it pending.
    if let GitActionKind::Push = action_kind {
        let p = push_payload.as_ref().expect("push payload");
        let token_ref = token.as_deref().expect("push token");
        let repo_ref = require_github_remote(&snapshot)?;
        let api = client(engine);
        let info = api
            .get_repo(token_ref, &repo_ref.owner, &repo_ref.repo)
            .map_err(map_forge_error)?;
        if let Err(blocked) =
            ensure_branch_pushable(engine, token_ref, &repo_ref.owner, &repo_ref.repo, &p.branch, &info.default_branch)
        {
            return block_git_approval(engine, approval, step_ctx.as_ref(), action_kind, &p.branch, &repo_ref, blocked, now);
        }
    }
    if let GitActionKind::PrCreate = action_kind {
        let p = pr_payload.as_ref().expect("pr payload");
        let token_ref = token.as_deref().expect("pr token");
        let repo_ref = require_github_remote(&snapshot)?;
        let api = client(engine);
        let existing = api
            .list_open_prs(token_ref, &repo_ref.owner, &repo_ref.repo, &p.head)
            .map_err(map_forge_error)?;
        if let Some(first) = existing.first() {
            let err = ApiError::with_details(
                ErrorCode::GithubPrExists,
                "An open pull request already exists for this head branch.",
                json!({
                    "existing_pr_number": first.number,
                    "existing_pr_url": first.url,
                    "retryable": false,
                }),
            );
            return block_git_approval(engine, approval, step_ctx.as_ref(), action_kind, &p.head, &repo_ref, err, now);
        }
    }

    // ----- consume the approval (pending -> approved) -----------------------
    let marked = {
        let mut conn = engine.db.conn();
        immediate_transaction(&mut conn, |tx| {
            let changed = approvals::mark_approved(tx, &approval.id, now, LOCAL_USER, None)?;
            if changed {
                if let Some(ctx) = &step_ctx {
                    duyarga_store::repos::auto_plan::set_step_state(tx, &ctx.step.id, "approved", None, None)?;
                    if ctx.plan.state == "proposed" {
                        duyarga_store::repos::auto_plan::update_plan_state(tx, &ctx.plan.id, "in_progress", None, None)?;
                    }
                }
            }
            Ok(changed)
        })
        .map_err(map_write_error)?
    };
    if !marked {
        let current = {
            let conn = engine.db.conn();
            approvals::get(&conn, &approval.id).map_err(map_store_error)?
        }
        .ok_or_else(|| crate::engine::approval_not_found(&approval.id))?;
        return Err(crate::approval_cmd::approval_already_decided(&current));
    }
    if let Some(ctx) = &step_ctx {
        {
            let conn = engine.db.conn();
            let _ = duyarga_store::repos::auto_plan::set_step_state(&conn, &ctx.step.id, "running", None, None);
        }
        engine.emit(Event::AutoPlanUpdated(duyarga_contract::event::AutoPlanUpdatedEvent {
            plan_id: ctx.plan.id.clone(),
        }));
    }

    // ----- execute the git / GitHub operation -------------------------------
    let started_at = now_utc();
    let mut op = match action_kind {
        GitActionKind::BranchCreate => run_branch_create(engine, &workspace, &snapshot, branch_payload.as_ref().expect("branch payload")),
        GitActionKind::Commit => run_commit(engine, &workspace, commit_payload.as_ref().expect("commit payload")),
        GitActionKind::Push => run_push(engine, &workspace, push_payload.as_ref().expect("push payload"), token.as_deref().unwrap_or_default()),
        GitActionKind::PrCreate => run_pr_create(engine, &workspace, &session_id, pr_payload.as_ref().expect("pr payload"), token.as_deref().unwrap_or_default()),
    };
    // Fill common action fields.
    match action_kind {
        GitActionKind::BranchCreate => {
            let p = branch_payload.as_ref().expect("branch payload");
            op.branch = Some(p.name.clone());
            op.remote_name = p.remote.name.clone();
            op.remote_url = p.remote.url_sanitized.clone();
            op.files = None;
        }
        GitActionKind::Commit => {
            let p = commit_payload.as_ref().expect("commit payload");
            op.files = Some(p.files.clone());
            op.branch = Some(p.branch.clone());
            op.remote_name = p.remote.name.clone();
            op.remote_url = p.remote.url_sanitized.clone();
        }
        GitActionKind::Push => {
            let p = push_payload.as_ref().expect("push payload");
            op.branch = Some(p.branch.clone());
            op.remote_name = p.remote.name.clone();
            op.remote_url = p.remote.url_sanitized.clone();
            if op.commit_sha.is_none() && op.status == "succeeded" {
                op.commit_sha = Some(p.commit_sha.clone());
            }
        }
        GitActionKind::PrCreate => {
            let p = pr_payload.as_ref().expect("pr payload");
            op.files = Some(p.files.clone());
            op.branch = Some(p.head.clone());
            op.remote_name = p.remote.name.clone();
            op.remote_url = p.remote.url_sanitized.clone();
            if op.commit_sha.is_none() {
                op.commit_sha = Some(p.commit_sha.clone());
            }
        }
    }
    let finished_at = now_utc();

    let git_action_id = new_id();
    let files_json_owned: Option<String> = op
        .files
        .as_ref()
        .and_then(|files| serde_json::to_string(files).ok());
    let action_row = NewGitActionRow {
        id: &git_action_id,
        session_id: &session_id,
        approval_id: Some(&approval.id),
        kind: action_kind.as_str(),
        status: op.status,
        files_json: files_json_owned.as_deref(),
        branch: op.branch.as_deref(),
        remote: op.remote_name.as_deref(),
        remote_url: op.remote_url.as_deref(),
        commit_sha: op.commit_sha.as_deref(),
        pr_number: op.pr_number.map(|n| n as i64),
        pr_url: op.pr_url.as_deref(),
        output_summary: op.output_summary.as_deref(),
        error_code: op.error_code.as_deref(),
        error_message: op.error_message.as_deref(),
        started_at: &started_at,
        finished_at: Some(&finished_at),
    };

    let pr_id = op.created_pr.as_ref().map(|c| c.id.clone());
    let succeeded = op.status == "succeeded";

    {
        let mut conn = engine.db.conn();
        let action_row_ref = &action_row;
        immediate_transaction(&mut conn, |tx| {
            duyarga_store::repos::git::insert_git_action(tx, action_row_ref)?;
            if let Some(created) = &op.created_pr {
                duyarga_store::repos::git::insert_pr_record(
                    tx,
                    &NewPrRecordRow {
                        id: &created.id,
                        session_id: &session_id,
                        workspace_id: &workspace.id,
                        git_action_id: Some(&git_action_id),
                        number: created.number as i64,
                        url: &created.url,
                        title: &created.title,
                        head_branch: &created.head,
                        base_branch: &created.base,
                        repo_owner: Some(&created.owner),
                        repo_name: Some(&created.repo),
                        remote_name: Some(&created.remote_name),
                        head_sha: Some(&created.head_sha),
                        state: "open",
                        last_ci_status: "unknown",
                    },
                )?;
            }
            if succeeded {
                approvals::mark_executed(tx, &approval.id, &finished_at, "{}")?;
            } else {
                let reason = op.error_code.clone().unwrap_or_else(|| "GIT_ACTION_FAILED".to_string());
                approvals::mark_failed(tx, &approval.id, &finished_at, &reason, "{}")?;
            }
            Ok(())
        })
        .map_err(map_write_error)?;
    }

    // The approval's `result` carries the executed/blocked action DTO.
    let stored_action = {
        let conn = engine.db.conn();
        duyarga_store::repos::git::get_git_action(&conn, &git_action_id).map_err(map_store_error)?
    };
    let result_json = match &stored_action {
        Some(row) => serde_json::to_string(&git_action_to_dto(row)?).map_err(|e| ApiError::internal(e.to_string()))?,
        None => "{}".to_string(),
    };
    {
        let conn = engine.db.conn();
        duyarga_store::repos::approvals::set_result_json(&conn, &approval.id, &result_json).map_err(map_write_error)?;
    }

    emit_git_updated(engine, &workspace.id);

    if succeeded {
        if let Some(ctx) = &step_ctx {
            let summary = op
                .output_summary
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| default_step_summary(action_kind, &op));
            auto_plan_cmd::complete_step_success(
                engine,
                &ctx.plan.id,
                &ctx.step.id,
                Some(&git_action_id),
                &summary,
                &finished_at,
            )?;
            if action_kind == GitActionKind::PrCreate {
                if let Some(pr_id_val) = &pr_id {
                    auto_plan_cmd::run_ci_watch_after_pr(engine, &ctx.plan.id, ctx.step.ord, pr_id_val, &finished_at)?;
                }
            } else {
                auto_plan_cmd::advance_plan_after_step(engine, &ctx.plan.id, &finished_at)?;
            }
        }
        return Ok(GitApprovalOutcome {
            git_action_id,
            pr_id,
            commit_sha: op.commit_sha.clone(),
            pr_number: op.pr_number,
            pr_url: op.pr_url.clone(),
            plan_id,
            step_id,
        });
    }

    // Failure or block: hard stop the plan (no auto retry).
    if let Some(ctx) = &step_ctx {
        let code = op.error_code.clone().unwrap_or_else(|| "GIT_ACTION_FAILED".to_string());
        let error_message = format!(
            "{code}: {}",
            op.error_message.clone().unwrap_or_else(|| "işlem başarısız".to_string())
        );
        let _ = auto_plan_cmd::fail_step_and_stop_plan(
            engine,
            &ctx.plan.id,
            &ctx.step.id,
            Some(&git_action_id),
            &bound_text(&error_message, 1000),
            &finished_at,
        );
    }
    let failure = op.failure.unwrap_or_else(|| {
        ApiError::with_details(
            ErrorCode::GitActionFailed,
            op.error_message.clone().unwrap_or_else(|| "git action failed".to_string()),
            json!({ "approval_id": approval.id, "git_action_id": git_action_id }),
        )
    });
    Err(failure)
}

fn default_step_summary(kind: GitActionKind, op: &OpResult) -> String {
    match kind {
        GitActionKind::BranchCreate => format!(
            "Dal oluşturuldu: {}",
            op.branch.clone().unwrap_or_default()
        ),
        GitActionKind::Commit => format!(
            "Commit oluşturuldu: {}",
            op.commit_sha.clone().unwrap_or_default()
        ),
        GitActionKind::Push => format!(
            "Dal gönderildi: {} ({})",
            op.branch.clone().unwrap_or_default(),
            op.commit_sha.clone().unwrap_or_default()
        ),
        GitActionKind::PrCreate => format!(
            "PR açıldı: #{} {}",
            op.pr_number.unwrap_or(0),
            op.pr_url.clone().unwrap_or_default()
        ),
    }
}

/// Records a blocked approval (protected branch / existing PR): approval
/// `failed`, `git_actions` row `blocked`, auto-plan hard stop, typed error.
fn block_git_approval(
    engine: &Engine,
    approval: &ApprovalRow,
    step_ctx: Option<&auto_plan_cmd::StepContext>,
    kind: GitActionKind,
    branch: &str,
    repo_ref: &GitHubRepoRef,
    error: ApiError,
    now: &str,
) -> Result<GitApprovalOutcome, ApiError> {
    // Consume the pending approval as failed (the decision was made and blocked).
    {
        let conn = engine.db.conn();
        let changed = approvals::mark_failed_from_pending(&conn, &approval.id, now, error.code_str(), "{}")
            .map_err(map_write_error)?;
        if !changed {
            let _ = approvals::invalidate(&conn, &approval.id, now, "not_pending");
        }
    }
    let git_action_id = new_id();
    let error_message = bound_text(&redact(&error.message), 1000);
    {
        let mut conn = engine.db.conn();
        immediate_transaction(&mut conn, |tx| {
            duyarga_store::repos::git::insert_git_action(
                tx,
                &NewGitActionRow {
                    id: &git_action_id,
                    session_id: approval.session_id.as_deref().unwrap_or_default(),
                    approval_id: Some(&approval.id),
                    kind: kind.as_str(),
                    status: "blocked",
                    files_json: None,
                    branch: Some(branch),
                    remote: repo_ref.remote.name.as_deref(),
                    remote_url: repo_ref.remote.url_sanitized.as_deref(),
                    commit_sha: None,
                    pr_number: None,
                    pr_url: None,
                    output_summary: None,
                    error_code: Some(error.code_str()),
                    error_message: Some(&error_message),
                    started_at: now,
                    finished_at: Some(now),
                },
            )?;
            Ok(())
        })
        .map_err(map_write_error)?;
    }
    let stored = {
        let conn = engine.db.conn();
        duyarga_store::repos::git::get_git_action(&conn, &git_action_id).map_err(map_store_error)?
    };
    if let Some(row) = &stored {
        let result_json = serde_json::to_string(&git_action_to_dto(row)?).map_err(|e| ApiError::internal(e.to_string()))?;
        let conn = engine.db.conn();
        duyarga_store::repos::approvals::set_result_json(&conn, &approval.id, &result_json).map_err(map_write_error)?;
    }
    if let Some(ctx) = step_ctx {
        let _ = auto_plan_cmd::fail_step_and_stop_plan(
            engine,
            &ctx.plan.id,
            &ctx.step.id,
            Some(&git_action_id),
            &format!("{}: {}", error.code_str(), error_message),
            now,
        );
    }
    if let Some(workspace_id) = approval_workspace_id_from_payload(approval) {
        emit_git_updated(engine, &workspace_id);
    }
    Err(error)
}

fn approval_workspace_id_from_payload(approval: &ApprovalRow) -> Option<String> {
    serde_json::from_str::<Value>(&approval.payload_json)
        .ok()
        .and_then(|v| v.get("workspace_id").and_then(|w| w.as_str()).map(|s| s.to_string()))
}

// ----- individual operations ------------------------------------------------

fn run_branch_create(
    engine: &Engine,
    workspace: &WorkspaceRow,
    snapshot: &GitSnapshot,
    payload: &GitBranchApprovalPayload,
) -> OpResult {
    let result = match run_git(
        engine,
        &snapshot.workspace_root,
        switch_create_args(&payload.name),
        GIT_MUTATION_TIMEOUT_SECS,
        None,
    ) {
        Ok(r) => r,
        Err(err) => return OpResult::failed("failed", ErrorCode::GitActionFailed, err),
    };
    if result.success {
        let mut op = OpResult::success();
        op.output_summary = Some(output_summary_of(&result, None));
        op
    } else {
        let (message, summary) = masked_git_failure(&result, None);
        let err = ApiError::with_details(
            ErrorCode::GitActionFailed,
            format!("git switch -c failed: {message}"),
            json!({ "reason": "branch_create_failed", "workspace_id": workspace.id, "exit_code": result.exit_code }),
        );
        let mut op = OpResult::failed("failed", ErrorCode::GitActionFailed, err);
        op.output_summary = Some(summary);
        op
    }
}

fn run_commit(engine: &Engine, workspace: &WorkspaceRow, payload: &GitCommitApprovalPayload) -> OpResult {
    // 1) Explicit add of the approved file list only.
    let add = match run_git(
        engine,
        Path::new(&workspace.path),
        gitcli::add_args(&payload.files),
        GIT_MUTATION_TIMEOUT_SECS,
        None,
    ) {
        Ok(r) => r,
        Err(err) => return OpResult::failed("failed", ErrorCode::GitActionFailed, err),
    };
    if !add.success {
        let (message, summary) = masked_git_failure(&add, None);
        let err = ApiError::with_details(
            ErrorCode::GitActionFailed,
            format!("git add failed: {message}"),
            json!({ "reason": "add_failed", "workspace_id": workspace.id, "exit_code": add.exit_code }),
        );
        let mut op = OpResult::failed("failed", ErrorCode::GitActionFailed, err);
        op.output_summary = Some(summary);
        return op;
    }
    // 2) Commit with the message file (hooks run, no --no-verify).
    let message_file = match write_commit_message_file(&payload.message) {
        Ok(path) => path,
        Err(err) => return OpResult::failed("failed", ErrorCode::GitActionFailed, err),
    };
    let commit = run_git(
        engine,
        Path::new(&workspace.path),
        commit_args(&message_file),
        GIT_MUTATION_TIMEOUT_SECS,
        None,
    );
    let _ = std::fs::remove_file(&message_file);
    let commit = match commit {
        Ok(r) => r,
        Err(err) => return OpResult::failed("failed", ErrorCode::GitActionFailed, err),
    };
    if !commit.success {
        let (message, summary) = masked_git_failure(&commit, None);
        let combined = format!("{} {}", commit.stdout, commit.stderr).to_ascii_lowercase();
        let (code, reason) = if combined.contains("nothing to commit") || combined.contains("no changes added to commit") {
            (ErrorCode::GitNothingToCommit, "nothing_to_commit")
        } else {
            (ErrorCode::GitCommitFailed, "commit_failed")
        };
        let err = ApiError::with_details(
            code,
            format!("git commit failed: {message}"),
            json!({ "reason": reason, "workspace_id": workspace.id, "exit_code": commit.exit_code }),
        );
        let mut op = OpResult::failed("failed", code, err);
        op.output_summary = Some(summary);
        return op;
    }
    let head = run_git(engine, Path::new(&workspace.path), gitcli::head_sha_args(), GIT_READ_TIMEOUT_SECS, None);
    let commit_sha = match head {
        Ok(r) if r.success => Some(stdout_trim(&r)),
        _ => None,
    };
    let mut op = OpResult::success();
    op.commit_sha = commit_sha;
    op.output_summary = Some(output_summary_of(&commit, None));
    op
}

fn run_push(
    engine: &Engine,
    workspace: &WorkspaceRow,
    payload: &GitPushApprovalPayload,
    token: &str,
) -> OpResult {
    let remote = payload
        .remote
        .name
        .clone()
        .unwrap_or_else(|| "origin".to_string());
    // S2-02: while the one-shot GIT_ASKPASS helper/token file exists, the push
    // runs with a fresh EMPTY `core.hooksPath` so a repo-controlled `pre-push`
    // hook cannot run or read the helper. Commit/branch hooks are unchanged.
    let hooks = match gitcli::create_empty_hooks_dir() {
        Ok(h) => h,
        Err(err) => {
            return OpResult::failed(
                "failed",
                ErrorCode::GitActionFailed,
                ApiError::with_details(
                    ErrorCode::GitActionFailed,
                    err.message,
                    json!({ "reason": "git_io", "retryable": false }),
                ),
            )
        }
    };
    let result = match run_git(
        engine,
        Path::new(&workspace.path),
        gitcli::push_args_with_hooks_dir(&remote, &payload.branch, &hooks.dir),
        GIT_PUSH_TIMEOUT_SECS,
        Some(token.to_string()),
    ) {
        Ok(r) => r,
        Err(err) => return OpResult::failed("failed", ErrorCode::GitActionFailed, err),
    };
    drop(hooks);
    let summary = output_summary_of(&result, Some(token));
    if result.success {
        let mut op = OpResult::success();
        op.output_summary = Some(summary);
        op
    } else {
        let (message, _) = masked_git_failure(&result, Some(token));
        let err = ApiError::with_details(
            ErrorCode::GitPushFailed,
            format!("git push failed: {message}"),
            json!({ "reason": "push_failed", "workspace_id": workspace.id, "exit_code": result.exit_code, "retryable": false }),
        );
        let mut op = OpResult::failed("failed", ErrorCode::GitPushFailed, err);
        op.output_summary = Some(summary);
        op
    }
}

fn run_pr_create(
    engine: &Engine,
    _workspace: &WorkspaceRow,
    _session_id: &str,
    payload: &GitPrApprovalPayload,
    token: &str,
) -> OpResult {
    let owner = payload.remote.owner.clone().unwrap_or_default();
    let repo = payload.remote.repo.clone().unwrap_or_default();
    let api = client(engine);
    let created = match api.create_pr(
        token,
        &owner,
        &repo,
        &CreatePrRequest {
            title: payload.title.clone(),
            head: payload.head.clone(),
            base: payload.base.clone(),
            body: payload.body.clone(),
        },
    ) {
        Ok(c) => c,
        Err(err) => {
            let api_err = map_forge_error(err);
            let code = api_err.code;
            let mut op = OpResult::failed("failed", code, api_err);
            op.pr_url = None;
            return op;
        }
    };
    let head_sha = created.head_sha.clone().unwrap_or_else(|| payload.commit_sha.clone());
    let pr_id = new_id();
    let mut op = OpResult::success();
    op.pr_number = Some(created.number);
    op.pr_url = Some(created.url.clone());
    op.commit_sha = Some(head_sha.clone());
    op.output_summary = Some(bound_text(
        &format!(
            "PR #{} açıldı: {} ({} -> {}, {})",
            created.number, created.url, payload.head, payload.base, head_sha
        ),
        500,
    ));
    op.created_pr = Some(CreatedPrRecord {
        id: pr_id,
        number: created.number,
        url: created.url,
        title: payload.title.clone(),
        head: payload.head.clone(),
        base: payload.base.clone(),
        owner,
        repo,
        remote_name: payload.remote.name.clone().unwrap_or_else(|| "origin".to_string()),
        head_sha,
    });
    op
}
