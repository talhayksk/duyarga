//! Plain row structs returned by the repositories and inputs for inserts.
//! Enum columns are parsed into `duyarga-contract` vocabulary types.

use duyarga_contract::commands::{
    AppUpdateChannel, AppUpdateCheckStatus, AppUpdateSignatureStatus, AppUpdateState, Consent,
    RulePackStatus, Workspace,
};
use duyarga_contract::d_event::{
    DBrowser, DBytesQuality, DCaptureBackend, DContentVisibility, DDirection, DExtensionInstallState,
    DExtensionKind, DExtensionStatus, DEvent, DHostSource, DMonitoringPeriod, DPlatform, DProtocol,
    DRecordsAction, DServiceState, DStopReason,
};
use duyarga_contract::vocab::{
    Confidence, ConsentKind, FindingStatus, Origin, ScanKind, ScanStatus, ScanTrigger, SessionStatus,
    Severity, WorkspaceKind,
};
use rusqlite::Row;
use serde::{Deserialize, Serialize};

fn parse_enum<T: std::str::FromStr<Err = String>>(wire: String, column: &str) -> rusqlite::Result<T> {
    wire.parse::<T>().map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("column {column}: {e}"),
            )),
        )
    })
}

fn parse_opt_enum<T: std::str::FromStr<Err = String>>(
    wire: Option<String>,
    column: &str,
) -> rusqlite::Result<Option<T>> {
    match wire {
        Some(w) => Ok(Some(parse_enum(w, column)?)),
        None => Ok(None),
    }
}

// ---------------------------------------------------------------------------
// settings
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct SettingRow {
    pub key: String,
    pub value_json: String,
    pub updated_at: String,
}

// ---------------------------------------------------------------------------
// workspaces
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct WorkspaceRow {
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

impl WorkspaceRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind: String = row.get("kind")?;
        Ok(Self {
            id: row.get("id")?,
            name: row.get("name")?,
            path: row.get("path")?,
            kind: parse_enum(kind, "workspaces.kind")?,
            dotnet_tfm: row.get("dotnet_tfm")?,
            dotnet_sdk_pin: row.get("dotnet_sdk_pin")?,
            angular_version: row.get("angular_version")?,
            is_git_repo: row.get::<_, i64>("is_git_repo")? != 0,
            git_remote_url: row.get("git_remote_url")?,
            git_remote_provider: row.get("git_remote_provider")?,
            git_default_branch: row.get("git_default_branch")?,
            last_opened_at: row.get("last_opened_at")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }

    pub fn to_contract(&self) -> Workspace {
        Workspace {
            id: self.id.clone(),
            name: self.name.clone(),
            path: self.path.clone(),
            kind: self.kind,
            dotnet_tfm: self.dotnet_tfm.clone(),
            dotnet_sdk_pin: self.dotnet_sdk_pin.clone(),
            angular_version: self.angular_version.clone(),
            is_git_repo: self.is_git_repo,
            git_remote_url: self.git_remote_url.clone(),
            git_remote_provider: self.git_remote_provider.clone(),
            git_default_branch: self.git_default_branch.clone(),
            last_opened_at: self.last_opened_at.clone(),
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// sessions
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct SessionRow {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub status: SessionStatus,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub app_version: String,
    pub kb_snapshot_version: Option<String>,
    pub rule_pack_versions_json: Option<String>,
}

impl SessionRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let status: String = row.get("status")?;
        Ok(Self {
            id: row.get("id")?,
            workspace_id: row.get("workspace_id")?,
            title: row.get("title")?,
            status: parse_enum(status, "sessions.status")?,
            started_at: row.get("started_at")?,
            ended_at: row.get("ended_at")?,
            app_version: row.get("app_version")?,
            kb_snapshot_version: row.get("kb_snapshot_version")?,
            rule_pack_versions_json: row.get("rule_pack_versions_json")?,
        })
    }
}

// ---------------------------------------------------------------------------
// consents
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct ConsentRow {
    pub id: String,
    pub kind: ConsentKind,
    pub text_id: String,
    pub text_version: String,
    pub text_sha256: String,
    pub subject_label: String,
    pub granted: bool,
    pub granted_at: String,
    pub revoked_at: Option<String>,
    pub related_session_id: Option<String>,
}

impl ConsentRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind: String = row.get("kind")?;
        Ok(Self {
            id: row.get("id")?,
            kind: parse_enum(kind, "consents.kind")?,
            text_id: row.get("text_id")?,
            text_version: row.get("text_version")?,
            text_sha256: row.get("text_sha256")?,
            subject_label: row.get("subject_label")?,
            granted: row.get::<_, i64>("granted")? != 0,
            granted_at: row.get("granted_at")?,
            revoked_at: row.get("revoked_at")?,
            related_session_id: row.get("related_session_id")?,
        })
    }

    pub fn to_contract(&self) -> Consent {
        Consent {
            id: self.id.clone(),
            kind: self.kind,
            text_id: self.text_id.clone(),
            text_version: self.text_version.clone(),
            text_sha256: self.text_sha256.clone(),
            subject_label: self.subject_label.clone(),
            granted: self.granted,
            granted_at: self.granted_at.clone(),
            revoked_at: self.revoked_at.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// kb_snapshots / rule_packs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct KbSnapshotRow {
    pub id: String,
    pub version: String,
    pub built_at: String,
    pub activated_at: Option<String>,
    pub state: String,
    pub origin: String,
    pub source_manifest_json: String,
    pub ecosystems_json: String,
    pub counts_json: String,
    pub manifest_sha256: String,
    pub signature_status: String,
    pub db_path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RulePackRow {
    pub id: String,
    pub pack_id: String,
    pub version: String,
    pub language: String,
    pub engine_min_version: String,
    pub rule_count: u32,
    pub sha256: String,
    pub signature_status: String,
    pub signer_key_id: Option<String>,
    pub installed_at: String,
    pub activated_at: Option<String>,
    pub state: String,
}

impl RulePackRow {
    pub fn to_contract(&self) -> RulePackStatus {
        RulePackStatus {
            pack_id: self.pack_id.clone(),
            version: self.version.clone(),
            language: self.language.clone(),
            rule_count: self.rule_count,
            sha256: self.sha256.clone(),
            signature_status: self.signature_status.clone(),
            signer_key_id: self.signer_key_id.clone(),
            state: self.state.clone(),
            installed_at: self.installed_at.clone(),
            activated_at: self.activated_at.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// scans
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct ScanRow {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub kind: ScanKind,
    pub trigger: ScanTrigger,
    pub parents_json: Option<String>,
    pub status: ScanStatus,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub duration_ms: Option<i64>,
    pub files_total: Option<i64>,
    pub files_scanned: Option<i64>,
    pub files_skipped_json: Option<String>,
    pub kb_snapshot_version: String,
    pub rule_pack_versions_json: String,
    pub summary_json: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

impl ScanRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind: String = row.get("kind")?;
        let trigger: String = row.get("trigger")?;
        let status: String = row.get("status")?;
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            workspace_id: row.get("workspace_id")?,
            kind: parse_enum(kind, "scans.kind")?,
            trigger: parse_enum(trigger, "scans.trigger")?,
            parents_json: row.get("parents_json")?,
            status: parse_enum(status, "scans.status")?,
            started_at: row.get("started_at")?,
            finished_at: row.get("finished_at")?,
            duration_ms: row.get("duration_ms")?,
            files_total: row.get("files_total")?,
            files_scanned: row.get("files_scanned")?,
            files_skipped_json: row.get("files_skipped_json")?,
            kb_snapshot_version: row.get("kb_snapshot_version")?,
            rule_pack_versions_json: row.get("rule_pack_versions_json")?,
            summary_json: row.get("summary_json")?,
            error_code: row.get("error_code")?,
            error_message: row.get("error_message")?,
        })
    }
}

/// Parsed content of `scans.summary_json`.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct ScanSummaryData {
    #[serde(default)]
    pub findings_total: u32,
    #[serde(default)]
    pub by_class: std::collections::BTreeMap<String, u32>,
    #[serde(default)]
    pub by_severity: std::collections::BTreeMap<String, u32>,
    #[serde(default)]
    pub unsupported_files: u32,
    #[serde(default)]
    pub skipped_rules: Vec<String>,
    #[serde(default)]
    pub secret_scan_skipped_files: u32,
}

// ---------------------------------------------------------------------------
// update_runs (knowledge-base / rule-pack updater, ticket #05)
// ---------------------------------------------------------------------------

pub const UPDATE_RUN_COLUMNS: &str = "id, kind, \"trigger\", started_at, finished_at, status, from_version, to_version, source, bytes_in, error_code, error_message";

#[derive(Debug, Clone, PartialEq)]
pub struct UpdateRunRow {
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
    pub bytes_in: i64,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

impl UpdateRunRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            kind: row.get("kind")?,
            trigger: row.get("trigger")?,
            started_at: row.get("started_at")?,
            finished_at: row.get("finished_at")?,
            status: row.get("status")?,
            from_version: row.get("from_version")?,
            to_version: row.get("to_version")?,
            source: row.get("source")?,
            bytes_in: row.get("bytes_in")?,
            error_code: row.get("error_code")?,
            error_message: row.get("error_message")?,
        })
    }
}

/// Input for `insert_update_run`; starts in status `running`.
pub struct NewUpdateRun<'a> {
    pub id: &'a str,
    pub kind: &'a str,
    pub trigger: &'a str,
    pub started_at: &'a str,
    pub from_version: Option<&'a str>,
}

