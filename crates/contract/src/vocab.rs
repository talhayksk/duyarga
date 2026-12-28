//! Fixed vocabularies (schema-side English values, architecture §4.1).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

// `ts_rs` is referenced through the derive; the helper `#[ts(...)]` attribute is
// provided by `TS`. Exported via `#[ts(export)]` into `TS_RS_EXPORT_DIR`
// (packages/ui/src/generated) when `cargo test -p duyarga-contract` runs.
#[allow(unused_imports)]
use ts_rs::TS;

macro_rules! string_enum {
    ($name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
        #[ts(export)]
        pub enum $name {
            $(#[serde(rename = $wire)] $variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire),+
                }
            }

            pub const ALL: &'static [$name] = &[$(Self::$variant),+];
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = String;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($wire => Ok(Self::$variant),)+
                    other => Err(format!(
                        "unknown {} value: {}",
                        stringify!($name),
                        other
                    )),
                }
            }
        }
    };
}

string_enum!(FindingStatus {
    Open => "open",
    UntouchedUserDecision => "untouched_user_decision",
    RiskAccepted => "risk_accepted",
    FixedUnverified => "fixed_unverified",
    Verified => "verified",
});

string_enum!(Severity {
    Critical => "critical",
    High => "high",
    Medium => "medium",
    Low => "low",
    Info => "info",
    Unknown => "unknown",
});

string_enum!(Origin {
    Code => "code",
    Secret => "secret",
    Dependency => "dependency",
    Active => "active",
});

string_enum!(Confidence {
    High => "high",
    Medium => "medium",
    Low => "low",
});

string_enum!(WorkspaceKind {
    Dotnet => "dotnet",
    Angular => "angular",
    DotnetAngular => "dotnet_angular",
    Unsupported => "unsupported",
});

string_enum!(ScanKind {
    Passive => "passive",
    Rescan => "rescan",
});

string_enum!(ScanTrigger {
    User => "user",
    Verification => "verification",
});

string_enum!(ScanStatus {
    Running => "running",
    Completed => "completed",
    Cancelled => "cancelled",
    Failed => "failed",
    Interrupted => "interrupted",
});

string_enum!(SessionStatus {
    Active => "active",
    Completed => "completed",
    Cancelled => "cancelled",
    Interrupted => "interrupted",
});

string_enum!(ConsentKind {
    PrivacyOnboarding => "privacy_onboarding",
    DActivation => "d_activation",
    DInstitutionStatement => "d_institution_statement",
    ExtensionActivation => "extension_activation",
});

string_enum!(ModuleStatus {
    Ready => "ready",
    Unavailable => "unavailable",
    NotConnected => "not_connected",
    DeviceLevel => "device_level",
});

string_enum!(ScanStep {
    Detect => "detect",
    DotnetRules => "dotnet_rules",
    AngularRules => "angular_rules",
    Secrets => "secrets",
    Dependencies => "dependencies",
    Report => "report",
});

// ---------------------------------------------------------------------------
// #06/#07/#08 vocabularies (additive)
// ---------------------------------------------------------------------------

// BYOK AI providers (architecture §4.2 `ai_calls.provider`; the schema also
// tolerates the `google` alias for `gemini`).
string_enum!(AiProvider {
    OpenAi => "openai",
    Anthropic => "anthropic",
    Gemini => "gemini",
    AzureOpenAi => "azure_openai",
    OpenAiCompatible => "openai_compatible",
});

// File-non-changing per-finding decisions accepted by `findings.decide`.
string_enum!(FindingDecisionOption {
    Leave => "leave",
    AcceptRisk => "accept_risk",
});

// Decision on a pending approval (`approvals.decide`).
string_enum!(ApprovalDecision {
    Approve => "approve",
    Reject => "reject",
});

// Decision on an `ai_calls` row awaiting consent (`ai.decide`).
string_enum!(AiCallDecision {
    Approve => "approve",
    Deny => "deny",
});

// Mode of `fix.prepareAi`: `solve` (#08) or `own_proposal` (#09).
string_enum!(FixPrepareMode {
    Solve => "solve",
    OwnProposal => "own_proposal",
});

// Export format of the evidence report (`reports.export`, #10).
string_enum!(ReportFormat {
    Pdf => "pdf",
    Html => "html",
    Markdown => "markdown",
});

