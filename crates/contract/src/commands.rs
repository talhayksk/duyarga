//! Command DTOs for the build-pass scope (#01 onboarding + #02 passive scan).
//! Field names are snake_case on the wire (architecture §5.10).
//!
//! Every public type also derives `ts_rs::TS` + `#[ts(export)]`: running
//! `cargo test -p duyarga-contract` writes the TypeScript mirror into
//! `packages/ui/src/generated/` (`TS_RS_EXPORT_DIR` in `.cargo/config.toml`).
//! 64-bit integers are annotated as `number` (JSON numbers), JSON `Value`
//! fields as `unknown` / `Record<string, unknown>`, and fields that the core
//! omits when absent (`skip_serializing_if` / `serde(default)`) as optional.

use crate::d_cmd::DStatus;
use crate::finding::{DependencyInfo, FixGuidance, Location};
use crate::vocab::{
    ActiveCheckClass, ActiveRunStatus, AiCallDecision, AiConnectionKind, AiProvider,
    ApprovalDecision, AutoPlanState, AutoPlanStepKind, AutoPlanStepState, CiStatus, CliAgentId,
    Confidence, ConsentKind, DeviceFlowState, FindingDecisionOption, FindingStatus, FixPrepareMode,
    GitActionKind, GitActionStatus, GitAuthMethod, GitChangeStatus, GitRemoteKind, ModuleStatus,
    Origin, ReportFormat, ScanKind, ScanStatus, ScanTrigger, Severity, TestFramework,
    TestGenerationTarget, TestHttpMethod, TestOutcome, TestRunStatus, TestRunner, WorkspaceKind,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use ts_rs::TS;

// ---------------------------------------------------------------------------
// app.*
// ---------------------------------------------------------------------------

/// Result of `app.info`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AppInfo {
    pub app_version: String,
    pub contract_version: u32,
    pub db_schema: u32,
    pub platform: String,
}

/// AI status summary shown in bootstrap. AI is not connected in this build pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AiSummary {
    pub connected: bool,
    pub provider: Option<String>,
}

/// Module D summary: device-level monitoring, disabled by default, not part of
/// the build-pass scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DSummary {
    /// `disabled` | `enabling` | `enabled` | `stopping` | `error`
    pub state: String,
    /// Whether the D service can be enabled from this build.
    pub available: bool,
    /// Stable reason code for the UI copy: `device_level_disabled_by_default`.
    pub reason_code: String,
}

/// Result of `app.bootstrap` (shape of the command, not yet the complete object).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AppBootstrap {
    pub app: AppInfo,
    pub consent_required: bool,
    pub privacy_consent: Option<Consent>,
    pub active_workspace: Option<Workspace>,
    pub kb: KbStatus,
    pub ai: AiSummary,
    pub d: DSummary,
    /// Privacy statement identity the onboarding consent must reference.
    pub privacy_text_id: String,
    pub privacy_text_version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
