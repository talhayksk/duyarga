//! Mapping between store row structs and contract DTOs, plus error conversion.

use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::finding::{DecisionRecord, DependencyInfo, FixGuidance, Location};
use duyarga_ai::AiError;
use duyarga_store::rows::{AiConnectionRow, ApprovalRow, DecisionRow, FindingRow, ScanRow, ScanSummaryData};
use duyarga_store::StoreError;
use duyarga_store::StoreErrorKind;
use duyarga_knowledge::KnowledgeError;
use duyarga_knowledge::KnowledgeErrorKind;
use duyarga_scan::ScanError;

pub fn map_store_error(err: StoreError) -> ApiError {
    let StoreError { kind, message } = err;
    match kind {
        StoreErrorKind::SchemaMigrationFailed => ApiError::new(ErrorCode::SchemaMigrationFailed, message),
        StoreErrorKind::SchemaTooNew => ApiError::new(ErrorCode::SchemaTooNew, message),
        StoreErrorKind::DbWriteFailed => ApiError::new(ErrorCode::DbWriteFailed, message),
        StoreErrorKind::InvalidData => ApiError::param("cursor", message),
        StoreErrorKind::NotFound => ApiError::new(ErrorCode::NotFound, message),
        StoreErrorKind::Db => ApiError::new(ErrorCode::DbError, message),
    }
}

pub fn map_write_error(err: StoreError) -> ApiError {
    let message = err.message.clone();
    match err.kind {
        StoreErrorKind::Db | StoreErrorKind::DbWriteFailed => {
            ApiError::new(ErrorCode::DbWriteFailed, message)
        }
        _ => map_store_error(err),
    }
}

pub fn map_ai_error(err: AiError) -> ApiError {
    let details = err.details();
    let code = err.error_code();
    ApiError::with_details(code, err.message, details)
}

pub fn map_knowledge_error(err: KnowledgeError) -> ApiError {
    let KnowledgeError { kind, message } = err;
    match kind {
        KnowledgeErrorKind::RulePackBadFormat => ApiError::new(ErrorCode::RulePackBadFormat, message),
        KnowledgeErrorKind::KbUnavailable => ApiError::new(ErrorCode::KbUnavailable, message),
    }
}

pub fn map_scan_error(err: ScanError) -> ApiError {
    use duyarga_scan::ScanErrorKind;
    match err.kind {
        ScanErrorKind::UnreadableRoot => ApiError::with_details(
            ErrorCode::WorkspaceUnreadable,
            err.message.clone(),
            serde_json::json!({ "reason": err.reason }),
        ),
        _ => ApiError::internal(err.message.clone()),
    }
}

fn invalid_column(column: &str, err: impl std::fmt::Display) -> ApiError {
    ApiError::internal(format!("database column {column} is invalid: {err}"))
}

fn parse_json_col<T: serde::de::DeserializeOwned>(raw: &str, column: &str) -> Result<T, ApiError> {
    serde_json::from_str(raw).map_err(|e| invalid_column(column, e))
}

fn parse_opt_json_col<T: serde::de::DeserializeOwned>(
    raw: &Option<String>,
    column: &str,
) -> Result<Option<T>, ApiError> {
    match raw {
        Some(text) => Ok(Some(parse_json_col(text, column)?)),
        None => Ok(None),
    }
}

pub fn finding_row_to_item(
    row: &FindingRow,
    decision_history: Vec<DecisionRecord>,
) -> Result<FindingListItem, ApiError> {
    let location: Location = parse_json_col(&row.location_json, "location_json")?;
    let fix_guidance: Option<FixGuidance> = parse_opt_json_col(&row.fix_guidance_json, "fix_guidance_json")?;
    let dependency: Option<DependencyInfo> = parse_opt_json_col(&row.dependency_json, "dependency_json")?;
    Ok(FindingListItem {
        finding_id: row.id.clone(),
        origin: row.origin,
        title: row.title.clone(),
        description: row.description.clone(),
        cwe_id: row.cwe_id.clone(),
        cwe_title: row.cwe_title.clone(),
        severity: row.severity,
        severity_source: row.severity_source.clone(),
        confidence: row.confidence,
        location,
        snippet_masked: row.snippet_masked.clone(),
        status: row.status,
        status_note: row.status_note.clone(),
        rule_id: row.rule_id.clone(),
        rule_pack_version: row.rule_pack_version.clone(),
        category: row.category.clone(),
        fix_guidance,
        dependency,
        decision_history,
    })
}

pub fn finding_row_to_detail(
    row: &FindingRow,
    decision_history: Vec<DecisionRecord>,
) -> Result<FindingDetail, ApiError> {
    Ok(FindingDetail {
        item: finding_row_to_item(row, decision_history)?,
        why: row.why.clone(),
        fingerprint: row.fingerprint.clone(),
        first_seen_at: row.first_seen_at.clone(),
        last_seen_at: row.last_seen_at.clone(),
        verified_at: row.verified_at.clone(),
        fixed_at: row.fixed_at.clone(),
        first_scan_id: row.first_scan_id.clone(),
        last_scan_id: row.last_scan_id.clone(),
        created_at: row.created_at.clone(),
        updated_at: row.updated_at.clone(),
        active_evidence: None,
    })
}

