//! Single error model for every command (architecture §5.1): a stable
//! UPPER_SNAKE `code`, an English diagnostic `message` (never shown to users)
//! and optional structured `details`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// The request itself could not be parsed into the envelope.
    InvalidRequest,
    /// Params are missing, malformed or carry an unsupported value.
    InvalidParams,
    /// No command handler is registered for `method`.
    UnknownMethod,
    /// Unexpected internal failure.
    InternalError,
    /// SQLite failure while reading or writing.
    DbError,
    /// SQLite refused a write (disk full, locked, read-only).
    DbWriteFailed,
    /// A schema migration failed; the application must not continue.
    SchemaMigrationFailed,
    /// The database schema is newer than this build understands.
    SchemaTooNew,
    /// Privacy onboarding consent has not been granted yet.
    ConsentRequired,
    /// The workspace path cannot be read (missing, not a directory, denied).
    WorkspaceUnreadable,
    /// No workspace with the given id exists.
    WorkspaceNotFound,
    /// An operation needs an active workspace, but none is selected.
    NoActiveWorkspace,
    /// No scan with the given id exists.
    ScanNotFound,
    /// Another scan is already running.
    ScanAlreadyRunning,
    /// No session with the given id exists.
    SessionNotFound,
    /// No finding with the given id exists.
    FindingNotFound,
    /// A requested consent record does not exist.
    ConsentNotFound,
    /// A generic record was not found.
    NotFound,
    /// The setting key is not part of the known settings.
    SettingUnknown,
    /// The bundled knowledge base could not be opened or is invalid.
    KbUnavailable,
    /// A rule pack violates the `duyarga.rulepack/v1` format.
    RulePackBadFormat,
    /// The knowledge-base feeds could not be reached (network / timeout).
    KbNetwork,
    /// A knowledge-base feed returned an unexpected HTTP status.
    KbHttpStatus,
    /// A knowledge-base feed (OSV zip, KEV JSON, EPSS JSON) was malformed or exceeded limits.
    KbBadFormat,
    /// The rule-pack channel could not be reached.
    RulePackNetwork,
    /// A rule pack or its manifest failed Ed25519 signature / hash verification.
    RulePackBadSignature,
    /// The operation needs network access, which is unavailable.
    Offline,
    /// The operation is recognised but not supported by this build.
    Unsupported,
    /// An AI action needs a connected provider key (or the matching provider is not connected).
    AiKeyMissing,
    /// The AI provider rejected the API key (HTTP 401/403).
    AiAuthFailed,
    /// The AI provider rate-limited the request (HTTP 429).
    AiRateLimited,
    /// The AI provider did not answer within the timeout.
    AiTimeout,
    /// The AI provider could not be reached (offline / DNS / connect failure).
    AiOffline,
    /// The AI provider answered with an unexpected status or an unparseable body.
    AiBadResponse,
    /// The AI provider refused the content (content filter / safety block).
    AiContentFilter,
    /// The `ai_calls` row is no longer awaiting a decision.
    AiCallAlreadyDecided,
    /// No `ai_calls` row with the given id exists.
    AiCallNotFound,
    /// The OS secret store failed to read, write or delete the key.
    AiKeyStoreFailed,
    /// No approval row with the given id exists.
    ApprovalNotFound,
    /// The approval payload/context no longer matches the current workspace or project state.
    ApprovalContextChanged,
    /// The approval needs an explicit confirmation flag (e.g. `test_expectation_change`).
    ApprovalConfirmationRequired,
    /// The approval row is no longer pending.
    ApprovalAlreadyDecided,
    /// The AI output could not be turned into a valid, safe structured patch.
    FixBadResponse,
    /// The test guard blocked the proposed patch (test deletion/skip/only directive).
    FixGuardBlocked,
    /// The action is not valid for the fix's current state.
    FixInvalidState,
    /// No fix with the given id exists.
    FixNotFound,
    /// Writing the approved patch to the workspace failed (snapshot restored, nothing applied).
    FixApplyFailed,
    /// Revert is refused because the workspace file changed after the fix was applied.
    FixRevertConflict,
    /// The finding cannot be fixed by an AI file patch in this build (no file, not open).
    FixNotApplicable,
    /// The finding's status does not accept the requested decision transition.
    FindingNotDecidable,
    /// PDF export is not supported by this build (no platform print path shipped yet).
    ReportFormatUnsupported,
    /// The export target path is not an absolute file path inside an existing directory.
    ReportTargetInvalid,
    /// The export target file already exists and `overwrite` was not true.
    ReportTargetExists,
    /// Writing the exported report file failed (permissions, disk, ...).
    ReportWriteFailed,
    /// The finding has no file location, so there is no editable base content for it.
    FixNoFileLocation,
    /// The finding's file cannot be read as workspace text (missing, not a file, invalid path or outside the workspace).
    FixFileUnreadable,
    /// The finding's file is binary (NUL bytes) or not valid UTF-8.
    FixUnsupportedFile,
    /// The finding's file exceeds the 256 KiB user-edit base limit.
    FixFileTooLarge,
    /// The selected CLI agent binary is not on PATH (connect or approved call).
    AiCliNotFound,
    /// The CLI agent could not be spawned, exited non-zero or produced empty/invalid output.
    AiCliFailed,
    /// A fixed loopback local endpoint is not a candidate or did not answer `/models`.
    AiLocalUnavailable,
    /// The requested model is empty, too long or not in the endpoint's `/models` list.
    AiModelNotFound,
    /// Active testing needs a written authorization record for the active workspace.
    AuthorizationRequired,
    /// Active testing authorization no longer matches the workspace scope/statement.
    AuthorizationScopeMismatch,
    /// A request would leave the authorized target scope (never sent).
    ActiveOutOfScope,
    /// The active run's request budget is exhausted (counted before every send).
    ActiveBudgetExhausted,
    /// The active run was stopped (by the user or runtime.stopAll).
    ActiveStopped,
    /// Active testing could not reach the target (DNS, connect, TLS transport error).
    ActiveNetwork,
    /// No active test run with the given id exists.
    ActiveRunNotFound,
    /// The workspace has no runnable tests of the requested framework (or is not .NET/C# or Angular/TypeScript).
    TestFrameworkUnsupported,
    /// The `dotnet` executable is not on PATH (no .NET SDK available).
    DotnetSdkNotFound,
    /// The Angular project uses Karma, which this build does not support.
    KarmaUnsupported,
    /// The Angular test target uses a builder/runner other than `@angular/build:unit-test` + Vitest.
    UnsupportedRunner,
    /// The Angular project's npm dependencies (`@angular/cli`) are not installed.
    NpmDepsMissing,
    /// The `node` executable is not on PATH (needed for the Angular unit-test sidecar).
    NodeNotFound,
    /// The Node sidecar entry (`packages/runner/runner.js`) could not be found.
    RunnerMissing,
    /// No test run with the given id exists.
    TestRunNotFound,
    /// Another test run is already executing in this process.
    TestRunAlreadyRunning,
    /// No `generated_tests` row with the given id exists.
    GeneratedTestNotFound,
    /// No `test_results` row with the given id exists.
    TestResultNotFound,
    /// A target file changed after the proposal was prepared; nothing is overwritten.
    TargetFileChanged,
    /// The AI response could not be parsed into valid, safe generated test files.
    TestGenerationBadResponse,
    /// Playwright is not resolvable for this workspace (not installed in the project and not bundled).
    PlaywrightUnavailable,
    /// The requested test result has no readable screenshot file in the run directory.
    TestScreenshotNotFound,
    /// The screenshot file exceeds the 5 MiB read limit.
    TestScreenshotTooLarge,
    /// No package inventory with the given id exists (#18).
    InventoryNotFound,
    /// No package update with the given id exists (#19).
    UpdateNotFound,
    /// The action is not valid for the update's current state (#19).
    UpdateInvalidState,
    /// Revert is refused because a workspace file changed after the update (#19).
    UpdateRevertConflict,
    /// The AI update-fix analysis needs a verified-failed (`unverified`) update (#20).
    UpdateFixNotApplicable,
    /// GitHub is not connected (no token in the secret store) (#21/#22/#23).
    GithubNotConnected,
    /// GitHub rejected the credential (HTTP 401/403) or the device flow failed.
    GithubAuthFailed,
    /// The GitHub App client id is not configured (`DUYARGA_GITHUB_CLIENT_ID`).
    GithubAppNotConfigured,
    /// GitHub could not be reached or answered with an unexpected status/body.
    GithubApiError,
    /// The target branch is the default branch or is protected (never pushed).
    GithubProtectedBranch,
    /// An open pull request already exists for the head branch.
    GithubPrExists,
    /// The workspace is not a git repository (toplevel mismatch or no `git`).
    NotAGitRepo,
    /// The branch name is empty or fails the safe branch-name rule.
    GitBranchInvalid,
    /// `git commit` failed (hooks ran; bounded output attached).
    GitCommitFailed,
    /// `git push` failed (bounded output attached).
    GitPushFailed,
    /// There is nothing to commit (no changed files / approved list is empty).
    GitNothingToCommit,
    /// A git action could not be prepared or executed for another reason.
    GitActionFailed,
    /// `autoPlan.generate` was called while `auto_select_enabled` is off.
    AutoSelectDisabled,
    /// No auto plan (or auto plan step) with the given id exists.
    AutoPlanNotFound,
    /// The action is not valid for the auto plan's or step's current state.
    AutoPlanInvalidState,
    /// The platform capture backend cannot run on this machine/kernel (Linux: no BTF / kernel < 5.8; or platform backend not available).
    UnsupportedKernel,
    /// Module D is not enabled (`d_service_state.state != 'enabled'`).
    DNotActivated,
    /// Module D is already enabled; activation cannot be prepared again.
    DAlreadyEnabled,
    /// Installing or starting the D service failed.
    DInstallFailed,
    /// The OS elevation prompt was denied or cancelled.
    DElevationDenied,
    /// The OS permission (macOS Network Extension / system extension) was not granted.
    DPermissionRequired,
    /// The D service did not answer IPC and could not be stopped.
    DServiceUnavailable,
    /// The browser extension is not installed for that browser.
    DExtensionNotAvailable,
    /// The monitoring period is not awaiting a keep/delete decision.
    DStopNotPending,
    /// The application update channel (`latest.json`) could not be reached.
    AppUpdateNetwork,
    /// The downloaded update package failed minisign signature verification.
    AppUpdateSignature,
    /// No prepared update matches the requested version or confirmation token.
    AppUpdateNotAvailable,
    /// The application update failed for another reason (stop/install/internal).
    AppUpdateFailed,
}