pub struct NoParams {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ScanListParams {
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u32>,
    #[serde(default)]
    #[ts(optional)]
    pub cursor: Option<String>,
}

// ---------------------------------------------------------------------------
// consents.*
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Consent {
    pub id: String,
    pub kind: ConsentKind,
    pub text_id: String,
    pub text_version: String,
    pub text_sha256: String,
    pub subject_label: String,
    pub granted: bool,
    pub granted_at: String,
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ConsentsListResult {
    pub items: Vec<Consent>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ConsentGrantParams {
    pub kind: ConsentKind,
    pub text_id: String,
    pub text_version: String,
    pub text_sha256: String,
    pub subject_label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ConsentRevokeParams {
    pub id: String,
}

// ---------------------------------------------------------------------------
// workspace.*
// ---------------------------------------------------------------------------

/// Persisted workspace row (architecture §4.2 `workspaces`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub path: String,
    pub kind: WorkspaceKind,
    pub dotnet_tfm: Option<String>,
    pub dotnet_sdk_pin: Option<String>,
    pub angular_version: Option<String>,
    pub is_git_repo: bool,
    pub git_remote_url: Option<String>,
    pub git_remote_provider: Option<String>,
    pub git_default_branch: Option<String>,
    pub last_opened_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct WorkspacePathParams {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceSetActiveParams {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WorkspaceGetActiveResult {
    pub workspace: Option<Workspace>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WorkspaceChooseResult {
    pub workspace: Workspace,
    pub detection: WorkspaceDetection,
}

/// A file skipped by the tree walk / scan limits (`files_skipped_json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SkippedFile {
    pub path: String,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    #[ts(type = "number")]
    pub bytes: Option<u64>,
}

/// Counts of files discovered in the workspace (E-03, E-16).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
pub struct FileCounts {
    /// Regular files found after directory exclusions (including skipped ones).
    pub total: u32,
    /// Files actually readable/processed (total - skipped).
    pub scanned: u32,
    pub dotnet: u32,
    pub angular: u32,
    /// Text/config files that belong to neither language (json, xml, md, …).
    pub other: u32,
    /// Files of a language/technology outside the supported set (e.g. Python).
    pub unsupported: u32,
    pub skipped: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UnsupportedGroup {
    /// Stable language key, e.g. `python`, `go`, `java`.
    pub language: String,
    pub extensions: Vec<String>,
    pub file_count: u32,
    /// Fixed UI label required by the acceptance criteria.
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DetectionNote {
    /// Stable code, e.g. `DOTNET_EOL`, `ANGULAR_UNSUPPORTED_VERSION`.
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DotnetDetection {
    pub tfms: Vec<String>,
    pub sdk_pin: Option<String>,
    pub project_count: u32,
    pub project_paths: Vec<String>,
    pub web_sdk: bool,
    pub package_count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AngularDetection {
    pub angular_version: Option<String>,
    pub major: Option<u32>,
    pub has_angular_json: bool,
    pub has_lockfile: bool,
    pub package_count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModuleCard {
    pub status: ModuleStatus,
    /// Data for the UI copy (e.g. `owner/repo` for C, reason code otherwise).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModulesAvailability {
    pub a: ModuleCard,
    pub b: ModuleCard,
    pub c: ModuleCard,
    pub d: ModuleCard,
}

/// Result of `workspace.detect` (read-only) and part of `workspace.choose`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WorkspaceDetection {
    pub path: String,
    pub name: String,
    pub kind: WorkspaceKind,
    /// Detected build signals (relative paths, package hints).
    pub signals: Vec<String>,
    pub dotnet: Option<DotnetDetection>,
    pub angular: Option<AngularDetection>,
    pub counts: FileCounts,
    pub unsupported: Vec<UnsupportedGroup>,
    pub notes: Vec<DetectionNote>,
    pub skipped: Vec<SkippedFile>,
    pub is_git_repo: bool,
    pub git_remote_url: Option<String>,
    pub git_remote_provider: Option<String>,
    pub git_default_branch: Option<String>,
    pub modules: ModulesAvailability,
    /// Set when this path is already saved as a workspace.
    pub saved_workspace_id: Option<String>,
}

// ---------------------------------------------------------------------------
// settings.*
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct SettingsGetParams {
    #[serde(default)]
    #[ts(optional)]
    pub keys: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SettingsGetResult {
    #[ts(type = "Record<string, unknown>")]
    pub values: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct SettingsSetParams {
    pub key: String,
    #[ts(type = "unknown")]
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SettingsSetResult {
    pub key: String,
    #[ts(type = "unknown")]
    pub value: Value,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct SettingsSetManyParams {
    #[ts(type = "Record<string, unknown>")]
    pub values: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SettingsSetManyResult {
    pub keys: Vec<String>,
    pub updated_at: String,
}

// ---------------------------------------------------------------------------
// kb.*
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct KbCounts {
    pub advisories: u32,
    pub kev: u32,
    pub epss: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RulePackStatus {
    pub pack_id: String,
    pub version: String,
    pub language: String,
    pub rule_count: u32,
    pub sha256: String,
    pub signature_status: String,
    /// Key id of the trusted Ed25519 key that signed an installed pack; null for bundled seed packs.
    pub signer_key_id: Option<String>,
    pub state: String,
    pub installed_at: String,
    pub activated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct KbStatus {
    pub active_version: String,
    pub built_at: String,
    pub origin: String,
    pub signature_status: String,
    pub source_label: String,
    pub ecosystems: Vec<String>,
    pub counts: KbCounts,
    pub rule_packs: Vec<RulePackStatus>,
    /// Update state: `up_to_date` | `update_available` | `updating` | `error` | `offline`.
    pub state: String,
    /// True when the last check found newer public feeds or rule packs.
    pub update_available: bool,
    /// Time of the last successful or failed check/update attempt (UTC ISO-8601 ms).
    pub last_checked_at: Option<String>,
    /// Time of the last successful update (or seed activation).
    pub last_success_at: Option<String>,
    /// Canonical error code of the last failed attempt (e.g. `OFFLINE`, `KB_NETWORK`, `RULE_PACK_BAD_SIGNATURE`).
    pub last_error_code: Option<String>,
}

/// `kb.history` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct KbHistoryParams {
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u32>,
}

/// One row of `update_runs` (update history / `kb.history`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpdateRunItem {
    pub id: String,
    /// `kb` | `rule_pack` | `version_metadata` | `app`
    pub kind: String,
    /// `auto` | `manual`
    pub trigger: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    /// `running` | `succeeded` | `failed` | `no_update` | `offline`
    pub status: String,
    pub from_version: Option<String>,
    pub to_version: Option<String>,
    pub source: Option<String>,
    pub bytes_in: u32,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct KbHistoryResult {
    pub items: Vec<UpdateRunItem>,
}

/// Result of `kb.checkNow`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct KbCheckResult {
    pub checked_at: String,
    pub active_version: String,
    /// Candidate snapshot version (build date `YYYY.MM.DD`) when `kb_update_available`.
    pub available_version: Option<String>,
    pub kb_update_available: bool,
    pub rules_update_available: bool,
    /// Pack ids whose channel version is newer than the active one.
    pub newer_rule_packs: Vec<String>,
}

/// Result of `kb.updateNow`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct KbUpdateResult {
    /// True when a new snapshot and/or newer rule packs were activated.
    pub updated: bool,
    pub kb_updated: bool,
    /// Pack ids installed at a new version.
    pub rules_updated: Vec<String>,
    pub previous_version: String,
    pub status: KbStatus,
}

// ---------------------------------------------------------------------------
// scan.* and runtime.*
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ScanStartParams {
    #[serde(default)]
    #[ts(optional)]
    pub kind: Option<ScanKind>,
    #[serde(default)]
    #[ts(optional)]
    pub session_id: Option<String>,
    /// Finding ids being verified by a `rescan` (not supported in this build).
    #[serde(default)]
    #[ts(optional)]
    pub parents: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ScanStartResult {
    pub scan_id: String,
    pub session_id: String,
    pub status: ScanStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ScanIdParams {
    pub scan_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ScanCancelResult {
    pub scan_id: String,
    /// True when this call caused (or confirmed) the cancellation.
    pub cancelled: bool,
    pub status: ScanStatus,
}

/// Result of `scan.get` and `scan.summary`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ScanSummary {
    pub scan_id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub kind: ScanKind,
    pub trigger: ScanTrigger,
    pub status: ScanStatus,
    pub started_at: String,
    pub finished_at: Option<String>,
    #[ts(type = "number | null")]
    pub duration_ms: Option<u64>,
    pub files_total: Option<u32>,
    pub files_scanned: Option<u32>,
    pub files_skipped: Vec<SkippedFile>,
    pub kb_snapshot_version: String,
    pub rule_pack_versions: BTreeMap<String, String>,
    pub findings_total: u32,
    /// Findings per class, keyed by origin (`code`, `secret`, `dependency`, `active`).
    pub by_class: BTreeMap<String, u32>,
    /// Severity distribution keyed by severity value; all six keys are present.
    pub by_severity: BTreeMap<String, u32>,
    pub unsupported_files: u32,
    pub skipped_rules: Vec<String>,
    pub secret_scan_skipped_files: u32,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ScanListResult {
    pub items: Vec<ScanSummary>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuntimeStopAllResult {
    pub cancelled_scan_ids: Vec<String>,
    /// Active test runs that were stopped by this call (#11).
    #[serde(default)]
    pub stopped_active_run_ids: Vec<String>,
    /// Test runs that were cancelled by this call (#13/#15).
    #[serde(default)]
    pub cancelled_test_run_ids: Vec<String>,
    /// True when module D was enabled and the D stop flow ran (D6).
    #[serde(default)]
    pub d_stopped: bool,
}

// ---------------------------------------------------------------------------
// findings.*
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FindingsFilter {
    #[serde(default)]
    #[ts(optional)]
    pub severity: Option<Vec<Severity>>,
    #[serde(default)]
    #[ts(optional)]
    pub origin: Option<Vec<Origin>>,
    #[serde(default)]
    #[ts(optional)]
    pub status: Option<Vec<FindingStatus>>,
    /// Exact relative file path as shown in `location.file`.
    #[serde(default)]
    #[ts(optional)]
    pub file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FindingsListParams {
    pub session_id: String,
    #[serde(default)]
    #[ts(optional)]
    pub filter: Option<FindingsFilter>,
    /// Only `severity_rank:desc` (the default) is supported in this build.
    #[serde(default)]
    #[ts(optional)]
    pub sort: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u32>,
    #[serde(default)]
    #[ts(optional)]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FindingsGetParams {
    pub finding_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FindingsCountsParams {
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FindingListItem {
    pub finding_id: String,
    pub origin: Origin,
    pub title: String,
    pub description: String,
    pub cwe_id: Option<String>,
    pub cwe_title: Option<String>,
    pub severity: Severity,
    pub severity_source: Option<String>,
    pub confidence: Option<Confidence>,
    pub location: Location,
    pub snippet_masked: Option<String>,
    pub status: FindingStatus,
    pub status_note: Option<String>,
    pub rule_id: Option<String>,
    pub rule_pack_version: Option<String>,
    pub category: Option<String>,
    pub fix_guidance: Option<FixGuidance>,
    pub dependency: Option<DependencyInfo>,
    pub decision_history: Vec<crate::finding::DecisionRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FindingDetail {
    #[serde(flatten)]
    pub item: FindingListItem,
    pub why: Option<String>,
    pub fingerprint: String,
    pub first_seen_at: String,
    pub last_seen_at: String,
    pub verified_at: Option<String>,
    pub fixed_at: Option<String>,
    pub first_scan_id: Option<String>,
    pub last_scan_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Evidence of an active-test finding (#11/#12); absent for code/secret/dependency findings.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub active_evidence: Option<ActiveEvidence>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FindingsListResult {
    pub items: Vec<FindingListItem>,
    pub next_cursor: Option<String>,
    pub total: u32,
}

/// Counts for the status/severity/origin chips of E-17; every key is present.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FindingsCounts {
    pub total: u32,
    pub by_status: BTreeMap<String, u32>,
    pub by_severity: BTreeMap<String, u32>,
    pub by_origin: BTreeMap<String, u32>,
}

// ---------------------------------------------------------------------------
// findings.decide / findings.clearDecision (#06)
// ---------------------------------------------------------------------------

/// `findings.decide` params: file-non-changing decisions for one or more findings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FindingsDecideParams {
    pub finding_ids: Vec<String>,
    pub option: FindingDecisionOption,
    #[serde(default)]
    #[ts(optional)]
    pub note: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

/// Updated findings (with their decision history) in request order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FindingsDecideResult {
    pub items: Vec<FindingListItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FindingsClearDecisionParams {
    pub finding_id: String,
}

// ---------------------------------------------------------------------------
// ai.* (#07)
// ---------------------------------------------------------------------------

/// Static description of one BYOK provider (E-07 provider picker).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AiProviderInfo {
    pub id: AiProvider,
    pub display_name: String,
    pub needs_model: bool,
    pub needs_base_url: bool,
    pub default_model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AiProvidersListResult {
    pub providers: Vec<AiProviderInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AiKeySetParams {
    pub provider: AiProvider,
    pub api_key: String,
    pub model: String,
    #[serde(default)]
    #[ts(optional)]
    pub base_url: Option<String>,
}

/// Connection status returned by `ai.keyStatus`, `ai.keySet`, `ai.connectCli`,
/// `ai.connectLocal` and embedded in `app.bootstrap`. Never contains the raw
/// key: only the masked hint (`••••••••7kQ2`, BYOK only; `null` for cli/local).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AiKeyStatusResult {
    pub connected: bool,
    pub provider: Option<AiProvider>,
    /// `byok` | `cli` | `local`; `null` when no connection exists (#33).
    pub connection_kind: Option<AiConnectionKind>,
    /// Human label of the active connection (catalog label, `CLI: <agent> (kendi oturumu)`,
    /// `Yerel model — <name>`); `null` when not connected (#33).
    pub provider_label: Option<String>,
    pub display_name: Option<String>,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub masked_hint: Option<String>,
    pub connected_at: Option<String>,
    pub last_used_at: Option<String>,
}

/// One allowlisted CLI agent found by `ai.discover` (PATH lookup only; the
/// binary is never executed and `binary_path` is display-only, never persisted).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CliAgentInfo {
    pub id: CliAgentId,
    pub display_name: String,
    pub found: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub binary_path: Option<String>,
}

/// One reachable fixed loopback OpenAI-compatible endpoint found by `ai.discover`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LocalEndpointInfo {
    /// Fixed candidate id: `ollama` | `lmstudio` | `llamacpp` | `vllm`.
    pub id: String,
    pub display_name: String,
    pub base_url: String,
    pub models: Vec<String>,
}

/// Result of `ai.discover`: all four allowlisted CLI agents (found or not) and
/// only the reachable fixed local endpoints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AiDiscoveryResult {
    pub cli_agents: Vec<CliAgentInfo>,
    pub local_endpoints: Vec<LocalEndpointInfo>,
}

/// `ai.connectCli` params: one agent of the closed allowlist (#33).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AiConnectCliParams {
    pub agent_id: CliAgentId,
}

/// `ai.connectLocal` params: one of the four fixed loopback base URLs and a
/// model from its `/models` list (#33).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AiConnectLocalParams {
    pub base_url: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AiKeyRemoveResult {
    pub removed: bool,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AiDecideParams {
    pub ai_call_id: String,
    pub decision: AiCallDecision,
}

/// Result of `ai.decide`. `status` is the resulting `ai_calls.status`
/// (`denied`, `succeeded`, or `failed` when an error envelope accompanies a consumed call).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AiDecideResult {
    pub ai_call_id: String,
    pub status: String,
    pub decision: AiCallDecision,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fix_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub guard_result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub summary: Option<String>,
    /// Set when a `generate_tests` call produced a `generated_tests` proposal (#14).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub generated_test_id: Option<String>,
}

/// One manifest item shown on the E-13 consent screen (preview only, no full content).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AiContextItem {
    pub key: String,
    pub label: String,
    pub kind: String,
    pub bytes: u32,
    pub sha256: String,
    pub preview: String,
    pub truncated: bool,
}

// ---------------------------------------------------------------------------
// fix.* (#08)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FixPrepareAiParams {
    pub finding_id: String,
    pub mode: FixPrepareMode,
    /// Free-text user instruction; required (1..=4000 chars, trimmed) for `mode:'own_proposal'` (#09).
    #[serde(default)]
    #[ts(optional)]
    pub instruction: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

/// Result of `fix.prepareAi`: an `ai_calls` row awaiting the E-13 consent decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FixPrepareAiResult {
    pub ai_call_id: String,
    pub finding_id: String,
    /// BYOK provider; `null` for CLI / local connections (#33).
    pub provider: Option<AiProvider>,
    /// `byok` | `cli` | `local` (#33).
    pub connection_kind: AiConnectionKind,
    /// E-13 target label; `display_name` equals this value (#33).
    pub provider_label: String,
    pub display_name: String,
    pub model: String,
    pub context_hash: String,
    pub context_bytes: u32,
    pub status: String,
    pub items: Vec<AiContextItem>,
    pub not_sent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FixIdParams {
    pub fix_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FixPrepareApplyParams {
    pub fix_id: String,
    #[serde(default)]
    #[ts(optional)]
    pub confirmations: Option<ApprovalConfirmations>,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

/// Result of `fix.prepareApply`: a pending `approvals` row (E-20).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FixPrepareApplyResult {
    pub approval_id: String,
    pub fix_id: String,
    pub payload_hash: String,
    #[ts(type = "unknown")]
    pub payload: Value,
    pub requires_confirmations: Vec<String>,
}

/// One user-supplied file replacement for `fix.prepareUserDiff` (#09).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FixUserFileInput {
    /// Workspace-relative path (`/` separators; no `..`, absolute path or `.git`).
    pub path: String,
    /// Complete new text content of the file after the edit.
    pub content_after: String,
}

/// `fix.prepareUserDiff` params: the user's own edit of allowed workspace files (no AI call).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FixPrepareUserDiffParams {
    pub finding_id: String,
    pub files: Vec<FixUserFileInput>,
    /// Optional free-text user instruction (1..=4000 chars, trimmed); stored as the fix's own-proposal text (#09).
    #[serde(default)]
    #[ts(optional)]
    pub instruction: Option<String>,
}

/// `fix.getUserEditBase` params: the complete, unmasked current content of the finding's file (#09).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct FixUserEditBaseParams {
    pub finding_id: String,
}

/// Result of `fix.getUserEditBase`: read-only base content of the finding's file for the no-AI editor (#09).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserEditBase {
    pub finding_id: String,
    /// Workspace-relative path of the finding's file (`/` separators).
    pub file_path: String,
    /// Complete, unmasked UTF-8 text equal to the file on disk.
    pub content: String,
    /// Lowercase hex SHA-256 of the raw file bytes.
    pub sha256: String,
    /// Raw byte length of the file on disk.
    #[ts(type = "number")]
    pub byte_len: u64,
}

/// One editable file returned by `fix.composeUserEdit` (#09): current base and proposed content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserEditFile {
    pub path: String,
    pub before: String,
    pub after: String,
    pub is_test_file: bool,
}

/// Result of `fix.composeUserEdit`: read-only editable content of a proposed fix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ComposeUserEditResult {
    pub fix_id: String,
    pub finding_id: Option<String>,
    pub origin: String,
    pub state: String,
    pub summary: String,
    pub base_manifest: Vec<FixBaseFile>,
    pub files: Vec<UserEditFile>,
}

/// One changed file of a fix (`fixes.files_json` entry).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FixFileItem {
    pub path: String,
    pub change_type: String,
    pub added: u32,
    pub removed: u32,
    pub is_test_file: bool,
    pub diff: String,
}

/// One entry of `fixes.base_manifest_json`: the file hash at proposal time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FixBaseFile {
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FixDetail {
    pub fix_id: String,
    pub session_id: String,
    pub finding_id: Option<String>,
    pub ai_call_id: Option<String>,
    pub approval_id: Option<String>,
    /// `ai_solve` | `ai_own_proposal` | `user_edited` | `ai_test_fix` | `ai_update_fix`
    pub origin: String,
    /// `proposed` | `rejected` | `invalidated` | `applied` | `failed` | `reverted`
    pub state: String,
    pub summary: String,
    pub files: Vec<FixFileItem>,
    pub summary_added: u32,
    pub summary_removed: u32,
    /// `ok` | `expectation_requires_confirm` | `blocked_test_removal_or_skip` | `blocked_only_directive` | `blocked_binary`
    pub guard_result: String,
    pub touches_tests: bool,
    pub test_expectation_changed: bool,
    pub base_manifest: Vec<FixBaseFile>,
    pub snapshot_id: Option<String>,
    pub rescan_scan_id: Option<String>,
    /// `verified` | `still_open` | `unverified`
    pub rescan_outcome: Option<String>,
    pub created_at: String,
    pub applied_at: Option<String>,
    pub reverted_at: Option<String>,
    pub invalidated_reason: Option<String>,
    /// Free-text instruction of the "apply my own proposal" flow (#09); null when not applicable.
    pub own_proposal_text: Option<String>,
    /// Root-cause paragraph of a test fix (`origin = ai_test_fix`) (#16); null otherwise.
    pub root_cause: Option<String>,
    /// Failed test result a test fix repairs (#16); null for finding fixes.
    pub test_result_id: Option<String>,
    /// `test_runs.id` of the single-test rerun of a test fix (#16).
    pub rerun_run_id: Option<String>,
    /// `passed` | `failed` | `skipped` outcome of that rerun (#16).
    pub rerun_outcome: Option<String>,
    /// Fixed Turkish note when the rerun could not verify the fix (e.g. skipped / not run) (#16).
    pub rerun_note: Option<String>,
    /// Package update a post-update fix belongs to (`origin = ai_update_fix`, #20); null otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub update_id: Option<String>,
}

// ---------------------------------------------------------------------------
// approvals.* (the single approval gate, §5.3)
// ---------------------------------------------------------------------------

/// Explicit confirmation flags stored in `approvals.confirmations_json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ApprovalConfirmations {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub major_risk: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub test_expectation_change: Option<bool>,
    /// Major package update acknowledgement (`package_update` approvals, #19).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub major_ack: Option<bool>,
}

impl ApprovalConfirmations {
    /// True when no confirmation flag is set.
    pub fn is_empty(&self) -> bool {
        self.major_risk.is_none() && self.test_expectation_change.is_none() && self.major_ack.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Approval {
    pub approval_id: String,
    pub session_id: Option<String>,
    pub kind: String,
    pub subject_type: String,
    pub subject_id: String,
    pub status: String,
    #[ts(type = "unknown")]
    pub payload: Value,
    pub payload_hash: String,
    pub confirmations: Option<ApprovalConfirmations>,
    pub client_request_id: Option<String>,
    pub requested_at: String,
    pub decided_at: Option<String>,
    pub decided_by: Option<String>,
    pub executed_at: Option<String>,
    pub invalidated_reason: Option<String>,
    #[ts(type = "unknown | null")]
    pub result: Option<Value>,
    /// Set on a `test_write` approval: the generated test proposal it writes (#14).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub generated_test_id: Option<String>,
    /// Set when this approval started a test run (generated tests auto-run or test-fix rerun) (#14/#16).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub test_run_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ApprovalsListParams {
    pub session_id: String,
    #[serde(default)]
    #[ts(optional)]
    pub status: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u32>,
    #[serde(default)]
    #[ts(optional)]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApprovalsListResult {
    pub items: Vec<Approval>,
    pub next_cursor: Option<String>,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ApprovalsGetParams {
    pub approval_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ApprovalsDecideParams {
    pub approval_id: String,
    pub decision: ApprovalDecision,
    #[serde(default)]
    #[ts(optional)]
    pub confirmations: Option<ApprovalConfirmations>,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApprovalsDecideResult {
    pub approval: Approval,
    /// Set when an `active_run` approval was approved and the run row was created (#11).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub active_run_id: Option<String>,
    /// Set when a `test_write` approval was decided: the generated test proposal (#14).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub generated_test_id: Option<String>,
    /// Set when the approved action started a test run: generated-tests auto-run (#14)
    /// or the single-test rerun of a test fix (#16).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub test_run_id: Option<String>,
    /// Set when a `package_update` approval was decided (approve or reject): its update (#19).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub update_id: Option<String>,
    /// Set when a `git_*` approval was decided and a git action row was executed (#21/#22/#23).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub git_action_id: Option<String>,
    /// Set when a `git_pr_create` approval created (or refused) a PR record (#22).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pr_id: Option<String>,
    /// Commit SHA produced by an approved `git_commit` / `git_push` / `git_pr_create` (#21).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub commit_sha: Option<String>,
    /// PR number created by an approved `git_pr_create` (#22).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pr_number: Option<u32>,
    /// PR URL created by an approved `git_pr_create` (#22).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pr_url: Option<String>,
    /// Auto plan affected when an `auto_plan_step` approval was decided (#23).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub plan_id: Option<String>,
    /// Auto plan step affected when an `auto_plan_step` approval was decided (#23).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub step_id: Option<String>,
    /// Module D status after a `d_activate` approval was decided (S0/§13.2).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub d_status: Option<DStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ApprovalsCancelParams {
    pub approval_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApprovalsCancelResult {
    pub approval: Approval,
}

// ---------------------------------------------------------------------------
// reports.* (#10)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ReportsPreviewParams {
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ReportsExportParams {
    pub session_id: String,
    pub format: ReportFormat,
    /// Absolute path of the file to write (the user-chosen save location).
    pub target_path: String,
    #[serde(default)]
    #[ts(optional)]
    pub overwrite: Option<bool>,
}

/// Label/value pair of a report item (Turkish labels).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReportField {
    pub label: String,
    pub value: String,
}

/// One item of a report section (e.g. one fix with its diff in `body`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReportItem {
    pub title: String,
    pub fields: Vec<ReportField>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub body: Option<String>,
}

/// Deterministic table of a report section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReportTable {
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// Severity histogram of one report group (all six keys always present).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReportSeverityCounts {
    pub critical: u32,
    pub high: u32,
    pub medium: u32,
    pub low: u32,
    pub info: u32,
    pub unknown: u32,
}

/// One finding family group of a report section (§14.1). Empty groups are
/// never produced (`count >= 1`); group order: highest severity → count desc →
/// title (tr-TR) → key. `items`/`tables` carry only the group's own content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReportGroup {
    /// Stable ASCII slug (`cwe-79`, `dep-nuget-newtonsoft-json-12-0-3`,
    /// `active-security-headers-config`, `rule-duy-net-001`, `origin-code`).
    pub key: String,
    /// Family title from the fixed family table (never user data, except the
    /// masked package name/version of a dependency family).
    pub title: String,
    /// Number of findings in the group (`>= 1`).
    pub count: u32,
    /// Highest severity in the group; omitted when no finding has a severity.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub highest_severity: Option<Severity>,
    pub severity_counts: ReportSeverityCounts,
    /// Finding groups: always contains the five fixed finding-status keys
    /// (zeros included). `None` for groups without finding statuses.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub status_counts: Option<BTreeMap<String, u32>>,
    pub items: Vec<ReportItem>,
    pub tables: Vec<ReportTable>,
}

/// One report section; only sections with data in the session are present.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReportSection {
    /// Stable section key: `summary` | `kb_versions` | `findings_decisions` | `approvals_changes`
    /// | `rescans` | `package_updates` | `active_test` | `test_results` | `git_ci` | `d_events`.
    pub key: String,
    pub title: String,
    pub items: Vec<ReportItem>,
    pub tables: Vec<ReportTable>,
    /// Family groups of this section (primary content when non-empty; always
    /// serialized, `[]` for ungrouped sections).
    #[serde(default)]
    pub groups: Vec<ReportGroup>,
}

/// Headline counts and section presence of the report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReportSummary {
    pub findings_total: u32,
    /// Counts keyed by finding status; all five fixed status keys are present.
    pub findings_by_status: BTreeMap<String, u32>,
    pub decisions_total: u32,
    pub applied_changes: u32,
    pub rescans_verified: u32,
    pub rescans_still_open: u32,
    pub rescans_unverified: u32,
    /// Section keys included in the report, in display order.
    pub included_sections: Vec<String>,
    /// Section keys omitted because the session has no data for them, in display order.
    pub omitted_sections: Vec<String>,
}

/// The single report content model shared by `reports.preview`, HTML and Markdown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReportContent {
    pub session_id: String,
    pub session_title: String,
    pub workspace_name: String,
    pub generated_at: String,
    /// Suggested file name stem: `duyarga-kanit-raporu-<tarih>-<saat>-<klasor>`.
    pub suggested_file_name: String,
    pub sections: Vec<ReportSection>,
    pub summary: ReportSummary,
}

/// Whether a report format can be exported by this build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReportFormatStatus {
    pub format: ReportFormat,
    pub supported: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason_code: Option<String>,
}

/// Result of `reports.preview`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReportPreviewResult {
    pub content: ReportContent,
    pub formats: Vec<ReportFormatStatus>,
}

/// Result of `reports.export`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReportExportResult {
    pub report_id: String,
    pub session_id: String,
    pub format: ReportFormat,
    pub file_name: String,
    pub target_path: String,
    #[ts(type = "number")]
    pub bytes: u64,
    pub sha256: String,
    pub created_at: String,
}

// ---------------------------------------------------------------------------
// active.* (#11/#12) — authorized active testing: scope, written authorization,
// per-run approval, budget/rate/stop, closed non-destructive catalog, evidence
// ---------------------------------------------------------------------------

/// One authorized target: normalized `origin` (`scheme://host[:port]`, default
/// port omitted, lowercase) and the path prefix requests may touch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ActiveTarget {
    pub origin: String,
    pub path_prefix: String,
}

/// Current written authorization record of a workspace (`authorizations`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Authorization {
    pub id: String,
    pub workspace_id: String,
    pub targets: Vec<ActiveTarget>,
    pub scope_hash: String,
    pub statement_version: String,
    pub accepted_by: String,
    pub accepted_at: String,
}

/// `authorization.save` params: the user's declared scope + written authorization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AuthorizationSaveParams {
    pub targets: Vec<ActiveTarget>,
    pub statement_version: String,
    pub confirm_ownership: bool,
    pub confirm_terms: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AuthorizationGetParams {
    pub workspace_id: String,
}

/// Result of `authorization.get`: the workspace's current authorization (or
/// null) plus the statement version the backend accepts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AuthorizationGetResult {
    pub authorization: Option<Authorization>,
    pub statement_version: String,
}

/// One user-supplied, in-scope GET probe (path + parameter name) for the
/// `input_reflection_probe` control class.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ActiveReflectionProbe {
    pub path: String,
    pub param: String,
}

/// `run.prepare` params (E-23): what the run approval will show and enforce.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ActiveRunPrepareParams {
    pub authorization_id: String,
    pub check_classes: Vec<ActiveCheckClass>,
    /// Request budget: 1..=1000 (each HTTP request, redirect hop and TLS probe consumes one).
    pub budget_requests: u32,
    /// Token-bucket rate limit: 1..=20 requests per second.
    pub rate_limit_per_sec: u32,
    /// Required when `auth_required_probe` is selected: in-scope paths probed without credentials.
    #[serde(default)]
    #[ts(optional)]
    pub protected_paths: Option<Vec<String>>,
    /// Required when `input_reflection_probe` is selected.
    #[serde(default)]
    #[ts(optional)]
    pub reflection_probes: Option<Vec<ActiveReflectionProbe>>,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

/// Everything the E-23 run approval screen shows; stored as the approval
/// payload and bound by `payload_hash`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActiveRunApprovalPayload {
    pub authorization_id: String,
    pub scope_hash: String,
    pub targets: Vec<ActiveTarget>,
    pub check_classes: Vec<ActiveCheckClass>,
    pub budget_requests: u32,
    pub rate_limit_per_sec: u32,
    pub protected_paths: Vec<String>,
    pub reflection_probes: Vec<ActiveReflectionProbe>,
    pub statement_version: String,
    pub accepted_by: String,
    pub accepted_at: String,
    /// Fixed scope/budget/rate statement shown on the approval screen.
    pub statement: String,
    /// Fixed flags: active testing never sends destructive/DoS payloads and never
    /// requests an out-of-scope target.
    pub destructive_payloads: bool,
    pub out_of_scope_requests: bool,
    /// True when at least one target is plain `http://` (E-23 shows the "şifresiz" warning).
    pub includes_plain_http_targets: bool,
}

/// Result of `run.prepare`: a pending `active_run` approval to decide (E-23).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActiveRunPrepareResult {
    pub approval_id: String,
    pub payload: ActiveRunApprovalPayload,
}

