//! GitHub REST + OAuth device-flow client (architecture §6.5; endpoints in
//! §5.9). Every HTTP call goes through the injectable `GitHubTransport`
//! boundary; the production `ReqwestGitHubTransport` is the only reqwest user
//! and reaches only `https://api.github.com/...` and the two
//! `https://github.com/login/*` endpoints (HTTPS, redirects off, 20 s timeout,
//! 1 MiB body bound, `User-Agent: Duyarga/<version>`, `Accept:
//! application/vnd.github+json`, `X-GitHub-Api-Version: 2022-11-28`).
//!
//! Tokens travel only in the `Authorization: Bearer` header of API calls and
//! are never placed in URLs, errors or stdout; error messages are redacted.

use crate::error::{ForgeError, ForgeErrorKind};
use crate::redact::redact_with_secret;
use serde_json::{json, Value};
use std::io::Read;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const API_BASE: &str = "https://api.github.com";
pub const API_HOST: &str = "api.github.com";
pub const GITHUB_HOST: &str = "github.com";
pub const DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
pub const ACCESS_TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
pub const API_VERSION: &str = "2022-11-28";
pub const USER_AGENT: &str = concat!("Duyarga/", env!("CARGO_PKG_VERSION"));
/// Hosts the forge HTTP client may ever contact.
pub const ALLOWED_HOSTS: &[&str] = &[API_HOST, GITHUB_HOST];
pub const REQUEST_TIMEOUT_SECS: u64 = 20;
pub const CONNECT_TIMEOUT_SECS: u64 = 5;
pub const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
pub const DEVICE_CODE_SCOPE: &str = "repo";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
}

impl HttpMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
        }
    }
}

