//! `autoPlan.*` commands (#23): the deterministic "auto select" plan.
//!
//! No AI is involved: the plan is derived from the workspace git state and the
//! session's verified fixes. `autoPlan.generate` runs only while the
//! `auto_select_enabled` setting is on (`AUTO_SELECT_DISABLED` otherwise); it
//! never executes anything. Every runnable step is `awaiting_approval`;
//! `autoPlan.prepareStep` opens a pending approval (`git_*` kind) for the step
//! and `approvals.decide approve` executes it through the same code path as
//! the manual `git.prepare*` flow (`git_cmd::execute_git_approval`).
//!
//! Hard stop: a failed/blocked/rejected step marks every later step `stopped`
//! and the plan `stopped_failed` (or `closed` when a single step approval was
//! rejected); there is no automatic retry - `retryStep` requires a new
//! approval. The last step `ci_watch` needs no approval and starts
//! automatically once `pr_create` succeeded.

use crate::engine::{
    new_id, now_utc, parse_params, to_value, Engine,
};
use crate::git_cmd::{
    self, auto_select_enabled, branch_name_for, build_branch_payload, build_commit_payload,
    build_pr_payload, build_push_payload, commit_message_for, create_git_approval, latest_verified_fix,
    map_forge_error, map_validation, poll_and_record_ci, require_snapshot, resolve_git_session,
    resolve_workspace, CiPollOutcome,
};
use crate::mapping::{map_store_error, map_write_error};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{AutoPlanUpdatedEvent, Event};
use duyarga_contract::vocab::{
    AutoPlanState, AutoPlanStepKind, AutoPlanStepState, CiStatus,
};
use duyarga_forge::gitcli::validate_branch_name;
use duyarga_forge::redact::{bound_text, redact_with_secret};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{approvals, auto_plan as auto_plan_repo, git as git_repo, sessions};
use duyarga_store::rows::*;
use serde_json::{json, Value};

const MAX_PLAN_BODY_CHARS: usize = 20_000;

pub(crate) struct StepContext {
    pub plan: AutoPlanRow,
    pub step: AutoPlanStepRow,
}

fn plan_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::AutoPlanNotFound,
        format!("No auto plan with id {id}"),
        json!({ "plan_id": id }),
    )
}

fn step_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::AutoPlanNotFound,
        format!("No auto plan step with id {id}"),
        json!({ "step_id": id }),
    )
}

fn plan_invalid_state(plan: &AutoPlanRow, action: &str, allowed: &[&str]) -> ApiError {
    ApiError::with_details(
        ErrorCode::AutoPlanInvalidState,
        format!("Auto plan {} cannot be {action}d in state '{}'.", plan.id, plan.state),
        json!({ "plan_id": plan.id, "state": plan.state, "action": action, "allowed_states": allowed }),
    )
}

fn step_invalid_state(step: &AutoPlanStepRow, action: &str, reason: &str, message: impl Into<String>) -> ApiError {
    ApiError::with_details(
        ErrorCode::AutoPlanInvalidState,
        message,
        json!({ "plan_id": step.plan_id, "step_id": step.id, "state": step.state, "action": action, "reason": reason }),
    )
}

fn auto_select_disabled() -> ApiError {
    ApiError::with_details(
        ErrorCode::AutoSelectDisabled,
        "The auto select mode is off; enable auto_select_enabled before generating a plan.",
        json!({ "setting": "auto_select_enabled", "reason": "auto_select_disabled", "retryable": false }),
    )
}

pub(crate) fn emit_plan_updated(engine: &Engine, plan_id: &str) {
    engine.emit(Event::AutoPlanUpdated(AutoPlanUpdatedEvent {
        plan_id: plan_id.to_string(),
    }));
}

pub(crate) fn load_step_context(engine: &Engine, step_id: &str) -> Result<StepContext, ApiError> {
    let (step, plan) = {
        let conn = engine.db.conn();
        let step = auto_plan_repo::get_step(&conn, step_id)
            .map_err(map_store_error)?
            .ok_or_else(|| step_not_found(step_id))?;
        let plan = auto_plan_repo::get_plan(&conn, &step.plan_id)
            .map_err(map_store_error)?
            .ok_or_else(|| plan_not_found(&step.plan_id))?;
        (step, plan)
    };
    Ok(StepContext { plan, step })
}

pub(crate) fn step_params(row: &AutoPlanStepRow) -> Result<AutoPlanStepParams, ApiError> {
    serde_json::from_str(&row.params_json)
        .map_err(|e| ApiError::internal(format!("auto_plan_steps.params_json invalid: {e}")))
}

fn params_json(params: &AutoPlanStepParams) -> Result<String, ApiError> {
    serde_json::to_string(params).map_err(|e| ApiError::internal(e.to_string()))
}

pub(crate) fn step_to_dto(row: &AutoPlanStepRow) -> Result<AutoPlanStep, ApiError> {
    let kind: AutoPlanStepKind = row.kind.parse().map_err(ApiError::internal)?;
    let state: AutoPlanStepState = row.state.parse().map_err(ApiError::internal)?;
    Ok(AutoPlanStep {
        id: row.id.clone(),
        ord: row.ord as u32,
        kind,
        params: step_params(row)?,
        params_edited: row.params_edited,
        state,
        approval_id: row.approval_id.clone(),
        git_action_id: row.git_action_id.clone(),
        error_message: row.error_message.clone(),
        result_summary: row.result_summary.clone(),
    })
}