/// One active test run (`active_runs` row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActiveRun {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub authorization_id: String,
    pub scope_hash: String,
    pub check_classes: Vec<ActiveCheckClass>,
    pub budget_requests: u32,
    pub rate_limit_per_sec: u32,
    pub requests_sent: u32,
    pub findings_count: u32,
    pub status: ActiveRunStatus,
    /// `budget_exhausted` | `stopped_by_user` | `out_of_scope_redirect` | `network_error` | `interrupted`
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stop_reason: Option<String>,
    pub started_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub finished_at: Option<String>,
    /// Summary of the last request actually sent (e.g. `GET /api/siparisler → 200`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_request_summary: Option<String>,
}

/// Evidence of one active-test finding: which request was sent and what came back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActiveEvidence {
    pub check_class: ActiveCheckClass,
    /// `GET` | `HEAD` | `OPTIONS` | `TLS` (`TLS` = handshake probe, no HTTP request).
    pub method: String,
    pub url: String,
    pub request_summary: String,
    pub response_summary: String,
    pub reproduction_steps: Vec<String>,
}

/// One finding produced by an active test run, with its evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActiveRunFinding {
    pub finding_id: String,
    pub rule_id: String,
    pub title: String,
    pub severity: Severity,
    pub origin: Origin,
    pub status: FindingStatus,
    pub url: String,
    pub evidence: ActiveEvidence,
}