/// One outbound GitHub request. Headers are complete as built by `GitHubClient`
/// (the production transport adds none).
#[derive(Debug, Clone, PartialEq)]
pub struct GitHubHttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub content_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GitHubHttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitHubTransportErrorKind {
    Network,
    Timeout,
    Io,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GitHubTransportError {
    pub kind: GitHubTransportErrorKind,
    pub message: String,
}

impl GitHubTransportError {
    pub fn new(kind: GitHubTransportErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// Injectable HTTP transport for GitHub (tests script responses and inspect
/// every request; no socket is opened).
pub trait GitHubTransport: Send + Sync {
    fn send(&self, request: &GitHubHttpRequest) -> Result<GitHubHttpResponse, GitHubTransportError>;
}

/// Injectable millisecond clock (device-flow interval / expiry checks).
pub trait ForgeClock: Send + Sync {
    fn now_ms(&self) -> u64;
}

/// Production wall clock (Unix epoch milliseconds).
pub struct SystemClock;

impl ForgeClock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// True when `url` is one of the allowed GitHub endpoints (HTTPS only):
/// anything under `api.github.com`, or the two `github.com/login/*` endpoints.
pub fn is_allowed_github_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let (host, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if host == API_HOST {
        return true;
    }
    if host == GITHUB_HOST {
        let path_only = path.split(['?', '#']).next().unwrap_or(path);
        return path_only == "/login/device/code" || path_only == "/login/oauth/access_token";
    }
    false
}

fn percent_encode(component: &str) -> String {
    let mut out = String::with_capacity(component.len());
    for byte in component.as_bytes() {
        let c = *byte as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~') {
            out.push(c);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

fn form_encode(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

// ---------------------------------------------------------------------------
// Response shapes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceFlowStartResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u32,
    pub interval: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceTokenPoll {
    Pending,
    SlowDown,
    Authorized {
        access_token: String,
        refresh_token: Option<String>,
    },
    Expired,
    Denied,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubUser {
    pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubRepoInfo {
    pub default_branch: String,
    pub can_push: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectionStatus {
    /// 200: the branch has protection rules.
    Protected,
    /// 404: GitHub answered "Branch not protected".
    NotProtected,
    /// 403: the token cannot read protection (treated as protected for the default branch).
    Forbidden,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPrRef {
    pub number: u32,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatePrRequest {
    pub title: String,
    pub head: String,
    pub base: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedPr {
    pub number: u32,
    pub url: String,
    pub head_sha: Option<String>,
}

fn transport_error(err: GitHubTransportError) -> ForgeError {
    match err.kind {
        GitHubTransportErrorKind::Timeout => {
            ForgeError::with_reason(ForgeErrorKind::ApiError, err.message, "timeout").retryable(true)
        }
        _ => ForgeError::with_reason(ForgeErrorKind::ApiError, err.message, "network").retryable(true),
    }
}

fn status_error(status: u16, body: &Value, token: Option<&str>, what: &str) -> ForgeError {
    let message = body
        .get("message")
        .and_then(|m| m.as_str())
        .map(|m| crate::redact::bound_text(&redact_with_secret(m, token), 300))
        .unwrap_or_else(|| format!("{what} failed"));
    if status == 401 || status == 403 {
        ForgeError::http(
            ForgeErrorKind::AuthFailed,
            format!("GitHub rejected the credential ({what}, HTTP {status}): {message}"),
            status,
        )
    } else {
        ForgeError::http(
            ForgeErrorKind::ApiError,
            format!("GitHub answered HTTP {status} ({what}): {message}"),
            status,
        )
    }
}

fn parse_json_body(body: &[u8], token: Option<&str>, what: &str) -> Result<Value, ForgeError> {
    serde_json::from_slice::<Value>(body).map_err(|e| {
        ForgeError::with_reason(
            ForgeErrorKind::ApiError,
            format!(
                "GitHub returned a malformed JSON body ({what}): {}",
                crate::redact::bound_text(&redact_with_secret(&e.to_string(), token), 200)
            ),
            "bad_response",
        )
    })
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

pub struct GitHubClient<'a> {
    transport: &'a dyn GitHubTransport,
}

impl<'a> GitHubClient<'a> {
    pub fn new(transport: &'a dyn GitHubTransport) -> Self {
        Self { transport }
    }

    fn request(
        &self,
        method: HttpMethod,
        url: &str,
        token: Option<&str>,
        accept: &str,
        body: Option<(&str, Vec<u8>)>,
    ) -> Result<(u16, Value), ForgeError> {
        if !is_allowed_github_url(url) {
            return Err(ForgeError::with_reason(
                ForgeErrorKind::ApiError,
                "refusing to call a URL outside the GitHub allowlist",
                "url_not_allowed",
            ));
        }
        let mut headers = vec![
            ("Accept".to_string(), accept.to_string()),
            ("User-Agent".to_string(), USER_AGENT.to_string()),
            ("X-GitHub-Api-Version".to_string(), API_VERSION.to_string()),
        ];
        // The token header is only ever attached to `api.github.com` calls.
        if let Some(token) = token {
            if url.starts_with("https://api.github.com/") {
                headers.push(("Authorization".to_string(), format!("Bearer {token}")));
            }
        }
        let (content_type, bytes) = match body {
            Some((ct, bytes)) => (Some(ct.to_string()), Some(bytes)),
            None => (None, None),
        };
        let request = GitHubHttpRequest {
            method,
            url: url.to_string(),
            headers,
            body: bytes,
            content_type,
        };
        let response = self.transport.send(&request).map_err(transport_error)?;
        let value = if response.body.is_empty() {
            Value::Null
        } else {
            parse_json_body(&response.body, token, "response")?
        };
        Ok((response.status, value))
    }

    fn get_api(&self, token: &str, url: &str) -> Result<(u16, Value), ForgeError> {
        self.request(
            HttpMethod::Get,
            url,
            Some(token),
            "application/vnd.github+json",
            None,
        )
    }

    /// `POST https://github.com/login/device/code`
    pub fn start_device_flow(&self, client_id: &str) -> Result<DeviceFlowStartResponse, ForgeError> {
        let body = form_encode(&[("client_id", client_id), ("scope", DEVICE_CODE_SCOPE)]);
        let (status, value) = self.request(
            HttpMethod::Post,
            DEVICE_CODE_URL,
            None,
            "application/json",
            Some(("application/x-www-form-urlencoded", body.into_bytes())),
        )?;
        if status != 200 {
            return Err(status_error(status, &value, None, "device code request"));
        }
        if let Some(err) = value.get("error").and_then(|v| v.as_str()) {
            let desc = value
                .get("error_description")
                .and_then(|v| v.as_str())
                .unwrap_or(err);
            return Err(ForgeError::with_reason(
                ForgeErrorKind::ApiError,
                format!("GitHub device flow could not start: {}", crate::redact::bound_text(desc, 200)),
                "device_flow_start",
            ));
        }
        let device_code = value
            .get("device_code")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let user_code = value
            .get("user_code")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let verification_uri = value
            .get("verification_uri")
            .and_then(|v| v.as_str())
            .unwrap_or("https://github.com/login/device")
            .to_string();
        let expires_in = value.get("expires_in").and_then(|v| v.as_u64()).unwrap_or(900) as u32;
        let interval = value.get("interval").and_then(|v| v.as_u64()).unwrap_or(5) as u32;
        if device_code.is_empty() || user_code.is_empty() {
            return Err(ForgeError::with_reason(
                ForgeErrorKind::ApiError,
                "GitHub device flow response is missing the device code or user code",
                "bad_response",
            ));
        }
        Ok(DeviceFlowStartResponse {
            device_code,
            user_code,
            verification_uri,
            expires_in,
            interval: interval.max(1),
        })
    }

    /// `POST https://github.com/login/oauth/access_token` (device grant poll).
    pub fn poll_device_token(
        &self,
        client_id: &str,
        device_code: &str,
    ) -> Result<DeviceTokenPoll, ForgeError> {
        let body = form_encode(&[
            ("client_id", client_id),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ]);
        let (status, value) = self.request(
            HttpMethod::Post,
            ACCESS_TOKEN_URL,
            None,
            "application/json",
            Some(("application/x-www-form-urlencoded", body.into_bytes())),
        )?;
        if status != 200 {
            return Err(status_error(status, &value, None, "device token poll"));
        }
        if let Some(err) = value.get("error").and_then(|v| v.as_str()) {
            return Ok(match err {
                "authorization_pending" => DeviceTokenPoll::Pending,
                "slow_down" => DeviceTokenPoll::SlowDown,
                "expired_token" => DeviceTokenPoll::Expired,
                "access_denied" => DeviceTokenPoll::Denied,
                other => DeviceTokenPoll::Error(other.to_string()),
            });
        }
        if let Some(token) = value
            .get("access_token")
            .and_then(|v| v.as_str())
            .filter(|t| !t.is_empty())
        {
            let refresh_token = value
                .get("refresh_token")
                .and_then(|v| v.as_str())
                .filter(|t| !t.is_empty())
                .map(|t| t.to_string());
            return Ok(DeviceTokenPoll::Authorized {
                access_token: token.to_string(),
                refresh_token,
            });
        }
        Ok(DeviceTokenPoll::Error("missing_access_token".to_string()))
    }

    /// `GET /user` (PAT / device token validation + login).
    pub fn get_user(&self, token: &str) -> Result<GitHubUser, ForgeError> {
        let (status, value) = self.get_api(token, &format!("{API_BASE}/user"))?;
        if status != 200 {
            return Err(status_error(status, &value, Some(token), "GET /user"));
        }
        let login = value
            .get("login")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        if login.is_empty() {
            return Err(ForgeError::with_reason(
                ForgeErrorKind::ApiError,
                "GitHub /user response is missing the login",
                "bad_response",
            ));
        }
        Ok(GitHubUser { login })
    }

    /// `GET /repos/{owner}/{repo}` (validates owner/repo, default branch, push permission).
    pub fn get_repo(&self, token: &str, owner: &str, repo: &str) -> Result<GitHubRepoInfo, ForgeError> {
        let url = format!(
            "{API_BASE}/repos/{}/{}",
            percent_encode(owner),
            percent_encode(repo)
        );
        let (status, value) = self.get_api(token, &url)?;
        if status != 200 {
            if status == 404 {
                return Err(ForgeError::http(
                    ForgeErrorKind::ApiError,
                    format!("GitHub repository {owner}/{repo} was not found or the token cannot access it (HTTP 404)."),
                    404,
                ));
            }
            return Err(status_error(status, &value, Some(token), "GET /repos"));
        }
        let default_branch = value
            .get("default_branch")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ForgeError::with_reason(
                    ForgeErrorKind::ApiError,
                    "GitHub repository response is missing default_branch",
                    "bad_response",
                )
            })?
            .to_string();
        let can_push = value
            .get("permissions")
            .and_then(|p| p.get("push"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        Ok(GitHubRepoInfo {
            default_branch,
            can_push,
        })
    }

    /// `GET /repos/{owner}/{repo}/branches/{branch}/protection`.
    pub fn branch_protection(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        branch: &str,
    ) -> Result<ProtectionStatus, ForgeError> {
        let url = format!(
            "{API_BASE}/repos/{}/{}/branches/{}/protection",
            percent_encode(owner),
            percent_encode(repo),
            percent_encode(branch)
        );
        let (status, value) = self.get_api(token, &url)?;
        Ok(match status {
            200 => ProtectionStatus::Protected,
            404 => ProtectionStatus::NotProtected,
            403 => ProtectionStatus::Forbidden,
            401 => {
                return Err(status_error(status, &value, Some(token), "branch protection"));
            }
            other => {
                return Err(status_error(other, &value, Some(token), "branch protection"));
            }
        })
    }

    /// `GET /repos/{owner}/{repo}/pulls?head={owner}:{head}&state=open`
    pub fn list_open_prs(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        head: &str,
    ) -> Result<Vec<OpenPrRef>, ForgeError> {
        let url = format!(
            "{API_BASE}/repos/{}/{}/pulls?head={}&state=open&per_page=100",
            percent_encode(owner),
            percent_encode(repo),
            percent_encode(&format!("{owner}:{head}"))
        );
        let (status, value) = self.get_api(token, &url)?;
        if status != 200 {
            return Err(status_error(status, &value, Some(token), "GET /pulls"));
        }
        let mut out = Vec::new();
        if let Some(items) = value.as_array() {
            for item in items {
                let number = item.get("number").and_then(|n| n.as_u64()).unwrap_or(0) as u32;
                let url = item
                    .get("html_url")
                    .and_then(|u| u.as_str())
                    .unwrap_or_default()
                    .to_string();
                if number > 0 && !url.is_empty() {
                    out.push(OpenPrRef { number, url });
                }
            }
        }
        Ok(out)
    }

    /// `POST /repos/{owner}/{repo}/pulls`
    pub fn create_pr(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        request: &CreatePrRequest,
    ) -> Result<CreatedPr, ForgeError> {
        let url = format!(
            "{API_BASE}/repos/{}/{}/pulls",
            percent_encode(owner),
            percent_encode(repo)
        );
        let payload = json!({
            "title": request.title,
            "head": request.head,
            "base": request.base,
            "body": request.body,
            "draft": false,
        });
        let bytes = serde_json::to_vec(&payload)
            .map_err(|e| ForgeError::new(ForgeErrorKind::ApiError, format!("pr payload: {e}")))?;
        let (status, value) = self.request(
            HttpMethod::Post,
            &url,
            Some(token),
            "application/vnd.github+json",
            Some(("application/json", bytes)),
        )?;
        if status != 201 && status != 200 {
            if status == 422 {
                let message = value
                    .get("errors")
                    .and_then(|e| e.as_array())
                    .and_then(|arr| arr.iter().find_map(|e| e.get("message").and_then(|m| m.as_str())))
                    .or_else(|| value.get("message").and_then(|m| m.as_str()))
                    .unwrap_or("");
                if message.to_ascii_lowercase().contains("already exists") {
                    return Err(ForgeError::with_reason(
                        ForgeErrorKind::PrExists,
                        "A pull request for this head branch already exists.",
                        "pull_request_exists",
                    ));
                }
            }
            return Err(status_error(status, &value, Some(token), "POST /pulls"));
        }
        let number = value.get("number").and_then(|n| n.as_u64()).unwrap_or(0) as u32;
        let pr_url = value
            .get("html_url")
            .and_then(|u| u.as_str())
            .unwrap_or_default()
            .to_string();
        if number == 0 || pr_url.is_empty() {
            return Err(ForgeError::with_reason(
                ForgeErrorKind::ApiError,
                "GitHub pull request response is missing number or html_url",
                "bad_response",
            ));
        }
        let head_sha = value
            .get("head")
            .and_then(|h| h.get("sha"))
            .and_then(|s| s.as_str())
            .map(|s| s.to_string());
        Ok(CreatedPr {
            number,
            url: pr_url,
            head_sha,
        })
    }

    /// CI checks of a commit: `check-runs`, then legacy `status`, then
    /// `actions/runs?head_sha=<sha>` (architecture §6.5; first non-empty wins).
    pub fn fetch_ci_checks(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        sha: &str,
    ) -> Result<Vec<crate::ci::RawCheck>, ForgeError> {
        // 1) Check runs.
        let check_runs_url = format!(
            "{API_BASE}/repos/{}/{}/commits/{}/check-runs?per_page=100",
            percent_encode(owner),
            percent_encode(repo),
            percent_encode(sha)
        );
        let (status, value) = self.get_api(token, &check_runs_url)?;
        if status != 200 {
            return Err(status_error(status, &value, Some(token), "GET /commits/check-runs"));
        }
        let mut checks = Vec::new();
        if let Some(runs) = value.get("check_runs").and_then(|r| r.as_array()) {
            for run in runs {
                let name = run.get("name").and_then(|n| n.as_str()).unwrap_or("check").to_string();
                let status = run.get("status").and_then(|s| s.as_str()).map(|s| s.to_string());
                let conclusion = run.get("conclusion").and_then(|c| c.as_str()).map(|c| c.to_string());
                let url = run.get("details_url").and_then(|u| u.as_str()).map(|u| u.to_string());
                let summary = run
                    .get("output")
                    .and_then(|o| {
                        o.get("summary")
                            .and_then(|s| s.as_str())
                            .or_else(|| o.get("title").and_then(|s| s.as_str()))
                    })
                    .map(|s| s.to_string());
                checks.push(crate::ci::RawCheck {
                    name,
                    status,
                    conclusion,
                    url,
                    summary,
                    source: crate::ci::CiSource::CheckRun,
                });
            }
        }
        if !checks.is_empty() {
            return Ok(checks);
        }

        // 2) Legacy commit statuses.
        let status_url = format!(
            "{API_BASE}/repos/{}/{}/commits/{}/status",
            percent_encode(owner),
            percent_encode(repo),
            percent_encode(sha)
        );
        let (status, value) = self.get_api(token, &status_url)?;
        if status != 200 {
            return Err(status_error(status, &value, Some(token), "GET /commits/status"));
        }
        let mut statuses = Vec::new();
        if let Some(items) = value.get("statuses").and_then(|s| s.as_array()) {
            for item in items {
                let context = item
                    .get("context")
                    .and_then(|c| c.as_str())
                    .unwrap_or("status")
                    .to_string();
                let state = item.get("state").and_then(|s| s.as_str()).unwrap_or("pending");
                let (status_field, conclusion) = match state {
                    "success" => (Some("completed".to_string()), Some("success".to_string())),
                    "failure" => (Some("completed".to_string()), Some("failure".to_string())),
                    "error" => (Some("completed".to_string()), Some("failure".to_string())),
                    _ => (Some("pending".to_string()), None),
                };
                let url = item.get("target_url").and_then(|u| u.as_str()).map(|u| u.to_string());
                let summary = item
                    .get("description")
                    .and_then(|d| d.as_str())
                    .map(|d| d.to_string());
                statuses.push(crate::ci::RawCheck {
                    name: context,
                    status: status_field,
                    conclusion,
                    url,
                    summary,
                    source: crate::ci::CiSource::Status,
                });
            }
        }
        if !statuses.is_empty() {
            return Ok(statuses);
        }

        // 3) Actions workflow runs for the head SHA.
        let runs_url = format!(
            "{API_BASE}/repos/{}/{}/actions/runs?head_sha={}&per_page=100",
            percent_encode(owner),
            percent_encode(repo),
            percent_encode(sha)
        );
        let (status, value) = self.get_api(token, &runs_url)?;
        if status != 200 {
            return Err(status_error(status, &value, Some(token), "GET /actions/runs"));
        }
        let mut runs_out = Vec::new();
        if let Some(runs) = value.get("workflow_runs").and_then(|r| r.as_array()) {
            for run in runs {
                let name = run
                    .get("name")
                    .and_then(|n| n.as_str())
                    .or_else(|| run.get("display_title").and_then(|n| n.as_str()))
                    .unwrap_or("workflow")
                    .to_string();
                let status = run.get("status").and_then(|s| s.as_str()).map(|s| s.to_string());
                let conclusion = run.get("conclusion").and_then(|c| c.as_str()).map(|c| c.to_string());
                let url = run.get("html_url").and_then(|u| u.as_str()).map(|u| u.to_string());
                runs_out.push(crate::ci::RawCheck {
                    name,
                    status,
                    conclusion,
                    url,
                    summary: None,
                    source: crate::ci::CiSource::WorkflowRun,
                });
            }
        }
        Ok(runs_out)
    }
}

// ---------------------------------------------------------------------------
// Production transport (the only reqwest user outside knowledge/ai/active/packages)
// ---------------------------------------------------------------------------

/// Production `GitHubTransport`: blocking reqwest with rustls, HTTPS only,
/// allowlisted hosts only, redirects disabled, 20 s timeout, 1 MiB body bound.
pub struct ReqwestGitHubTransport {
    client: reqwest::blocking::Client,
}

impl ReqwestGitHubTransport {
    pub fn new() -> Result<Self, ForgeError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| {
                ForgeError::with_reason(
                    ForgeErrorKind::ApiError,
                    format!("github http client: {e}"),
                    "network",
                )
                .retryable(true)
            })?;
        Ok(Self { client })
    }

    fn execute(&self, request: &GitHubHttpRequest) -> Result<GitHubHttpResponse, GitHubTransportError> {
        if !is_allowed_github_url(&request.url) {
            return Err(GitHubTransportError::new(
                GitHubTransportErrorKind::Io,
                "refusing to call a URL outside the GitHub allowlist",
            ));
        }
        let mut builder = match request.method {
            HttpMethod::Get => self.client.get(&request.url),
            HttpMethod::Post => self.client.post(&request.url),
        };
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if let Some(content_type) = &request.content_type {
            builder = builder.header("Content-Type", content_type);
        }
        if let Some(body) = &request.body {
            builder = builder.body(body.clone());
        }
        let mut response = builder.send().map_err(|e| {
            let kind = if e.is_timeout() {
                GitHubTransportErrorKind::Timeout
            } else {
                GitHubTransportErrorKind::Network
            };
            GitHubTransportError::new(kind, format!("github request failed: {e}"))
        })?;
        let status = response.status().as_u16();
        if let Some(len) = response.content_length() {
            if len > MAX_RESPONSE_BYTES as u64 {
                return Err(GitHubTransportError::new(
                    GitHubTransportErrorKind::Io,
                    "github response exceeds the 1 MiB bound",
                ));
            }
        }
        let mut body = Vec::new();
        let mut limited = response.by_ref().take((MAX_RESPONSE_BYTES + 1) as u64);
        limited.read_to_end(&mut body).map_err(|e| {
            GitHubTransportError::new(GitHubTransportErrorKind::Network, format!("github read failed: {e}"))
        })?;
        if body.len() > MAX_RESPONSE_BYTES {
            return Err(GitHubTransportError::new(
                GitHubTransportErrorKind::Io,
                "github response exceeds the 1 MiB bound",
            ));
        }
        Ok(GitHubHttpResponse { status, body })
    }
}

impl GitHubTransport for ReqwestGitHubTransport {
    fn send(&self, request: &GitHubHttpRequest) -> Result<GitHubHttpResponse, GitHubTransportError> {
        self.execute(request)
    }
}

/// Always fails with a network error (fallback when the HTTP client cannot be built).
pub struct UnavailableGitHubTransport;

impl GitHubTransport for UnavailableGitHubTransport {
    fn send(&self, _request: &GitHubHttpRequest) -> Result<GitHubHttpResponse, GitHubTransportError> {
        Err(GitHubTransportError::new(
            GitHubTransportErrorKind::Network,
            "GitHub client is unavailable in this environment",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_allowlist_is_exactly_two_github_hosts_with_https() {
        assert!(is_allowed_github_url("https://api.github.com/user"));
        assert!(is_allowed_github_url("https://api.github.com/repos/o/r/pulls"));
        assert!(is_allowed_github_url("https://github.com/login/device/code"));
        assert!(is_allowed_github_url("https://github.com/login/oauth/access_token"));
        assert!(!is_allowed_github_url("http://api.github.com/user"));
        assert!(!is_allowed_github_url("https://evil.example/api.github.com/user"));
        assert!(!is_allowed_github_url("https://api.github.com.evil.example/user"));
        assert!(!is_allowed_github_url("https://github.com/talhayksk/duyarga"));
        assert!(!is_allowed_github_url("https://github.com/login/device/code/extra"));
        assert!(!is_allowed_github_url("https://api.github.com:444/user"));
        assert_eq!(ALLOWED_HOSTS, &["api.github.com", "github.com"]);
    }

    #[test]
    fn percent_encode_and_form_encode_are_strict() {
        assert_eq!(percent_encode("feature/x y"), "feature%2Fx%20y");
        assert_eq!(form_encode(&[("a", "b c")]), "a=b%20c");
    }
}
