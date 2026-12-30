//! `approvals.*` — the single approval gate (architecture §5.3) and the
//! approved-fix execution pipeline (#08): re-verify context → confirmations →
//! snapshot → atomic write → automatic rescan verification → executed result.
//! `fix.revert` intentionally does not go through this gate (reversible).

use crate::engine::{
    approval_not_found, new_id, now_utc, parse_params, session_not_found, to_value, Engine,
    LOCAL_USER,
};
use crate::fix_cmd::{fix_option_for_origin, fix_own_proposal_text, rebuild_patch};
use crate::generate_cmd::approve_test_write;
use crate::mapping::{approval_row_to_dto, map_scan_error, map_store_error, map_write_error};
use crate::scan_cmd::new_finding_row;
use crate::test_fix_cmd::{load_session_workspace, rerun_test_fix_test};
use duyarga_contract::commands::*;
use duyarga_contract::d_cmd::DStatus;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{
    Event, FindingsUpdatedEvent, ScanProgressEvent, ScanUpdatedEvent, FixUpdatedEvent,
};
use duyarga_contract::finding::FindingDraft;
use duyarga_contract::vocab::{ApprovalDecision, FindingStatus, ScanKind, ScanStatus, ScanTrigger};
use duyarga_fix::verify::STILL_OPEN_NOTE;
use duyarga_fix::RescanOutcome;
use duyarga_scan::pipeline::{run_passive, PassiveScanInput};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{
    approvals, decisions, findings, fixes as fixes_repo, generated as generated_repo, scans,
    sessions, snapshots, tests as tests_repo, workspaces,
};
use duyarga_store::rows::*;
use duyarga_store::StoreError;
use duyarga_wsops::snapshot::{apply_writes, take_snapshot, ManifestEntry};
use duyarga_wsops::{file_sha256, restore_snapshot};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const DEFAULT_LIST_LIMIT: u32 = 50;
const MAX_LIST_LIMIT: u32 = 200;

const APPROVAL_STATUSES: &[&str] = &[
    "pending", "approved", "rejected", "invalidated", "executed", "failed", "cancelled",
];

pub(crate) fn approval_already_decided(row: &ApprovalRow) -> ApiError {
    ApiError::with_details(
        ErrorCode::ApprovalAlreadyDecided,
        format!("Approval {} is no longer pending (status '{}').", row.id, row.status),
        json!({ "approval_id": row.id, "status": row.status }),
    )
}

/// Serializes the merged confirmation flags (`None` when no flag is present).
pub(crate) fn approval_confirmations_json(merged: &ApprovalConfirmations) -> Option<String> {
    if merged.is_empty() {
        return None;
    }
    serde_json::to_string(merged).ok()
}

pub(crate) fn fix_prepare_apply_result_from_row(row: &ApprovalRow) -> Result<FixPrepareApplyResult, ApiError> {
    let payload: Value = serde_json::from_str(&row.payload_json)
        .map_err(|e| ApiError::internal(format!("approvals.payload_json invalid: {e}")))?;
    let requires_confirmations: Vec<String> = payload
        .get("requires_confirmations")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    Ok(FixPrepareApplyResult {
        approval_id: row.id.clone(),
        fix_id: row.subject_id.clone(),
        payload_hash: row.payload_hash.clone(),
        payload,
        requires_confirmations,
    })
}

fn merge_confirmations(
    stored: Option<ApprovalConfirmations>,
    incoming: Option<&ApprovalConfirmations>,
) -> ApprovalConfirmations {
    let mut merged = stored.unwrap_or_default();
    if let Some(incoming) = incoming {
        if incoming.major_risk.is_some() {
            merged.major_risk = incoming.major_risk;
        }
        if incoming.test_expectation_change.is_some() {
            merged.test_expectation_change = incoming.test_expectation_change;
        }
        if incoming.major_ack.is_some() {
            merged.major_ack = incoming.major_ack;
        }
    }
    merged
}

struct RescanResult {
    scan_id: Option<String>,
    outcome: RescanOutcome,
}