/// Result of `run.get` and `run.stop`: the run record, the written
/// authorization it ran under, and its evidenced findings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActiveRunDetail {
    pub run: ActiveRun,
    pub authorization: Authorization,
    pub findings: Vec<ActiveRunFinding>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ActiveRunIdParams {
    pub run_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct ActiveRunListParams {
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActiveRunListResult {
    pub runs: Vec<ActiveRun>,
}

// ---------------------------------------------------------------------------
// tests.* (#13/#15) — running existing .NET and Angular tests without AI:
// discovery, background run, per-test results, cancellation, history
// ---------------------------------------------------------------------------

/// One test project/target discovered in the active workspace (file-based discovery;
/// discovery never spawns `dotnet` or `ng`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestProjectInfo {
    pub framework: TestFramework,
    /// .NET: project file stem (`Siparis.Tests`). Angular: `angular.json` project name.
    pub name: String,
    /// .NET: workspace-relative `.csproj` path. Angular: `angular.json` (workspace-relative).
    pub path: String,
    /// Detected runner/framework (`xunit`, `nunit`, `mstest`, `vitest`, `karma`, `playwright`, `other`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub runner: Option<TestRunner>,
    pub supported: bool,
    /// Stable reason code when `supported` is false: `KARMA_UNSUPPORTED`, `UNSUPPORTED_RUNNER`,
    /// `NO_TEST_TARGET`, `NOT_DOTNET`, `NO_TEST_PROJECTS`; for `angular_e2e`: `NO_PLAYWRIGHT`,
    /// `NO_E2E_CONFIG`, `NO_E2E_TESTS`, `NOT_ANGULAR`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<String>,
}

/// Result of `tests.discover`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestDiscoveryResult {
    /// The supported first set, in display order: `.NET/C#` (`dotnet`) and `Angular/TypeScript` (`angular`).
    pub supported_frameworks: Vec<TestFramework>,
    pub workspace_kind: WorkspaceKind,
    pub projects: Vec<TestProjectInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestsDiscoverParams {
    #[serde(default)]
    #[ts(optional)]
    pub framework: Option<TestFramework>,
}

/// `tests.run` params. Runs the user's existing tests without an approval: no
/// workspace file is changed (only `<appdata>/runs/<run_id>` scratch output is written).
/// `angular_e2e` (#17) runs the workspace's Playwright e2e tests (`runner.runE2e`);
/// `target` is ignored there (the discovered Playwright config is used) and
/// `filter` is passed to Playwright as `--grep`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestsRunParams {
    pub framework: TestFramework,
    /// .NET: workspace-relative `.csproj`/`.sln` path. Angular: `angular.json` project name.
    /// `angular_e2e`: omitted (the discovered `playwright.config.*` is the target).
    /// Omitted: the single test project/solution of the workspace.
    #[serde(default)]
    #[ts(optional)]
    pub target: Option<String>,
    /// Optional test filter (1..=200 chars): .NET `FullyQualifiedName~<filter>`; Angular
    /// full-name/test-key substring applied to the parsed results; `angular_e2e`
    /// Playwright `--grep` pattern.
    #[serde(default)]
    #[ts(optional)]
    pub filter: Option<String>,
}