// ---------------------------------------------------------------------------
// findings
// ---------------------------------------------------------------------------

pub const FINDING_COLUMNS: &str = "id, session_id, workspace_id, origin, rule_id, rule_pack_version, title, description, why, \
fix_guidance_json, cwe_id, cwe_title, category, severity, severity_source, confidence, file_path, start_line, end_line, \
location_json, snippet_masked, snippet_sha256, dependency_json, fingerprint, status, status_note, first_scan_id, \
last_scan_id, verified_by_scan_id, supersedes_finding_id, first_seen_at, last_seen_at, verified_at, fixed_at, \
created_at, updated_at";

#[derive(Debug, Clone, PartialEq)]
pub struct FindingRow {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub origin: Origin,
    pub rule_id: Option<String>,
    pub rule_pack_version: Option<String>,
    pub title: String,
    pub description: String,
    pub why: Option<String>,
    pub fix_guidance_json: Option<String>,
    pub cwe_id: Option<String>,
    pub cwe_title: Option<String>,
    pub category: Option<String>,
    pub severity: Severity,
    pub severity_source: Option<String>,
    pub confidence: Option<Confidence>,
    pub file_path: Option<String>,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
    pub location_json: String,
    pub snippet_masked: Option<String>,
    pub snippet_sha256: Option<String>,
    pub dependency_json: Option<String>,
    pub fingerprint: String,
    pub status: FindingStatus,
    pub status_note: Option<String>,
    pub first_scan_id: Option<String>,
    pub last_scan_id: Option<String>,
    pub verified_by_scan_id: Option<String>,
    pub supersedes_finding_id: Option<String>,
    pub first_seen_at: String,
    pub last_seen_at: String,
    pub verified_at: Option<String>,
    pub fixed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl FindingRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let origin: String = row.get("origin")?;
        let severity: String = row.get("severity")?;
        let confidence: Option<String> = row.get("confidence")?;
        let status: String = row.get("status")?;
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            workspace_id: row.get("workspace_id")?,
            origin: parse_enum(origin, "findings.origin")?,
            rule_id: row.get("rule_id")?,
            rule_pack_version: row.get("rule_pack_version")?,
            title: row.get("title")?,
            description: row.get("description")?,
            why: row.get("why")?,
            fix_guidance_json: row.get("fix_guidance_json")?,
            cwe_id: row.get("cwe_id")?,
            cwe_title: row.get("cwe_title")?,
            category: row.get("category")?,
            severity: parse_enum(severity, "findings.severity")?,
            severity_source: row.get("severity_source")?,
            confidence: parse_opt_enum(confidence, "findings.confidence")?,
            file_path: row.get("file_path")?,
            start_line: row.get::<_, Option<i64>>("start_line")?.map(|v| v as u32),
            end_line: row.get::<_, Option<i64>>("end_line")?.map(|v| v as u32),
            location_json: row.get("location_json")?,
            snippet_masked: row.get("snippet_masked")?,
            snippet_sha256: row.get("snippet_sha256")?,
            dependency_json: row.get("dependency_json")?,
            fingerprint: row.get("fingerprint")?,
            status: parse_enum(status, "findings.status")?,
            status_note: row.get("status_note")?,
            first_scan_id: row.get("first_scan_id")?,
            last_scan_id: row.get("last_scan_id")?,
            verified_by_scan_id: row.get("verified_by_scan_id")?,
            supersedes_finding_id: row.get("supersedes_finding_id")?,
            first_seen_at: row.get("first_seen_at")?,
            last_seen_at: row.get("last_seen_at")?,
            verified_at: row.get("verified_at")?,
            fixed_at: row.get("fixed_at")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }
}

/// Input row for `findings` insert; status/timestamps are filled by the repo.
#[derive(Debug, Clone, PartialEq)]
pub struct NewFindingRow {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub origin: Origin,
    pub rule_id: Option<String>,
    pub rule_pack_version: Option<String>,
    pub title: String,
    pub description: String,
    pub why: Option<String>,
    pub fix_guidance_json: Option<String>,
    pub cwe_id: Option<String>,
    pub cwe_title: Option<String>,
    pub category: Option<String>,
    pub severity: Severity,
    pub severity_source: Option<String>,
    pub confidence: Option<Confidence>,
    pub file_path: Option<String>,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
    pub location_json: String,
    pub snippet_masked: Option<String>,
    pub snippet_sha256: Option<String>,
    pub dependency_json: Option<String>,
    pub fingerprint: String,
    pub scan_id: String,
    /// Set by a verification rescan when the finding was still produced; `None` otherwise.
    pub supersedes_finding_id: Option<String>,
}

// ---------------------------------------------------------------------------
// finding_decisions (#06/#08)
// ---------------------------------------------------------------------------

pub const DECISION_COLUMNS: &str = "id, finding_id, session_id, option, status_before, status_after, user_note, \
own_proposal_text, ai_call_id, fix_id, approval_id, rescan_scan_id, outcome, is_bulk, decided_by, decided_at, \
client_request_id";

#[derive(Debug, Clone, PartialEq)]
pub struct DecisionRow {
    pub id: String,
    pub finding_id: String,
    pub session_id: String,
    pub option: String,
    pub status_before: FindingStatus,
    pub status_after: FindingStatus,
    pub user_note: Option<String>,
    pub own_proposal_text: Option<String>,
    pub ai_call_id: Option<String>,
    pub fix_id: Option<String>,
    pub approval_id: Option<String>,
    pub rescan_scan_id: Option<String>,
    pub outcome: Option<String>,
    pub is_bulk: bool,
    pub decided_by: String,
    pub decided_at: String,
    pub client_request_id: Option<String>,
}

impl DecisionRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let before: String = row.get("status_before")?;
        let after: String = row.get("status_after")?;
        Ok(Self {
            id: row.get("id")?,
            finding_id: row.get("finding_id")?,
            session_id: row.get("session_id")?,
            option: row.get("option")?,
            status_before: parse_enum(before, "finding_decisions.status_before")?,
            status_after: parse_enum(after, "finding_decisions.status_after")?,
            user_note: row.get("user_note")?,
            own_proposal_text: row.get("own_proposal_text")?,
            ai_call_id: row.get("ai_call_id")?,
            fix_id: row.get("fix_id")?,
            approval_id: row.get("approval_id")?,
            rescan_scan_id: row.get("rescan_scan_id")?,
            outcome: row.get("outcome")?,
            is_bulk: row.get::<_, i64>("is_bulk")? != 0,
            decided_by: row.get("decided_by")?,
            decided_at: row.get("decided_at")?,
            client_request_id: row.get("client_request_id")?,
        })
    }
}

/// Input for `finding_decisions` insert (append-only history).
pub struct NewDecisionRow<'a> {
    pub id: &'a str,
    pub finding_id: &'a str,
    pub session_id: &'a str,
    pub option: &'a str,
    pub status_before: FindingStatus,
    pub status_after: FindingStatus,
    pub user_note: Option<&'a str>,
    pub own_proposal_text: Option<&'a str>,
    pub ai_call_id: Option<&'a str>,
    pub fix_id: Option<&'a str>,
    pub approval_id: Option<&'a str>,
    pub rescan_scan_id: Option<&'a str>,
    pub outcome: Option<&'a str>,
    pub is_bulk: bool,
    pub decided_by: &'a str,
    pub decided_at: &'a str,
    pub client_request_id: Option<&'a str>,
}

// ---------------------------------------------------------------------------
// approvals (#07/#08)
// ---------------------------------------------------------------------------

pub const APPROVAL_COLUMNS: &str = "id, session_id, kind, subject_type, subject_id, status, payload_json, \
payload_hash, confirmations_json, client_request_id, requested_at, decided_at, decided_by, executed_at, \
invalidated_reason, result_json";

#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalRow {
    pub id: String,
    pub session_id: Option<String>,
    pub kind: String,
    pub subject_type: String,
    pub subject_id: String,
    pub status: String,
    pub payload_json: String,
    pub payload_hash: String,
    pub confirmations_json: Option<String>,
    pub client_request_id: Option<String>,
    pub requested_at: String,
    pub decided_at: Option<String>,
    pub decided_by: Option<String>,
    pub executed_at: Option<String>,
    pub invalidated_reason: Option<String>,
    pub result_json: Option<String>,
}

impl ApprovalRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            kind: row.get("kind")?,
            subject_type: row.get("subject_type")?,
            subject_id: row.get("subject_id")?,
            status: row.get("status")?,
            payload_json: row.get("payload_json")?,
            payload_hash: row.get("payload_hash")?,
            confirmations_json: row.get("confirmations_json")?,
            client_request_id: row.get("client_request_id")?,
            requested_at: row.get("requested_at")?,
            decided_at: row.get("decided_at")?,
            decided_by: row.get("decided_by")?,
            executed_at: row.get("executed_at")?,
            invalidated_reason: row.get("invalidated_reason")?,
            result_json: row.get("result_json")?,
        })
    }
}

pub struct NewApprovalRow<'a> {
    pub id: &'a str,
    pub session_id: Option<&'a str>,
    pub kind: &'a str,
    pub subject_type: &'a str,
    pub subject_id: &'a str,
    pub payload_json: &'a str,
    pub payload_hash: &'a str,
    pub confirmations_json: Option<&'a str>,
    pub client_request_id: Option<&'a str>,
    pub requested_at: &'a str,
}

