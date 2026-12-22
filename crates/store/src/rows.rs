//! Plain row structs returned by the repositories and inputs for inserts.
//! Enum columns are parsed into `duyarga-contract` vocabulary types.

use duyarga_contract::commands::{Consent, RulePackStatus, Workspace};
use duyarga_contract::vocab::{
    Confidence, ConsentKind, FindingStatus, Origin, ScanKind, ScanStatus, ScanTrigger, SessionStatus,
    Severity, WorkspaceKind,
};
use rusqlite::Row;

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
}