/// One test run (`test_runs` row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestRun {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub framework: TestFramework,
    /// Resolved target: .NET workspace-relative `.csproj`/`.sln` path, Angular project name,
    /// `angular_e2e` workspace-relative Playwright config path (`playwright.config.ts`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub filter: Option<String>,
    /// `manual` | `generated_tests` | `fix_rerun` | `update_verification` (#14/#16).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trigger: Option<String>,
    pub status: TestRunStatus,
    pub totals_passed: u32,
    pub totals_failed: u32,
    pub totals_skipped: u32,
    pub totals_total: u32,
    pub started_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub finished_at: Option<String>,
    #[ts(type = "number | null")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_message: Option<String>,
}

/// One test outcome (`test_results` row) in the single shared result model.
/// `skipped` is always separate and is never counted as `passed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestResultItem {
    pub id: String,
    pub run_id: String,
    /// Stable identity inside the framework: .NET `FullyQualifiedName`, Angular `<file> > <fullName>`,
    /// Angular e2e `<file> > <title path>`.
    pub test_key: String,
    /// Display name (test title / fully qualified name).
    pub name: String,
    pub framework: TestFramework,
    pub status: TestOutcome,
    #[ts(type = "number | null")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub failure_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub location_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub location_line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stack_trace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub remaining_steps: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub screenshot_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub output_excerpt: Option<String>,
    /// True when the result belongs to a run of AI-generated tests (#14); omitted otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub is_generated: Option<bool>,
}

/// Result of `tests.run` and `tests.get`: the run record and its results
/// (ordered failed → skipped → passed, then name).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestRunDetail {
    pub run: TestRun,
    pub results: Vec<TestResultItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestsRunIdParams {
    pub run_id: String,
}

/// Result of `tests.cancel` (idempotent).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestRunCancelResult {
    pub run_id: String,
    /// True when this call caused the cancellation (the run was still running).
    pub cancelled: bool,
    pub status: TestRunStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestsResultsFilter {
    #[serde(default)]
    #[ts(optional)]
    pub outcome: Option<Vec<TestOutcome>>,
}

/// `tests.results` params: paged results of one run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestsResultsParams {
    pub run_id: String,
    #[serde(default)]
    #[ts(optional)]
    pub filter: Option<TestsResultsFilter>,
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u32>,
    #[serde(default)]
    #[ts(optional)]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestResultsResult {
    pub items: Vec<TestResultItem>,
    pub next_cursor: Option<String>,
}

/// `tests.screenshot` params (#17): reads the stored screenshot of one failed
/// e2e test result (`test_results.screenshot_path`) from `<appdata>/runs/<run_id>/`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestsScreenshotParams {
    pub test_result_id: String,
}

/// Result of `tests.screenshot`: the PNG screenshot as a data URL (the UI shows
/// it in an `<img>`; CSP allows `data:` images). Bounded to 5 MiB.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestScreenshotResult {
    pub test_result_id: String,
    /// Always `image/png` (Playwright failure screenshots).
    pub mime: String,
    /// `data:image/png;base64,<base64>` of the stored screenshot bytes.
    pub data_url: String,
    /// Decoded screenshot size in bytes.
    pub bytes: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestsHistoryParams {
    #[serde(default)]
    #[ts(optional)]
    pub framework: Option<TestFramework>,
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestHistoryResult {
    pub items: Vec<TestRun>,
}

// ---------------------------------------------------------------------------
// tests.generate.* (#14) — AI-generated .NET tests: context consent → proposal
// → write approval (+ automatic run). tests.fix.* (#16) — failed .NET test
// root cause + approved fix + single-test rerun.
// ---------------------------------------------------------------------------

/// One API endpoint selected for .NET API test generation (E-31).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestEndpointSelection {
    pub method: TestHttpMethod,
    /// Endpoint path, must start with `/` (e.g. `/api/siparisler`).
    pub path: String,
    #[serde(default)]
    #[ts(optional)]
    pub description: Option<String>,
}