impl ErrorCode {
    /// Every error code, in declaration order (contract count test: 118).
    pub const ALL: &'static [ErrorCode] = &[
        ErrorCode::InvalidRequest,
        ErrorCode::InvalidParams,
        ErrorCode::UnknownMethod,
        ErrorCode::InternalError,
        ErrorCode::DbError,
        ErrorCode::DbWriteFailed,
        ErrorCode::SchemaMigrationFailed,
        ErrorCode::SchemaTooNew,
        ErrorCode::ConsentRequired,
        ErrorCode::WorkspaceUnreadable,
        ErrorCode::WorkspaceNotFound,
        ErrorCode::NoActiveWorkspace,
        ErrorCode::ScanNotFound,
        ErrorCode::ScanAlreadyRunning,
        ErrorCode::SessionNotFound,
        ErrorCode::FindingNotFound,
        ErrorCode::ConsentNotFound,
        ErrorCode::NotFound,
        ErrorCode::SettingUnknown,
        ErrorCode::KbUnavailable,
        ErrorCode::RulePackBadFormat,
        ErrorCode::KbNetwork,
        ErrorCode::KbHttpStatus,
        ErrorCode::KbBadFormat,
        ErrorCode::RulePackNetwork,
        ErrorCode::RulePackBadSignature,
        ErrorCode::Offline,
        ErrorCode::Unsupported,
        ErrorCode::AiKeyMissing,
        ErrorCode::AiAuthFailed,
        ErrorCode::AiRateLimited,
        ErrorCode::AiTimeout,
        ErrorCode::AiOffline,
        ErrorCode::AiBadResponse,
        ErrorCode::AiContentFilter,
        ErrorCode::AiCallAlreadyDecided,
        ErrorCode::AiCallNotFound,
        ErrorCode::AiKeyStoreFailed,
        ErrorCode::ApprovalNotFound,
        ErrorCode::ApprovalContextChanged,
        ErrorCode::ApprovalConfirmationRequired,
        ErrorCode::ApprovalAlreadyDecided,
        ErrorCode::FixBadResponse,
        ErrorCode::FixGuardBlocked,
        ErrorCode::FixInvalidState,
        ErrorCode::FixNotFound,
        ErrorCode::FixApplyFailed,
        ErrorCode::FixRevertConflict,
        ErrorCode::FixNotApplicable,
        ErrorCode::FindingNotDecidable,
        ErrorCode::ReportFormatUnsupported,
        ErrorCode::ReportTargetInvalid,
        ErrorCode::ReportTargetExists,
        ErrorCode::ReportWriteFailed,
        ErrorCode::FixNoFileLocation,
        ErrorCode::FixFileUnreadable,
        ErrorCode::FixUnsupportedFile,
        ErrorCode::FixFileTooLarge,
        ErrorCode::AiCliNotFound,
        ErrorCode::AiCliFailed,
        ErrorCode::AiLocalUnavailable,
        ErrorCode::AiModelNotFound,
        ErrorCode::AuthorizationRequired,
        ErrorCode::AuthorizationScopeMismatch,
        ErrorCode::ActiveOutOfScope,
        ErrorCode::ActiveBudgetExhausted,
        ErrorCode::ActiveStopped,
        ErrorCode::ActiveNetwork,
        ErrorCode::ActiveRunNotFound,
        ErrorCode::TestFrameworkUnsupported,
        ErrorCode::DotnetSdkNotFound,
        ErrorCode::KarmaUnsupported,
        ErrorCode::UnsupportedRunner,
        ErrorCode::NpmDepsMissing,
        ErrorCode::NodeNotFound,
        ErrorCode::RunnerMissing,
        ErrorCode::TestRunNotFound,
        ErrorCode::TestRunAlreadyRunning,
        ErrorCode::GeneratedTestNotFound,
        ErrorCode::TestResultNotFound,
        ErrorCode::TargetFileChanged,
        ErrorCode::TestGenerationBadResponse,
        ErrorCode::PlaywrightUnavailable,
        ErrorCode::TestScreenshotNotFound,
        ErrorCode::TestScreenshotTooLarge,
        ErrorCode::InventoryNotFound,
        ErrorCode::UpdateNotFound,
        ErrorCode::UpdateInvalidState,
        ErrorCode::UpdateRevertConflict,
        ErrorCode::UpdateFixNotApplicable,
        ErrorCode::GithubNotConnected,
        ErrorCode::GithubAuthFailed,
        ErrorCode::GithubAppNotConfigured,
        ErrorCode::GithubApiError,
        ErrorCode::GithubProtectedBranch,
        ErrorCode::GithubPrExists,
        ErrorCode::NotAGitRepo,
        ErrorCode::GitBranchInvalid,
        ErrorCode::GitCommitFailed,
        ErrorCode::GitPushFailed,
        ErrorCode::GitNothingToCommit,
        ErrorCode::GitActionFailed,
        ErrorCode::AutoSelectDisabled,
        ErrorCode::AutoPlanNotFound,
        ErrorCode::AutoPlanInvalidState,
        ErrorCode::UnsupportedKernel,
        ErrorCode::DNotActivated,
        ErrorCode::DAlreadyEnabled,
        ErrorCode::DInstallFailed,
        ErrorCode::DElevationDenied,
        ErrorCode::DPermissionRequired,
        ErrorCode::DServiceUnavailable,
        ErrorCode::DExtensionNotAvailable,
        ErrorCode::DStopNotPending,
        ErrorCode::AppUpdateNetwork,
        ErrorCode::AppUpdateSignature,
        ErrorCode::AppUpdateNotAvailable,
        ErrorCode::AppUpdateFailed,
    ];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    // `details` is an arbitrary JSON object; the wire shape omits it when absent.
    #[ts(type = "unknown")]
    pub details: Option<Value>,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: None,
        }
    }

    pub fn with_details(code: ErrorCode, message: impl Into<String>, details: Value) -> Self {
        Self {
            code,
            message: message.into(),
            details: Some(details),
        }
    }

    /// Invalid or missing parameter `field`.
    pub fn param(field: &str, message: impl Into<String>) -> Self {
        Self::with_details(
            ErrorCode::InvalidParams,
            message,
            json!({ "field": field }),
        )
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InternalError, message)
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code_str(), self.message)
    }
}

