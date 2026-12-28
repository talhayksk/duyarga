//! Error type shared by the forge boundary. The core maps every kind onto a
//! stable contract `ErrorCode`; messages are English diagnostics and never
//! contain credentials.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgeErrorKind {
    /// No GitHub token is stored (`GITHUB_NOT_CONNECTED`).
    NotConnected,
    /// GitHub rejected the credential (HTTP 401/403) (`GITHUB_AUTH_FAILED`).
    AuthFailed,
    /// The device flow needs a configured client id (`GITHUB_APP_NOT_CONFIGURED`).
    AppNotConfigured,
    /// GitHub could not be reached or answered unexpectedly (`GITHUB_API_ERROR`).
    ApiError,
    /// Branch is the default branch or protected (`GITHUB_PROTECTED_BRANCH`).
    ProtectedBranch,
    /// An open PR already exists for the head branch (`GITHUB_PR_EXISTS`).
    PrExists,
    /// Not a git repository (toplevel mismatch) or `git` is unavailable (`NOT_A_GIT_REPO`).
    NotAGitRepo,
    /// Branch name fails the safe branch-name rule (`GIT_BRANCH_INVALID`).
    BranchInvalid,
    /// `git commit` failed (`GIT_COMMIT_FAILED`).
    CommitFailed,
    /// `git push` failed (`GIT_PUSH_FAILED`).
    PushFailed,
    /// Nothing to commit (`GIT_NOTHING_TO_COMMIT`).
    NothingToCommit,
    /// Any other git action failure (`GIT_ACTION_FAILED`).
    ActionFailed,
    /// Invalid caller parameter (`INVALID_PARAMS`).
    InvalidParams,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForgeError {
    pub kind: ForgeErrorKind,
    pub message: String,
    /// HTTP status when the failure came from a GitHub response.
    pub status: Option<u16>,
    /// Short machine reason (`network`, `timeout`, `bad_response`, `git_not_found`, ...).
    pub reason: Option<String>,
    pub retryable: bool,
}

impl ForgeError {
    pub fn new(kind: ForgeErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            status: None,
            reason: None,
            retryable: false,
        }
    }

    pub fn with_reason(kind: ForgeErrorKind, message: impl Into<String>, reason: &str) -> Self {
        Self {
            kind,
            message: message.into(),
            status: None,
            reason: Some(reason.to_string()),
            retryable: false,
        }
    }

    pub fn http(kind: ForgeErrorKind, message: impl Into<String>, status: u16) -> Self {
        Self {
            kind,
            message: message.into(),
            status: Some(status),
            reason: Some("http_status".to_string()),
            retryable: false,
        }
    }

    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }
}

impl fmt::Display for ForgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for ForgeError {}