/// One module selected for .NET unit test generation (E-31).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestModuleSelection {
    /// Module / class name (e.g. `Siparis.Application/SiparisService`).
    pub name: String,
    #[serde(default)]
    #[ts(optional)]
    pub description: Option<String>,
}

/// One Angular UI flow selected for e2e test generation (#17, E-31): the user
/// enters a name (1..=80 chars) and a description of what to test (1..=2000 chars).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestFlowSelection {
    /// Flow name (1..=80 chars after trimming); used to derive the spec file slug.
    pub name: String,
    /// What the user does in this flow and what should be verified (1..=2000 chars).
    pub description: String,
}

/// `tests.generate.prepare` selection (#14/#17): .NET selects at least one
/// endpoint or module (at most 20 of each; `test_env_url` required with
/// endpoints); `angular_e2e` selects the app base URL and 1..=20 user flows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestGenerateSelection {
    #[serde(default)]
    #[ts(optional)]
    pub endpoints: Option<Vec<TestEndpointSelection>>,
    #[serde(default)]
    #[ts(optional)]
    pub modules: Option<Vec<TestModuleSelection>>,
    /// Optional existing .NET test project (workspace-relative `.csproj` path).
    #[serde(default)]
    #[ts(optional)]
    pub project: Option<String>,
    /// Test environment address; absolute `http://`/`https://` URL, required with endpoints.
    #[serde(default)]
    #[ts(optional)]
    pub test_env_url: Option<String>,
    /// `angular_e2e` only: the Angular application base URL; absolute `http://`/`https://` URL
    /// (required for `angular_e2e`, becomes the generated Playwright config `use.baseURL`).
    #[serde(default)]
    #[ts(optional)]
    pub base_url: Option<String>,
    /// `angular_e2e` only: 1..=20 user flows, one runnable e2e test per flow.
    #[serde(default)]
    #[ts(optional)]
    pub flows: Option<Vec<TestFlowSelection>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestsGeneratePrepareParams {
    pub target: TestGenerationTarget,
    pub selection: TestGenerateSelection,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

/// Result of `tests.generate.prepare`: an `ai_calls` row awaiting E-13 consent
/// (same manifest shape as `fix.prepareAi`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestGeneratePrepareResult {
    pub ai_call_id: String,
    /// BYOK provider; `null` for CLI / local connections.
    pub provider: Option<AiProvider>,
    /// `byok` | `cli` | `local`.
    pub connection_kind: AiConnectionKind,
    /// E-13 target label; `display_name` equals this value.
    pub provider_label: String,
    pub display_name: String,
    pub model: String,
    pub context_hash: String,
    pub context_bytes: u32,
    pub status: String,
    pub items: Vec<AiContextItem>,
    pub not_sent: Vec<String>,
}

/// One file of a generated test proposal (E-32 / `tests.generate.get`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GeneratedTestFile {
    pub path: String,
    pub is_new: bool,
    /// `add` | `modify`
    pub change_type: String,
    pub content_sha256: String,
    pub diff: String,
    /// Complete proposed file content; shown on E-32 and required for the approved write.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub content: Option<String>,
    /// True when this modify changes an existing test file's expectation (#16 guard rule).
    pub expectation_changed: bool,
}

/// One file of the `test_write` approval payload (E-32): full content + diff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestWriteFile {
    pub path: String,
    /// `add` | `modify`
    pub change_type: String,
    pub is_new: bool,
    pub content_sha256: String,
    pub content: String,
    pub diff: String,
}

/// Everything the E-32 "generated files" approval screen shows; stored as the
/// `test_write` approval payload and bound by `payload_hash`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestWriteApprovalPayload {
    pub kind: String,
    pub generated_test_id: String,
    pub target: TestGenerationTarget,
    pub session_id: String,
    /// Test environment address for `.NET` API tests; for `angular_e2e` the selected
    /// application base URL (becomes `use.baseURL` in the generated Playwright config).
    pub test_env_url: Option<String>,
    /// Resolved workspace-relative `.csproj`/`.sln` the generated tests will run with;
    /// for `angular_e2e` the Playwright config path (`playwright.config.ts` or the existing config).
    pub test_project: String,
    pub files: Vec<TestWriteFile>,
    /// Fixed true: approving writes the files and starts the test run.
    pub run_after_approval: bool,
    /// True when a modify changes an existing test file's expectation; requires
    /// `confirmations.test_expectation_change=true` and is reported separately.
    pub test_expectation_changed: bool,
    pub expectation_change_files: Vec<String>,
    pub requires_confirmations: Vec<String>,
    pub statements: Vec<String>,
    pub reversibility: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestsGeneratePrepareWriteParams {
    pub generated_test_id: String,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

/// Result of `tests.generate.prepareWrite`: a pending `test_write` approval (E-32).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestGeneratePrepareWriteResult {
    pub approval_id: String,
    pub payload_hash: String,
    pub payload: TestWriteApprovalPayload,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestsGenerateGetParams {
    pub generated_test_id: String,
}

/// A generated test proposal row (`generated_tests`), returned by
/// `tests.generate.get` for reloading E-32 after navigation/restart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GeneratedTest {
    pub id: String,
    pub session_id: String,
    pub target: TestGenerationTarget,
    pub selection: TestGenerateSelection,
    pub files: Vec<GeneratedTestFile>,
    /// `proposed` | `approved_written` | `rejected` | `failed`
    pub state: String,
    pub approval_id: Option<String>,
    pub snapshot_id: Option<String>,
    pub ai_call_id: Option<String>,
    pub run_id: Option<String>,
    pub test_expectation_changed: bool,
    pub expectation_change_files: Vec<String>,
    pub created_at: String,
    pub written_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct TestsFixPrepareAiParams {
    pub test_result_id: String,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

/// Result of `tests.fix.prepareAi`: an `ai_calls` row awaiting E-13 consent for
/// a failed .NET test (same manifest shape as `fix.prepareAi`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestFixPrepareAiResult {
    pub ai_call_id: String,
    pub test_result_id: String,
    /// BYOK provider; `null` for CLI / local connections.
    pub provider: Option<AiProvider>,
    /// `byok` | `cli` | `local`.
    pub connection_kind: AiConnectionKind,
    /// E-13 target label; `display_name` equals this value.
    pub provider_label: String,
    pub display_name: String,
    pub model: String,
    pub context_hash: String,
    pub context_bytes: u32,
    pub status: String,
    pub items: Vec<AiContextItem>,
    pub not_sent: Vec<String>,
}

// ---------------------------------------------------------------------------
// packages.* (#18/#19/#20) — package inventory & advisories, approved update
// with verification and revert, post-update AI error analysis + approved fix
// ---------------------------------------------------------------------------

/// Target frameworks of one `.csproj` project (`dotnet_tfm`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageTfms {
    /// Workspace-relative project path (forward slashes).
    pub project: String,
    pub tfms: Vec<String>,
}

/// Machine-level .NET state read (never modified) by `packages.inventory.refresh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageDotnetSdk {
    /// `global.json` SDK pin when the workspace has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub global_json_pin: Option<String>,
    /// Raw `dotnet --list-sdks` lines (e.g. `10.0.100 [C:\Program Files\dotnet\sdk]`).
    pub installed_sdks: Vec<String>,
    /// Raw `dotnet --list-runtimes` lines (e.g. `Microsoft.NETCore.App 10.0.0 [...]`).
    pub installed_runtimes: Vec<String>,
}

/// Deterministic guidance for the machine-level .NET SDK/runtime state (#18, D14).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SdkGuidance {
    /// `ok` | `missing` | `mismatch`
    pub status: String,
    /// Turkish message shown to the user.
    pub message: String,
    /// Turkish next steps; Duyarga never installs or updates an SDK.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub guidance: Option<String>,
}

/// Counts shown in the inventory header.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
pub struct PackageInventorySummary {
    pub total_items: u32,
    pub vuln_items: u32,
    pub outdated_items: u32,
}

/// One stored inventory snapshot (`package_inventories` + items + advisories).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageInventory {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    /// `complete` | `partial` | `failed`
    pub state: String,
    pub dotnet_tfm: Vec<PackageTfms>,
    pub dotnet_sdk: PackageDotnetSdk,
    pub sdk_guidance: SdkGuidance,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub angular_version: Option<String>,
    /// Workspace-relative lock files that were read (e.g. `packages.lock.json`, `package-lock.json`).
    pub lockfiles: Vec<String>,
    pub summary: PackageInventorySummary,
    pub created_at: String,
    pub items: Vec<InventoryItem>,
}

