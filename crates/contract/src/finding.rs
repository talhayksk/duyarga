//! Finding model shared between scanner, core and the wire format
//! (architecture §6.3 A3, §5.10).

use crate::vocab::{Confidence, FindingStatus, Origin, Severity};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Location of a finding: a file position or a package identity (§4.3 `location_json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(untagged)]
pub enum Location {
    File {
        file: String,
        start_line: u32,
        end_line: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        start_col: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        end_col: Option<u32>,
    },
    Package {
        package: String,
        ecosystem: String,
        version: String,
    },
    /// Active-test finding location: the tested URL (no file or package).
    Active { url: String, host: String },
}

impl Location {
    pub fn file_path(&self) -> Option<&str> {
        match self {
            Location::File { file, .. } => Some(file),
            Location::Package { .. } | Location::Active { .. } => None,
        }
    }

    pub fn start_line(&self) -> Option<u32> {
        match self {
            Location::File { start_line, .. } => Some(*start_line),
            Location::Package { .. } | Location::Active { .. } => None,
        }
    }

    pub fn end_line(&self) -> Option<u32> {
        match self {
            Location::File { end_line, .. } => Some(*end_line),
            Location::Package { .. } | Location::Active { .. } => None,
        }
    }
}

/// Deterministic fix guidance; text direction only, never an automatic edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FixGuidance {
    pub summary: String,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub safe_example: Option<String>,
}

/// Known-vulnerable dependency details (`findings.dependency_json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
pub struct DependencyInfo {
    pub ecosystem: String,
    pub name: String,
    pub installed_version: String,
    pub osv_id: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub cve_ids: Vec<String>,
    /// `None` = unknown (no KEV data in the bundled snapshot) → UI shows "bilinmiyor".
    pub kev: Option<bool>,
    pub kev_due_date: Option<String>,
    /// `None` = unknown → UI shows "bilinmiyor".
    pub epss: Option<f64>,
    pub epss_percentile: Option<f64>,
    #[serde(default)]
    pub fixed_versions: Vec<String>,
    pub recommended_version: Option<String>,
    pub summary: Option<String>,
    pub cvss_score: Option<f64>,
    pub cvss_vector: Option<String>,
}

/// One entry of the per-finding decision history (#06/#08; never carries raw AI context).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DecisionRecord {
    pub id: String,
    pub option: String,
    pub status_before: FindingStatus,
    pub status_after: FindingStatus,
    pub user_note: Option<String>,
    /// Free-text instruction of the "apply my own proposal" flow (#09; always absent in this build).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub own_proposal_text: Option<String>,
    /// `not_applicable` | `applied` | `verified` | `still_open` | `unverified` | `reverted`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub outcome: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fix_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub approval_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rescan_scan_id: Option<String>,
    pub is_bulk: bool,
    pub decided_by: String,
    pub decided_at: String,
}

/// Finding as produced by the scanner before persistence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindingDraft {
    pub origin: Origin,
    pub rule_id: String,
    pub rule_pack_version: Option<String>,
    pub title: String,
    pub description: String,
    pub why: Option<String>,
    pub cwe_id: Option<String>,
    pub cwe_title: Option<String>,
    pub category: Option<String>,
    pub severity: Severity,
    pub severity_source: Option<String>,
    pub confidence: Option<Confidence>,
    pub location: Location,
    pub snippet_masked: Option<String>,
    pub dependency: Option<DependencyInfo>,
    pub fix_guidance: Option<FixGuidance>,
    pub fingerprint: String,
}