// ---------------------------------------------------------------------------
// ai_calls / ai_connections (#07)
// ---------------------------------------------------------------------------

pub const AI_CALL_COLUMNS: &str = "id, session_id, workspace_id, provider, model, base_url, purpose, \
linked_entity_type, linked_entity_id, context_manifest_json, context_hash, context_bytes, status, decided_at, \
decided_by, started_at, finished_at, http_status, error_code, error_message, prompt_tokens, completion_tokens, \
response_sha256, client_request_id, created_at";

#[derive(Debug, Clone, PartialEq)]
pub struct AiCallRow {
    pub id: String,
    pub session_id: Option<String>,
    pub workspace_id: Option<String>,
    pub provider: String,
    pub model: String,
    pub base_url: Option<String>,
    pub purpose: String,
    pub linked_entity_type: Option<String>,
    pub linked_entity_id: Option<String>,
    pub context_manifest_json: String,
    pub context_hash: String,
    pub context_bytes: i64,
    pub status: String,
    pub decided_at: Option<String>,
    pub decided_by: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub http_status: Option<i64>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub response_sha256: Option<String>,
    pub client_request_id: Option<String>,
    pub created_at: String,
}

impl AiCallRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            workspace_id: row.get("workspace_id")?,
            provider: row.get("provider")?,
            model: row.get("model")?,
            base_url: row.get("base_url")?,
            purpose: row.get("purpose")?,
            linked_entity_type: row.get("linked_entity_type")?,
            linked_entity_id: row.get("linked_entity_id")?,
            context_manifest_json: row.get("context_manifest_json")?,
            context_hash: row.get("context_hash")?,
            context_bytes: row.get("context_bytes")?,
            status: row.get("status")?,
            decided_at: row.get("decided_at")?,
            decided_by: row.get("decided_by")?,
            started_at: row.get("started_at")?,
            finished_at: row.get("finished_at")?,
            http_status: row.get("http_status")?,
            error_code: row.get("error_code")?,
            error_message: row.get("error_message")?,
            prompt_tokens: row.get("prompt_tokens")?,
            completion_tokens: row.get("completion_tokens")?,
            response_sha256: row.get("response_sha256")?,
            client_request_id: row.get("client_request_id")?,
            created_at: row.get("created_at")?,
        })
    }
}

pub struct NewAiCallRow<'a> {
    pub id: &'a str,
    pub session_id: Option<&'a str>,
    pub workspace_id: Option<&'a str>,
    pub provider: &'a str,
    pub model: &'a str,
    pub base_url: Option<&'a str>,
    pub purpose: &'a str,
    pub linked_entity_type: Option<&'a str>,
    pub linked_entity_id: Option<&'a str>,
    pub context_manifest_json: &'a str,
    pub context_hash: &'a str,
    pub context_bytes: i64,
    pub status: &'a str,
    pub decided_at: Option<&'a str>,
    pub decided_by: Option<&'a str>,
    pub client_request_id: Option<&'a str>,
    pub created_at: &'a str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AiConnectionRow {
    pub provider: String,
    pub model: String,
    pub base_url: Option<String>,
    /// `None` for cli/local connections (no key; architecture §12.2/§12.3).
    pub masked_hint: Option<String>,
    pub connected_at: String,
    pub last_used_at: Option<String>,
}

impl AiConnectionRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            provider: row.get("provider")?,
            model: row.get("model")?,
            base_url: row.get("base_url")?,
            masked_hint: row.get("masked_hint")?,
            connected_at: row.get("connected_at")?,
            last_used_at: row.get("last_used_at")?,
        })
    }
}

// ---------------------------------------------------------------------------
// fixes (#08)
// ---------------------------------------------------------------------------

pub const FIX_COLUMNS: &str = "id, session_id, finding_id, test_result_id, update_id, origin, ai_call_id, state, \
base_manifest_json, files_json, diff_json, summary_added, summary_removed, guard_result, touches_tests, \
test_expectation_changed, approval_id, snapshot_id, applied_at, rescan_scan_id, rescan_outcome, reverted_at, \
invalidated_reason, created_at, root_cause, rerun_run_id, rerun_outcome, rerun_note";

#[derive(Debug, Clone, PartialEq)]
pub struct FixRow {
    pub id: String,
    pub session_id: String,
    pub finding_id: Option<String>,
    pub test_result_id: Option<String>,
    pub update_id: Option<String>,
    pub origin: String,
    pub ai_call_id: Option<String>,
    pub state: String,
    pub base_manifest_json: String,
    pub files_json: String,
    pub diff_json: String,
    pub summary_added: u32,
    pub summary_removed: u32,
    pub guard_result: String,
    pub touches_tests: bool,
    pub test_expectation_changed: bool,
    pub approval_id: Option<String>,
    pub snapshot_id: Option<String>,
    pub applied_at: Option<String>,
    pub rescan_scan_id: Option<String>,
    pub rescan_outcome: Option<String>,
    pub reverted_at: Option<String>,
    pub invalidated_reason: Option<String>,
    pub created_at: String,
    /// Root-cause paragraph of a test fix (#16).
    pub root_cause: Option<String>,
    /// `test_runs.id` of the single-test rerun of a test fix (#16).
    pub rerun_run_id: Option<String>,
    /// `passed` | `failed` | `skipped` (#16).
    pub rerun_outcome: Option<String>,
    /// Fixed Turkish note when the rerun could not verify (e.g. skipped) (#16).
    pub rerun_note: Option<String>,
}

impl FixRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            finding_id: row.get("finding_id")?,
            test_result_id: row.get("test_result_id")?,
            update_id: row.get("update_id")?,
            origin: row.get("origin")?,
            ai_call_id: row.get("ai_call_id")?,
            state: row.get("state")?,
            base_manifest_json: row.get("base_manifest_json")?,
            files_json: row.get("files_json")?,
            diff_json: row.get("diff_json")?,
            summary_added: row.get::<_, i64>("summary_added")? as u32,
            summary_removed: row.get::<_, i64>("summary_removed")? as u32,
            guard_result: row.get("guard_result")?,
            touches_tests: row.get::<_, i64>("touches_tests")? != 0,
            test_expectation_changed: row.get::<_, i64>("test_expectation_changed")? != 0,
            approval_id: row.get("approval_id")?,
            snapshot_id: row.get("snapshot_id")?,
            applied_at: row.get("applied_at")?,
            rescan_scan_id: row.get("rescan_scan_id")?,
            rescan_outcome: row.get("rescan_outcome")?,
            reverted_at: row.get("reverted_at")?,
            invalidated_reason: row.get("invalidated_reason")?,
            created_at: row.get("created_at")?,
            root_cause: row.get("root_cause")?,
            rerun_run_id: row.get("rerun_run_id")?,
            rerun_outcome: row.get("rerun_outcome")?,
            rerun_note: row.get("rerun_note")?,
        })
    }
}

pub struct NewFixRow<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub finding_id: Option<&'a str>,
    /// Failed test result a test fix repairs (#16); `None` for finding fixes.
    pub test_result_id: Option<&'a str>,
    /// Package update a post-update fix belongs to (#20); `None` otherwise.
    pub update_id: Option<&'a str>,
    pub origin: &'a str,
    pub ai_call_id: Option<&'a str>,
    pub state: &'a str,
    pub base_manifest_json: &'a str,
    pub files_json: &'a str,
    pub diff_json: &'a str,
    pub summary_added: u32,
    pub summary_removed: u32,
    pub guard_result: &'a str,
    pub touches_tests: bool,
    pub test_expectation_changed: bool,
    pub created_at: &'a str,
    /// Root-cause paragraph of a test fix (#16).
    pub root_cause: Option<&'a str>,
}

// ---------------------------------------------------------------------------
// snapshots (#08)
// ---------------------------------------------------------------------------

pub const SNAPSHOT_COLUMNS: &str = "id, session_id, workspace_id, purpose, ref_id, dir_path, manifest_json, \
file_count, bytes, state, created_at, restored_at, pruned_at";

#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotRow {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub purpose: String,
    pub ref_id: String,
    pub dir_path: String,
    pub manifest_json: String,
    pub file_count: u32,
    pub bytes: u64,
    pub state: String,
    pub created_at: String,
    pub restored_at: Option<String>,
    pub pruned_at: Option<String>,
}

impl SnapshotRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            workspace_id: row.get("workspace_id")?,
            purpose: row.get("purpose")?,
            ref_id: row.get("ref_id")?,
            dir_path: row.get("dir_path")?,
            manifest_json: row.get("manifest_json")?,
            file_count: row.get::<_, i64>("file_count")? as u32,
            bytes: row.get::<_, i64>("bytes")? as u64,
            state: row.get("state")?,
            created_at: row.get("created_at")?,
            restored_at: row.get("restored_at")?,
            pruned_at: row.get("pruned_at")?,
        })
    }
}

pub struct NewSnapshotRow<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub workspace_id: &'a str,
    pub purpose: &'a str,
    pub ref_id: &'a str,
    pub dir_path: &'a str,
    pub manifest_json: &'a str,
    pub file_count: u32,
    pub bytes: u64,
    pub created_at: &'a str,
}

// ---------------------------------------------------------------------------
// reports (#10)
// ---------------------------------------------------------------------------

pub const REPORT_COLUMNS: &str = "id, session_id, format, target_path, bytes, sha256, created_at";

#[derive(Debug, Clone, PartialEq)]
pub struct ReportRow {
    pub id: String,
    pub session_id: String,
    pub format: String,
    pub target_path: String,
    pub bytes: u64,
    pub sha256: String,
    pub created_at: String,
}