// #33 local AI discovery: the kind of the single active AI connection.
string_enum!(AiConnectionKind {
    Byok => "byok",
    Cli => "cli",
    Local => "local",
});

// #33 fixed CLI agent allowlist (the only CLI binaries Duyarga can connect to).
string_enum!(CliAgentId {
    Opencode => "opencode",
    Claude => "claude",
    Codex => "codex",
    Gemini => "gemini",
});

// ---------------------------------------------------------------------------
// #11/#12 authorized active testing vocabularies
// ---------------------------------------------------------------------------

// Closed, non-destructive control class catalog (v1.0; architecture A6).
string_enum!(ActiveCheckClass {
    SecurityHeadersConfig => "security_headers_config",
    TlsBasics => "tls_basics",
    AuthRequiredProbe => "auth_required_probe",
    InputReflectionProbe => "input_reflection_probe",
});

// Lifecycle of one authorized active test run (`active_runs.status`).
string_enum!(ActiveRunStatus {
    Running => "running",
    Completed => "completed",
    Stopped => "stopped",
    StoppedOutOfScope => "stopped_out_of_scope",
    Failed => "failed",
});

// ---------------------------------------------------------------------------
// #13/#15 existing-test execution vocabularies (no AI generation in this round)
// ---------------------------------------------------------------------------

// Language/framework family of a test run (`test_runs.framework`).
//   dotnet      - existing .NET/C# tests (#13, `dotnet test`)
//   angular     - existing Angular unit tests (#15, Vitest via `ng test`)
//   angular_e2e - Angular UI/e2e tests (#17, Playwright generated tests)
string_enum!(TestFramework {
    Dotnet => "dotnet",
    Angular => "angular",
    AngularE2e => "angular_e2e",
});

// Lifecycle of one test run (`test_runs.status`).
//   running        – child process / sidecar is executing
//   completed      – tests executed and results were parsed (individual tests may have failed)
//   failed         – the run could not complete (timeout, runner error, non-zero exit without results)
//   cancelled      – the user stopped it (tests.cancel / runtime.stopAll)
//   build_failed   – the test project failed to build/compile before any test ran
//   runner_missing – dotnet / node / runner.js / npm dependencies are missing
//   unsupported    – the project uses an unsupported runner (e.g. Karma)
//   crashed        – the sidecar or runner process died unexpectedly (or the app restarted)
string_enum!(TestRunStatus {
    Running => "running",
    Completed => "completed",
    Failed => "failed",
    Cancelled => "cancelled",
    BuildFailed => "build_failed",
    RunnerMissing => "runner_missing",
    Unsupported => "unsupported",
    Crashed => "crashed",
});

// Single outcome of one test (`test_results.status`): skipped is always separate and never counted as passed.
string_enum!(TestOutcome {
    Passed => "passed",
    Failed => "failed",
    Skipped => "skipped",
});

// Test runner / framework detected for a project (`TestProjectInfo.runner`).
string_enum!(TestRunner {
    Xunit => "xunit",
    Nunit => "nunit",
    Mstest => "mstest",
    Vitest => "vitest",
    Karma => "karma",
    Playwright => "playwright",
    Other => "other",
});

// ---------------------------------------------------------------------------
// #14/#16 AI test generation and failed-test fix vocabularies
// ---------------------------------------------------------------------------

// Target of `tests.generate.prepare`: `dotnet` (#14, .NET/C# API + unit tests)
// or `angular_e2e` (#17, Angular/TypeScript Playwright e2e tests for user flows).
string_enum!(TestGenerationTarget {
    Dotnet => "dotnet",
    AngularE2e => "angular_e2e",
});

// HTTP method of a selected API endpoint (`TestEndpointSelection.method`).
string_enum!(TestHttpMethod {
    Get => "GET",
    Post => "POST",
    Put => "PUT",
    Patch => "PATCH",
    Delete => "DELETE",
    Head => "HEAD",
    Options => "OPTIONS",
});

// ---------------------------------------------------------------------------
// #21/#22/#23 Git / GitHub / CI / auto-plan vocabularies
// ---------------------------------------------------------------------------

// Remote host classification of the active workspace (`GitRemote.kind`).
// v1.0 supports GitHub only; any other host stays `other` and module C is off.
string_enum!(GitRemoteKind {
    Github => "github",
    Other => "other",
    None => "none",
});