pub(crate) fn plan_to_dto(engine: &Engine, plan: &AutoPlanRow) -> Result<AutoPlan, ApiError> {
    let (workspace_id, steps) = {
        let conn = engine.db.conn();
        let session = sessions::get(&conn, &plan.session_id)
            .map_err(map_store_error)?
            .ok_or_else(|| crate::engine::session_not_found(&plan.session_id))?;
        let steps = auto_plan_repo::steps_for_plan(&conn, &plan.id).map_err(map_store_error)?;
        (session.workspace_id, steps)
    };
    let state: AutoPlanState = plan.state.parse().map_err(ApiError::internal)?;
    let steps = steps.iter().map(step_to_dto).collect::<Result<Vec<_>, _>>()?;
    Ok(AutoPlan {
        id: plan.id.clone(),
        session_id: plan.session_id.clone(),
        workspace_id,
        state,
        base_head_sha: plan.base_head_sha.clone(),
        created_at: plan.created_at.clone(),
        closed_at: plan.closed_at.clone(),
        close_reason: plan.close_reason.clone(),
        steps,
    })
}

fn session_workspace_id(engine: &Engine, session_id: &str) -> Result<String, ApiError> {
    let conn = engine.db.conn();
    let session = sessions::get(&conn, session_id)
        .map_err(map_store_error)?
        .ok_or_else(|| crate::engine::session_not_found(session_id))?;
    Ok(session.workspace_id)
}