impl ReportRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            format: row.get("format")?,
            target_path: row.get("target_path")?,
            bytes: row.get::<_, i64>("bytes")?.max(0) as u64,
            sha256: row.get("sha256")?,
            created_at: row.get("created_at")?,
        })
    }
}

pub struct NewReportRow<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub format: &'a str,
    pub target_path: &'a str,
    pub bytes: u64,
    pub sha256: &'a str,
    pub created_at: &'a str,
}

// ---------------------------------------------------------------------------
// authorizations / active_runs / active_test_requests / active_test_evidence
// (#11/#12 authorized active testing)
// ---------------------------------------------------------------------------

pub const AUTHORIZATION_COLUMNS: &str = "id, workspace_id, targets_json, scope_hash, statement_version, \
confirm_ownership, confirm_terms, accepted_by, accepted_at";

#[derive(Debug, Clone, PartialEq)]
pub struct AuthorizationRow {
    pub id: String,
    pub workspace_id: String,
    pub targets_json: String,
    pub scope_hash: String,
    pub statement_version: String,
    pub confirm_ownership: bool,
    pub confirm_terms: bool,
    pub accepted_by: String,
    pub accepted_at: String,
}

impl AuthorizationRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            workspace_id: row.get("workspace_id")?,
            targets_json: row.get("targets_json")?,
            scope_hash: row.get("scope_hash")?,
            statement_version: row.get("statement_version")?,
            confirm_ownership: row.get::<_, i64>("confirm_ownership")? != 0,
            confirm_terms: row.get::<_, i64>("confirm_terms")? != 0,
            accepted_by: row.get("accepted_by")?,
            accepted_at: row.get("accepted_at")?,
        })
    }
}

pub struct NewAuthorizationRow<'a> {
    pub id: &'a str,
    pub workspace_id: &'a str,
    pub targets_json: &'a str,
    pub scope_hash: &'a str,
    pub statement_version: &'a str,
    pub accepted_by: &'a str,
    pub accepted_at: &'a str,
}

pub const ACTIVE_RUN_COLUMNS: &str = "id, session_id, workspace_id, authorization_id, approval_id, scope_hash, \
check_classes_json, budget_requests, rate_limit_per_sec, protected_paths_json, reflection_probes_json, status, \
stop_reason, requests_sent, findings_count, last_request_summary, started_at, finished_at";

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveRunRow {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub authorization_id: String,
    pub approval_id: Option<String>,
    pub scope_hash: String,
    pub check_classes_json: String,
    pub budget_requests: u32,
    pub rate_limit_per_sec: u32,
    pub protected_paths_json: String,
    pub reflection_probes_json: String,
    pub status: String,
    pub stop_reason: Option<String>,
    pub requests_sent: u32,
    pub findings_count: u32,
    pub last_request_summary: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

impl ActiveRunRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            workspace_id: row.get("workspace_id")?,
            authorization_id: row.get("authorization_id")?,
            approval_id: row.get("approval_id")?,
            scope_hash: row.get("scope_hash")?,
            check_classes_json: row.get("check_classes_json")?,
            budget_requests: row.get::<_, i64>("budget_requests")? as u32,
            rate_limit_per_sec: row.get::<_, i64>("rate_limit_per_sec")? as u32,
            protected_paths_json: row.get("protected_paths_json")?,
            reflection_probes_json: row.get("reflection_probes_json")?,
            status: row.get("status")?,
            stop_reason: row.get("stop_reason")?,
            requests_sent: row.get::<_, i64>("requests_sent")?.max(0) as u32,
            findings_count: row.get::<_, i64>("findings_count")?.max(0) as u32,
            last_request_summary: row.get("last_request_summary")?,
            started_at: row.get("started_at")?,
            finished_at: row.get("finished_at")?,
        })
    }
}

pub struct NewActiveRunRow<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub workspace_id: &'a str,
    pub authorization_id: &'a str,
    pub approval_id: &'a str,
    pub scope_hash: &'a str,
    pub check_classes_json: &'a str,
    pub budget_requests: u32,
    pub rate_limit_per_sec: u32,
    pub protected_paths_json: &'a str,
    pub reflection_probes_json: &'a str,
    pub started_at: &'a str,
}

pub const ACTIVE_REQUEST_COLUMNS: &str = "id, run_id, seq, check_class, method, url, host, request_summary_json, \
response_summary_json, status_code, duration_ms, created_at";

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveRequestRow {
    pub id: String,
    pub run_id: String,
    pub seq: u32,
    pub check_class: String,
    pub method: String,
    pub url: String,
    pub host: String,
    pub request_summary_json: String,
    pub response_summary_json: Option<String>,
    pub status_code: Option<i64>,
    pub duration_ms: Option<i64>,
    pub created_at: String,
}

impl ActiveRequestRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            run_id: row.get("run_id")?,
            seq: row.get::<_, i64>("seq")? as u32,
            check_class: row.get("check_class")?,
            method: row.get("method")?,
            url: row.get("url")?,
            host: row.get("host")?,
            request_summary_json: row.get("request_summary_json")?,
            response_summary_json: row.get("response_summary_json")?,
            status_code: row.get("status_code")?,
            duration_ms: row.get("duration_ms")?,
            created_at: row.get("created_at")?,
        })
    }
}

pub struct NewActiveRequestRow<'a> {
    pub id: &'a str,
    pub run_id: &'a str,
    pub seq: u32,
    pub check_class: &'a str,
    pub method: &'a str,
    pub url: &'a str,
    pub host: &'a str,
    pub request_summary_json: &'a str,
    pub response_summary_json: Option<&'a str>,
    pub status_code: Option<u16>,
    pub duration_ms: Option<u64>,
    pub created_at: &'a str,
}

pub const ACTIVE_EVIDENCE_COLUMNS: &str = "id, run_id, request_id, finding_id, check_class, summary, \
reproduction_steps_json, created_at";

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveEvidenceRow {
    pub id: String,
    pub run_id: String,
    pub request_id: Option<String>,
    pub finding_id: String,
    pub check_class: String,
    pub summary: String,
    pub reproduction_steps_json: String,
    pub created_at: String,
}

impl ActiveEvidenceRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            run_id: row.get("run_id")?,
            request_id: row.get("request_id")?,
            finding_id: row.get("finding_id")?,
            check_class: row.get("check_class")?,
            summary: row.get("summary")?,
            reproduction_steps_json: row.get("reproduction_steps_json")?,
            created_at: row.get("created_at")?,
        })
    }
}

pub struct NewActiveEvidenceRow<'a> {
    pub id: &'a str,
    pub run_id: &'a str,
    pub request_id: Option<&'a str>,
    pub finding_id: &'a str,
    pub check_class: &'a str,
    pub summary: &'a str,
    pub reproduction_steps_json: &'a str,
    pub created_at: &'a str,
}

/// Evidence joined with its request and finding — what an active-test finding
/// needs to be shown (E-18/E-25) and reported.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveEvidenceViewRow {
    pub evidence_id: String,
    pub run_id: String,
    pub finding_id: String,
    pub check_class: String,
    pub summary: String,
    pub reproduction_steps_json: String,
    pub created_at: String,
    pub method: Option<String>,
    pub url: Option<String>,
    pub request_summary_json: Option<String>,
    pub response_summary_json: Option<String>,
}

impl ActiveEvidenceViewRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            evidence_id: row.get("evidence_id")?,
            run_id: row.get("run_id")?,
            finding_id: row.get("finding_id")?,
            check_class: row.get("check_class")?,
            summary: row.get("summary")?,
            reproduction_steps_json: row.get("reproduction_steps_json")?,
            created_at: row.get("created_at")?,
            method: row.get("method")?,
            url: row.get("url")?,
            request_summary_json: row.get("request_summary_json")?,
            response_summary_json: row.get("response_summary_json")?,
        })
    }
}

// ---------------------------------------------------------------------------
// test_runs / test_results (#13/#15 existing-test execution)
// ---------------------------------------------------------------------------

pub const TEST_RUN_COLUMNS: &str = "id, session_id, workspace_id, framework, target, filter, status, \
totals_passed, totals_failed, totals_skipped, totals_total, started_at, finished_at, duration_ms, \
error_code, error_message, created_at, trigger";

#[derive(Debug, Clone, PartialEq)]
pub struct TestRunRow {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    /// `dotnet` | `angular` | `angular_e2e`
    pub framework: String,
    pub target: Option<String>,
    pub filter: Option<String>,
    /// `manual` | `generated_tests` | `fix_rerun` | `update_verification`
    pub trigger: String,
    pub status: String,
    pub totals_passed: u32,
    pub totals_failed: u32,
    pub totals_skipped: u32,
    pub totals_total: u32,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub duration_ms: Option<i64>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub created_at: String,
}