impl Engine {
    pub(crate) fn cmd_approvals_list(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ApprovalsListParams = parse_params(params)?;
        if let Some(status) = &p.status {
            if !APPROVAL_STATUSES.contains(&status.as_str()) {
                return Err(ApiError::param("status", "unknown approval status filter"));
            }
        }
        let limit = p.limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT);
        let (rows, next_cursor, total) = {
            let conn = self.db.conn();
            if sessions::get(&conn, &p.session_id).map_err(map_store_error)?.is_none() {
                return Err(session_not_found(&p.session_id));
            }
            let page = approvals::list(
                &conn,
                &p.session_id,
                p.status.as_deref(),
                limit,
                p.cursor.as_deref(),
            )
            .map_err(|e| {
                if e.kind == duyarga_store::StoreErrorKind::InvalidData {
                    ApiError::param("cursor", e.message)
                } else {
                    map_store_error(e)
                }
            })?;
            (page.rows, page.next_cursor, page.total)
        };
        let items = rows
            .iter()
            .map(approval_row_to_dto)
            .collect::<Result<Vec<_>, _>>()?;
        to_value(ApprovalsListResult {
            items,
            next_cursor,
            total,
        })
    }

    pub(crate) fn cmd_approvals_get(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ApprovalsGetParams = parse_params(params)?;
        let row = {
            let conn = self.db.conn();
            approvals::get(&conn, &p.approval_id).map_err(map_store_error)?
        }
        .ok_or_else(|| approval_not_found(&p.approval_id))?;
        to_value(approval_row_to_dto(&row)?)
    }

    pub(crate) fn cmd_approvals_cancel(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ApprovalsCancelParams = parse_params(params)?;
        let row = {
            let conn = self.db.conn();
            approvals::get(&conn, &p.approval_id).map_err(map_store_error)?
        }
        .ok_or_else(|| approval_not_found(&p.approval_id))?;
        if row.status != "pending" {
            return Err(approval_already_decided(&row));
        }
        let now = now_utc();
        let changed = {
            let conn = self.db.conn();
            approvals::mark_cancelled(&conn, &row.id, &now).map_err(map_write_error)?
        };
        let updated = {
            let conn = self.db.conn();
            approvals::get(&conn, &row.id).map_err(map_store_error)?
        }
        .ok_or_else(|| approval_not_found(&p.approval_id))?;
        if !changed {
            return Err(approval_already_decided(&updated));
        }
        if row.kind == "package_update" {
            self.abort_package_update(&row.subject_id, "CANCELLED_BY_USER", &now);
        }
        if row.subject_type == "auto_plan_step" {
            crate::auto_plan_cmd::on_step_approval_cancelled(self, &row, &now)?;
        }
        to_value(ApprovalsCancelResult {
            approval: approval_row_to_dto(&updated)?,
        })
    }

    pub(crate) fn cmd_approvals_decide(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ApprovalsDecideParams = parse_params(params)?;
        let row = {
            let conn = self.db.conn();
            approvals::get(&conn, &p.approval_id).map_err(map_store_error)?
        }
        .ok_or_else(|| approval_not_found(&p.approval_id))?;
        if row.status != "pending" {
            return Err(approval_already_decided(&row));
        }
        let subject_fix = if row.kind == "fix_apply" || row.kind == "update_fix_apply" {
            let conn = self.db.conn();
            fixes_repo::get(&conn, &row.subject_id).map_err(map_store_error)?
        } else {
            None
        };
        // Integrity: the stored payload must still match its recorded hash.
        let payload: Value = serde_json::from_str(&row.payload_json)
            .map_err(|e| ApiError::internal(format!("approvals.payload_json invalid: {e}")))?;
        let recomputed = duyarga_ai::canonical::hash_canonical(&payload)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        if recomputed != row.payload_hash {
            return Err(ApiError::with_details(
                ErrorCode::ApprovalContextChanged,
                "The approval payload no longer matches its recorded hash.",
                json!({ "approval_id": row.id, "reason": "payload_hash_mismatch", "retryable": false }),
            ));
        }
        let stored_confirmations: Option<ApprovalConfirmations> = match &row.confirmations_json {
            Some(raw) => Some(
                serde_json::from_str(raw)
                    .map_err(|e| ApiError::internal(format!("approvals.confirmations_json invalid: {e}")))?,
            ),
            None => None,
        };
        let merged = merge_confirmations(stored_confirmations, p.confirmations.as_ref());
        let now = now_utc();
        match p.decision {
            ApprovalDecision::Reject => {
                let confirmations_json = if merged.is_empty() {
                    None
                } else {
                    Some(serde_json::to_string(&merged).map_err(|e| ApiError::internal(e.to_string()))?)
                };
                let reject_outcome = {
                    let mut conn = self.db.conn();
                    immediate_transaction(&mut conn, |tx| {
                        let changed = approvals::mark_rejected(
                            tx,
                            &row.id,
                            &now,
                            LOCAL_USER,
                            confirmations_json.as_deref(),
                        )?;
                        if changed && (row.kind == "fix_apply" || row.kind == "update_fix_apply") {
                            fixes_repo::mark_rejected(tx, &row.subject_id)?;
                            // #09: rejecting an own-proposal / user-edited fix
                            // is recorded in the finding's decision history.
                            if let Some(fix) = &subject_fix {
                                if fix.origin != "ai_solve" {
                                    if let Some(finding_id) = fix.finding_id.as_deref() {
                                        if let Some(finding) = findings::get(tx, finding_id)? {
                                            let own_text = fix_own_proposal_text(fix);
                                            decisions::insert(
                                                tx,
                                                &NewDecisionRow {
                                                    id: &new_id(),
                                                    finding_id: &finding.id,
                                                    session_id: &finding.session_id,
                                                    option: "apply_own",
                                                    status_before: finding.status,
                                                    status_after: finding.status,
                                                    user_note: None,
                                                    own_proposal_text: own_text.as_deref(),
                                                    ai_call_id: fix.ai_call_id.as_deref(),
                                                    fix_id: Some(&fix.id),
                                                    approval_id: Some(&row.id),
                                                    rescan_scan_id: None,
                                                    outcome: Some("not_applicable"),
                                                    is_bulk: false,
                                                    decided_by: LOCAL_USER,
                                                    decided_at: &now,
                                                    client_request_id: None,
                                                },
                                            )?;
                                        }
                                    }
                                }
                            }
                        }
                        if changed && row.kind == "test_write" && row.subject_type == "generated_test" {
                            // Rejected generated tests never touch the workspace (#14).
                            generated_repo::mark_rejected(tx, &row.subject_id)?;
                        }
                        Ok(changed)
                    })
                    .map_err(map_write_error)?
                };
                let changed = reject_outcome;
                if !changed {
                    let current = {
                        let conn = self.db.conn();
                        approvals::get(&conn, &row.id).map_err(map_store_error)?
                    }
                    .ok_or_else(|| approval_not_found(&row.id))?;
                    return Err(approval_already_decided(&current));
                }
                if row.kind == "package_update" {
                    self.abort_package_update(&row.subject_id, "APPROVAL_REJECTED", &now);
                }
                if row.kind == "fix_apply" || row.kind == "update_fix_apply" {
                    self.emit(Event::FixUpdated(FixUpdatedEvent {
                        fix_id: row.subject_id.clone(),
                        state: "rejected".to_string(),
                        rescan_outcome: None,
                    }));
                    if let Some(fix) = &subject_fix {
                        if fix.origin != "ai_solve" {
                            if let Some(finding_id) = fix.finding_id.as_deref() {
                                let session_id = {
                                    let conn = self.db.conn();
                                    findings::get(&conn, finding_id).ok().flatten().map(|f| f.session_id)
                                };
                                if let Some(session_id) = session_id {
                                    self.emit(Event::FindingsUpdated(FindingsUpdatedEvent { session_id }));
                                }
                            }
                        }
                    }
                }
                let updated = {
                    let conn = self.db.conn();
                    approvals::get(&conn, &row.id).map_err(map_store_error)?
                }
                .ok_or_else(|| approval_not_found(&row.id))?;
                let rejected_generated = if row.kind == "test_write" && row.subject_type == "generated_test" {
                    Some(row.subject_id.clone())
                } else {
                    None
                };
                let rejected_update = if row.kind == "package_update" && changed {
                    Some(row.subject_id.clone())
                } else {
                    None
                };
                // #23: rejecting an auto-plan step approval rejects the step,
                // stops later steps and closes the plan.
                let (plan_id, step_id) = if row.subject_type == "auto_plan_step" {
                    match crate::auto_plan_cmd::on_step_approval_rejected(self, &row, &now)? {
                        Some((plan_id, step_id)) => (Some(plan_id), Some(step_id)),
                        None => (None, None),
                    }
                } else {
                    (None, None)
                };
                // Rejecting a d_activate approval leaves D disabled with a
                // denied elevation step and returns the D status (§13.2).
                let d_status: Option<DStatus> = if row.kind == "d_activate" && changed {
                    Some(self.reject_d_activate(&row)?)
                } else {
                    None
                };
                to_value(ApprovalsDecideResult {
                    approval: approval_row_to_dto(&updated)?,
                    active_run_id: None,
                    generated_test_id: rejected_generated,
                    test_run_id: None,
                    update_id: rejected_update,
                    git_action_id: None,
                    pr_id: None,
                    commit_sha: None,
                    pr_number: None,
                    pr_url: None,
                    plan_id,
                    step_id,
                    d_status,
                })
            }
            ApprovalDecision::Approve => {
                let mut active_run_id: Option<String> = None;
                let mut generated_test_id: Option<String> = None;
                let mut test_run_id: Option<String> = None;
                let mut update_id: Option<String> = None;
                let mut git_action_id: Option<String> = None;
                let mut pr_id: Option<String> = None;
                let mut commit_sha: Option<String> = None;
                let mut pr_number: Option<u32> = None;
                let mut pr_url: Option<String> = None;
                let mut plan_id: Option<String> = None;
                let mut step_id: Option<String> = None;
                let mut d_status: Option<DStatus> = None;
                match row.kind.as_str() {
                    "d_activate" => {
                        d_status = Some(self.approve_d_activate(&row, &payload, &now)?);
                    }
                    "fix_apply" => {
                        test_run_id = self.approve_fix_apply(&row, &merged, &now)?;
                    }
                    "update_fix_apply" => {
                        let fix = {
                            let conn = self.db.conn();
                            fixes_repo::get(&conn, &row.subject_id).map_err(map_store_error)?
                        }
                        .ok_or_else(|| approval_not_found(&row.id))?;
                        let (run_id, upd_id) = self.approve_update_fix_apply(&row, &fix, &merged, &now)?;
                        test_run_id = run_id;
                        update_id = Some(upd_id);
                    }
                    "package_update" => {
                        update_id = Some(self.approve_package_update(&row, &payload, &merged, &now)?);
                    }
                    "test_write" => {
                        let outcome = approve_test_write(self, &row, &payload, &merged, &now)?;
                        generated_test_id = Some(outcome.generated_test_id);
                        test_run_id = outcome.test_run_id;
                    }
                    "active_run" => {
                        active_run_id = Some(self.approve_active_run(&row, &payload, &now)?);
                    }
                    "git_branch_create" | "git_commit" | "git_push" | "git_pr_create" => {
                        let outcome = crate::git_cmd::execute_git_approval(self, &row, &payload, &now)?;
                        git_action_id = Some(outcome.git_action_id);
                        pr_id = outcome.pr_id;
                        commit_sha = outcome.commit_sha;
                        pr_number = outcome.pr_number;
                        pr_url = outcome.pr_url;
                        plan_id = outcome.plan_id;
                        step_id = outcome.step_id;
                    }
                    other => {
                        return Err(ApiError::with_details(
                            ErrorCode::Unsupported,
                            format!("Approval kind '{}' is not executable in this build.", other),
                            json!({ "approval_id": row.id, "kind": row.kind }),
                        ));
                    }
                }
                let updated = {
                    let conn = self.db.conn();
                    approvals::get(&conn, &row.id).map_err(map_store_error)?
                }
                .ok_or_else(|| approval_not_found(&row.id))?;
                to_value(ApprovalsDecideResult {
                    approval: approval_row_to_dto(&updated)?,
                    active_run_id,
                    generated_test_id,
                    test_run_id,
                    update_id,
                    git_action_id,
                    pr_id,
                    commit_sha,
                    pr_number,
                    pr_url,
                    plan_id,
                    step_id,
                    d_status,
                })
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn invalidate_for_context_change(
        &self,
        approval: &ApprovalRow,
        fix: &FixRow,
        now: &str,
        db_reason: &str,
        files: Vec<String>,
        message: &str,
    ) -> ApiError {
        {
            let mut conn = self.db.conn();
            let _ = immediate_transaction(&mut conn, |tx| {
                approvals::invalidate(tx, &approval.id, now, db_reason)?;
                fixes_repo::mark_invalidated(tx, &fix.id, db_reason)?;
                Ok(())
            });
        }
        self.emit(Event::FixUpdated(FixUpdatedEvent {
            fix_id: fix.id.clone(),
            state: "invalidated".to_string(),
            rescan_outcome: None,
        }));
        ApiError::with_details(
            ErrorCode::ApprovalContextChanged,
            message,
            json!({
                "approval_id": approval.id,
                "fix_id": fix.id,
                "reason": "file_hash_changed",
                "files": files,
                "retryable": true,
            }),
        )
    }

    pub(crate) fn fail_fix_apply(&self, approval_id: &str, fix_id: &str, now: &str, reason: &str, message: &str) -> ApiError {
        {
            let mut conn = self.db.conn();
            let result = json!({ "fix_id": fix_id, "error": reason }).to_string();
            let _ = immediate_transaction(&mut conn, |tx| {
                approvals::mark_failed(tx, approval_id, now, reason, &result)?;
                fixes_repo::mark_failed(tx, fix_id, reason)?;
                Ok(())
            });
        }
        self.emit(Event::FixUpdated(FixUpdatedEvent {
            fix_id: fix_id.to_string(),
            state: "failed".to_string(),
            rescan_outcome: None,
        }));
        ApiError::with_details(
            ErrorCode::FixApplyFailed,
            message,
            json!({ "approval_id": approval_id, "fix_id": fix_id, "reason": reason }),
        )
    }

    fn approve_fix_apply(
        &self,
        approval: &ApprovalRow,
        merged: &ApprovalConfirmations,
        now: &str,
    ) -> Result<Option<String>, ApiError> {
        let fix = {
            let conn = self.db.conn();
            fixes_repo::get(&conn, &approval.subject_id).map_err(map_store_error)?
        }
        .ok_or_else(|| approval_not_found(&approval.id))?;
        if fix.state != "proposed" {
            let _ = {
                let conn = self.db.conn();
                approvals::invalidate(&conn, &approval.id, now, "fix_not_proposed")
            };
            return Err(ApiError::with_details(
                ErrorCode::ApprovalContextChanged,
                "The fix is no longer proposed; the approval was invalidated.",
                json!({ "approval_id": approval.id, "fix_id": fix.id, "reason": "fix_not_proposed", "retryable": false }),
            ));
        }
        if fix.origin == "ai_test_fix" || (fix.finding_id.is_none() && fix.test_result_id.is_some()) {
            return self.approve_test_fix_apply(approval, &fix, merged, now);
        }
        let finding_id = fix
            .finding_id
            .clone()
            .ok_or_else(|| ApiError::internal("fix has no finding_id"))?;
        let (finding, workspace) = {
            let conn = self.db.conn();
            let finding = findings::get(&conn, &finding_id)
                .map_err(map_store_error)?
                .ok_or_else(|| ApiError::internal("finding of the fix is missing"))?;
            let workspace = workspaces::get(&conn, &finding.workspace_id)
                .map_err(map_store_error)?
                .ok_or_else(|| ApiError::internal("workspace of the fix is missing"))?;
            (finding, workspace)
        };
        let root = Path::new(&workspace.path);
        // 1) Re-verify the workspace base state (file hashes at proposal time).
        let base_manifest: Vec<FixBaseFile> = serde_json::from_str(&fix.base_manifest_json)
            .map_err(|e| ApiError::internal(format!("fixes.base_manifest_json invalid: {e}")))?;
        let mut changed: Vec<String> = Vec::new();
        for entry in &base_manifest {
            let current = file_sha256(root, &entry.path).map_err(|e| ApiError::internal(e.message))?;
            if current.as_deref() != Some(entry.sha256.as_str()) {
                changed.push(entry.path.clone());
            }
        }
        if !changed.is_empty() {
            return Err(self.invalidate_for_context_change(
                approval,
                &fix,
                now,
                "context_changed",
                changed,
                "The workspace files changed after the fix was prepared; the approval was invalidated.",
            ));
        }
        // 2) Confirmations / guard checks happen before consuming the approval.
        if fix.guard_result == "blocked_test_removal_or_skip"
            || fix.guard_result == "blocked_only_directive"
            || fix.guard_result == "blocked_binary"
        {
            return Err(ApiError::with_details(
                ErrorCode::FixGuardBlocked,
                "The test guard blocked this fix; it cannot be applied.",
                json!({ "approval_id": approval.id, "fix_id": fix.id, "guard_result": fix.guard_result }),
            ));
        }
        if fix.guard_result == "expectation_requires_confirm" && merged.test_expectation_change != Some(true) {
            return Err(ApiError::with_details(
                ErrorCode::ApprovalConfirmationRequired,
                "This fix changes test expectations; confirm with test_expectation_change=true.",
                json!({
                    "approval_id": approval.id,
                    "fix_id": fix.id,
                    "required": ["test_expectation_change"],
                }),
            ));
        }
        // 3) Rebuild the patch from the stored structured edits against the verified files.
        let patch = match rebuild_patch(root, &fix.diff_json) {
            Ok(p) => p,
            Err(err) => return Err(self.fail_fix_apply(&approval.id, &fix.id, now, "rebuild_failed", &err.message)),
        };
        for file in &patch.files {
            let expected = base_manifest.iter().find(|b| b.path == file.path);
            if expected.map(|b| b.sha256.as_str()) != Some(file.before_sha256.as_str()) {
                return Err(self.invalidate_for_context_change(
                    approval,
                    &fix,
                    now,
                    "context_changed",
                    vec![file.path.clone()],
                    "The workspace files changed after the fix was prepared; the approval was invalidated.",
                ));
            }
        }
        // 4) Consume the single-use approval (pending → approved).
        let confirmations_json = if merged.is_empty() {
            None
        } else {
            Some(serde_json::to_string(merged).map_err(|e| ApiError::internal(e.to_string()))?)
        };
        let approved = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                let changed = approvals::mark_approved(
                    tx,
                    &approval.id,
                    now,
                    LOCAL_USER,
                    confirmations_json.as_deref(),
                )?;
                if changed && merged.test_expectation_change == Some(true) {
                    fixes_repo::set_test_expectation_changed(tx, &fix.id)?;
                }
                Ok(changed)
            })
            .map_err(map_write_error)?
        };
        if !approved {
            let current = {
                let conn = self.db.conn();
                approvals::get(&conn, &approval.id).map_err(map_store_error)?
            }
            .ok_or_else(|| approval_not_found(&approval.id))?;
            return Err(approval_already_decided(&current));
        }

        // 5) Snapshot → atomic write → record snapshot → fix applied.
        let snapshot_id = new_id();
        let snapshot_dir = self.data_dir.join("snapshots").join(&snapshot_id);
        let paths: Vec<String> = patch.files.iter().map(|f| f.path.clone()).collect();
        let taken = match take_snapshot(&snapshot_dir, root, &paths) {
            Ok(t) => t,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&snapshot_dir);
                return Err(self.fail_fix_apply(
                    &approval.id,
                    &fix.id,
                    &now_utc(),
                    "snapshot_failed",
                    &format!("Creating the rollback snapshot failed: {}", e.message),
                ));
            }
        };
        let writes: Vec<(String, Vec<u8>)> = patch
            .files
            .iter()
            .map(|f| (f.path.clone(), f.after.as_bytes().to_vec()))
            .collect();
        let written = match apply_writes(root, &writes) {
            Ok(w) => w,
            Err(e) => {
                let _ = restore_snapshot(&snapshot_dir, root, &taken.manifest);
                let _ = std::fs::remove_dir_all(&snapshot_dir);
                return Err(self.fail_fix_apply(
                    &approval.id,
                    &fix.id,
                    &now_utc(),
                    "write_failed",
                    &format!("Writing the approved patch failed (snapshot restored): {}", e.message),
                ));
            }
        };
        let after_hashes: HashMap<String, String> = written.into_iter().collect();
        let mut manifest: Vec<ManifestEntry> = taken.manifest.clone();
        for entry in &mut manifest {
            entry.sha256_after = after_hashes.get(&entry.path).cloned();
        }
        let manifest_json =
            serde_json::to_string(&manifest).map_err(|e| ApiError::internal(e.to_string()))?;
        {
            let mut conn = self.db.conn();
            let inserted: Result<(), StoreError> = immediate_transaction(&mut conn, |tx| {
                snapshots::insert(
                    tx,
                    &NewSnapshotRow {
                        id: &snapshot_id,
                        session_id: &fix.session_id,
                        workspace_id: &finding.workspace_id,
                        purpose: "fix_apply",
                        ref_id: &fix.id,
                        dir_path: &format!("snapshots/{snapshot_id}"),
                        manifest_json: &manifest_json,
                        file_count: taken.file_count,
                        bytes: taken.bytes,
                        created_at: now,
                    },
                )?;
                let changed = fixes_repo::mark_applied(tx, &fix.id, &approval.id, &snapshot_id, now)?;
                if !changed {
                    return Err(StoreError::invalid("fix is no longer proposed"));
                }
                Ok(())
            });
            if let Err(e) = inserted {
                let _ = restore_snapshot(&snapshot_dir, root, &manifest);
                let _ = std::fs::remove_dir_all(&snapshot_dir);
                return Err(self.fail_fix_apply(
                    &approval.id,
                    &fix.id,
                    &now_utc(),
                    "apply_record_failed",
                    &format!("Recording the applied fix failed (snapshot restored): {}", e.message),
                ));
            }
        }
        self.emit(Event::FixUpdated(FixUpdatedEvent {
            fix_id: fix.id.clone(),
            state: "applied".to_string(),
            rescan_outcome: None,
        }));

        // 6) Automatic verification rescan.
        let rescan = self.run_fix_rescan(&fix, &finding, &workspace, &approval.id, now);
        let executed_at = now_utc();
        let final_finding_status = match rescan.outcome {
            RescanOutcome::Verified => FindingStatus::Verified,
            RescanOutcome::StillOpen => FindingStatus::Open,
            RescanOutcome::Unverified => FindingStatus::FixedUnverified,
        };
        let result_json = json!({
            "fix_id": fix.id,
            "snapshot_id": snapshot_id,
            "rescan_scan_id": rescan.scan_id,
            "rescan_outcome": rescan.outcome.as_str(),
            "finding_id": finding.id,
            "finding_status": final_finding_status.as_str(),
        })
        .to_string();
        let executed = {
            let conn = self.db.conn();
            approvals::mark_executed(&conn, &approval.id, &executed_at, &result_json)
                .map_err(map_write_error)?
        };
        if !executed {
            return Err(ApiError::internal("approval could not be marked executed"));
        }
        Ok(None)
    }

    /// #16: applies an approved test fix (`origin='ai_test_fix'`), snapshots the
    /// target files (`purpose='test_fix_apply'`), reruns ONLY the related failed
    /// test (`trigger='fix_rerun'`) and records `verified` / `still_open` /
    /// `unverified`. No finding side effects (test fixes have no finding).
    fn approve_test_fix_apply(
        &self,
        approval: &ApprovalRow,
        fix: &FixRow,
        merged: &ApprovalConfirmations,
        now: &str,
    ) -> Result<Option<String>, ApiError> {
        let test_result_id = fix
            .test_result_id
            .clone()
            .ok_or_else(|| ApiError::internal("test fix has no test_result_id"))?;
        let result = {
            let conn = self.db.conn();
            tests_repo::get_result(&conn, &test_result_id).map_err(map_store_error)?
        };
        let Some(result) = result else {
            {
                let mut conn = self.db.conn();
                let _ = immediate_transaction(&mut conn, |tx| {
                    approvals::invalidate(tx, &approval.id, now, "test_result_missing")?;
                    fixes_repo::mark_invalidated(tx, &fix.id, "test_result_missing")?;
                    Ok(())
                });
            }
            self.emit(Event::FixUpdated(FixUpdatedEvent {
                fix_id: fix.id.clone(),
                state: "invalidated".to_string(),
                rescan_outcome: None,
            }));
            return Err(ApiError::with_details(
                ErrorCode::TestResultNotFound,
                "The failed test result of this fix no longer exists; the approval was invalidated.",
                json!({ "approval_id": approval.id, "fix_id": fix.id, "test_result_id": test_result_id, "reason": "test_result_missing", "retryable": false }),
            ));
        };
        let (_session, workspace) = load_session_workspace(self, &fix.session_id)?;
        let root = Path::new(&workspace.path);
        // 1) Re-verify the workspace base state (file hashes at proposal time).
        let base_manifest: Vec<FixBaseFile> = serde_json::from_str(&fix.base_manifest_json)
            .map_err(|e| ApiError::internal(format!("fixes.base_manifest_json invalid: {e}")))?;
        let mut changed: Vec<String> = Vec::new();
        for entry in &base_manifest {
            let current = file_sha256(root, &entry.path).map_err(|e| ApiError::internal(e.message))?;
            if current.as_deref() != Some(entry.sha256.as_str()) {
                changed.push(entry.path.clone());
            }
        }
        if !changed.is_empty() {
            return Err(self.invalidate_for_context_change(
                approval,
                fix,
                now,
                "context_changed",
                changed,
                "The workspace files changed after the fix was prepared; the approval was invalidated.",
            ));
        }
        // 2) Guard + expectation confirmation before consuming the approval.
        if fix.guard_result.starts_with("blocked_") {
            return Err(ApiError::with_details(
                ErrorCode::FixGuardBlocked,
                "The test guard blocked this fix; it cannot be applied.",
                json!({ "approval_id": approval.id, "fix_id": fix.id, "guard_result": fix.guard_result }),
            ));
        }
        if fix.guard_result == "expectation_requires_confirm" && merged.test_expectation_change != Some(true) {
            return Err(ApiError::with_details(
                ErrorCode::ApprovalConfirmationRequired,
                "This fix changes test expectations; confirm with test_expectation_change=true.",
                json!({
                    "approval_id": approval.id,
                    "fix_id": fix.id,
                    "required": ["test_expectation_change"],
                }),
            ));
        }
        // 3) Rebuild the patch from the stored structured edits against the verified files.
        let patch = match rebuild_patch(root, &fix.diff_json) {
            Ok(p) => p,
            Err(err) => return Err(self.fail_fix_apply(&approval.id, &fix.id, now, "rebuild_failed", &err.message)),
        };
        for file in &patch.files {
            let expected = base_manifest.iter().find(|b| b.path == file.path);
            if expected.map(|b| b.sha256.as_str()) != Some(file.before_sha256.as_str()) {
                return Err(self.invalidate_for_context_change(
                    approval,
                    fix,
                    now,
                    "context_changed",
                    vec![file.path.clone()],
                    "The workspace files changed after the fix was prepared; the approval was invalidated.",
                ));
            }
        }
        // 4) Consume the single-use approval (pending → approved).
        let confirmation_flag = merged.test_expectation_change == Some(true);
        let confirmations_json = approval_confirmations_json(merged);
        let approved = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                let changed = approvals::mark_approved(
                    tx,
                    &approval.id,
                    now,
                    LOCAL_USER,
                    confirmations_json.as_deref(),
                )?;
                if changed && confirmation_flag {
                    fixes_repo::set_test_expectation_changed(tx, &fix.id)?;
                }
                Ok(changed)
            })
            .map_err(map_write_error)?
        };
        if !approved {
            let current = {
                let conn = self.db.conn();
                approvals::get(&conn, &approval.id).map_err(map_store_error)?
            }
            .ok_or_else(|| approval_not_found(&approval.id))?;
            return Err(approval_already_decided(&current));
        }
        // 5) Snapshot → atomic write → record snapshot → fix applied.
        let snapshot_id = new_id();
        let snapshot_dir = self.data_dir.join("snapshots").join(&snapshot_id);
        let paths: Vec<String> = patch.files.iter().map(|f| f.path.clone()).collect();
        let taken = match take_snapshot(&snapshot_dir, root, &paths) {
            Ok(t) => t,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&snapshot_dir);
                return Err(self.fail_fix_apply(
                    &approval.id,
                    &fix.id,
                    &now_utc(),
                    "snapshot_failed",
                    &format!("Creating the rollback snapshot failed: {}", e.message),
                ));
            }
        };
        let writes: Vec<(String, Vec<u8>)> = patch
            .files
            .iter()
            .map(|f| (f.path.clone(), f.after.as_bytes().to_vec()))
            .collect();
        let written = match apply_writes(root, &writes) {
            Ok(w) => w,
            Err(e) => {
                let _ = restore_snapshot(&snapshot_dir, root, &taken.manifest);
                let _ = std::fs::remove_dir_all(&snapshot_dir);
                return Err(self.fail_fix_apply(
                    &approval.id,
                    &fix.id,
                    &now_utc(),
                    "write_failed",
                    &format!("Writing the approved patch failed (snapshot restored): {}", e.message),
                ));
            }
        };
        let after_hashes: HashMap<String, String> = written.into_iter().collect();
        let mut manifest: Vec<ManifestEntry> = taken.manifest.clone();
        for entry in &mut manifest {
            entry.sha256_after = after_hashes.get(&entry.path).cloned();
        }
        let manifest_json =
            serde_json::to_string(&manifest).map_err(|e| ApiError::internal(e.to_string()))?;
        {
            let mut conn = self.db.conn();
            let inserted: Result<(), StoreError> = immediate_transaction(&mut conn, |tx| {
                snapshots::insert(
                    tx,
                    &NewSnapshotRow {
                        id: &snapshot_id,
                        session_id: &fix.session_id,
                        workspace_id: &workspace.id,
                        purpose: "test_fix_apply",
                        ref_id: &fix.id,
                        dir_path: &format!("snapshots/{snapshot_id}"),
                        manifest_json: &manifest_json,
                        file_count: taken.file_count,
                        bytes: taken.bytes,
                        created_at: now,
                    },
                )?;
                let changed = fixes_repo::mark_applied(tx, &fix.id, &approval.id, &snapshot_id, now)?;
                if !changed {
                    return Err(StoreError::invalid("fix is no longer proposed"));
                }
                Ok(())
            });
            if let Err(e) = inserted {
                let _ = restore_snapshot(&snapshot_dir, root, &manifest);
                let _ = std::fs::remove_dir_all(&snapshot_dir);
                return Err(self.fail_fix_apply(
                    &approval.id,
                    &fix.id,
                    &now_utc(),
                    "apply_record_failed",
                    &format!("Recording the applied fix failed (snapshot restored): {}", e.message),
                ));
            }
        }
        self.emit(Event::FixUpdated(FixUpdatedEvent {
            fix_id: fix.id.clone(),
            state: "applied".to_string(),
            rescan_outcome: None,
        }));

        // 6) Rerun ONLY the related failed test (synchronous wait like the finding rescan).
        let outcome = rerun_test_fix_test(self, &result, &workspace);
        {
            let conn = self.db.conn();
            fixes_repo::set_rerun(
                &conn,
                &fix.id,
                outcome.rerun_run_id.as_deref(),
                outcome.rerun_outcome.as_deref(),
                outcome.rerun_note.as_deref(),
                &outcome.rescan_outcome,
            )
            .map_err(map_write_error)?;
        }
        self.emit(Event::FixUpdated(FixUpdatedEvent {
            fix_id: fix.id.clone(),
            state: "applied".to_string(),
            rescan_outcome: Some(outcome.rescan_outcome.clone()),
        }));
        let executed_at = now_utc();
        let result_json = json!({
            "fix_id": fix.id,
            "snapshot_id": snapshot_id,
            "test_result_id": test_result_id,
            "test_run_id": outcome.rerun_run_id,
            "rerun_run_id": outcome.rerun_run_id,
            "rerun_outcome": outcome.rerun_outcome,
            "rerun_note": outcome.rerun_note,
            "rescan_outcome": outcome.rescan_outcome,
            "test_expectation_changed": fix.test_expectation_changed || confirmation_flag,
        })
        .to_string();
        let executed = {
            let conn = self.db.conn();
            approvals::mark_executed(&conn, &approval.id, &executed_at, &result_json)
                .map_err(map_write_error)?
        };
        if !executed {
            return Err(ApiError::internal("approval could not be marked executed"));
        }
        Ok(outcome.rerun_run_id)
    }

    fn run_fix_rescan(
        &self,
        fix: &FixRow,
        finding: &FindingRow,
        workspace: &WorkspaceRow,
        approval_id: &str,
        applied_at: &str,
    ) -> RescanResult {
        let parent_rule = finding.rule_id.clone();
        let parent_file = finding.file_path.clone();
        let scan_id = new_id();
        let flag = Arc::new(AtomicBool::new(false));
        {
            let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
            if !running.is_empty() {
                // Single running slot busy: the fix stays applied but unverified.
                let finished = now_utc();
                return RescanResult {
                    scan_id: None,
                    outcome: self.finish_fix_unverified(fix, finding, approval_id, None, &finished, applied_at),
                };
            }
            running.insert(scan_id.clone(), flag.clone());
        }
        let rules = self.rules_snapshot();
        let kb = self.kb_snapshot();
        let rule_pack_versions: std::collections::BTreeMap<String, String> = rules
            .packs
            .iter()
            .map(|(pack_id, version, _)| (pack_id.clone(), version.clone()))
            .collect();
        let rule_pack_versions_json =
            serde_json::to_string(&rule_pack_versions).unwrap_or_else(|_| "{}".to_string());
        let now = now_utc();
        let parents_json = json!([finding.id]).to_string();
        let prepared = {
            let conn = self.db.conn();
            scans::insert_running(
                &conn,
                &scans::NewScan {
                    id: &scan_id,
                    session_id: &finding.session_id,
                    workspace_id: &finding.workspace_id,
                    kind: ScanKind::Rescan,
                    trigger: ScanTrigger::Verification,
                    parents_json: Some(&parents_json),
                    started_at: &now,
                    kb_snapshot_version: kb.version(),
                    rule_pack_versions_json: &rule_pack_versions_json,
                },
            )
        };
        if let Err(e) = prepared {
            self.running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&scan_id);
            let finished = now_utc();
            let _ = e;
            return RescanResult {
                scan_id: None,
                outcome: self.finish_fix_unverified(fix, finding, approval_id, None, &finished, applied_at),
            };
        }
        self.emit(Event::ScanUpdated(ScanUpdatedEvent {
            scan_id: scan_id.clone(),
            status: ScanStatus::Running,
        }));
        let mut on_progress = |step: duyarga_contract::vocab::ScanStep, current: u32, total: u32| {
            self.emit(Event::ScanProgress(ScanProgressEvent {
                scan_id: scan_id.clone(),
                step,
                current,
                total,
            }));
        };
        let outcome = run_passive(PassiveScanInput {
            root: Path::new(&workspace.path),
            engine: &rules,
            kb: &kb,
            cancel: &flag,
            on_progress: &mut on_progress,
        });
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&scan_id);

        let out = match outcome {
            Ok(out) => out,
            Err(err) => {
                let api_err = map_scan_error(err);
                let code = api_err.code_str().to_string();
                let finished = now_utc();
                let changed = {
                    let conn = self.db.conn();
                    scans::mark_failed(&conn, &scan_id, &finished, &code, &api_err.message).unwrap_or(false)
                };
                if changed {
                    self.emit(Event::ScanUpdated(ScanUpdatedEvent {
                        scan_id: scan_id.clone(),
                        status: ScanStatus::Failed,
                    }));
                }
                let outcome =
                    self.finish_fix_unverified(fix, finding, approval_id, Some(&scan_id), &finished, applied_at);
                return RescanResult {
                    scan_id: Some(scan_id),
                    outcome,
                };
            }
        };
        if out.cancelled {
            let finished = now_utc();
            let changed = {
                let conn = self.db.conn();
                scans::mark_cancelled(
                    &conn,
                    &scan_id,
                    &finished,
                    Some(out.duration_ms),
                    Some(out.files_total),
                    Some(out.files_scanned),
                )
                .unwrap_or(false)
            };
            if changed {
                self.emit(Event::ScanUpdated(ScanUpdatedEvent {
                    scan_id: scan_id.clone(),
                    status: ScanStatus::Cancelled,
                }));
            }
            let outcome =
                self.finish_fix_unverified(fix, finding, approval_id, Some(&scan_id), &finished, applied_at);
            return RescanResult {
                scan_id: Some(scan_id),
                outcome,
            };
        }

        let finished = now_utc();
        let skipped_json = match serde_json::to_string(&out.skipped) {
            Ok(s) => s,
            Err(_) => "[]".to_string(),
        };
        let summary_data = ScanSummaryData {
            findings_total: out.findings.len() as u32,
            by_class: out.by_class.clone(),
            by_severity: out.by_severity.clone(),
            unsupported_files: out.unsupported_files,
            skipped_rules: out.skipped_rules.clone(),
            secret_scan_skipped_files: out.secret_scan_skipped_files,
        };
        let summary_json = serde_json::to_string(&summary_data).unwrap_or_else(|_| "{}".to_string());

        // Match against the findings that already exist in the session.
        let existing = {
            let conn = self.db.conn();
            findings::identities_for_session(&conn, &finding.session_id).unwrap_or_default()
        };
        let mut by_fingerprint: HashMap<String, String> = HashMap::new();
        for ident in &existing {
            by_fingerprint
                .entry(ident.fingerprint.clone())
                .or_insert_with(|| ident.id.clone());
        }
        let matching_parent = |draft: &FindingDraft| -> bool {
            parent_rule.as_deref() == Some(draft.rule_id.as_str())
                && parent_file.as_deref() == draft.location.file_path()
        };
        let (evaluated, _matches) = duyarga_fix::evaluate_rescan(
            parent_rule.as_deref(),
            parent_file.as_deref(),
            &out.findings,
        );
        let mut rows_to_insert: Vec<NewFindingRow> = Vec::new();
        let mut touch_ids: Vec<String> = Vec::new();
        let mut build_error: Option<ApiError> = None;
        for draft in &out.findings {
            if matching_parent(draft) {
                match new_finding_row(draft, &finding.session_id, &finding.workspace_id, &scan_id, Some(finding.id.clone())) {
                    Ok(row) => rows_to_insert.push(row),
                    Err(e) => build_error = Some(e),
                }
            } else if let Some(existing_id) = by_fingerprint.get(&draft.fingerprint) {
                touch_ids.push(existing_id.clone());
            } else {
                match new_finding_row(draft, &finding.session_id, &finding.workspace_id, &scan_id, None) {
                    Ok(row) => {
                        by_fingerprint.insert(draft.fingerprint.clone(), row.id.clone());
                        rows_to_insert.push(row);
                    }
                    Err(e) => build_error = Some(e),
                }
            }
        }
        if let Some(err) = build_error {
            let code = err.code_str().to_string();
            let changed = {
                let conn = self.db.conn();
                scans::mark_failed(&conn, &scan_id, &finished, &code, &err.message).unwrap_or(false)
            };
            if changed {
                self.emit(Event::ScanUpdated(ScanUpdatedEvent {
                    scan_id: scan_id.clone(),
                    status: ScanStatus::Failed,
                }));
            }
            let outcome =
                self.finish_fix_unverified(fix, finding, approval_id, Some(&scan_id), &finished, applied_at);
            return RescanResult {
                scan_id: Some(scan_id),
                outcome,
            };
        }
        let outcome = match evaluated {
            RescanOutcome::Verified => RescanOutcome::Verified,
            RescanOutcome::StillOpen => RescanOutcome::StillOpen,
            RescanOutcome::Unverified => RescanOutcome::Unverified,
        };
        let decision_option = fix_option_for_origin(&fix.origin);
        let own_text = fix_own_proposal_text(fix);
        let committed = {
            let mut guard = self.db.conn();
            immediate_transaction(&mut guard, |tx| {
                let still_running = scans::complete_running(
                    tx,
                    &scans::CompleteScan {
                        id: &scan_id,
                        finished_at: &finished,
                        duration_ms: out.duration_ms,
                        files_total: out.files_total,
                        files_scanned: out.files_scanned,
                        files_skipped_json: &skipped_json,
                        summary_json: &summary_json,
                    },
                )?;
                if !still_running {
                    return Ok(false);
                }
                findings::insert_many(tx, &rows_to_insert, &finished)?;
                for id in &touch_ids {
                    findings::touch_last_seen(tx, id, &scan_id, &finished)?;
                }
                let (status_after, outcome_wire) = match outcome {
                    RescanOutcome::Verified => {
                        findings::mark_verified(
                            tx,
                            &finding.id,
                            &scan_id,
                            &finished,
                            applied_at,
                            &finished,
                        )?;
                        (FindingStatus::Verified, "verified")
                    }
                    RescanOutcome::StillOpen => {
                        findings::mark_still_open(tx, &finding.id, STILL_OPEN_NOTE, &finished)?;
                        (FindingStatus::Open, "still_open")
                    }
                    RescanOutcome::Unverified => {
                        findings::mark_fixed_unverified(tx, &finding.id, &finished, &finished)?;
                        (FindingStatus::FixedUnverified, "unverified")
                    }
                };
                fixes_repo::mark_rescan(tx, &fix.id, &scan_id, outcome_wire)?;
                decisions::insert(
                    tx,
                    &NewDecisionRow {
                        id: &new_id(),
                        finding_id: &finding.id,
                        session_id: &finding.session_id,
                        option: decision_option,
                        status_before: FindingStatus::Open,
                        status_after: status_after,
                        user_note: None,
                        own_proposal_text: own_text.as_deref(),
                        ai_call_id: fix.ai_call_id.as_deref(),
                        fix_id: Some(&fix.id),
                        approval_id: Some(approval_id),
                        rescan_scan_id: Some(&scan_id),
                        outcome: Some(outcome_wire),
                        is_bulk: false,
                        decided_by: LOCAL_USER,
                        decided_at: &finished,
                        client_request_id: None,
                    },
                )?;
                Ok(true)
            })
            .map_err(map_write_error)
        };
        match committed {
            Ok(true) => {
                self.emit(Event::FindingsUpdated(FindingsUpdatedEvent {
                    session_id: finding.session_id.clone(),
                }));
                self.emit(Event::FixUpdated(FixUpdatedEvent {
                    fix_id: fix.id.clone(),
                    state: "applied".to_string(),
                    rescan_outcome: Some(outcome.as_str().to_string()),
                }));
                self.emit(Event::ScanUpdated(ScanUpdatedEvent {
                    scan_id: scan_id.clone(),
                    status: ScanStatus::Completed,
                }));
                RescanResult {
                    scan_id: Some(scan_id),
                    outcome,
                }
            }
            _ => {
                // Cancelled between the last pipeline step and finalisation.
                let changed = {
                    let conn = self.db.conn();
                    scans::mark_cancelled(
                        &conn,
                        &scan_id,
                        &finished,
                        Some(out.duration_ms),
                        Some(out.files_total),
                        Some(out.files_scanned),
                    )
                    .unwrap_or(false)
                };
                if changed {
                    self.emit(Event::ScanUpdated(ScanUpdatedEvent {
                        scan_id: scan_id.clone(),
                        status: ScanStatus::Cancelled,
                    }));
                }
                let outcome = self.finish_fix_unverified(
                    fix,
                    finding,
                    approval_id,
                    Some(&scan_id),
                    &finished,
                    applied_at,
                );
                RescanResult {
                    scan_id: Some(scan_id),
                    outcome,
                }
            }
        }
    }

    /// Records the `fixed_unverified` / `unverified` state (rescan cancelled or
    /// failed): the applied change stays, the finding is never reported `verified`.
    #[allow(clippy::too_many_arguments)]
    fn finish_fix_unverified(
        &self,
        fix: &FixRow,
        finding: &FindingRow,
        approval_id: &str,
        scan_id: Option<&str>,
        finished: &str,
        applied_at: &str,
    ) -> RescanOutcome {
        let decision_option = fix_option_for_origin(&fix.origin);
        let own_text = fix_own_proposal_text(fix);
        {
            let mut conn = self.db.conn();
            let _ = immediate_transaction(&mut conn, |tx| {
                findings::mark_fixed_unverified(tx, &finding.id, applied_at, finished)?;
                match scan_id {
                    Some(scan_id) => {
                        fixes_repo::mark_rescan(tx, &fix.id, scan_id, "unverified")?;
                    }
                    None => {
                        fixes_repo::set_rescan_outcome(tx, &fix.id, "unverified")?;
                    }
                }
                decisions::insert(
                    tx,
                    &NewDecisionRow {
                        id: &new_id(),
                        finding_id: &finding.id,
                        session_id: &finding.session_id,
                        option: decision_option,
                        status_before: FindingStatus::Open,
                        status_after: FindingStatus::FixedUnverified,
                        user_note: None,
                        own_proposal_text: own_text.as_deref(),
                        ai_call_id: fix.ai_call_id.as_deref(),
                        fix_id: Some(&fix.id),
                        approval_id: Some(approval_id),
                        rescan_scan_id: scan_id,
                        outcome: Some("unverified"),
                        is_bulk: false,
                        decided_by: LOCAL_USER,
                        decided_at: finished,
                        client_request_id: None,
                    },
                )?;
                Ok(())
            });
        }
        self.emit(Event::FindingsUpdated(FindingsUpdatedEvent {
            session_id: finding.session_id.clone(),
        }));
        self.emit(Event::FixUpdated(FixUpdatedEvent {
            fix_id: fix.id.clone(),
            state: "applied".to_string(),
            rescan_outcome: Some("unverified".to_string()),
        }));
        RescanOutcome::Unverified
    }
}