/// One package (direct or transitive) of an inventory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InventoryItem {
    pub id: String,
    /// `nuget` | `npm`
    pub ecosystem: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub installed_version: Option<String>,
    /// Declared range/attribute (`^22.1.0`, `[13.0.1, )`) when the manifest carries one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub requested_range: Option<String>,
    pub is_direct: bool,
    pub is_dev: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub latest_version: Option<String>,
    /// `registry` | `kb` | `unknown`
    pub latest_source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub proposed_version: Option<String>,
    /// `none` | `patch` | `minor` | `major` | `unknown`
    pub update_type: String,
    pub is_outdated: bool,
    pub advisory_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub source_file: Option<String>,
    /// `package_reference` | `central_package` | `lockfile_transitive` | `npm_dependency`
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub dependency_kind: Option<String>,
    /// `known` | `partial` | `unknown` (how much the KB knows about this package).
    pub knowledge: String,
    pub advisories: Vec<PackageAdvisory>,
}

/// One advisory row matching the installed version of an item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageAdvisory {
    pub id: String,
    pub osv_id: String,
    pub aliases: Vec<String>,
    pub cve_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub summary: Option<String>,
    /// `critical` | `high` | `medium` | `low` | `info` | `unknown`
    pub severity: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub severity_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cvss_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cvss_vector: Option<String>,
    /// `true` in CISA KEV, `false` not listed (CVE known), `null` unknown (no CVE id).
    pub kev: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kev_due_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub epss_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub epss_percentile: Option<f64>,
    pub fixed_versions: Vec<String>,
    pub kb_snapshot_version: String,
    /// `known` | `partial` | `unknown`
    pub knowledge: String,
}

/// `packages.inventory.refresh` params: optional session to attach the inventory to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct PackagesInventoryRefreshParams {
    #[serde(default)]
    #[ts(optional)]
    pub session_id: Option<String>,
}

/// Result of `packages.inventory.refresh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InventoryRefreshResult {
    pub inventory: PackageInventory,
}

/// `packages.inventory.latest` params: optional session filter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct PackagesInventoryLatestParams {
    #[serde(default)]
    #[ts(optional)]
    pub session_id: Option<String>,
}

/// Result of `packages.inventory.latest`; `inventory` is `null` when none exists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InventoryLatestResult {
    pub inventory: Option<PackageInventory>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct PackagesInventoryGetParams {
    pub inventory_id: String,
}

/// Result of `packages.inventory.get`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InventoryGetResult {
    pub inventory: PackageInventory,
}

/// One requested package update of `packages.prepareUpdate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct PackageUpdateRequestItem {
    pub inventory_item_id: String,
    /// Target version: exact semver (npm) or normalized 4-part NuGet version.
    pub to_version: String,
}

/// `packages.prepareUpdate` params (E-27).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct PackagesPrepareUpdateParams {
    pub inventory_id: String,
    pub items: Vec<PackageUpdateRequestItem>,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

/// One planned item of the update approval payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageUpdatePlanItem {
    pub inventory_item_id: String,
    pub package: String,
    pub ecosystem: String,
    pub from_version: String,
    pub to_version: String,
    pub update_type: String,
}

/// One dependency file the approved update will change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageUpdatePlanFile {
    pub path: String,
    /// Always `modify` in this build.
    pub change_type: String,
}

/// Everything the E-27 update approval screen shows; stored as the approval
/// payload and bound by `payload_hash`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageUpdateApprovalPayload {
    pub update_id: String,
    pub inventory_id: String,
    pub items: Vec<PackageUpdatePlanItem>,
    pub files: Vec<PackageUpdatePlanFile>,
    /// True when at least one item is a major update; requires `confirmations.major_ack=true`.
    pub has_major: bool,
    /// Deterministic steps the approved update will run, in order.
    pub steps: Vec<String>,
    pub reversibility_note: String,
    /// Fixed approval statements (Turkish) shown on E-27.
    pub statements: Vec<String>,
}

/// Result of `packages.prepareUpdate`: a pending `package_update` approval (E-27).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageUpdatePrepareResult {
    pub approval_id: String,
    pub payload_hash: String,
    pub payload: PackageUpdateApprovalPayload,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct PackagesUpdateIdParams {
    pub update_id: String,
}

/// One item of a stored package update.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageUpdateItem {
    /// The `inventory_items.id` the update starts from; omitted for synthesized rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub item_id: Option<String>,
    pub package: String,
    pub ecosystem: String,
    pub from_version: String,
    pub to_version: String,
    pub update_type: String,
}

/// One dependency file touched by an update, with before/after SHA-256.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageUpdateFile {
    pub path: String,
    pub change_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub before_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub after_sha256: Option<String>,
}

/// One recorded step of an update run (`steps_json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageUpdateStep {
    /// `snapshot` | `edit` | `restore` | `build` | `test`
    pub step: String,
    /// `pending` | `running` | `done` | `failed` | `skipped`
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub message: Option<String>,
}

/// Test totals of the update verification run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
pub struct PackageUpdateTestSummary {
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub total: u32,
}

/// One stored package update (`updates` row + plan items), returned by
/// `packages.update.get` and `packages.update.revert`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackageUpdate {
    pub id: String,
    pub inventory_id: String,
    pub session_id: String,
    /// `proposed` | `approved` | `running` | `applied` | `verified` | `unverified` | `reverted` | `cancelled` | `failed`
    pub state: String,
    pub has_major: bool,
    pub items: Vec<PackageUpdateItem>,
    pub files: Vec<PackageUpdateFile>,
    pub steps: Vec<PackageUpdateStep>,
    /// Unified diff of the edited dependency files (bounded, masked).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub diff: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub build_ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub test_summary: Option<PackageUpdateTestSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_message: Option<String>,
    /// Deterministic Turkish next steps when the update is `unverified`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub guidance: Option<String>,
    /// Latest update-fix (`fixes` row, `origin='ai_update_fix'`) linked to this update.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fix_id: Option<String>,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub finished_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reverted_at: Option<String>,
}

/// `packages.fix.prepareAi` params (E-29): AI error analysis of an unverified update.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct PackagesFixPrepareAiParams {
    pub update_id: String,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

/// Result of `packages.fix.prepareAi`: an `ai_calls` row awaiting E-13 consent
/// (same manifest shape as `fix.prepareAi`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpdateFixPrepareAiResult {
    pub ai_call_id: String,
    pub update_id: String,
    /// BYOK provider; `null` for CLI / local connections.
    pub provider: Option<AiProvider>,
    /// `byok` | `cli` | `local`.
    pub connection_kind: AiConnectionKind,
    /// E-13 target label; `display_name` equals this value.
    pub provider_label: String,
    pub display_name: String,
    pub model: String,
    pub context_hash: String,
    pub context_bytes: u32,
    pub status: String,
    pub items: Vec<AiContextItem>,
    pub not_sent: Vec<String>,
}

// ---------------------------------------------------------------------------
// git.* / autoPlan.* (#21 GitHub connection + changes + approved branch/commit/
// push; #22 approved PR + CI watching; #23 deterministic "auto select" plan)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct GitStatusParams {
    pub workspace_id: String,
}

/// Detected git remote of the workspace (sanitized; never contains userinfo).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitRemote {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub url_sanitized: Option<String>,
    pub kind: GitRemoteKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub owner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub repo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub host: Option<String>,
}

/// One changed file of the workspace (`git status --porcelain=v2` + numstat).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitChange {
    pub path: String,
    pub status: GitChangeStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub added: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub removed: Option<u32>,
}

/// Aggregate of the working-tree changes (`git diff --numstat -z HEAD` + untracked files).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitDiffSummary {
    pub files_changed: u32,
    pub added: u32,
    pub removed: u32,
}

/// Result of `git.status`: read-only snapshot of the workspace git state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitStatus {
    pub is_repo: bool,
    pub workspace_id: String,
    pub remote: GitRemote,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub default_branch: Option<String>,
    /// Local heuristic: true when the current branch is the remote default branch.
    /// The authoritative protection check runs before an approved push.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub is_protected_branch: Option<bool>,
    pub changes: Vec<GitChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub diff_summary: Option<GitDiffSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub suggested_commit_message: Option<String>,
    pub github_connected: bool,
    pub auto_select_enabled: bool,
    /// `not_a_git_repo` | `unsupported_remote_host` | `no_remote` | `github_not_connected`
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub blocked_reason: Option<String>,
}