impl TestRunRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            workspace_id: row.get("workspace_id")?,
            framework: row.get("framework")?,
            target: row.get("target")?,
            filter: row.get("filter")?,
            trigger: row.get("trigger")?,
            status: row.get("status")?,
            totals_passed: row.get::<_, i64>("totals_passed")?.max(0) as u32,
            totals_failed: row.get::<_, i64>("totals_failed")?.max(0) as u32,
            totals_skipped: row.get::<_, i64>("totals_skipped")?.max(0) as u32,
            totals_total: row.get::<_, i64>("totals_total")?.max(0) as u32,
            started_at: row.get("started_at")?,
            finished_at: row.get("finished_at")?,
            duration_ms: row.get("duration_ms")?,
            error_code: row.get("error_code")?,
            error_message: row.get("error_message")?,
            created_at: row.get("created_at")?,
        })
    }

    pub fn framework_enum(&self) -> duyarga_contract::vocab::TestFramework {
        self.framework
            .parse()
            .unwrap_or(duyarga_contract::vocab::TestFramework::Dotnet)
    }

    pub fn status_enum(&self) -> duyarga_contract::vocab::TestRunStatus {
        self.status
            .parse()
            .unwrap_or(duyarga_contract::vocab::TestRunStatus::Failed)
    }
}

pub struct NewTestRunRow<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub workspace_id: &'a str,
    pub framework: &'a str,
    pub target: Option<&'a str>,
    pub filter: Option<&'a str>,
    /// `manual` (default) | `generated_tests` | `fix_rerun` (#14/#16).
    pub trigger: &'a str,
    pub started_at: &'a str,
    pub created_at: &'a str,
}

pub const TEST_RESULT_COLUMNS: &str = "id, run_id, test_key, name, framework, status, duration_ms, \
failure_message, location_file, location_line, stack_trace, remaining_steps_json, screenshot_path, \
output_excerpt, created_at, is_generated";

#[derive(Debug, Clone, PartialEq)]
pub struct TestResultRow {
    pub id: String,
    pub run_id: String,
    pub test_key: String,
    pub name: String,
    pub framework: String,
    /// `passed` | `failed` | `skipped`
    pub status: String,
    pub duration_ms: Option<i64>,
    pub failure_message: Option<String>,
    pub location_file: Option<String>,
    pub location_line: Option<i64>,
    pub stack_trace: Option<String>,
    pub remaining_steps_json: Option<String>,
    pub screenshot_path: Option<String>,
    pub output_excerpt: Option<String>,
    pub created_at: String,
    /// True when this result belongs to a run of AI-generated tests (#14).
    pub is_generated: bool,
}

impl TestResultRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            run_id: row.get("run_id")?,
            test_key: row.get("test_key")?,
            name: row.get("name")?,
            framework: row.get("framework")?,
            status: row.get("status")?,
            duration_ms: row.get("duration_ms")?,
            failure_message: row.get("failure_message")?,
            location_file: row.get("location_file")?,
            location_line: row.get("location_line")?,
            stack_trace: row.get("stack_trace")?,
            remaining_steps_json: row.get("remaining_steps_json")?,
            screenshot_path: row.get("screenshot_path")?,
            output_excerpt: row.get("output_excerpt")?,
            created_at: row.get("created_at")?,
            is_generated: row.get::<_, i64>("is_generated")? != 0,
        })
    }
}

pub struct NewTestResultRow<'a> {
    pub id: &'a str,
    pub run_id: &'a str,
    pub test_key: &'a str,
    pub name: &'a str,
    pub framework: &'a str,
    pub status: &'a str,
    pub duration_ms: Option<u64>,
    pub failure_message: Option<&'a str>,
    pub location_file: Option<&'a str>,
    pub location_line: Option<u32>,
    pub stack_trace: Option<&'a str>,
    pub remaining_steps_json: Option<&'a str>,
    pub screenshot_path: Option<&'a str>,
    pub output_excerpt: Option<&'a str>,
    pub created_at: &'a str,
    /// Mark all results of a generated-tests run as generated (#14).
    pub is_generated: bool,
}

// ---------------------------------------------------------------------------
// generated_tests (#14) — AI-generated .NET test proposals
// ---------------------------------------------------------------------------

pub const GENERATED_TEST_COLUMNS: &str = "id, session_id, workspace_id, target, ai_call_id, selection_json, \
files_json, state, approval_id, snapshot_id, run_id, guard_result, test_expectation_changed, \
expectation_change_files_json, created_at, written_at";

/// One stored file of `generated_tests.files_json`: the full proposed content,
/// its hashes, the unified diff and the per-file test-guard classification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedTestFileRecord {
    pub path: String,
    pub is_new: bool,
    /// `add` | `modify`
    pub change_type: String,
    pub content_sha256: String,
    /// Hash of the existing file at proposal time (only for `modify`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_sha256: Option<String>,
    pub diff: String,
    /// Complete proposed text content written on approval.
    pub content: String,
    /// True when this `modify` changes an existing test file's expectation.
    #[serde(default)]
    pub expectation_changed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GeneratedTestRow {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    /// `dotnet` | `angular_e2e`
    pub target: String,
    pub ai_call_id: Option<String>,
    pub selection_json: String,
    pub files_json: String,
    /// `proposed` | `approved_written` | `rejected` | `failed`
    pub state: String,
    pub approval_id: Option<String>,
    pub snapshot_id: Option<String>,
    pub run_id: Option<String>,
    pub guard_result: String,
    pub test_expectation_changed: bool,
    pub expectation_change_files_json: String,
    pub created_at: String,
    pub written_at: Option<String>,
}

impl GeneratedTestRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            workspace_id: row.get("workspace_id")?,
            target: row.get("target")?,
            ai_call_id: row.get("ai_call_id")?,
            selection_json: row.get("selection_json")?,
            files_json: row.get("files_json")?,
            state: row.get("state")?,
            approval_id: row.get("approval_id")?,
            snapshot_id: row.get("snapshot_id")?,
            run_id: row.get("run_id")?,
            guard_result: row.get("guard_result")?,
            test_expectation_changed: row.get::<_, i64>("test_expectation_changed")? != 0,
            expectation_change_files_json: row.get("expectation_change_files_json")?,
            created_at: row.get("created_at")?,
            written_at: row.get("written_at")?,
        })
    }
}

pub struct NewGeneratedTestRow<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub workspace_id: &'a str,
    pub target: &'a str,
    pub ai_call_id: Option<&'a str>,
    pub selection_json: &'a str,
    pub files_json: &'a str,
    pub state: &'a str,
    pub guard_result: &'a str,
    pub test_expectation_changed: bool,
    pub expectation_change_files_json: &'a str,
    pub created_at: &'a str,
}



// ---------------------------------------------------------------------------
// packages (#18/#19/#20)
// ---------------------------------------------------------------------------

pub const PACKAGE_INVENTORY_COLUMNS: &str = "id, session_id, workspace_id, state, dotnet_tfm_json, \
dotnet_sdk_json, sdk_guidance_json, angular_version, lockfiles_json, summary_json, notes_json, created_at";

#[derive(Debug, Clone, PartialEq)]
pub struct PackageInventoryRow {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub state: String,
    pub dotnet_tfm_json: Option<String>,
    pub dotnet_sdk_json: Option<String>,
    pub sdk_guidance_json: Option<String>,
    pub angular_version: Option<String>,
    pub lockfiles_json: Option<String>,
    pub summary_json: Option<String>,
    pub notes_json: Option<String>,
    pub created_at: String,
}

impl PackageInventoryRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            workspace_id: row.get("workspace_id")?,
            state: row.get("state")?,
            dotnet_tfm_json: row.get("dotnet_tfm_json")?,
            dotnet_sdk_json: row.get("dotnet_sdk_json")?,
            sdk_guidance_json: row.get("sdk_guidance_json")?,
            angular_version: row.get("angular_version")?,
            lockfiles_json: row.get("lockfiles_json")?,
            summary_json: row.get("summary_json")?,
            notes_json: row.get("notes_json")?,
            created_at: row.get("created_at")?,
        })
    }
}

pub struct NewPackageInventoryRow<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub workspace_id: &'a str,
    pub state: &'a str,
    pub dotnet_tfm_json: Option<&'a str>,
    pub dotnet_sdk_json: Option<&'a str>,
    pub sdk_guidance_json: Option<&'a str>,
    pub angular_version: Option<&'a str>,
    pub lockfiles_json: Option<&'a str>,
    pub summary_json: Option<&'a str>,
    pub notes_json: Option<&'a str>,
    pub created_at: &'a str,
}

pub const INVENTORY_ITEM_COLUMNS: &str = "id, inventory_id, ecosystem, name, installed_version, \
requested_range, is_direct, is_dev, latest_version, latest_source, proposed_version, update_type, \
is_outdated, advisory_count, source_file, dependency_kind, knowledge, seq";

#[derive(Debug, Clone, PartialEq)]
pub struct InventoryItemRow {
    pub id: String,
    pub inventory_id: String,
    pub ecosystem: String,
    pub name: String,
    pub installed_version: Option<String>,
    pub requested_range: Option<String>,
    pub is_direct: bool,
    pub is_dev: bool,
    pub latest_version: Option<String>,
    pub latest_source: String,
    pub proposed_version: Option<String>,
    pub update_type: String,
    pub is_outdated: bool,
    pub advisory_count: u32,
    pub source_file: Option<String>,
    pub dependency_kind: Option<String>,
    pub knowledge: String,
    pub seq: u32,
}

impl InventoryItemRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            inventory_id: row.get("inventory_id")?,
            ecosystem: row.get("ecosystem")?,
            name: row.get("name")?,
            installed_version: row.get("installed_version")?,
            requested_range: row.get("requested_range")?,
            is_direct: row.get::<_, i64>("is_direct")? != 0,
            is_dev: row.get::<_, i64>("is_dev")? != 0,
            latest_version: row.get("latest_version")?,
            latest_source: row.get("latest_source")?,
            proposed_version: row.get("proposed_version")?,
            update_type: row.get("update_type")?,
            is_outdated: row.get::<_, i64>("is_outdated")? != 0,
            advisory_count: row.get::<_, i64>("advisory_count")? as u32,
            source_file: row.get("source_file")?,
            dependency_kind: row.get("dependency_kind")?,
            knowledge: row.get("knowledge")?,
            seq: row.get::<_, i64>("seq")? as u32,
        })
    }
}