impl std::error::Error for ApiError {}

impl ErrorCode {
    /// Stable UPPER_SNAKE wire string (mirrors the serde representation).
    pub fn code_str(self) -> &'static str {
        use ErrorCode::*;
        match self {
            InvalidRequest => "INVALID_REQUEST",
            InvalidParams => "INVALID_PARAMS",
            UnknownMethod => "UNKNOWN_METHOD",
            InternalError => "INTERNAL_ERROR",
            DbError => "DB_ERROR",
            DbWriteFailed => "DB_WRITE_FAILED",
            SchemaMigrationFailed => "SCHEMA_MIGRATION_FAILED",
            SchemaTooNew => "SCHEMA_TOO_NEW",
            ConsentRequired => "CONSENT_REQUIRED",
            WorkspaceUnreadable => "WORKSPACE_UNREADABLE",
            WorkspaceNotFound => "WORKSPACE_NOT_FOUND",
            NoActiveWorkspace => "NO_ACTIVE_WORKSPACE",
            ScanNotFound => "SCAN_NOT_FOUND",
            ScanAlreadyRunning => "SCAN_ALREADY_RUNNING",
            SessionNotFound => "SESSION_NOT_FOUND",
            FindingNotFound => "FINDING_NOT_FOUND",
            ConsentNotFound => "CONSENT_NOT_FOUND",
            NotFound => "NOT_FOUND",
            SettingUnknown => "SETTING_UNKNOWN",
            KbUnavailable => "KB_UNAVAILABLE",
            RulePackBadFormat => "RULE_PACK_BAD_FORMAT",
            KbNetwork => "KB_NETWORK",
            KbHttpStatus => "KB_HTTP_STATUS",
            KbBadFormat => "KB_BAD_FORMAT",
            RulePackNetwork => "RULE_PACK_NETWORK",
            RulePackBadSignature => "RULE_PACK_BAD_SIGNATURE",
            Offline => "OFFLINE",
            Unsupported => "UNSUPPORTED",
            AiKeyMissing => "AI_KEY_MISSING",
            AiAuthFailed => "AI_AUTH_FAILED",
            AiRateLimited => "AI_RATE_LIMITED",
            AiTimeout => "AI_TIMEOUT",
            AiOffline => "AI_OFFLINE",
            AiBadResponse => "AI_BAD_RESPONSE",
            AiContentFilter => "AI_CONTENT_FILTER",
            AiCallAlreadyDecided => "AI_CALL_ALREADY_DECIDED",
            AiCallNotFound => "AI_CALL_NOT_FOUND",
            AiKeyStoreFailed => "AI_KEY_STORE_FAILED",
            ApprovalNotFound => "APPROVAL_NOT_FOUND",
            ApprovalContextChanged => "APPROVAL_CONTEXT_CHANGED",
            ApprovalConfirmationRequired => "APPROVAL_CONFIRMATION_REQUIRED",
            ApprovalAlreadyDecided => "APPROVAL_ALREADY_DECIDED",
            FixBadResponse => "FIX_BAD_RESPONSE",
            FixGuardBlocked => "FIX_GUARD_BLOCKED",
            FixInvalidState => "FIX_INVALID_STATE",
            FixNotFound => "FIX_NOT_FOUND",
            FixApplyFailed => "FIX_APPLY_FAILED",
            FixRevertConflict => "FIX_REVERT_CONFLICT",
            FixNotApplicable => "FIX_NOT_APPLICABLE",
            FindingNotDecidable => "FINDING_NOT_DECIDABLE",
            ReportFormatUnsupported => "REPORT_FORMAT_UNSUPPORTED",
            ReportTargetInvalid => "REPORT_TARGET_INVALID",
            ReportTargetExists => "REPORT_TARGET_EXISTS",
            ReportWriteFailed => "REPORT_WRITE_FAILED",
            FixNoFileLocation => "FIX_NO_FILE_LOCATION",
            FixFileUnreadable => "FIX_FILE_UNREADABLE",
            FixUnsupportedFile => "FIX_UNSUPPORTED_FILE",
            FixFileTooLarge => "FIX_FILE_TOO_LARGE",
            AiCliNotFound => "AI_CLI_NOT_FOUND",
            AiCliFailed => "AI_CLI_FAILED",
            AiLocalUnavailable => "AI_LOCAL_UNAVAILABLE",
            AiModelNotFound => "AI_MODEL_NOT_FOUND",
            AuthorizationRequired => "AUTHORIZATION_REQUIRED",
            AuthorizationScopeMismatch => "AUTHORIZATION_SCOPE_MISMATCH",
            ActiveOutOfScope => "ACTIVE_OUT_OF_SCOPE",
            ActiveBudgetExhausted => "ACTIVE_BUDGET_EXHAUSTED",
            ActiveStopped => "ACTIVE_STOPPED",
            ActiveNetwork => "ACTIVE_NETWORK",
            ActiveRunNotFound => "ACTIVE_RUN_NOT_FOUND",
            TestFrameworkUnsupported => "TEST_FRAMEWORK_UNSUPPORTED",
            DotnetSdkNotFound => "DOTNET_SDK_NOT_FOUND",
            KarmaUnsupported => "KARMA_UNSUPPORTED",
            UnsupportedRunner => "UNSUPPORTED_RUNNER",
            NpmDepsMissing => "NPM_DEPS_MISSING",
            NodeNotFound => "NODE_NOT_FOUND",
            RunnerMissing => "RUNNER_MISSING",
            TestRunNotFound => "TEST_RUN_NOT_FOUND",
            TestRunAlreadyRunning => "TEST_RUN_ALREADY_RUNNING",
            GeneratedTestNotFound => "GENERATED_TEST_NOT_FOUND",
            TestResultNotFound => "TEST_RESULT_NOT_FOUND",
            TargetFileChanged => "TARGET_FILE_CHANGED",
            TestGenerationBadResponse => "TEST_GENERATION_BAD_RESPONSE",
            PlaywrightUnavailable => "PLAYWRIGHT_UNAVAILABLE",
            TestScreenshotNotFound => "TEST_SCREENSHOT_NOT_FOUND",
            TestScreenshotTooLarge => "TEST_SCREENSHOT_TOO_LARGE",
            InventoryNotFound => "INVENTORY_NOT_FOUND",
            UpdateNotFound => "UPDATE_NOT_FOUND",
            UpdateInvalidState => "UPDATE_INVALID_STATE",
            UpdateRevertConflict => "UPDATE_REVERT_CONFLICT",
            UpdateFixNotApplicable => "UPDATE_FIX_NOT_APPLICABLE",
            GithubNotConnected => "GITHUB_NOT_CONNECTED",
            GithubAuthFailed => "GITHUB_AUTH_FAILED",
            GithubAppNotConfigured => "GITHUB_APP_NOT_CONFIGURED",
            GithubApiError => "GITHUB_API_ERROR",
            GithubProtectedBranch => "GITHUB_PROTECTED_BRANCH",
            GithubPrExists => "GITHUB_PR_EXISTS",
            NotAGitRepo => "NOT_A_GIT_REPO",
            GitBranchInvalid => "GIT_BRANCH_INVALID",
            GitCommitFailed => "GIT_COMMIT_FAILED",
            GitPushFailed => "GIT_PUSH_FAILED",
            GitNothingToCommit => "GIT_NOTHING_TO_COMMIT",
            GitActionFailed => "GIT_ACTION_FAILED",
            AutoSelectDisabled => "AUTO_SELECT_DISABLED",
            AutoPlanNotFound => "AUTO_PLAN_NOT_FOUND",
            AutoPlanInvalidState => "AUTO_PLAN_INVALID_STATE",
            UnsupportedKernel => "UNSUPPORTED_KERNEL",
            DNotActivated => "D_NOT_ACTIVATED",
            DAlreadyEnabled => "D_ALREADY_ENABLED",
            DInstallFailed => "D_INSTALL_FAILED",
            DElevationDenied => "D_ELEVATION_DENIED",
            DPermissionRequired => "D_PERMISSION_REQUIRED",
            DServiceUnavailable => "D_SERVICE_UNAVAILABLE",
            DExtensionNotAvailable => "D_EXTENSION_NOT_AVAILABLE",
            DStopNotPending => "D_STOP_NOT_PENDING",
            AppUpdateNetwork => "APP_UPDATE_NETWORK",
            AppUpdateSignature => "APP_UPDATE_SIGNATURE",
            AppUpdateNotAvailable => "APP_UPDATE_NOT_AVAILABLE",
            AppUpdateFailed => "APP_UPDATE_FAILED",
        }
    }
}

impl ApiError {
    pub fn code_str(&self) -> &'static str {
        self.code.code_str()
    }
}