pub fn decision_row_to_record(row: &DecisionRow) -> DecisionRecord {
    DecisionRecord {
        id: row.id.clone(),
        option: row.option.clone(),
        status_before: row.status_before,
        status_after: row.status_after,
        user_note: row.user_note.clone(),
        own_proposal_text: row.own_proposal_text.clone(),
        outcome: row.outcome.clone(),
        fix_id: row.fix_id.clone(),
        approval_id: row.approval_id.clone(),
        rescan_scan_id: row.rescan_scan_id.clone(),
        is_bulk: row.is_bulk,
        decided_by: row.decided_by.clone(),
        decided_at: row.decided_at.clone(),
    }
}

/// Converts an `approvals` row to the wire DTO (JSON columns parsed).
pub fn approval_row_to_dto(row: &ApprovalRow) -> Result<Approval, ApiError> {
    let payload: serde_json::Value = parse_json_col(&row.payload_json, "approvals.payload_json")?;
    let confirmations: Option<ApprovalConfirmations> =
        parse_opt_json_col(&row.confirmations_json, "approvals.confirmations_json")?;
    let result: Option<serde_json::Value> =
        parse_opt_json_col(&row.result_json, "approvals.result_json")?;
    let generated_test_id = if row.subject_type == "generated_test" {
        Some(row.subject_id.clone())
    } else {
        None
    };
    let test_run_id = result.as_ref().and_then(|value| {
        value
            .get("test_run_id")
            .or_else(|| value.get("rerun_run_id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    });
    Ok(Approval {
        approval_id: row.id.clone(),
        session_id: row.session_id.clone(),
        kind: row.kind.clone(),
        subject_type: row.subject_type.clone(),
        subject_id: row.subject_id.clone(),
        status: row.status.clone(),
        payload,
        payload_hash: row.payload_hash.clone(),
        confirmations,
        client_request_id: row.client_request_id.clone(),
        requested_at: row.requested_at.clone(),
        decided_at: row.decided_at.clone(),
        decided_by: row.decided_by.clone(),
        executed_at: row.executed_at.clone(),
        invalidated_reason: row.invalidated_reason.clone(),
        result,
        generated_test_id,
        test_run_id,
    })
}

/// Converts the single `ai_connections` row to `ai.keyStatus` (#33: all three
/// connection kinds; `provider` is BYOK-only, `connection_kind` + `provider_label`
/// describe the active connection, `masked_hint` is BYOK-only).
pub fn ai_connection_to_status(row: Option<&AiConnectionRow>) -> AiKeyStatusResult {
    match row {
        None => AiKeyStatusResult {
            connected: false,
            provider: None,
            connection_kind: None,
            provider_label: None,
            display_name: None,
            model: None,
            base_url: None,
            masked_hint: None,
            connected_at: None,
            last_used_at: None,
        },
        Some(row) => {
            let provider = row.provider.parse::<duyarga_contract::vocab::AiProvider>().ok();
            let label = duyarga_ai::status_label_of(&row.provider);
            AiKeyStatusResult {
                connected: true,
                provider,
                connection_kind: Some(duyarga_ai::connection_kind_of(&row.provider)),
                provider_label: Some(label.clone()),
                display_name: Some(label),
                model: Some(row.model.clone()),
                base_url: row.base_url.clone(),
                masked_hint: row.masked_hint.clone(),
                connected_at: Some(row.connected_at.clone()),
                last_used_at: row.last_used_at.clone(),
            }
        }
    }
}

pub fn scan_row_to_summary(row: &ScanRow) -> Result<ScanSummary, ApiError> {
    let files_skipped: Vec<SkippedFile> = match &row.files_skipped_json {
        Some(raw) => parse_json_col(raw, "files_skipped_json")?,
        None => Vec::new(),
    };
    let rule_pack_versions: std::collections::BTreeMap<String, String> =
        parse_json_col(&row.rule_pack_versions_json, "rule_pack_versions_json")?;
    let summary: Option<ScanSummaryData> = match &row.summary_json {
        Some(raw) => Some(parse_json_col(raw, "summary_json")?),
        None => None,
    };
    let (findings_total, by_class, by_severity, unsupported_files, skipped_rules, secret_scan_skipped_files) =
        match summary {
            Some(s) => (
                s.findings_total,
                s.by_class,
                s.by_severity,
                s.unsupported_files,
                s.skipped_rules,
                s.secret_scan_skipped_files,
            ),
            None => (
                0,
                std::collections::BTreeMap::new(),
                std::collections::BTreeMap::new(),
                0,
                Vec::new(),
                0,
            ),
        };
    Ok(ScanSummary {
        scan_id: row.id.clone(),
        session_id: row.session_id.clone(),
        workspace_id: row.workspace_id.clone(),
        kind: row.kind,
        trigger: row.trigger,
        status: row.status,
        started_at: row.started_at.clone(),
        finished_at: row.finished_at.clone(),
        duration_ms: row.duration_ms.map(|v| v.max(0) as u64),
        files_total: row.files_total.map(|v| v.max(0) as u32),
        files_scanned: row.files_scanned.map(|v| v.max(0) as u32),
        files_skipped,
        kb_snapshot_version: row.kb_snapshot_version.clone(),
        rule_pack_versions,
        findings_total,
        by_class,
        by_severity,
        unsupported_files,
        skipped_rules,
        secret_scan_skipped_files,
        error_code: row.error_code.clone(),
        error_message: row.error_message.clone(),
    })
}