// One changed file of `git.status` (`GitChange.status`).
string_enum!(GitChangeStatus {
    Modified => "modified",
    Added => "added",
    Deleted => "deleted",
    Renamed => "renamed",
    Untracked => "untracked",
});

// How GitHub is connected (`GitAuthStatus.method`).
string_enum!(GitAuthMethod {
    App => "app",
    Pat => "pat",
});

// Result state of one `git.auth.pollDeviceFlow` call.
string_enum!(DeviceFlowState {
    Pending => "pending",
    SlowDown => "slow_down",
    Authorized => "authorized",
    Expired => "expired",
    Denied => "denied",
    Error => "error",
});

// Executed git action kind (`git_actions.kind`, approval kinds `git_*`).
string_enum!(GitActionKind {
    BranchCreate => "branch_create",
    Commit => "commit",
    Push => "push",
    PrCreate => "pr_create",
});

// Result state of an executed git action (`git_actions.status`).
string_enum!(GitActionStatus {
    Succeeded => "succeeded",
    Failed => "failed",
    Blocked => "blocked",
    Cancelled => "cancelled",
});

// Last known / evaluated CI state of a pull request (`pr_records.last_ci_status`).
string_enum!(CiStatus {
    Pending => "pending",
    Passed => "passed",
    Failed => "failed",
    Unknown => "unknown",
});

// Lifecycle state of an "auto select" plan (`auto_plans.state`).
string_enum!(AutoPlanState {
    Proposed => "proposed",
    InProgress => "in_progress",
    Completed => "completed",
    StoppedFailed => "stopped_failed",
    Rejected => "rejected",
    Closed => "closed",
});

// Kind of one auto-plan step (`auto_plan_steps.kind`).
string_enum!(AutoPlanStepKind {
    BranchCreate => "branch_create",
    Commit => "commit",
    Push => "push",
    PrCreate => "pr_create",
    CiWatch => "ci_watch",
});

// State of one auto-plan step (`auto_plan_steps.state`).
string_enum!(AutoPlanStepState {
    AwaitingApproval => "awaiting_approval",
    Approved => "approved",
    Running => "running",
    Succeeded => "succeeded",
    Failed => "failed",
    Stopped => "stopped",
    Rejected => "rejected",
    Skipped => "skipped",
});

impl AiProvider {
    pub fn display_name(self) -> &'static str {
        match self {
            AiProvider::OpenAi => "OpenAI",
            AiProvider::Anthropic => "Anthropic",
            AiProvider::Gemini => "Google Gemini",
            AiProvider::AzureOpenAi => "Azure OpenAI",
            AiProvider::OpenAiCompatible => "OpenAI uyumlu",
        }
    }

    /// True when the provider needs a user-supplied HTTPS base URL.
    pub fn needs_base_url(self) -> bool {
        matches!(self, AiProvider::AzureOpenAi | AiProvider::OpenAiCompatible)
    }

    pub fn default_model(self) -> Option<&'static str> {
        match self {
            AiProvider::OpenAi => Some("gpt-4o-mini"),
            AiProvider::Anthropic => Some("claude-3-5-sonnet-latest"),
            AiProvider::Gemini => Some("gemini-2.0-flash"),
            AiProvider::AzureOpenAi => None,
            AiProvider::OpenAiCompatible => None,
        }
    }
}

impl Severity {
    /// Deterministic severity ordering used by `findings.list` (architecture §6.3 A3).
    pub fn rank(self) -> u8 {
        match self {
            Severity::Critical => 5,
            Severity::High => 4,
            Severity::Medium => 3,
            Severity::Low => 2,
            Severity::Info => 1,
            Severity::Unknown => 0,
        }
    }
}

impl FindingStatus {
    /// The five fixed statuses in UI display order.
    pub const UI_ORDER: &'static [FindingStatus] = &[
        FindingStatus::Open,
        FindingStatus::UntouchedUserDecision,
        FindingStatus::RiskAccepted,
        FindingStatus::FixedUnverified,
        FindingStatus::Verified,
    ];
}

impl ScanStep {
    /// The six passive scan steps in order (E-15).
    pub const ORDERED: &'static [ScanStep] = &[
        ScanStep::Detect,
        ScanStep::DotnetRules,
        ScanStep::AngularRules,
        ScanStep::Secrets,
        ScanStep::Dependencies,
        ScanStep::Report,
    ];
}