pub struct NewInventoryItemRow<'a> {
    pub id: &'a str,
    pub inventory_id: &'a str,
    pub ecosystem: &'a str,
    pub name: &'a str,
    pub installed_version: Option<&'a str>,
    pub requested_range: Option<&'a str>,
    pub is_direct: bool,
    pub is_dev: bool,
    pub latest_version: Option<&'a str>,
    pub latest_source: &'a str,
    pub proposed_version: Option<&'a str>,
    pub update_type: &'a str,
    pub is_outdated: bool,
    pub advisory_count: u32,
    pub source_file: Option<&'a str>,
    pub dependency_kind: Option<&'a str>,
    pub knowledge: &'a str,
    pub seq: u32,
}

pub const PACKAGE_ADVISORY_COLUMNS: &str = "id, inventory_item_id, osv_id, aliases_json, cve_ids_json, \
summary, severity, severity_source, cvss_score, cvss_vector, kev, kev_due_date, epss_score, \
epss_percentile, fixed_versions_json, kb_snapshot_version, knowledge";

#[derive(Debug, Clone, PartialEq)]
pub struct PackageAdvisoryRow {
    pub id: String,
    pub inventory_item_id: String,
    pub osv_id: String,
    pub aliases_json: String,
    pub cve_ids_json: String,
    pub summary: Option<String>,
    pub severity: String,
    pub severity_source: Option<String>,
    pub cvss_score: Option<f64>,
    pub cvss_vector: Option<String>,
    pub kev: Option<bool>,
    pub kev_due_date: Option<String>,
    pub epss_score: Option<f64>,
    pub epss_percentile: Option<f64>,
    pub fixed_versions_json: String,
    pub kb_snapshot_version: String,
    pub knowledge: String,
}

impl PackageAdvisoryRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            inventory_item_id: row.get("inventory_item_id")?,
            osv_id: row.get("osv_id")?,
            aliases_json: row.get("aliases_json")?,
            cve_ids_json: row.get("cve_ids_json")?,
            summary: row.get("summary")?,
            severity: row.get("severity")?,
            severity_source: row.get("severity_source")?,
            cvss_score: row.get("cvss_score")?,
            cvss_vector: row.get("cvss_vector")?,
            kev: row.get::<_, Option<i64>>("kev")?.map(|v| v != 0),
            kev_due_date: row.get("kev_due_date")?,
            epss_score: row.get("epss_score")?,
            epss_percentile: row.get("epss_percentile")?,
            fixed_versions_json: row.get("fixed_versions_json")?,
            kb_snapshot_version: row.get("kb_snapshot_version")?,
            knowledge: row.get("knowledge")?,
        })
    }
}

pub struct NewPackageAdvisoryRow<'a> {
    pub id: &'a str,
    pub inventory_item_id: &'a str,
    pub osv_id: &'a str,
    pub aliases_json: &'a str,
    pub cve_ids_json: &'a str,
    pub summary: Option<&'a str>,
    pub severity: &'a str,
    pub severity_source: Option<&'a str>,
    pub cvss_score: Option<f64>,
    pub cvss_vector: Option<&'a str>,
    pub kev: Option<bool>,
    pub kev_due_date: Option<&'a str>,
    pub epss_score: Option<f64>,
    pub epss_percentile: Option<f64>,
    pub fixed_versions_json: &'a str,
    pub kb_snapshot_version: &'a str,
    pub knowledge: &'a str,
}

pub const UPDATE_PLAN_COLUMNS: &str = "id, session_id, inventory_id, state, has_major, files_json, created_at, decided_at";

#[derive(Debug, Clone, PartialEq)]
pub struct UpdatePlanRow {
    pub id: String,
    pub session_id: String,
    pub inventory_id: String,
    pub state: String,
    pub has_major: bool,
    pub files_json: String,
    pub created_at: String,
    pub decided_at: Option<String>,
}

impl UpdatePlanRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            inventory_id: row.get("inventory_id")?,
            state: row.get("state")?,
            has_major: row.get::<_, i64>("has_major")? != 0,
            files_json: row.get("files_json")?,
            created_at: row.get("created_at")?,
            decided_at: row.get("decided_at")?,
        })
    }
}

pub struct NewUpdatePlanRow<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub inventory_id: &'a str,
    pub state: &'a str,
    pub has_major: bool,
    pub files_json: &'a str,
    pub created_at: &'a str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UpdatePlanItemRow {
    pub id: String,
    pub plan_id: String,
    pub inventory_item_id: String,
    pub package: String,
    pub ecosystem: String,
    pub from_version: String,
    pub to_version: String,
    pub update_type: String,
}

pub const UPDATE_PLAN_ITEM_COLUMNS: &str =
    "id, plan_id, inventory_item_id, package, ecosystem, from_version, to_version, update_type";

impl UpdatePlanItemRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            plan_id: row.get("plan_id")?,
            inventory_item_id: row.get("inventory_item_id")?,
            package: row.get("package")?,
            ecosystem: row.get("ecosystem")?,
            from_version: row.get("from_version")?,
            to_version: row.get("to_version")?,
            update_type: row.get("update_type")?,
        })
    }
}

pub struct NewUpdatePlanItemRow<'a> {
    pub id: &'a str,
    pub plan_id: &'a str,
    pub inventory_item_id: &'a str,
    pub package: &'a str,
    pub ecosystem: &'a str,
    pub from_version: &'a str,
    pub to_version: &'a str,
    pub update_type: &'a str,
}

pub const UPDATE_COLUMNS: &str = "id, plan_id, session_id, inventory_id, approval_id, snapshot_id, \
state, has_major, items_json, files_json, steps_json, diff, build_ok, test_summary_json, \
error_code, error_message, guidance, dotnet_test_run_id, angular_test_run_id, created_at, \
started_at, finished_at, reverted_at";

#[derive(Debug, Clone, PartialEq)]
pub struct UpdateRow {
    pub id: String,
    pub plan_id: String,
    pub session_id: String,
    pub inventory_id: String,
    pub approval_id: Option<String>,
    pub snapshot_id: Option<String>,
    pub state: String,
    pub has_major: bool,
    pub items_json: String,
    pub files_json: String,
    pub steps_json: String,
    pub diff: Option<String>,
    pub build_ok: Option<bool>,
    pub test_summary_json: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub guidance: Option<String>,
    pub dotnet_test_run_id: Option<String>,
    pub angular_test_run_id: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub reverted_at: Option<String>,
}

impl UpdateRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            plan_id: row.get("plan_id")?,
            session_id: row.get("session_id")?,
            inventory_id: row.get("inventory_id")?,
            approval_id: row.get("approval_id")?,
            snapshot_id: row.get("snapshot_id")?,
            state: row.get("state")?,
            has_major: row.get::<_, i64>("has_major")? != 0,
            items_json: row.get("items_json")?,
            files_json: row.get("files_json")?,
            steps_json: row.get("steps_json")?,
            diff: row.get("diff")?,
            build_ok: row.get::<_, Option<i64>>("build_ok")?.map(|v| v != 0),
            test_summary_json: row.get("test_summary_json")?,
            error_code: row.get("error_code")?,
            error_message: row.get("error_message")?,
            guidance: row.get("guidance")?,
            dotnet_test_run_id: row.get("dotnet_test_run_id")?,
            angular_test_run_id: row.get("angular_test_run_id")?,
            created_at: row.get("created_at")?,
            started_at: row.get("started_at")?,
            finished_at: row.get("finished_at")?,
            reverted_at: row.get("reverted_at")?,
        })
    }
}

pub struct NewUpdateRow<'a> {
    pub id: &'a str,
    pub plan_id: &'a str,
    pub session_id: &'a str,
    pub inventory_id: &'a str,
    pub approval_id: Option<&'a str>,
    pub state: &'a str,
    pub has_major: bool,
    pub items_json: &'a str,
    pub created_at: &'a str,
}

// ---------------------------------------------------------------------------
// git_actions / pr_records / ci_polls / auto_plans / auto_plan_steps (#21/#22/#23)
// ---------------------------------------------------------------------------

pub const GIT_ACTION_COLUMNS: &str = "id, session_id, approval_id, kind, status, files_json, branch, remote, \
remote_url, commit_sha, pr_number, pr_url, output_summary, error_code, error_message, started_at, finished_at";

#[derive(Debug, Clone, PartialEq)]
pub struct GitActionRow {
    pub id: String,
    pub session_id: String,
    pub approval_id: Option<String>,
    pub kind: String,
    pub status: String,
    pub files_json: Option<String>,
    pub branch: Option<String>,
    pub remote: Option<String>,
    pub remote_url: Option<String>,
    pub commit_sha: Option<String>,
    pub pr_number: Option<i64>,
    pub pr_url: Option<String>,
    pub output_summary: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

impl GitActionRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            approval_id: row.get("approval_id")?,
            kind: row.get("kind")?,
            status: row.get("status")?,
            files_json: row.get("files_json")?,
            branch: row.get("branch")?,
            remote: row.get("remote")?,
            remote_url: row.get("remote_url")?,
            commit_sha: row.get("commit_sha")?,
            pr_number: row.get("pr_number")?,
            pr_url: row.get("pr_url")?,
            output_summary: row.get("output_summary")?,
            error_code: row.get("error_code")?,
            error_message: row.get("error_message")?,
            started_at: row.get("started_at")?,
            finished_at: row.get("finished_at")?,
        })
    }
}