fn steps_of(engine: &Engine, plan_id: &str) -> Result<Vec<AutoPlanStepRow>, ApiError> {
    let conn = engine.db.conn();
    auto_plan_repo::steps_for_plan(&conn, plan_id).map_err(map_store_error)
}
/// Keeps the later `push` step in sync when the `branch_create` step's branch
/// name is edited/prepared: a push step the user has not edited follows the new
/// branch name (its pending approval, if any, is invalidated).
/// Keeps the later `pr_create` title in sync with a commit message the user
/// edited before the PR step was touched (title = commit message, #23).
fn propagate_commit_message(
    engine: &Engine,
    plan_id: &str,
    message: &str,
    now: &str,
) -> Result<(), ApiError> {
    let steps = steps_of(engine, plan_id)?;
    for s in steps {
        if s.kind != "pr_create" || s.state != "awaiting_approval" || s.params_edited {
            continue;
        }
        let mut params = step_params(&s)?;
        if params.title.as_deref() == Some(message) {
            continue;
        }
        params.title = Some(message.to_string());
        let pj = params_json(&params)?;
        let conn = engine.db.conn();
        auto_plan_repo::set_step_params(&conn, &s.id, &pj, s.params_edited)
            .map_err(map_write_error)?;
        auto_plan_repo::set_step_approval(&conn, &s.id, None).map_err(map_write_error)?;
        approvals::invalidate_pending_for_subject(&conn, "auto_plan_step", &s.id, now, "commit_step_changed")
            .map_err(map_write_error)?;
    }
    Ok(())
}
fn propagate_branch_change(
    engine: &Engine,
    plan_id: &str,
    branch: &str,
    now: &str,
) -> Result<(), ApiError> {
    let steps = steps_of(engine, plan_id)?;
    for s in steps {
        if s.kind != "push" || s.state != "awaiting_approval" || s.params_edited {
            continue;
        }
        let mut params = step_params(&s)?;
        if params.branch.as_deref() == Some(branch) {
            continue;
        }
        params.branch = Some(branch.to_string());
        let pj = params_json(&params)?;
        let conn = engine.db.conn();
        auto_plan_repo::set_step_params(&conn, &s.id, &pj, s.params_edited)
            .map_err(map_write_error)?;
        auto_plan_repo::set_step_approval(&conn, &s.id, None).map_err(map_write_error)?;
        approvals::invalidate_pending_for_subject(&conn, "auto_plan_step", &s.id, now, "branch_step_changed")
            .map_err(map_write_error)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Execution helpers called from `git_cmd::execute_git_approval`
// ---------------------------------------------------------------------------

pub(crate) fn complete_step_success(
    engine: &Engine,
    plan_id: &str,
    step_id: &str,
    git_action_id: Option<&str>,
    result_summary: &str,
    _now: &str,
) -> Result<(), ApiError> {
    {
        let conn = engine.db.conn();
        auto_plan_repo::set_step_state(&conn, step_id, "succeeded", None, Some(result_summary))
            .map_err(map_write_error)?;
        if let Some(action_id) = git_action_id {
            auto_plan_repo::set_step_git_action(&conn, step_id, Some(action_id))
                .map_err(map_write_error)?;
        }
    }
    emit_plan_updated(engine, plan_id);
    Ok(())
}

/// Marks the plan `completed` once every non-skipped step succeeded.
pub(crate) fn advance_plan_after_step(engine: &Engine, plan_id: &str, now: &str) -> Result<(), ApiError> {
    let (plan, steps) = {
        let conn = engine.db.conn();
        let Some(plan) = auto_plan_repo::get_plan(&conn, plan_id).map_err(map_store_error)? else {
            return Ok(());
        };
        let steps = auto_plan_repo::steps_for_plan(&conn, plan_id).map_err(map_store_error)?;
        (plan, steps)
    };
    if matches!(plan.state.as_str(), "proposed" | "in_progress") {
        let all_done = steps
            .iter()
            .filter(|s| s.state != "skipped")
            .all(|s| s.state == "succeeded");
        if all_done {
            let conn = engine.db.conn();
            auto_plan_repo::update_plan_state(&conn, plan_id, "completed", Some(now), None)
                .map_err(map_write_error)?;
        }
    }
    emit_plan_updated(engine, plan_id);
    Ok(())
}

/// Hard stop: the step becomes `failed`, every later `awaiting_approval` step
/// becomes `stopped`, pending approvals of later steps are invalidated and
/// the plan becomes `stopped_failed` (no automatic retry).
pub(crate) fn fail_step_and_stop_plan(
    engine: &Engine,
    plan_id: &str,
    step_id: &str,
    git_action_id: Option<&str>,
    error_message: &str,
    now: &str,
) -> Result<(), ApiError> {
    let step = {
        let conn = engine.db.conn();
        auto_plan_repo::get_step(&conn, step_id).map_err(map_store_error)?
    };
    let Some(step) = step else {
        return Ok(());
    };
    let later_ids: Vec<String> = {
        let conn = engine.db.conn();
        auto_plan_repo::steps_for_plan(&conn, plan_id)
            .map_err(map_store_error)?
            .into_iter()
            .filter(|s| s.ord > step.ord)
            .map(|s| s.id)
            .collect()
    };
    {
        let mut conn = engine.db.conn();
        immediate_transaction(&mut conn, |tx| {
            auto_plan_repo::set_step_state(tx, step_id, "failed", Some(error_message), None)?;
            if let Some(action_id) = git_action_id {
                auto_plan_repo::set_step_git_action(tx, step_id, Some(action_id))?;
            }
            for later in &later_ids {
                auto_plan_repo::set_step_state(tx, later, "stopped", None, None)?;
                approvals::invalidate_pending_for_subject(tx, "auto_plan_step", later, now, "plan_stopped")?;
            }
            let Some(plan) = auto_plan_repo::get_plan(tx, plan_id)? else {
                return Ok(());
            };
            if matches!(plan.state.as_str(), "proposed" | "in_progress") {
                auto_plan_repo::update_plan_state(tx, plan_id, "stopped_failed", Some(now), Some("step_failed"))?;
            }
            Ok(())
        })
        .map_err(map_write_error)?;
    }
    emit_plan_updated(engine, plan_id);
    Ok(())
}

/// Starts the `ci_watch` step automatically after `pr_create` succeeded (no
/// approval needed) and polls CI once.
pub(crate) fn run_ci_watch_after_pr(
    engine: &Engine,
    plan_id: &str,
    pr_create_ord: i64,
    pr_id: &str,
    now: &str,
) -> Result<(), ApiError> {
    let watch = {
        let conn = engine.db.conn();
        auto_plan_repo::steps_for_plan(&conn, plan_id)
            .map_err(map_store_error)?
            .into_iter()
            .find(|s| s.kind == "ci_watch" && s.ord > pr_create_ord)
    };
    let Some(watch) = watch else {
        return advance_plan_after_step(engine, plan_id, now);
    };
    if watch.state == "skipped" {
        return advance_plan_after_step(engine, plan_id, now);
    }
    {
        let mut params = step_params(&watch)?;
        params.pr_id = Some(pr_id.to_string());
        let pj = params_json(&params)?;
        let conn = engine.db.conn();
        auto_plan_repo::set_step_params(&conn, &watch.id, &pj, watch.params_edited)
            .map_err(map_write_error)?;
        auto_plan_repo::set_step_state(&conn, &watch.id, "running", None, Some("CI izleniyor"))
            .map_err(map_write_error)?;
        approvals::invalidate_pending_for_subject(&conn, "auto_plan_step", &watch.id, now, "superseded")
            .map_err(map_write_error)?;
        auto_plan_repo::set_step_approval(&conn, &watch.id, None).map_err(map_write_error)?;
    }
    emit_plan_updated(engine, plan_id);

    let pr = {
        let conn = engine.db.conn();
        git_repo::get_pr_record(&conn, pr_id).map_err(map_store_error)?
    };
    let Some(pr) = pr else {
        return Ok(());
    };
    let outcome = poll_and_record_ci(engine, &pr, now)?;
    let updated = {
        let conn = engine.db.conn();
        git_repo::get_pr_record(&conn, pr_id).map_err(map_store_error)?
    }
    .unwrap_or(pr);
    match outcome {
        CiPollOutcome::Evaluated(summary) | CiPollOutcome::Failed { summary, .. } => {
            update_ci_watch_for_pr(engine, &updated, &summary, now)?;
        }
    }
    Ok(())
}

/// Applies a CI summary to every `running` `ci_watch` step bound to the PR
/// (initial watch, manual `git.pr.refreshCi`).
pub(crate) fn update_ci_watch_for_pr(
    engine: &Engine,
    pr: &PrRecordRow,
    summary: &CiSummary,
    now: &str,
) -> Result<(), ApiError> {
    let running = {
        let conn = engine.db.conn();
        auto_plan_repo::steps_by_kind_state(&conn, "ci_watch", "running").map_err(map_store_error)?
    };
    for step in running {
        let params = step_params(&step)?;
        if params.pr_id.as_deref() != Some(pr.id.as_str()) {
            continue;
        }
        let check_count = summary.checks.len();
        match summary.overall {
            CiStatus::Passed => {
                complete_step_success(
                    engine,
                    &step.plan_id,
                    &step.id,
                    step.git_action_id.as_deref(),
                    &format!("CI geçti ({check_count} kontrol)."),
                    now,
                )?;
                advance_plan_after_step(engine, &step.plan_id, now)?;
            }
            CiStatus::Failed => {
                let failed_name = summary
                    .failed_step_name
                    .clone()
                    .unwrap_or_else(|| "bilinmeyen adım".to_string());
                let mut result_summary = format!("Başarısız adım: {failed_name}");
                if let Some(url) = &summary.failed_step_url {
                    result_summary.push_str(&format!(" ({url})"));
                }
                let error_message = bound_text(&redact_with_secret(&format!("CI kaldı: {failed_name}"), None), 500);
                {
                    let mut conn = engine.db.conn();
                    immediate_transaction(&mut conn, |tx| {
                        auto_plan_repo::set_step_state(
                            tx,
                            &step.id,
                            "failed",
                            Some(&error_message),
                            Some(&result_summary),
                        )?;
                        let Some(plan) = auto_plan_repo::get_plan(tx, &step.plan_id)? else {
                            return Ok(());
                        };
                        let steps = auto_plan_repo::steps_for_plan(tx, &step.plan_id)?;
                        for later in steps.iter().filter(|s| s.ord > step.ord) {
                            auto_plan_repo::set_step_state(tx, &later.id, "stopped", None, None)?;
                            approvals::invalidate_pending_for_subject(
                                tx,
                                "auto_plan_step",
                                &later.id,
                                now,
                                "plan_stopped",
                            )?;
                        }
                        if matches!(plan.state.as_str(), "proposed" | "in_progress") {
                            auto_plan_repo::update_plan_state(
                                tx,
                                &step.plan_id,
                                "stopped_failed",
                                Some(now),
                                Some("ci_failed"),
                            )?;
                        }
                        Ok(())
                    })
                    .map_err(map_write_error)?;
                }
                emit_plan_updated(engine, &step.plan_id);
            }
            CiStatus::Pending => {
                let text = format!("CI çalışıyor ({check_count} kontrol).");
                let conn = engine.db.conn();
                auto_plan_repo::set_step_state(&conn, &step.id, "running", None, Some(&text))
                    .map_err(map_write_error)?;
                emit_plan_updated(engine, &step.plan_id);
            }
            CiStatus::Unknown => {
                let text = summary
                    .error
                    .clone()
                    .unwrap_or_else(|| "CI durumu alınamadı.".to_string());
                let text = bound_text(&redact_with_secret(&text, None), 500);
                let conn = engine.db.conn();
                auto_plan_repo::set_step_state(&conn, &step.id, "running", Some(&text), Some(&text))
                    .map_err(map_write_error)?;
                emit_plan_updated(engine, &step.plan_id);
            }
        }
    }
    Ok(())
}

/// `approvals.decide reject` on a step approval: the step is `rejected`, later
/// steps become `stopped`, the plan is `closed` (`close_reason="step_rejected"`).
pub(crate) fn on_step_approval_rejected(
    engine: &Engine,
    approval: &ApprovalRow,
    now: &str,
) -> Result<Option<(String, String)>, ApiError> {
    let step = {
        let conn = engine.db.conn();
        auto_plan_repo::get_step(&conn, &approval.subject_id).map_err(map_store_error)?
    };
    let Some(step) = step else {
        return Ok(None);
    };
    let plan_id = step.plan_id.clone();
    let step_id = step.id.clone();
    {
        let mut conn = engine.db.conn();
        immediate_transaction(&mut conn, |tx| {
            auto_plan_repo::set_step_state(tx, &step_id, "rejected", None, Some("Kullanıcı adımı reddetti."))?;
            let steps = auto_plan_repo::steps_for_plan(tx, &plan_id)?;
            for later in steps.iter().filter(|s| s.ord > step.ord) {
                if matches!(later.state.as_str(), "awaiting_approval" | "approved" | "running") {
                    auto_plan_repo::set_step_state(tx, &later.id, "stopped", None, None)?;
                    approvals::invalidate_pending_for_subject(tx, "auto_plan_step", &later.id, now, "step_rejected")?;
                }
            }
            if let Some(plan) = auto_plan_repo::get_plan(tx, &plan_id)? {
                if matches!(plan.state.as_str(), "proposed" | "in_progress") {
                    auto_plan_repo::update_plan_state(tx, &plan_id, "closed", Some(now), Some("step_rejected"))?;
                }
            }
            Ok(())
        })
        .map_err(map_write_error)?;
    }
    emit_plan_updated(engine, &plan_id);
    Ok(Some((plan_id, step_id)))
}

/// `approvals.cancel` on a pending step approval: the step returns to
/// `awaiting_approval` without an approval so it can be prepared again.
pub(crate) fn on_step_approval_cancelled(engine: &Engine, approval: &ApprovalRow, _now: &str) -> Result<(), ApiError> {
    let conn = engine.db.conn();
    let Some(step) = auto_plan_repo::get_step(&conn, &approval.subject_id).map_err(map_store_error)? else {
        return Ok(());
    };
    if step.state == "awaiting_approval" || step.state == "approved" {
        auto_plan_repo::set_step_state(&conn, &step.id, "awaiting_approval", None, None)
            .map_err(map_write_error)?;
        auto_plan_repo::set_step_approval(&conn, &step.id, None).map_err(map_write_error)?;
        emit_plan_updated(engine, &step.plan_id);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Step params helpers
// ---------------------------------------------------------------------------

fn build_pr_body_template(message: &str, files: &[String]) -> String {
    let mut body = String::new();
    body.push_str("## Özet\n\n");
    body.push_str(message.trim());
    body.push_str("\n\n## Değişiklikler\n\n");
    for file in files {
        body.push_str(&format!("- `{file}`\n"));
    }
    body.push_str("\n## Doğrulama\n\n");
    body.push_str("Bu değişiklik Duyarga \"otomatik seçim\" planıyla hazırlandı; her adım kullanıcı tarafından ayrı ayrı onaylanmıştır.\n");
    bound_text(&redact_with_secret(&body, None), MAX_PLAN_BODY_CHARS)
}

fn apply_step_edit(
    step: &AutoPlanStepRow,
    edit: &AutoPlanStepEditParams,
) -> Result<AutoPlanStepParams, ApiError> {
    let mut params = step_params(step)?;
    let kind = step.kind.as_str();
    let any = edit.branch.is_some()
        || edit.files.is_some()
        || edit.message.is_some()
        || edit.remote.is_some()
        || edit.title.is_some()
        || edit.body.is_some()
        || edit.include_evidence.is_some();
    if !any {
        return Err(ApiError::param("params", "params must contain at least one editable field"));
    }
    let not_editable = |field: &str| {
        ApiError::with_details(
            ErrorCode::InvalidParams,
            format!("Field '{field}' is not editable for a {kind} step."),
            json!({ "field": "params", "reason": "field_not_editable_for_step", "step_field": field, "kind": kind }),
        )
    };
    match kind {
        "branch_create" => {
            if edit.files.is_some() || edit.message.is_some() || edit.remote.is_some() || edit.title.is_some() || edit.body.is_some() || edit.include_evidence.is_some() {
                return Err(not_editable("only_branch_is_editable"));
            }
            if let Some(branch) = &edit.branch {
                let name = branch.trim();
                validate_branch_name(name).map_err(|e| map_validation(e, "branch"))?;
                params.branch = Some(name.to_string());
            }
        }
        "commit" => {
            if edit.branch.is_some() || edit.remote.is_some() || edit.title.is_some() || edit.body.is_some() || edit.include_evidence.is_some() {
                return Err(not_editable("only_files_and_message_are_editable"));
            }
            if let Some(files) = &edit.files {
                if files.is_empty() {
                    return Err(ApiError::param("params", "files must contain at least one path"));
                }
                let mut cleaned: Vec<String> = Vec::new();
                for raw in files {
                    let path = raw.trim().to_string();
                    crate::git_cmd::validate_relative_path_core(&path)?;
                    if !cleaned.iter().any(|p| p == &path) {
                        cleaned.push(path);
                    }
                }
                params.files = Some(cleaned);
            }
            if let Some(message) = &edit.message {
                let cleaned = crate::git_cmd::validate_message_core(message, "message")?;
                params.message = Some(cleaned);
            }
        }
        "push" => {
            if edit.files.is_some() || edit.message.is_some() || edit.title.is_some() || edit.body.is_some() || edit.include_evidence.is_some() {
                return Err(not_editable("only_branch_and_remote_are_editable"));
            }
            if let Some(branch) = &edit.branch {
                let name = branch.trim();
                validate_branch_name(name).map_err(|e| map_validation(e, "branch"))?;
                params.branch = Some(name.to_string());
            }
            if let Some(remote) = &edit.remote {
                let name = remote.trim();
                duyarga_forge::gitcli::validate_remote_name(name).map_err(|e| map_validation(e, "remote"))?;
                params.remote = Some(name.to_string());
            }
        }
        "pr_create" => {
            if edit.branch.is_some() || edit.files.is_some() || edit.message.is_some() || edit.remote.is_some() {
                return Err(not_editable("only_title_body_and_include_evidence_are_editable"));
            }
            if let Some(title) = &edit.title {
                let cleaned = crate::git_cmd::validate_pr_title_core(title)?;
                params.title = Some(cleaned);
            }
            if let Some(body) = &edit.body {
                if body.contains('\0') {
                    return Err(ApiError::param("params", "body must not contain NUL characters"));
                }
                let trimmed = body.trim();
                if trimmed.chars().count() > 60_000 {
                    return Err(ApiError::param("params", "body must be at most 60000 characters"));
                }
                params.body = Some(trimmed.to_string());
            }
            if let Some(flag) = edit.include_evidence {
                params.include_evidence = Some(flag);
            }
        }
        "ci_watch" => {
            return Err(ApiError::with_details(
                ErrorCode::InvalidParams,
                "ci_watch steps have no editable parameters.",
                json!({ "field": "params", "reason": "step_not_editable", "kind": kind }),
            ));
        }
        _ => return Err(ApiError::internal(format!("unknown auto plan step kind {kind}"))),
    }
    Ok(params)
}

fn sync_params_after_prepare(
    _engine: &Engine,
    step: &AutoPlanStepRow,
    payload: &Value,
) -> Result<AutoPlanStepParams, ApiError> {
    let mut params = step_params(step)?;
    match step.kind.as_str() {
        "branch_create" => {
            let p: GitBranchApprovalPayload = serde_json::from_value(payload.clone())
                .map_err(|e| ApiError::internal(e.to_string()))?;
            params.branch = Some(p.name);
        }
        "commit" => {
            let p: GitCommitApprovalPayload = serde_json::from_value(payload.clone())
                .map_err(|e| ApiError::internal(e.to_string()))?;
            params.files = Some(p.files);
            params.message = Some(p.message);
        }
        "push" => {
            let p: GitPushApprovalPayload = serde_json::from_value(payload.clone())
                .map_err(|e| ApiError::internal(e.to_string()))?;
            params.branch = Some(p.branch);
            params.remote = p.remote.name;
        }
        "pr_create" => {
            let p: GitPrApprovalPayload = serde_json::from_value(payload.clone())
                .map_err(|e| ApiError::internal(e.to_string()))?;
            params.title = Some(p.title);
            params.body = Some(p.body);
            params.include_evidence = Some(p.include_evidence);
            params.base = Some(p.base);
        }
        _ => {}
    }
    Ok(params)
}

// ---------------------------------------------------------------------------
// Engine commands
// ---------------------------------------------------------------------------

impl Engine {
    pub(crate) fn cmd_auto_plan_generate(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: AutoPlanGenerateParams = parse_params(params)?;
        if !auto_select_enabled(self)? {
            return Err(auto_select_disabled());
        }
        let now = now_utc();
        // Workspace: the session's workspace when session_id is given, else active.
        let workspace = match p.session_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(sid) => {
                let conn = self.db.conn();
                let session = sessions::get(&conn, sid)
                    .map_err(map_store_error)?
                    .ok_or_else(|| crate::engine::session_not_found(sid))?;
                drop(conn);
                git_cmd::resolve_workspace(self, Some(&session.workspace_id))?
            }
            None => git_cmd::resolve_workspace(self, None)?,
        };
        let session_id = resolve_git_session(self, &workspace, p.session_id.as_deref(), &now)?;
        let snapshot = require_snapshot(self, &workspace)?;
        let branch = snapshot.branch.clone().ok_or_else(|| {
            map_forge_error(duyarga_forge::ForgeError::with_reason(
                duyarga_forge::ForgeErrorKind::ActionFailed,
                "The workspace is on a detached HEAD; check out a branch before generating an auto plan.",
                "detached_head",
            ))
        })?;
        let head_sha = snapshot.head_sha.clone().unwrap_or_default();
        let default_branch = snapshot.default_branch.clone().or_else(|| workspace.git_default_branch.clone());
        let on_feature = default_branch
            .as_deref()
            .map(|d| d != branch.as_str())
            .unwrap_or(false);
        let has_changes = !snapshot.changes.is_empty();
        let remote_name = snapshot.remote.name.clone().unwrap_or_else(|| "origin".to_string());

        let fix = latest_verified_fix(self, &session_id)?;
        let suggested_message = commit_message_for(fix.as_ref());
        let suggested_branch = branch_name_for(fix.as_ref(), &now);
        let changed_files: Vec<String> = snapshot.changes.iter().map(|c| c.path.clone()).collect();
        let head_branch = if on_feature {
            branch.clone()
        } else {
            suggested_branch.clone()
        };
        let base_branch = default_branch.clone().unwrap_or_else(|| "main".to_string());
        let pr_body = build_pr_body_template(&suggested_message, &changed_files);

        // Build the five deterministic steps.
        struct StepSpec {
            kind: AutoPlanStepKind,
            state: AutoPlanStepState,
            params: AutoPlanStepParams,
        }
        let mut specs: Vec<StepSpec> = Vec::new();
        // 1) branch_create
        let branch_params = if on_feature {
            AutoPlanStepParams { reason: Some("already_on_feature_branch".into()), ..Default::default() }
        } else if !has_changes {
            AutoPlanStepParams { reason: Some("working_tree_clean".into()), ..Default::default() }
        } else {
            AutoPlanStepParams { branch: Some(suggested_branch.clone()), ..Default::default() }
        };
        specs.push(StepSpec {
            kind: AutoPlanStepKind::BranchCreate,
            state: if on_feature || !has_changes { AutoPlanStepState::Skipped } else { AutoPlanStepState::AwaitingApproval },
            params: branch_params,
        });
        // 2) commit
        specs.push(StepSpec {
            kind: AutoPlanStepKind::Commit,
            state: if has_changes { AutoPlanStepState::AwaitingApproval } else { AutoPlanStepState::Skipped },
            params: if has_changes {
                AutoPlanStepParams {
                    files: Some(changed_files.clone()),
                    message: Some(suggested_message.clone()),
                    ..Default::default()
                }
            } else {
                AutoPlanStepParams { reason: Some("working_tree_clean".into()), ..Default::default() }
            },
        });
        // 3) push
        specs.push(StepSpec {
            kind: AutoPlanStepKind::Push,
            state: if has_changes { AutoPlanStepState::AwaitingApproval } else { AutoPlanStepState::Skipped },
            params: if has_changes {
                AutoPlanStepParams {
                    branch: Some(head_branch.clone()),
                    remote: Some(remote_name.clone()),
                    ..Default::default()
                }
            } else {
                AutoPlanStepParams { reason: Some("working_tree_clean".into()), ..Default::default() }
            },
        });
        // 4) pr_create
        specs.push(StepSpec {
            kind: AutoPlanStepKind::PrCreate,
            state: if has_changes { AutoPlanStepState::AwaitingApproval } else { AutoPlanStepState::Skipped },
            params: if has_changes {
                AutoPlanStepParams {
                    title: Some(suggested_message.clone()),
                    body: Some(pr_body.clone()),
                    include_evidence: Some(true),
                    base: Some(base_branch.clone()),
                    ..Default::default()
                }
            } else {
                AutoPlanStepParams { reason: Some("working_tree_clean".into()), ..Default::default() }
            },
        });
        // 5) ci_watch (no approval; starts automatically after pr_create)
        specs.push(StepSpec {
            kind: AutoPlanStepKind::CiWatch,
            state: if has_changes { AutoPlanStepState::AwaitingApproval } else { AutoPlanStepState::Skipped },
            params: if has_changes {
                AutoPlanStepParams::default()
            } else {
                AutoPlanStepParams { reason: Some("working_tree_clean".into()), ..Default::default() }
            },
        });

        let any_runnable = specs.iter().any(|s| s.state == AutoPlanStepState::AwaitingApproval);
        let plan_id = new_id();

        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                // Supersede every older active plan of this session.
                for old in auto_plan_repo::active_plans_for_session(tx, &session_id)? {
                    let steps = auto_plan_repo::steps_for_plan(tx, &old.id)?;
                    for s in &steps {
                        if matches!(s.state.as_str(), "awaiting_approval" | "approved" | "running") {
                            auto_plan_repo::set_step_state(tx, &s.id, "stopped", None, None)?;
                        }
                        approvals::invalidate_pending_for_subject(tx, "auto_plan_step", &s.id, &now, "plan_superseded")?;
                    }
                    auto_plan_repo::update_plan_state(tx, &old.id, "closed", Some(&now), Some("superseded_by_new_plan"))?;
                }
                let initial_state = if any_runnable { "proposed" } else { "completed" };
                auto_plan_repo::insert_plan(
                    tx,
                    &NewAutoPlanRow {
                        id: &plan_id,
                        session_id: &session_id,
                        state: initial_state,
                        base_head_sha: &head_sha,
                        created_at: &now,
                    },
                )?;
                for (index, spec) in specs.iter().enumerate() {
                    let pj = serde_json::to_string(&spec.params)
                        .map_err(|e| duyarga_store::StoreError::invalid(e.to_string()))?;
                    auto_plan_repo::insert_step(
                        tx,
                        &NewAutoPlanStepRow {
                            id: &new_id(),
                            plan_id: &plan_id,
                            ord: (index + 1) as i64,
                            kind: spec.kind.as_str(),
                            params_json: &pj,
                            state: spec.state.as_str(),
                        },
                    )?;
                }
                if !any_runnable {
                    auto_plan_repo::update_plan_state(tx, &plan_id, "completed", Some(&now), Some("nothing_to_do"))?;
                }
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        emit_plan_updated(self, &plan_id);
        let plan = {
            let conn = self.db.conn();
            auto_plan_repo::get_plan(&conn, &plan_id)
                .map_err(map_store_error)?
                .ok_or_else(|| plan_not_found(&plan_id))?
        };
        to_value(plan_to_dto(self, &plan)?)
    }

    pub(crate) fn cmd_auto_plan_get(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: AutoPlanIdParams = parse_params(params)?;
        let plan = {
            let conn = self.db.conn();
            auto_plan_repo::get_plan(&conn, &p.plan_id).map_err(map_store_error)?
        }
        .ok_or_else(|| plan_not_found(&p.plan_id))?;
        to_value(plan_to_dto(self, &plan)?)
    }

    pub(crate) fn cmd_auto_plan_edit_step(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: AutoPlanEditStepParams = parse_params(params)?;
        if !auto_select_enabled(self)? {
            return Err(auto_select_disabled());
        }
        let now = now_utc();
        let ctx = load_step_context(self, &p.step_id)?;
        if !matches!(ctx.plan.state.as_str(), "proposed" | "in_progress") {
            return Err(plan_invalid_state(&ctx.plan, "edit", &["proposed", "in_progress"]));
        }
        if ctx.step.state != "awaiting_approval" {
            return Err(step_invalid_state(
                &ctx.step,
                "edit",
                "step_not_awaiting_approval",
                "Only a step awaiting approval can be edited.",
            ));
        }
        let new_params = apply_step_edit(&ctx.step, &p.params)?;
        let pj = params_json(&new_params)?;
        let branch_change = if ctx.step.kind == "branch_create" { new_params.branch.clone() } else { None };
        let message_change = if ctx.step.kind == "commit" { new_params.message.clone() } else { None };
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                auto_plan_repo::set_step_params(tx, &ctx.step.id, &pj, true)?;
                auto_plan_repo::set_step_state(tx, &ctx.step.id, "awaiting_approval", None, None)?;
                auto_plan_repo::set_step_approval(tx, &ctx.step.id, None)?;
                approvals::invalidate_pending_for_subject(tx, "auto_plan_step", &ctx.step.id, &now, "step_edited")?;
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        if let Some(branch) = branch_change.as_deref() {
            propagate_branch_change(self, &ctx.plan.id, branch, &now)?;
        }
        if let Some(message) = message_change.as_deref() {
            propagate_commit_message(self, &ctx.plan.id, message, &now)?;
        }
        emit_plan_updated(self, &ctx.plan.id);
        let updated = {
            let conn = self.db.conn();
            auto_plan_repo::get_step(&conn, &ctx.step.id)
                .map_err(map_store_error)?
                .ok_or_else(|| step_not_found(&ctx.step.id))?
        };
        to_value(step_to_dto(&updated)?)
    }

    pub(crate) fn cmd_auto_plan_prepare_step(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: AutoPlanStepIdParams = parse_params(params)?;
        if !auto_select_enabled(self)? {
            return Err(auto_select_disabled());
        }
        let now = now_utc();
        let ctx = load_step_context(self, &p.step_id)?;
        if !matches!(ctx.plan.state.as_str(), "proposed" | "in_progress") {
            return Err(plan_invalid_state(&ctx.plan, "prepare", &["proposed", "in_progress"]));
        }
        if ctx.step.state != "awaiting_approval" {
            return Err(step_invalid_state(
                &ctx.step,
                "prepare",
                "step_not_awaiting_approval",
                "Only a step awaiting approval can be prepared.",
            ));
        }
        let kind: AutoPlanStepKind = ctx.step.kind.parse().map_err(ApiError::internal)?;
        if kind == AutoPlanStepKind::CiWatch {
            return Err(step_invalid_state(
                &ctx.step,
                "prepare",
                "ci_watch_needs_no_approval",
                "The ci_watch step needs no approval; it starts automatically after the pull request is created.",
            ));
        }
        let steps = steps_of(self, &ctx.plan.id)?;
        for earlier in steps.iter().filter(|s| s.ord < ctx.step.ord) {
            if earlier.state != "succeeded" && earlier.state != "skipped" {
                return Err(step_invalid_state(
                    &ctx.step,
                    "prepare",
                    "previous_step_not_succeeded",
                    "A previous step of the plan has not succeeded yet.",
                ));
            }
        }
        let params = step_params(&ctx.step)?;
        let workspace_id = session_workspace_id(self, &ctx.plan.session_id)?;
        let workspace = resolve_workspace(self, Some(&workspace_id))?;
        let session_id = ctx.plan.session_id.clone();
        let built = match kind {
            AutoPlanStepKind::BranchCreate => {
                let name = params.branch.clone().ok_or_else(|| ApiError::param("params", "branch_create step has no branch"))?;
                build_branch_payload(self, &workspace, &session_id, &name)?
            }
            AutoPlanStepKind::Commit => {
                let files = params.files.clone().unwrap_or_default();
                let message = params.message.clone().unwrap_or_default();
                build_commit_payload(self, &workspace, &session_id, &files, &message)?
            }
            AutoPlanStepKind::Push => {
                let branch = params.branch.clone().ok_or_else(|| ApiError::param("params", "push step has no branch"))?;
                let remote = params.remote.clone().unwrap_or_else(|| "origin".to_string());
                build_push_payload(self, &workspace, &session_id, &branch, &remote)?
            }
            AutoPlanStepKind::PrCreate => {
                let title = params.title.clone().unwrap_or_default();
                let body = params.body.clone().unwrap_or_default();
                let include_evidence = params.include_evidence.unwrap_or(true);
                build_pr_payload(self, &workspace, &session_id, &title, &body, include_evidence, &now)?
            }
            AutoPlanStepKind::CiWatch => unreachable!("handled above"),
        };
        // Sync the (possibly enriched) prepared values back into the step params.
        let synced = sync_params_after_prepare(self, &ctx.step, &built.payload)?;
        let pj = params_json(&synced)?;
        let (approval_id, payload_hash, payload) = {
            {
                let conn = self.db.conn();
                approvals::invalidate_pending_for_subject(&conn, "auto_plan_step", &ctx.step.id, &now, "superseded")
                    .map_err(map_write_error)?;
            }
            create_git_approval(
                self,
                &session_id,
                built.kind,
                "auto_plan_step",
                &ctx.step.id,
                &built.payload,
                None,
                &now,
            )?
        };
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                auto_plan_repo::set_step_params(tx, &ctx.step.id, &pj, ctx.step.params_edited)?;
                auto_plan_repo::set_step_state(tx, &ctx.step.id, "awaiting_approval", None, None)?;
                auto_plan_repo::set_step_approval(tx, &ctx.step.id, Some(&approval_id))?;
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        if kind == AutoPlanStepKind::BranchCreate {
            if let Some(branch) = synced.branch.clone() {
                propagate_branch_change(self, &ctx.plan.id, &branch, &now)?;
            }
        }
        if kind == AutoPlanStepKind::Commit {
            if let Some(message) = synced.message.clone() {
                propagate_commit_message(self, &ctx.plan.id, &message, &now)?;
            }
        }
        emit_plan_updated(self, &ctx.plan.id);
        to_value(AutoPlanPrepareStepResult {
            approval_id,
            step_id: ctx.step.id.clone(),
            plan_id: ctx.plan.id.clone(),
            kind,
            payload_hash,
            payload,
        })
    }

    pub(crate) fn cmd_auto_plan_retry_step(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: AutoPlanStepIdParams = parse_params(params)?;
        if !auto_select_enabled(self)? {
            return Err(auto_select_disabled());
        }
        let now = now_utc();
        let ctx = load_step_context(self, &p.step_id)?;
        if ctx.step.state != "failed" {
            return Err(step_invalid_state(
                &ctx.step,
                "retry",
                "step_not_failed",
                "Only a failed step can be retried.",
            ));
        }
        if !matches!(ctx.plan.state.as_str(), "stopped_failed") {
            return Err(plan_invalid_state(&ctx.plan, "retry", &["stopped_failed"]));
        }
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                auto_plan_repo::set_step_state(tx, &ctx.step.id, "awaiting_approval", None, None)?;
                auto_plan_repo::set_step_git_action(tx, &ctx.step.id, None)?;
                auto_plan_repo::set_step_approval(tx, &ctx.step.id, None)?;
                approvals::invalidate_pending_for_subject(tx, "auto_plan_step", &ctx.step.id, &now, "step_retried")?;
                for later in auto_plan_repo::steps_for_plan(tx, &ctx.plan.id)? {
                    if later.ord > ctx.step.ord && later.state == "stopped" {
                        auto_plan_repo::set_step_state(tx, &later.id, "awaiting_approval", None, None)?;
                        auto_plan_repo::set_step_approval(tx, &later.id, None)?;
                    }
                }
                auto_plan_repo::reset_plan_active(tx, &ctx.plan.id)?;
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        emit_plan_updated(self, &ctx.plan.id);
        let updated = {
            let conn = self.db.conn();
            auto_plan_repo::get_step(&conn, &ctx.step.id)
                .map_err(map_store_error)?
                .ok_or_else(|| step_not_found(&ctx.step.id))?
        };
        to_value(step_to_dto(&updated)?)
    }

    pub(crate) fn cmd_auto_plan_reject_all(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: AutoPlanIdParams = parse_params(params)?;
        let now = now_utc();
        let plan = {
            let conn = self.db.conn();
            auto_plan_repo::get_plan(&conn, &p.plan_id).map_err(map_store_error)?
        }
        .ok_or_else(|| plan_not_found(&p.plan_id))?;
        if !matches!(plan.state.as_str(), "proposed" | "in_progress" | "stopped_failed") {
            return Err(plan_invalid_state(
                &plan,
                "reject",
                &["proposed", "in_progress", "stopped_failed"],
            ));
        }
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                for step in auto_plan_repo::steps_for_plan(tx, &plan.id)? {
                    match step.state.as_str() {
                        "awaiting_approval" => {
                            auto_plan_repo::set_step_state(tx, &step.id, "rejected", None, Some("Kullanıcı tüm planı reddetti."))?;
                        }
                        "approved" | "running" | "failed" => {
                            auto_plan_repo::set_step_state(tx, &step.id, "stopped", None, None)?;
                        }
                        _ => {}
                    }
                    approvals::invalidate_pending_for_subject(tx, "auto_plan_step", &step.id, &now, "plan_rejected")?;
                }
                auto_plan_repo::update_plan_state(tx, &plan.id, "rejected", Some(&now), Some("rejected_all"))?;
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        emit_plan_updated(self, &plan.id);
        let updated = {
            let conn = self.db.conn();
            auto_plan_repo::get_plan(&conn, &plan.id)
                .map_err(map_store_error)?
                .ok_or_else(|| plan_not_found(&plan.id))?
        };
        to_value(plan_to_dto(self, &updated)?)
    }

    pub(crate) fn cmd_auto_plan_close(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: AutoPlanIdParams = parse_params(params)?;
        let now = now_utc();
        let plan = {
            let conn = self.db.conn();
            auto_plan_repo::get_plan(&conn, &p.plan_id).map_err(map_store_error)?
        }
        .ok_or_else(|| plan_not_found(&p.plan_id))?;
        if plan.state == "closed" {
            return to_value(plan_to_dto(self, &plan)?);
        }
        if !matches!(plan.state.as_str(), "proposed" | "in_progress" | "stopped_failed") {
            return Err(plan_invalid_state(
                &plan,
                "close",
                &["proposed", "in_progress", "stopped_failed"],
            ));
        }
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                for step in auto_plan_repo::steps_for_plan(tx, &plan.id)? {
                    if matches!(step.state.as_str(), "awaiting_approval" | "approved" | "running") {
                        auto_plan_repo::set_step_state(tx, &step.id, "stopped", None, None)?;
                    }
                    approvals::invalidate_pending_for_subject(tx, "auto_plan_step", &step.id, &now, "plan_closed")?;
                }
                auto_plan_repo::update_plan_state(tx, &plan.id, "closed", Some(&now), Some("user_closed"))?;
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        emit_plan_updated(self, &plan.id);
        let updated = {
            let conn = self.db.conn();
            auto_plan_repo::get_plan(&conn, &plan.id)
                .map_err(map_store_error)?
                .ok_or_else(|| plan_not_found(&plan.id))?
        };
        to_value(plan_to_dto(self, &updated)?)
    }
}