/// Result of `git.auth.status` / `git.auth.setPat` / `git.auth.signOut`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitAuthStatus {
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub method: Option<GitAuthMethod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub login: Option<String>,
    /// True when a GitHub App client id is configured (`DUYARGA_GITHUB_CLIENT_ID`).
    pub app_configured: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct GitAuthSetPatParams {
    pub token: String,
}

/// Result of `git.auth.startDeviceFlow` (E-31 user code + verification page).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DeviceFlowStart {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u32,
    pub interval: u32,
}

/// Result of `git.auth.pollDeviceFlow` (one poll; honors `interval` and `slow_down`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DeviceFlowPoll {
    pub state: DeviceFlowState,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub login: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_code: Option<String>,
}

/// Parameters of `git.prepareBranch` / `git.prepareCommit` / `git.preparePush` /
/// `git.preparePr`: the workspace defaults to the active one; the session
/// defaults to the workspace's latest active session (or a new "Git oturumu").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct GitPrepareBranchParams {
    pub name: String,
    #[serde(default)]
    #[ts(optional)]
    pub session_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct GitPrepareCommitParams {
    pub files: Vec<String>,
    pub message: String,
    #[serde(default)]
    #[ts(optional)]
    pub session_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct GitPreparePushParams {
    #[serde(default)]
    #[ts(optional)]
    pub session_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct GitPreparePrParams {
    pub title: String,
    pub body: String,
    pub include_evidence: bool,
    #[serde(default)]
    #[ts(optional)]
    pub session_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

/// Approval payload of `git_branch_create` (E-36): everything the screen shows
/// is inside the hashed payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitBranchApprovalPayload {
    pub kind: String,
    pub workspace_id: String,
    pub workspace_name: String,
    pub session_id: String,
    pub name: String,
    pub from_branch: String,
    pub remote: GitRemote,
    pub statements: Vec<String>,
}

/// Approval payload of `git_commit` (E-37): explicit file list, branch, message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitCommitApprovalPayload {
    pub kind: String,
    pub workspace_id: String,
    pub workspace_name: String,
    pub session_id: String,
    pub files: Vec<String>,
    pub changes: Vec<GitChange>,
    pub branch: String,
    pub message: String,
    pub remote: GitRemote,
    pub diff_summary: GitDiffSummary,
    pub statements: Vec<String>,
}

/// Approval payload of `git_push` (E-38): branch, remote, commit SHA.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitPushApprovalPayload {
    pub kind: String,
    pub workspace_id: String,
    pub workspace_name: String,
    pub session_id: String,
    pub branch: String,
    pub remote: GitRemote,
    pub commit_sha: String,
    pub commit_subject: String,
    pub statements: Vec<String>,
}

/// Approval payload of `git_pr_create` (E-39): title, body (with optional
/// evidence markdown summary), head/base, remote, files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitPrApprovalPayload {
    pub kind: String,
    pub workspace_id: String,
    pub workspace_name: String,
    pub session_id: String,
    pub title: String,
    pub body: String,
    pub head: String,
    pub base: String,
    pub remote: GitRemote,
    pub files: Vec<String>,
    pub commit_sha: String,
    pub include_evidence: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub evidence_summary: Option<String>,
    pub statements: Vec<String>,
}

/// Result of `git.prepare*`: a pending approval row to decide via `approvals.decide`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitPrepareResult {
    pub approval_id: String,
    pub payload_hash: String,
    #[ts(type = "unknown")]
    pub payload: Value,
}

/// One executed git action (`git_actions` row), also stored as the approval's `result`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitAction {
    pub id: String,
    pub session_id: String,
    pub kind: GitActionKind,
    pub status: GitActionStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub files: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub remote: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub commit_sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pr_number: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pr_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub output_summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_message: Option<String>,
    pub started_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub finished_at: Option<String>,
}

/// One check of the CI status summary (`check-runs` / legacy `statuses` / `actions/runs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CiCheck {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub conclusion: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub url: Option<String>,
}

/// CI evaluation of the PR head commit; failed step name/url/summary included.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CiSummary {
    pub overall: CiStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub failed_step_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub failed_step_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub failed_step_summary: Option<String>,
    pub checks: Vec<CiCheck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// One pull request record (`pr_records` row) with the last known CI state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PullRequestRecord {
    pub id: String,
    pub workspace_id: String,
    pub session_id: String,
    pub number: u32,
    pub url: String,
    pub title: String,
    pub head_branch: String,
    pub base_branch: String,
    /// `open` | `closed` | `merged`
    pub state: String,
    pub last_ci_status: CiStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_ci_checked_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_ci_summary: Option<CiSummary>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct GitPrsListParams {
    pub workspace_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitPrsListResult {
    pub prs: Vec<PullRequestRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct GitPrRefreshCiParams {
    pub pr_id: String,
}

/// Typed parameters of an auto-plan step (a superset struct; only the fields
/// relevant for the step kind are populated). `pr_id` is set on `ci_watch`
/// once the PR exists; `reason` explains a `skipped` step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
pub struct AutoPlanStepParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub files: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub remote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub include_evidence: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pr_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<String>,
}

/// Editable fields of `autoPlan.editStep` (validated per step kind).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AutoPlanStepEditParams {
    #[serde(default)]
    #[ts(optional)]
    pub branch: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub files: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional)]
    pub message: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub remote: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub title: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub body: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub include_evidence: Option<bool>,
}

/// One step of an auto plan (`auto_plan_steps` row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AutoPlanStep {
    pub id: String,
    pub ord: u32,
    pub kind: AutoPlanStepKind,
    pub params: AutoPlanStepParams,
    pub params_edited: bool,
    pub state: AutoPlanStepState,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub approval_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub git_action_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub result_summary: Option<String>,
}

/// An "auto select" plan (`auto_plans` row) with its ordered steps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AutoPlan {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub state: AutoPlanState,
    pub base_head_sha: String,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub closed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub close_reason: Option<String>,
    pub steps: Vec<AutoPlanStep>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AutoPlanGenerateParams {
    #[serde(default)]
    #[ts(optional)]
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AutoPlanIdParams {
    pub plan_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AutoPlanStepIdParams {
    pub step_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AutoPlanEditStepParams {
    pub step_id: String,
    pub params: AutoPlanStepEditParams,
}

/// Result of `autoPlan.prepareStep`: the pending approval to decide via
/// `approvals.decide` (`kind` is one of the four `git_*` approval kinds).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AutoPlanPrepareStepResult {
    pub approval_id: String,
    pub step_id: String,
    pub plan_id: String,
    pub kind: AutoPlanStepKind,
    pub payload_hash: String,
    #[ts(type = "unknown")]
    pub payload: Value,
}

// ---------------------------------------------------------------------------
// appUpdate.* (#32, architecture §5.2, §13.6 P0)
// ---------------------------------------------------------------------------

macro_rules! app_update_string_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        $(#[$meta])*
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

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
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

app_update_string_enum!(
    /// Update channel (`app_update_state.channel`): `stable` | `beta`.
    AppUpdateChannel {
        Stable => "stable",
        Beta => "beta",
    }
);

app_update_string_enum!(
    /// Result of the last channel check (`app_update_state.last_check_status`).
    AppUpdateCheckStatus {
        Idle => "idle",
        UpToDate => "up_to_date",
        Available => "available",
        Offline => "offline",
        Error => "error",
    }
);

app_update_string_enum!(
    /// Install state machine (`app_update_state.state`).
    AppUpdateState {
        Idle => "idle",
        Downloading => "downloading",
        Ready => "ready",
        Installing => "installing",
        Failed => "failed",
    }
);

app_update_string_enum!(
    /// Signature verification status (`app_update_state.signature_status`).
    AppUpdateSignatureStatus {
        Pending => "pending",
        Verified => "verified",
        Rejected => "rejected",
    }
);

/// Result of `appUpdate.check` (manual or hourly; read-only GET `latest.json`).
/// A failed check is returned as a result with `status` `offline`/`error` and
/// `error_code`, not as an error envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AppUpdateCheckResult {
    pub current_version: String,
    pub channel: AppUpdateChannel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub latest_version: Option<String>,
    pub status: AppUpdateCheckStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_code: Option<String>,
}

/// Params of `appUpdate.prepareInstall`; `version` must be the latest version
/// reported by the last `available` check. Never downloads anything.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AppUpdatePrepareInstallParams {
    pub version: String,
}

/// Result of `appUpdate.prepareInstall`: the single-use confirmation token the
/// UI passes to `appUpdate.install` after the user confirms the install.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AppUpdatePrepareInstallResult {
    pub confirm_token: String,
}

/// Params of `appUpdate.install`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AppUpdateInstallParams {
    pub confirm_token: String,
}

/// Result of `appUpdate.install`: on success `state` is `installing` and
/// `installed_version` is the version that will run after the restart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AppUpdateInstallResult {
    pub state: AppUpdateState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub installed_version: Option<String>,
}