pub struct NewGitActionRow<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub approval_id: Option<&'a str>,
    pub kind: &'a str,
    pub status: &'a str,
    pub files_json: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub remote: Option<&'a str>,
    pub remote_url: Option<&'a str>,
    pub commit_sha: Option<&'a str>,
    pub pr_number: Option<i64>,
    pub pr_url: Option<&'a str>,
    pub output_summary: Option<&'a str>,
    pub error_code: Option<&'a str>,
    pub error_message: Option<&'a str>,
    pub started_at: &'a str,
    pub finished_at: Option<&'a str>,
}

pub const PR_RECORD_COLUMNS: &str = "id, session_id, workspace_id, git_action_id, number, url, title, \
head_branch, base_branch, repo_owner, repo_name, remote_name, head_sha, state, last_ci_status, last_ci_checked_at, last_ci_summary_json";

#[derive(Debug, Clone, PartialEq)]
pub struct PrRecordRow {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub git_action_id: Option<String>,
    pub number: i64,
    pub url: String,
    pub title: String,
    pub head_branch: String,
    pub base_branch: String,
    pub repo_owner: Option<String>,
    pub repo_name: Option<String>,
    pub remote_name: Option<String>,
    pub head_sha: Option<String>,
    pub state: String,
    pub last_ci_status: String,
    pub last_ci_checked_at: Option<String>,
    pub last_ci_summary_json: Option<String>,
}

impl PrRecordRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            workspace_id: row.get("workspace_id")?,
            git_action_id: row.get("git_action_id")?,
            number: row.get("number")?,
            url: row.get("url")?,
            title: row.get("title")?,
            head_branch: row.get("head_branch")?,
            base_branch: row.get("base_branch")?,
            repo_owner: row.get("repo_owner")?,
            repo_name: row.get("repo_name")?,
            remote_name: row.get("remote_name")?,
            head_sha: row.get("head_sha")?,
            state: row.get("state")?,
            last_ci_status: row.get("last_ci_status")?,
            last_ci_checked_at: row.get("last_ci_checked_at")?,
            last_ci_summary_json: row.get("last_ci_summary_json")?,
        })
    }
}

pub struct NewPrRecordRow<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub workspace_id: &'a str,
    pub git_action_id: Option<&'a str>,
    pub number: i64,
    pub url: &'a str,
    pub title: &'a str,
    pub head_branch: &'a str,
    pub base_branch: &'a str,
    pub repo_owner: Option<&'a str>,
    pub repo_name: Option<&'a str>,
    pub remote_name: Option<&'a str>,
    pub head_sha: Option<&'a str>,
    pub state: &'a str,
    pub last_ci_status: &'a str,
}

pub const CI_POLL_COLUMNS: &str = "id, pr_id, polled_at, overall, failed_step_name, failed_step_url, \
failed_step_summary, checks_json, error";

#[derive(Debug, Clone, PartialEq)]
pub struct CiPollRow {
    pub id: String,
    pub pr_id: String,
    pub polled_at: String,
    pub overall: String,
    pub failed_step_name: Option<String>,
    pub failed_step_url: Option<String>,
    pub failed_step_summary: Option<String>,
    pub checks_json: Option<String>,
    pub error: Option<String>,
}

impl CiPollRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            pr_id: row.get("pr_id")?,
            polled_at: row.get("polled_at")?,
            overall: row.get("overall")?,
            failed_step_name: row.get("failed_step_name")?,
            failed_step_url: row.get("failed_step_url")?,
            failed_step_summary: row.get("failed_step_summary")?,
            checks_json: row.get("checks_json")?,
            error: row.get("error")?,
        })
    }
}

pub struct NewCiPollRow<'a> {
    pub id: &'a str,
    pub pr_id: &'a str,
    pub polled_at: &'a str,
    pub overall: &'a str,
    pub failed_step_name: Option<&'a str>,
    pub failed_step_url: Option<&'a str>,
    pub failed_step_summary: Option<&'a str>,
    pub checks_json: Option<&'a str>,
    pub error: Option<&'a str>,
}

pub const AUTO_PLAN_COLUMNS: &str = "id, session_id, state, base_head_sha, created_at, closed_at, close_reason";

#[derive(Debug, Clone, PartialEq)]
pub struct AutoPlanRow {
    pub id: String,
    pub session_id: String,
    pub state: String,
    pub base_head_sha: String,
    pub created_at: String,
    pub closed_at: Option<String>,
    pub close_reason: Option<String>,
}

impl AutoPlanRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            state: row.get("state")?,
            base_head_sha: row.get("base_head_sha")?,
            created_at: row.get("created_at")?,
            closed_at: row.get("closed_at")?,
            close_reason: row.get("close_reason")?,
        })
    }
}

pub struct NewAutoPlanRow<'a> {
    pub id: &'a str,
    pub session_id: &'a str,
    pub state: &'a str,
    pub base_head_sha: &'a str,
    pub created_at: &'a str,
}

pub const AUTO_PLAN_STEP_COLUMNS: &str = "id, plan_id, ord, kind, params_json, params_edited, state, \
approval_id, git_action_id, error_message, result_summary";

#[derive(Debug, Clone, PartialEq)]
pub struct AutoPlanStepRow {
    pub id: String,
    pub plan_id: String,
    pub ord: i64,
    pub kind: String,
    pub params_json: String,
    pub params_edited: bool,
    pub state: String,
    pub approval_id: Option<String>,
    pub git_action_id: Option<String>,
    pub error_message: Option<String>,
    pub result_summary: Option<String>,
}

impl AutoPlanStepRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            plan_id: row.get("plan_id")?,
            ord: row.get("ord")?,
            kind: row.get("kind")?,
            params_json: row.get("params_json")?,
            params_edited: row.get::<_, i64>("params_edited")? != 0,
            state: row.get("state")?,
            approval_id: row.get("approval_id")?,
            git_action_id: row.get("git_action_id")?,
            error_message: row.get("error_message")?,
            result_summary: row.get("result_summary")?,
        })
    }
}

pub struct NewAutoPlanStepRow<'a> {
    pub id: &'a str,
    pub plan_id: &'a str,
    pub ord: i64,
    pub kind: &'a str,
    pub params_json: &'a str,
    pub state: &'a str,
}

// ---------------------------------------------------------------------------
// Module D (#24-#28 / migration 0013)
// ---------------------------------------------------------------------------

pub const D_SERVICE_STATE_COLUMNS: &str = "id, state, consent_id, platform, service_version, \
permissions_json, enabled_at, started_at, stopped_at, last_event_at, lost_events, \
last_error_code, last_error_message";

#[derive(Debug, Clone, PartialEq)]
pub struct DServiceStateRow {
    pub id: i64,
    pub state: DServiceState,
    pub consent_id: Option<String>,
    pub platform: DPlatform,
    pub service_version: Option<String>,
    pub permissions_json: Option<String>,
    pub enabled_at: Option<String>,
    pub started_at: Option<String>,
    pub stopped_at: Option<String>,
    pub last_event_at: Option<String>,
    pub lost_events: u32,
    pub last_error_code: Option<String>,
    pub last_error_message: Option<String>,
}

impl DServiceStateRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let state: String = row.get("state")?;
        let platform: String = row.get("platform")?;
        Ok(Self {
            id: row.get("id")?,
            state: parse_enum(state, "d_service_state.state")?,
            consent_id: row.get("consent_id")?,
            platform: parse_enum(platform, "d_service_state.platform")?,
            service_version: row.get("service_version")?,
            permissions_json: row.get("permissions_json")?,
            enabled_at: row.get("enabled_at")?,
            started_at: row.get("started_at")?,
            stopped_at: row.get("stopped_at")?,
            last_event_at: row.get("last_event_at")?,
            lost_events: row.get::<_, i64>("lost_events")? as u32,
            last_error_code: row.get("last_error_code")?,
            last_error_message: row.get("last_error_message")?,
        })
    }
}

pub const D_MONITORING_PERIOD_COLUMNS: &str =
    "id, started_at, ended_at, stop_reason, records_action, event_count";

#[derive(Debug, Clone, PartialEq)]
pub struct DMonitoringPeriodRow {
    pub id: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub stop_reason: Option<DStopReason>,
    pub records_action: DRecordsAction,
    pub event_count: u32,
}

impl DMonitoringPeriodRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let stop_reason: Option<String> = row.get("stop_reason")?;
        let records_action: String = row.get("records_action")?;
        Ok(Self {
            id: row.get("id")?,
            started_at: row.get("started_at")?,
            ended_at: row.get("ended_at")?,
            stop_reason: parse_opt_enum(stop_reason, "d_monitoring_periods.stop_reason")?,
            records_action: parse_enum(records_action, "d_monitoring_periods.records_action")?,
            event_count: row.get::<_, i64>("event_count")? as u32,
        })
    }

    pub fn to_contract(&self) -> DMonitoringPeriod {
        DMonitoringPeriod {
            id: self.id.clone(),
            started_at: self.started_at.clone(),
            ended_at: self.ended_at.clone(),
            stop_reason: self.stop_reason,
            records_action: self.records_action,
            event_count: self.event_count,
        }
    }
}

pub struct NewDMonitoringPeriodRow<'a> {
    pub id: &'a str,
    pub started_at: &'a str,
}

pub const D_EVENT_COLUMNS: &str = "id, event_uuid, period_id, ts_utc, app_name, app_path, app_signer, \
app_bundle_id, pid, dest_host, dest_host_source, dest_sni, dest_ip, dest_port, protocol, direction, \
bytes_out, bytes_quality, capture_backend, content_visibility, agent_version, created_at";

#[derive(Debug, Clone, PartialEq)]
pub struct DEventRow {
    pub id: i64,
    pub event_uuid: String,
    pub period_id: Option<String>,
    pub ts_utc: String,
    pub app_name: String,
    pub app_path: Option<String>,
    pub app_signer: Option<String>,
    pub app_bundle_id: Option<String>,
    pub pid: Option<u32>,
    pub dest_host: Option<String>,
    pub dest_host_source: DHostSource,
    pub dest_sni: Option<String>,
    pub dest_ip: Option<String>,
    pub dest_port: Option<u16>,
    pub protocol: DProtocol,
    pub direction: DDirection,
    pub bytes_out: u64,
    pub bytes_quality: DBytesQuality,
    pub capture_backend: DCaptureBackend,
    pub content_visibility: DContentVisibility,
    pub agent_version: String,
    pub created_at: String,
}

impl DEventRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let host_source: String = row.get("dest_host_source")?;
        let protocol: String = row.get("protocol")?;
        let direction: String = row.get("direction")?;
        let bytes_quality: String = row.get("bytes_quality")?;
        let capture_backend: String = row.get("capture_backend")?;
        let content_visibility: String = row.get("content_visibility")?;
        Ok(Self {
            id: row.get("id")?,
            event_uuid: row.get("event_uuid")?,
            period_id: row.get("period_id")?,
            ts_utc: row.get("ts_utc")?,
            app_name: row.get("app_name")?,
            app_path: row.get("app_path")?,
            app_signer: row.get("app_signer")?,
            app_bundle_id: row.get("app_bundle_id")?,
            pid: row.get::<_, Option<i64>>("pid")?.map(|v| v as u32),
            dest_host: row.get("dest_host")?,
            dest_host_source: parse_enum(host_source, "d_events.dest_host_source")?,
            dest_sni: row.get("dest_sni")?,
            dest_ip: row.get("dest_ip")?,
            dest_port: row.get::<_, Option<i64>>("dest_port")?.map(|v| v as u16),
            protocol: parse_enum(protocol, "d_events.protocol")?,
            direction: parse_enum(direction, "d_events.direction")?,
            bytes_out: row.get::<_, i64>("bytes_out")? as u64,
            bytes_quality: parse_enum(bytes_quality, "d_events.bytes_quality")?,
            capture_backend: parse_enum(capture_backend, "d_events.capture_backend")?,
            content_visibility: parse_enum(content_visibility, "d_events.content_visibility")?,
            agent_version: row.get("agent_version")?,
            created_at: row.get("created_at")?,
        })
    }

    pub fn to_contract(&self) -> DEvent {
        DEvent {
            event_uuid: self.event_uuid.clone(),
            ts_utc: self.ts_utc.clone(),
            app: duyarga_contract::d_event::DApp {
                name: self.app_name.clone(),
                path: self.app_path.clone(),
                signer: self.app_signer.clone(),
                bundle_id: self.app_bundle_id.clone(),
            },
            pid: self.pid,
            dest: duyarga_contract::d_event::DDest {
                host: self.dest_host.clone(),
                host_source: self.dest_host_source,
                sni: self.dest_sni.clone(),
                ip: self.dest_ip.clone(),
                port: self.dest_port,
                protocol: self.protocol,
            },
            direction: self.direction,
            bytes_out: self.bytes_out,
            bytes_quality: self.bytes_quality,
            capture_backend: self.capture_backend,
            content_visibility: self.content_visibility,
            agent_version: self.agent_version.clone(),
        }
    }
}

pub struct NewDEventRow<'a> {
    pub event_uuid: &'a str,
    pub period_id: Option<&'a str>,
    pub ts_utc: &'a str,
    pub app_name: &'a str,
    pub app_path: Option<&'a str>,
    pub app_signer: Option<&'a str>,
    pub app_bundle_id: Option<&'a str>,
    pub pid: Option<u32>,
    pub dest_host: Option<&'a str>,
    pub dest_host_source: DHostSource,
    pub dest_sni: Option<&'a str>,
    pub dest_ip: Option<&'a str>,
    pub dest_port: Option<u16>,
    pub protocol: DProtocol,
    pub bytes_out: u64,
    pub bytes_quality: DBytesQuality,
    pub capture_backend: DCaptureBackend,
    pub agent_version: &'a str,
    pub created_at: &'a str,
}

pub const D_EXTENSION_EVENT_COLUMNS: &str =
    "id, period_id, ts_utc, browser, extension_version, site_host, kind, field_types_json, files_json";

#[derive(Debug, Clone, PartialEq)]
pub struct DExtensionEventRow {
    pub id: String,
    pub period_id: Option<String>,
    pub ts_utc: String,
    pub browser: DBrowser,
    pub extension_version: String,
    pub site_host: String,
    pub kind: DExtensionKind,
    pub field_types_json: String,
    pub files_json: Option<String>,
}

impl DExtensionEventRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let browser: String = row.get("browser")?;
        let kind: String = row.get("kind")?;
        Ok(Self {
            id: row.get("id")?,
            period_id: row.get("period_id")?,
            ts_utc: row.get("ts_utc")?,
            browser: parse_enum(browser, "d_extension_events.browser")?,
            extension_version: row.get("extension_version")?,
            site_host: row.get("site_host")?,
            kind: parse_enum(kind, "d_extension_events.kind")?,
            field_types_json: row.get("field_types_json")?,
            files_json: row.get("files_json")?,
        })
    }
}

pub struct NewDExtensionEventRow<'a> {
    pub id: &'a str,
    pub period_id: Option<&'a str>,
    pub ts_utc: &'a str,
    pub browser: DBrowser,
    pub extension_version: &'a str,
    pub site_host: &'a str,
    pub kind: DExtensionKind,
    pub field_types_json: &'a str,
    pub files_json: Option<&'a str>,
}

pub const D_EXTENSION_INSTALLATION_COLUMNS: &str =
    "browser, state, extension_version, connected_at, last_seen_at, disabled_at, consent_id";

#[derive(Debug, Clone, PartialEq)]
pub struct DExtensionInstallationRow {
    pub browser: DBrowser,
    pub state: DExtensionInstallState,
    pub extension_version: Option<String>,
    pub connected_at: Option<String>,
    pub last_seen_at: Option<String>,
    pub disabled_at: Option<String>,
    pub consent_id: Option<String>,
}

impl DExtensionInstallationRow {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let browser: String = row.get("browser")?;
        let state: String = row.get("state")?;
        Ok(Self {
            browser: parse_enum(browser, "d_extension_installations.browser")?,
            state: parse_enum(state, "d_extension_installations.state")?,
            extension_version: row.get("extension_version")?,
            connected_at: row.get("connected_at")?,
            last_seen_at: row.get("last_seen_at")?,
            disabled_at: row.get("disabled_at")?,
            consent_id: row.get("consent_id")?,
        })
    }

    pub fn to_contract(&self) -> DExtensionStatus {
        DExtensionStatus {
            browser: self.browser,
            state: self.state,
            extension_version: self.extension_version.clone(),
            connected_at: self.connected_at.clone(),
            last_seen_at: self.last_seen_at.clone(),
            disabled_at: self.disabled_at.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// app_update_state (migration 0014, single row id = 1; never seeded)
// ---------------------------------------------------------------------------

pub const APP_UPDATE_STATE_COLUMNS: &str = "id, channel, current_version, latest_version, \
last_checked_at, last_check_status, state, signature_status, last_error";

#[derive(Debug, Clone, PartialEq)]
pub struct AppUpdateStateRow {
    pub id: i64,
    pub channel: AppUpdateChannel,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub last_checked_at: Option<String>,
    pub last_check_status: AppUpdateCheckStatus,
    pub state: AppUpdateState,
    pub signature_status: Option<AppUpdateSignatureStatus>,
    pub last_error: Option<String>,
}

impl AppUpdateStateRow {
    /// Defaults synthesised before the first check (no seed row).
    pub fn initial(current_version: &str) -> Self {
        Self {
            id: 1,
            channel: AppUpdateChannel::Stable,
            current_version: current_version.to_string(),
            latest_version: None,
            last_checked_at: None,
            last_check_status: AppUpdateCheckStatus::Idle,
            state: AppUpdateState::Idle,
            signature_status: None,
            last_error: None,
        }
    }

    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let channel: String = row.get("channel")?;
        let last_check_status: String = row.get("last_check_status")?;
        let state: String = row.get("state")?;
        let signature_status: Option<String> = row.get("signature_status")?;
        Ok(Self {
            id: row.get("id")?,
            channel: parse_enum(channel, "app_update_state.channel")?,
            current_version: row.get("current_version")?,
            latest_version: row.get("latest_version")?,
            last_checked_at: row.get("last_checked_at")?,
            last_check_status: parse_enum(last_check_status, "app_update_state.last_check_status")?,
            state: parse_enum(state, "app_update_state.state")?,
            signature_status: parse_opt_enum(signature_status, "app_update_state.signature_status")?,
            last_error: row.get("last_error")?,
        })
    }
}
