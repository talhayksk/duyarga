//! `fix.*` commands (#08): AI fix proposal consent (`prepareAi`), fix detail,
//! rejection, approval preparation (`prepareApply`) and revert. Application,
//! rescan verification and approval rows live in `approval_cmd`.

use crate::ai_cmd::{
    ai_call_already_decided, build_provider_request, manifest_json_and_hash, parse_provider_ref,
};
use crate::approval_cmd::{approval_already_decided, fix_prepare_apply_result_from_row};
use crate::engine::{
    fix_not_found, new_id, normalize_client_request_id, now_utc, parse_params, to_value, Engine,
    LOCAL_USER,
};
use crate::mapping::{map_ai_error, map_store_error, map_write_error};
use duyarga_ai::canonical::hash_canonical;
use duyarga_ai::context::{
    build_item, public_items, render_context, StoredContext, CONTEXT_SCHEMA,
};
use duyarga_ai::{local, ProviderRef};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{AiUpdatedEvent, Event, FindingsUpdatedEvent, FixUpdatedEvent};
use duyarga_contract::vocab::{FindingStatus, FixPrepareMode};
use duyarga_fix::{parse_proposal, prepare_patch, FixErrorKind, StructuredEdit, StructuredProposal};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{
    ai as ai_repo, approvals, decisions, findings, fixes as fixes_repo, snapshots, tests as tests_repo,
    workspaces,
};
use duyarga_store::rows::{
    AiCallRow, FindingRow, FixRow, NewApprovalRow, NewDecisionRow, NewFixRow,
};
use duyarga_wsops::snapshot::{restore_snapshot, verify_files, VerifyPhase};
use duyarga_wsops::{file_sha256, normalize_rel_path, read_text, sha256_hex, WsError, WsErrorKind};
use serde_json::{json, Value};
use std::path::Path;

pub(crate) const FIX_INSTRUCTION: &str = "Sen Duyarga'nın güvenlik düzeltme asistanısın. Sana gönderilen bulgu bilgisi ve dosya içeriğine göre bulguyu giderecek en küçük değişikliği öner. Yalnızca şu biçimde tek bir JSON nesnesi döndür: {\"summary\": \"<kısa Türkçe özet>\", \"edits\": [{\"path\": \"<göreli dosya yolu>\", \"find\": \"<dosyada tam olarak bir kez geçen mevcut metin>\", \"replace\": \"<yeni metin>\"}]}. Başka açıklama, markdown veya kod bloğu ekleme. Test dosyalarını silme, atlama veya beklentilerini değiştirme. Yalnızca verilen dosyayı düzenle.";

pub(crate) const OWN_PROPOSAL_INSTRUCTION: &str = "Sen Duyarga'nın güvenlik düzeltme asistanısın. Kullanıcı bu bulgu için kendi çözüm talimatını/önerisini yazdı. Yalnızca kullanıcının talimatına, gönderilen bulgu bilgisine ve dosya içeriğine göre bulguyu giderecek en küçük değişikliği öner. Güvenlik kurallarını aşan, verilen dosya dışına çıkan veya test dosyalarını silen, atlayan ya da beklentilerini değiştiren bir öneri üretme. Yalnızca şu biçimde tek bir JSON nesnesi döndür: {\"summary\": \"<kısa Türkçe özet>\", \"edits\": [{\"path\": \"<göreli dosya yolu>\", \"find\": \"<dosyada tam olarak bir kez geçen mevcut metin>\", \"replace\": \"<yeni metin>\"}]}. Başka açıklama, markdown veya kod bloğu ekleme. Yalnızca verilen dosyayı düzenle.";

pub(crate) const MAX_INSTRUCTION_CHARS: usize = 4000;
pub(crate) const MAX_USER_FILES: usize = 32;
/// Size limit of the read-only editor base (`fix.getUserEditBase`): 256 KiB.
pub(crate) const MAX_USER_EDIT_BASE_BYTES: u64 = 256 * 1024;

pub(crate) const WHOLE_FILE_LIMIT: usize = 64 * 1024;
pub(crate) const WINDOW_RADIUS: usize = 20;
pub(crate) const WINDOW_MAX_LINES: usize = 120;

/// Decision option recorded in `finding_decisions` for a fix of this origin:
/// AI "Çöz" fixes use `solve`; own-proposal / user-edited fixes use `apply_own`.
pub(crate) fn fix_option_for_origin(origin: &str) -> &'static str {
    if origin == "ai_solve" {
        "solve"
    } else {
        "apply_own"
    }
}

/// The user's own-proposal instruction stored with a fix (in `diff_json`).
pub(crate) fn fix_own_proposal_text(fix: &FixRow) -> Option<String> {
    let value: Value = serde_json::from_str(&fix.diff_json).ok()?;
    value
        .get("own_proposal_text")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

/// The user instruction of an `own_proposal_to_diff` AI call (from its manifest).
pub(crate) fn call_own_instruction(call: &AiCallRow) -> Option<String> {
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json).ok()?;
    ctx.items
        .into_iter()
        .find(|i| i.key == "own_instruction")
        .map(|i| i.content)
}

/// Validates a free-text user instruction (#09): trimmed, 1..=4000 characters.
fn validate_instruction(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::param(
            "instruction",
            "instruction must not be empty",
        ));
    }
    if trimmed.chars().count() > MAX_INSTRUCTION_CHARS {
        return Err(ApiError::param(
            "instruction",
            "instruction must be at most 4000 characters",
        ));
    }
    Ok(trimmed.to_string())
}

/// Maps a `wsops` read failure of the editor-base file to a typed error.
fn map_user_edit_base_error(finding_id: &str, file_path: &str, e: WsError) -> ApiError {
    match e.kind {
        WsErrorKind::NotText => ApiError::with_details(
            ErrorCode::FixUnsupportedFile,
            format!("The file of finding {finding_id} is binary or not valid UTF-8: {}", e.message),
            json!({ "finding_id": finding_id, "file_path": file_path, "reason": "binary_or_not_utf8" }),
        ),
        WsErrorKind::TooLarge => ApiError::with_details(
            ErrorCode::FixFileTooLarge,
            format!(
                "The file of finding {finding_id} exceeds the {MAX_USER_EDIT_BASE_BYTES} byte limit: {}",
                e.message
            ),
            json!({ "finding_id": finding_id, "file_path": file_path, "max_bytes": MAX_USER_EDIT_BASE_BYTES }),
        ),
        other => {
            let reason = match other {
                WsErrorKind::InvalidPath => "invalid_path",
                WsErrorKind::OutsideWorkspace => "outside_workspace",
                WsErrorKind::NotFound => "not_found",
                WsErrorKind::NotAFile => "not_a_file",
                _ => "unreadable",
            };
            ApiError::with_details(
                ErrorCode::FixFileUnreadable,
                format!("The file of finding {finding_id} cannot be read: {}", e.message),
                json!({ "finding_id": finding_id, "file_path": file_path, "reason": reason }),
            )
        }
    }
}

fn fix_not_applicable(finding_id: &str, reason: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::FixNotApplicable,
        format!("Finding {finding_id} cannot be fixed by an AI file patch ({reason})."),
        json!({ "finding_id": finding_id, "reason": reason }),
    )
}

fn fix_invalid_state(fix: &FixRow, action: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::FixInvalidState,
        format!("Fix {} cannot be {action}d in state '{}'.", fix.id, fix.state),
        json!({ "fix_id": fix.id, "state": fix.state, "action": action }),
    )
}

/// Maps a `fixes` row to `FixDetail` (parses the three JSON columns).
pub(crate) fn fix_row_to_detail(row: &FixRow) -> Result<FixDetail, ApiError> {
    let files: Vec<FixFileItem> = serde_json::from_str(&row.files_json)
        .map_err(|e| ApiError::internal(format!("fixes.files_json invalid: {e}")))?;
    let base_manifest: Vec<FixBaseFile> = serde_json::from_str(&row.base_manifest_json)
        .map_err(|e| ApiError::internal(format!("fixes.base_manifest_json invalid: {e}")))?;
    let diff: Value = serde_json::from_str(&row.diff_json)
        .map_err(|e| ApiError::internal(format!("fixes.diff_json invalid: {e}")))?;
    let summary = diff
        .get("summary")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .to_string();
    let own_proposal_text = diff
        .get("own_proposal_text")
        .and_then(|s| s.as_str())
        .map(|s| s.to_string());
    let root_cause = row
        .root_cause
        .clone()
        .or_else(|| diff.get("root_cause").and_then(|s| s.as_str()).map(|s| s.to_string()));
    Ok(FixDetail {
        fix_id: row.id.clone(),
        session_id: row.session_id.clone(),
        finding_id: row.finding_id.clone(),
        ai_call_id: row.ai_call_id.clone(),
        approval_id: row.approval_id.clone(),
        origin: row.origin.clone(),
        state: row.state.clone(),
        summary,
        files,
        summary_added: row.summary_added,
        summary_removed: row.summary_removed,
        guard_result: row.guard_result.clone(),
        touches_tests: row.touches_tests,
        test_expectation_changed: row.test_expectation_changed,
        base_manifest,
        snapshot_id: row.snapshot_id.clone(),
        rescan_scan_id: row.rescan_scan_id.clone(),
        rescan_outcome: row.rescan_outcome.clone(),
        created_at: row.created_at.clone(),
        applied_at: row.applied_at.clone(),
        reverted_at: row.reverted_at.clone(),
        invalidated_reason: row.invalidated_reason.clone(),
        own_proposal_text,
        root_cause,
        test_result_id: row.test_result_id.clone(),
        rerun_run_id: row.rerun_run_id.clone(),
        rerun_outcome: row.rerun_outcome.clone(),
        rerun_note: row.rerun_note.clone(),
        update_id: row.update_id.clone(),
    })
}

fn public_manifest_result(call: &AiCallRow) -> Result<FixPrepareAiResult, ApiError> {
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json)
        .map_err(|e| ApiError::internal(format!("ai_calls.context_manifest_json invalid: {e}")))?;
    let provider_ref = parse_provider_ref(&call.provider)?;
    let provider_label = provider_ref.e13_label();
    Ok(FixPrepareAiResult {
        ai_call_id: call.id.clone(),
        finding_id: call.linked_entity_id.clone().unwrap_or_default(),
        provider: provider_ref.byok(),
        connection_kind: provider_ref.kind(),
        provider_label: provider_label.clone(),
        display_name: provider_label,
        model: call.model.clone(),
        context_hash: call.context_hash.clone(),
        context_bytes: call.context_bytes.max(0) as u32,
        status: call.status.clone(),
        items: public_items(&ctx)
            .into_iter()
            .map(|i| AiContextItem {
                key: i.key,
                label: i.label,
                kind: i.kind,
                bytes: i.bytes,
                sha256: i.sha256,
                preview: i.preview,
                truncated: i.truncated,
            })
            .collect(),
        not_sent: ctx.not_sent,
    })
}

fn finding_item_content(row: &FindingRow) -> Result<String, ApiError> {
    let location: Value = serde_json::from_str(&row.location_json)
        .map_err(|e| ApiError::internal(format!("findings.location_json invalid: {e}")))?;
    let fix_guidance: Option<Value> = row
        .fix_guidance_json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|e| ApiError::internal(format!("findings.fix_guidance_json invalid: {e}")))?;
    let value = json!({
        "rule_id": row.rule_id,
        "origin": row.origin.as_str(),
        "title": row.title,
        "description": row.description,
        "cwe_id": row.cwe_id,
        "cwe_title": row.cwe_title,
        "category": row.category,
        "severity": row.severity.as_str(),
        "file_path": row.file_path,
        "start_line": row.start_line,
        "end_line": row.end_line,
        "location": location,
        "snippet_masked": row.snippet_masked,
        "fix_guidance": fix_guidance,
    });
    serde_json::to_string(&value).map_err(|e| ApiError::internal(e.to_string()))
}

/// Builds the bounded target-file item: whole file when ≤ 64 KiB, otherwise a
/// ±20-line window around the finding line capped at 120 lines.
fn file_item(rel_path: &str, content: &str, start_line: Option<u32>) -> (String, String) {
    if content.len() <= WHOLE_FILE_LIMIT {
        return (
            format!("Dosya içeriği: {rel_path}"),
            content.to_string(),
        );
    }
    let lines: Vec<&str> = content.lines().collect();
    let total = lines.len().max(1);
    let center = start_line.unwrap_or(1).max(1) as usize;
    let from = center.saturating_sub(WINDOW_RADIUS).max(1);
    let to = (from + WINDOW_MAX_LINES - 1).min(total).max(from);
    let window = lines
        .get(from - 1..to)
        .map(|slice| slice.join("\n"))
        .unwrap_or_default();
    (
        format!("Dosya bölümü: {rel_path} satır {from}–{to}"),
        window,
    )
}

fn fail_fix_call(
    engine: &Engine,
    call_id: &str,
    code: ErrorCode,
    message: &str,
    http_status: Option<i64>,
    response_sha256: Option<&str>,
    fix_id: Option<&str>,
) -> ApiError {
    let at = now_utc();
    {
        let conn = engine.db.conn();
        let _ = ai_repo::mark_failed(
            &conn,
            call_id,
            &at,
            http_status,
            code.code_str(),
            message,
            response_sha256,
        );
    }
    engine.emit(Event::AiUpdated(AiUpdatedEvent {
        ai_call_id: Some(call_id.to_string()),
        status: "failed".to_string(),
        fix_id: fix_id.map(|s| s.to_string()),
    }));
    let mut details = json!({ "ai_call_id": call_id });
    if let Some(fix_id) = fix_id {
        details["fix_id"] = json!(fix_id);
    }
    ApiError::with_details(code, message, details)
}

/// Completes a `finding_fix` AI call whose provider response arrived: parses
/// and validates the structured proposal, computes the unified diff + guard
/// decision and stores a `proposed` fix. Never writes workspace files.
pub(crate) fn finish_fix_ai_call(
    engine: &Engine,
    call: &AiCallRow,
    response_text: &str,
    http_status: Option<i64>,
    response_sha256: &str,
    finished: &str,
) -> Result<Value, ApiError> {
    let finding_id = call.linked_entity_id.clone().unwrap_or_default();
    let finding = {
        let conn = engine.db.conn();
        findings::get(&conn, &finding_id).map_err(map_store_error)?
    };
    let Some(finding) = finding else {
        return Err(fail_fix_call(
            engine,
            &call.id,
            ErrorCode::FixNotApplicable,
            "The finding of this AI call no longer exists.",
            http_status,
            Some(response_sha256),
            None,
        ));
    };
    let proposal = match parse_proposal(response_text) {
        Ok(p) => p,
        Err(err) => {
            return Err(fail_fix_call(
                engine,
                &call.id,
                ErrorCode::FixBadResponse,
                &err.message,
                http_status,
                Some(response_sha256),
                None,
            ))
        }
    };
    let workspace = {
        let conn = engine.db.conn();
        workspaces::get(&conn, &finding.workspace_id).map_err(map_store_error)?
    };
    let Some(workspace) = workspace else {
        return Err(fail_fix_call(
            engine,
            &call.id,
            ErrorCode::FixNotApplicable,
            "The workspace of this finding no longer exists.",
            http_status,
            Some(response_sha256),
            None,
        ));
    };
    let patch = match prepare_patch(Path::new(&workspace.path), &proposal) {
        Ok(p) => p,
        Err(err) => {
            let code = match err.kind {
                FixErrorKind::NotApplicable => ErrorCode::FixNotApplicable,
                _ => ErrorCode::FixBadResponse,
            };
            return Err(fail_fix_call(
                engine,
                &call.id,
                code,
                &err.message,
                http_status,
                Some(response_sha256),
                None,
            ));
        }
    };
    let is_own_proposal = call.purpose == "own_proposal_to_diff";
    let origin = if is_own_proposal { "ai_own_proposal" } else { "ai_solve" };
    let own_proposal_text = if is_own_proposal {
        call_own_instruction(call)
    } else {
        None
    };
    let guard = patch.guard.clone();
    let guard_result = guard.result.as_str().to_string();
    let base_manifest_json = serde_json::to_string(&patch.base_manifest())
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let rules = engine.rules_snapshot();
    let files_json = serde_json::to_string(&crate::engine::redacted_fix_file_items(
        &rules,
        patch.file_items(),
    ))
    .map_err(|e| ApiError::internal(e.to_string()))?;
    let mut diff_value = json!({
        "schema": "duyarga.fixdiff/v1",
        "summary": patch.summary,
        "edits": patch.edits.iter().map(|e| json!({"path": e.path, "find": e.find, "replace": e.replace})).collect::<Vec<_>>(),
    });
    if let Some(text) = &own_proposal_text {
        diff_value["own_proposal_text"] = json!(text);
    }
    let diff_json = serde_json::to_string(&diff_value).map_err(|e| ApiError::internal(e.to_string()))?;
    let fix_id = new_id();
    {
        let mut guard_conn = engine.db.conn();
        immediate_transaction(&mut guard_conn, |tx| {
            fixes_repo::insert(
                tx,
                &NewFixRow {
                    id: &fix_id,
                    session_id: &finding.session_id,
                    finding_id: Some(&finding.id),
                    test_result_id: None,
                    update_id: None,
                    origin,
                    ai_call_id: Some(&call.id),
                    state: "proposed",
                    base_manifest_json: &base_manifest_json,
                    files_json: &files_json,
                    diff_json: &diff_json,
                    summary_added: patch.summary_added(),
                    summary_removed: patch.summary_removed(),
                    guard_result: &guard_result,
                    touches_tests: guard.touches_tests,
                    test_expectation_changed: guard.test_expectation_changed,
                    created_at: finished,
                    root_cause: None,
                },
            )?;
            ai_repo::mark_succeeded(tx, &call.id, finished, http_status, Some(response_sha256))?;
            Ok(())
        })
        .map_err(map_write_error)?;
    }
    engine.emit(Event::AiUpdated(AiUpdatedEvent {
        ai_call_id: Some(call.id.clone()),
        status: "succeeded".to_string(),
        fix_id: Some(fix_id.clone()),
    }));
    engine.emit(Event::FixUpdated(FixUpdatedEvent {
        fix_id: fix_id.clone(),
        state: "proposed".to_string(),
        rescan_outcome: None,
    }));
    if guard_result == "blocked_test_removal_or_skip"
        || guard_result == "blocked_only_directive"
        || guard_result == "blocked_binary"
    {
        return Err(ApiError::with_details(
            ErrorCode::FixGuardBlocked,
            "The test guard blocked the proposed patch (test deletion, skip or removal).",
            json!({ "ai_call_id": call.id, "fix_id": fix_id, "guard_result": guard_result }),
        ));
    }
    to_value(AiDecideResult {
        ai_call_id: call.id.clone(),
        status: "succeeded".to_string(),
        decision: duyarga_contract::vocab::AiCallDecision::Approve,
        fix_id: Some(fix_id),
        guard_result: Some(guard_result),
        summary: Some(patch.summary),
        generated_test_id: None,
    })
}

impl Engine {
    pub(crate) fn cmd_fix_prepare_ai(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: FixPrepareAiParams = parse_params(params)?;
        let (purpose, own_instruction) = match p.mode {
            FixPrepareMode::Solve => ("finding_fix", None),
            FixPrepareMode::OwnProposal => {
                let raw = p.instruction.as_deref().ok_or_else(|| {
                    ApiError::param(
                        "instruction",
                        "instruction is required for mode 'own_proposal'",
                    )
                })?;
                ("own_proposal_to_diff", Some(validate_instruction(raw)?))
            }
        };
        let client_request_id = normalize_client_request_id(p.client_request_id.as_deref())?;
        let finding_id = p.finding_id.trim();
        if finding_id.is_empty() {
            return Err(ApiError::param("finding_id", "finding_id must not be empty"));
        }
        let connection = {
            let conn = self.db.conn();
            ai_repo::get_connection(&conn).map_err(map_store_error)?
        };
        let Some(connection) = connection else {
            return Err(crate::ai_cmd::ai_key_missing(None));
        };
        let provider_ref = ProviderRef::parse(&connection.provider).map_err(map_ai_error)?;
        let finding = {
            let conn = self.db.conn();
            findings::get(&conn, finding_id).map_err(map_store_error)?
        }
        .ok_or_else(|| crate::engine::finding_not_found(finding_id))?;
        if finding.status != FindingStatus::Open {
            return Err(fix_not_applicable(finding_id, "finding_not_open"));
        }
        let Some(_rule_id) = finding.rule_id.clone() else {
            return Err(fix_not_applicable(finding_id, "no_rule_id"));
        };
        let Some(file_path) = finding.file_path.clone() else {
            return Err(fix_not_applicable(finding_id, "no_file"));
        };

        // Idempotency: same client_request_id / existing pending call for the finding.
        if let Some(cid) = &client_request_id {
            let existing = {
                let conn = self.db.conn();
                ai_repo::call_by_client_request(&conn, cid).map_err(map_store_error)?
            };
            if let Some(existing) = existing {
                if existing.purpose == purpose && existing.linked_entity_id.as_deref() == Some(finding.id.as_str()) {
                    if existing.status == "awaiting_approval" {
                        return to_value(public_manifest_result(&existing)?);
                    }
                    return Err(ai_call_already_decided(&existing));
                }
                return Err(ApiError::param(
                    "client_request_id",
                    "client_request_id was already used for another AI call",
                ));
            }
        }
        {
            let conn = self.db.conn();
            if let Some(existing) = ai_repo::pending_call_for_entity(&conn, "finding", &finding.id)
                .map_err(map_store_error)?
            {
                if existing.purpose == purpose {
                    return to_value(public_manifest_result(&existing)?);
                }
                return Err(ApiError::param(
                    "finding_id",
                    "another AI call for this finding is still awaiting approval",
                ));
            }
        }

        let workspace = {
            let conn = self.db.conn();
            workspaces::get(&conn, &finding.workspace_id).map_err(map_store_error)?
        }
        .ok_or_else(|| fix_not_applicable(finding_id, "workspace_missing"))?;
        let root = Path::new(&workspace.path);
        let content = read_text(root, &file_path, duyarga_wsops::path::MAX_EDIT_FILE_BYTES)
            .map_err(|e| fix_not_applicable(finding_id, &format!("target_file_unreadable: {:?}", e.kind)))?;
        // S2-01: file content enters the AI manifest only after canonical secret
        // redaction; raw secret values never reach the manifest, DB/WAL or provider.
        let rules = self.rules_snapshot();
        let redacted = crate::engine::redact_ai_context(&rules, &content);
        let (file_label, file_content) = file_item(&file_path, &redacted, finding.start_line);
        let finding_content = finding_item_content(&finding)?;
        let mut items = Vec::new();
        if own_instruction.is_some() {
            items.push(build_item(
                "instruction",
                "Talimat",
                "system",
                OWN_PROPOSAL_INSTRUCTION,
            ));
        } else {
            items.push(build_item("instruction", "Talimat", "system", FIX_INSTRUCTION));
        }
        items.push(build_item("finding", "Bulgu bilgisi", "finding", &finding_content));
        if let Some(instruction) = &own_instruction {
            items.push(build_item(
                "own_instruction",
                "Kullanıcının kendi önerisi",
                "instruction",
                instruction,
            ));
        }
        items.push(build_item("file", &file_label, "file", &file_content));
        let ctx = StoredContext {
            schema: CONTEXT_SCHEMA.to_string(),
            provider: connection.provider.clone(),
            model: connection.model.clone(),
            request_kind: purpose.to_string(),
            items,
            not_sent: vec![
                "projenin geri kalanı".to_string(),
                "diğer dosyalar".to_string(),
                "diğer bulgular".to_string(),
            ],
        };
        let (manifest_json, hash, bytes) = manifest_json_and_hash(&ctx)?;
        // Sanity (architecture §12.9-1): BYOK builds the provider request and
        // local builds the loopback request from the approved manifest before
        // showing consent. CLI requests are built only at approval time.
        match provider_ref {
            ProviderRef::Byok(provider) => {
                let _ = build_provider_request(
                    provider,
                    &connection.model,
                    connection.base_url.as_deref(),
                    "manifest-only",
                    &ctx,
                    &hash,
                )
                .map_err(map_ai_error)?;
            }
            ProviderRef::Local(endpoint) => {
                let rendered = render_context(&ctx).map_err(map_ai_error)?;
                local::build_local_request(endpoint.base_url, &connection.model, &rendered)
                    .map_err(map_ai_error)?;
            }
            ProviderRef::Cli(_) => {}
        }
        let call_id = new_id();
        let now = now_utc();
        {
            let conn = self.db.conn();
            ai_repo::insert_call(
                &conn,
                &duyarga_store::rows::NewAiCallRow {
                    id: &call_id,
                    session_id: Some(&finding.session_id),
                    workspace_id: Some(&finding.workspace_id),
                    provider: &connection.provider,
                    model: &connection.model,
                    base_url: connection.base_url.as_deref(),
                    purpose,
                    linked_entity_type: Some("finding"),
                    linked_entity_id: Some(&finding.id),
                    context_manifest_json: &manifest_json,
                    context_hash: &hash,
                    context_bytes: bytes as i64,
                    status: "awaiting_approval",
                    decided_at: None,
                    decided_by: None,
                    client_request_id: client_request_id.as_deref(),
                    created_at: &now,
                },
            )
            .map_err(map_write_error)?;
        }
        let call = {
            let conn = self.db.conn();
            ai_repo::get_call(&conn, &call_id).map_err(map_store_error)?
        }
        .ok_or_else(|| ApiError::internal("ai_call vanished after insert"))?;
        self.emit(Event::AiUpdated(AiUpdatedEvent {
            ai_call_id: Some(call_id),
            status: "awaiting_approval".to_string(),
            fix_id: None,
        }));
        to_value(public_manifest_result(&call)?)
    }

    pub(crate) fn cmd_fix_get(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: FixIdParams = parse_params(params)?;
        let fix = {
            let conn = self.db.conn();
            fixes_repo::get(&conn, &p.fix_id).map_err(map_store_error)?
        }
        .ok_or_else(|| fix_not_found(&p.fix_id))?;
        to_value(fix_row_to_detail(&fix)?)
    }

    pub(crate) fn cmd_fix_reject(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: FixIdParams = parse_params(params)?;
        let fix = {
            let conn = self.db.conn();
            fixes_repo::get(&conn, &p.fix_id).map_err(map_store_error)?
        }
        .ok_or_else(|| fix_not_found(&p.fix_id))?;
        if fix.state == "rejected" {
            return to_value(fix_row_to_detail(&fix)?);
        }
        if fix.state != "proposed" {
            return Err(fix_invalid_state(&fix, "reject"));
        }
        let now = now_utc();
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                fixes_repo::mark_rejected(tx, &fix.id)?;
                if let Some(approval_id) = &fix.approval_id {
                    approvals::invalidate(tx, approval_id, &now, "fix_rejected")?;
                }
                // #09: rejecting an own-proposal / user-edited fix is recorded in
                // the finding's decision history (option `apply_own`).
                if fix.origin != "ai_solve" {
                    if let Some(finding_id) = fix.finding_id.as_deref() {
                        if let Some(finding) = findings::get(tx, finding_id)? {
                            let own_text = fix_own_proposal_text(&fix);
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
                                    approval_id: fix.approval_id.as_deref(),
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
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        let rejected_own = fix.origin != "ai_solve";
        self.emit(Event::FixUpdated(FixUpdatedEvent {
            fix_id: fix.id.clone(),
            state: "rejected".to_string(),
            rescan_outcome: None,
        }));
        if rejected_own {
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
        let updated = {
            let conn = self.db.conn();
            fixes_repo::get(&conn, &fix.id).map_err(map_store_error)?
        }
        .ok_or_else(|| fix_not_found(&p.fix_id))?;
        to_value(fix_row_to_detail(&updated)?)
    }

    pub(crate) fn cmd_fix_prepare_apply(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: FixPrepareApplyParams = parse_params(params)?;
        let client_request_id = normalize_client_request_id(p.client_request_id.as_deref())?;
        let fix = {
            let conn = self.db.conn();
            fixes_repo::get(&conn, &p.fix_id).map_err(map_store_error)?
        }
        .ok_or_else(|| fix_not_found(&p.fix_id))?;

        // Idempotency (§5.5): same client_request_id / existing pending approval.
        if let Some(cid) = &client_request_id {
            let existing = {
                let conn = self.db.conn();
                approvals::get_by_client_request(&conn, cid).map_err(map_store_error)?
            };
            if let Some(row) = existing {
                if row.subject_type == "fix" && row.subject_id == fix.id {
                    if row.status == "pending" {
                        return to_value(fix_prepare_apply_result_from_row(&row)?);
                    }
                    return Err(approval_already_decided(&row));
                }
                return Err(ApiError::param(
                    "client_request_id",
                    "client_request_id was already used for another approval",
                ));
            }
        }
        if let Some(pending) = {
            let conn = self.db.conn();
            approvals::pending_for_subject(&conn, "fix", &fix.id).map_err(map_store_error)?
        } {
            return to_value(fix_prepare_apply_result_from_row(&pending)?);
        }

        if fix.state != "proposed" {
            return Err(fix_invalid_state(&fix, "prepare_apply"));
        }
        if fix.guard_result != "ok" && fix.guard_result != "expectation_requires_confirm" {
            return Err(ApiError::with_details(
                ErrorCode::FixGuardBlocked,
                "The test guard blocked this fix; it cannot be applied.",
                json!({ "fix_id": fix.id, "guard_result": fix.guard_result }),
            ));
        }
        let is_update_fix = fix.origin == "ai_update_fix";
        let is_test_fix = !is_update_fix
            && (fix.origin == "ai_test_fix"
                || (fix.finding_id.is_none() && fix.test_result_id.is_some()));
        let (finding, test_result, workspace) = if is_update_fix {
            let (_session, workspace) =
                crate::test_fix_cmd::load_session_workspace(self, &fix.session_id)?;
            (None, None, workspace)
        } else if is_test_fix {
            let test_result_id = fix
                .test_result_id
                .clone()
                .ok_or_else(|| ApiError::internal("test fix has no test_result_id"))?;
            let test_result = {
                let conn = self.db.conn();
                tests_repo::get_result(&conn, &test_result_id).map_err(map_store_error)?
            }
            .ok_or_else(|| crate::test_fix_cmd::test_result_not_found(&test_result_id))?;
            let (_session, workspace) = crate::test_fix_cmd::load_session_workspace(self, &fix.session_id)?;
            (None, Some(test_result), workspace)
        } else {
            let finding_id = fix
                .finding_id
                .clone()
                .ok_or_else(|| ApiError::internal("fix has no finding_id"))?;
            let (finding, workspace) = {
                let conn = self.db.conn();
                let finding = findings::get(&conn, &finding_id)
                    .map_err(map_store_error)?
                    .ok_or_else(|| crate::engine::finding_not_found(&finding_id))?;
                let workspace = workspaces::get(&conn, &finding.workspace_id)
                    .map_err(map_store_error)?
                    .ok_or_else(|| fix_not_applicable(&finding_id, "workspace_missing"))?;
                (finding, workspace)
            };
            (Some(finding), None, workspace)
        };
        let root = Path::new(&workspace.path);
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
            {
                let mut conn = self.db.conn();
                immediate_transaction(&mut conn, |tx| {
                    fixes_repo::mark_invalidated(tx, &fix.id, "context_changed")?;
                    Ok(())
                })
                .map_err(map_write_error)?;
            }
            self.emit(Event::FixUpdated(FixUpdatedEvent {
                fix_id: fix.id.clone(),
                state: "invalidated".to_string(),
                rescan_outcome: None,
            }));
            return Err(ApiError::with_details(
                ErrorCode::ApprovalContextChanged,
                "The workspace files changed since the fix was proposed.",
                json!({ "fix_id": fix.id, "reason": "file_hash_changed", "files": changed, "retryable": true }),
            ));
        }
        let detail = fix_row_to_detail(&fix)?;
        let requires: Vec<String> = if fix.guard_result == "expectation_requires_confirm" {
            vec!["test_expectation_change".to_string()]
        } else {
            Vec::new()
        };
        let mut payload = json!({
            "kind": "fix_apply",
            "fix_id": fix.id,
            "session_id": fix.session_id,
            "summary": detail.summary,
            "files": detail.files,
            "summary_added": detail.summary_added,
            "summary_removed": detail.summary_removed,
            "guard_result": fix.guard_result,
            "touches_tests": fix.touches_tests,
            "requires_confirmations": requires,
            "base_manifest": base_manifest,
            "reversibility": "Geri alınabilir: uygulamadan önce geri dönüş noktası oluşturulur; tek işlemle geri alabilirsiniz.",
        });
        if let Some(finding) = &finding {
            payload["finding"] = json!({
                "finding_id": finding.id,
                "rule_id": finding.rule_id,
                "title": finding.title,
                "severity": finding.severity.as_str(),
                "location": serde_json::from_str::<Value>(&finding.location_json).unwrap_or(Value::Null),
            });
        }
        if is_update_fix {
            payload["origin"] = json!(fix.origin);
            payload["update_fix"] = json!({
                "update_id": fix.update_id,
                "rerun": "full_build_and_tests",
                "root_cause": detail.root_cause,
                "test_expectation_changed": fix.test_expectation_changed,
            });
        }
        if let Some(result) = &test_result {
            payload["origin"] = json!(fix.origin);
            payload["test_fix"] = json!({
                "test_result_id": result.id,
                "run_id": result.run_id,
                "test_key": result.test_key,
                "test_name": result.name,
                "failure_message": result.failure_message,
                "location_file": result.location_file,
                "location_line": result.location_line,
                "rerun": "only_related_test",
            });
            payload["test_expectation_changed"] = json!(fix.test_expectation_changed);
            if let Some(root_cause) = &detail.root_cause {
                payload["root_cause"] = json!(root_cause);
            }
        }
        // #09: carry the user's own-proposal instruction into the approval/E-20 payload
        // when present (additive; omitted for fixes without own-proposal text).
        if let Some(text) = fix_own_proposal_text(&fix) {
            payload["own_proposal_text"] = json!(text);
        }
        let payload_json = serde_json::to_string(&payload).map_err(|e| ApiError::internal(e.to_string()))?;
        let payload_hash = hash_canonical(&payload).map_err(|e| ApiError::internal(e.to_string()))?;
        let confirmations = p.confirmations.clone().filter(|c| !c.is_empty());
        let confirmations_json = confirmations
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let confirmed_expectation = confirmations
            .as_ref()
            .and_then(|c| c.test_expectation_change)
            .unwrap_or(false);
        let approval_id = new_id();
        let now = now_utc();
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                approvals::insert(
                    tx,
                    &NewApprovalRow {
                        id: &approval_id,
                        session_id: Some(&fix.session_id),
                        kind: if is_update_fix { "update_fix_apply" } else { "fix_apply" },
                        subject_type: "fix",
                        subject_id: &fix.id,
                        payload_json: &payload_json,
                        payload_hash: &payload_hash,
                        confirmations_json: confirmations_json.as_deref(),
                        client_request_id: client_request_id.as_deref(),
                        requested_at: &now,
                    },
                )?;
                fixes_repo::set_approval(tx, &fix.id, &approval_id)?;
                if confirmed_expectation {
                    fixes_repo::set_test_expectation_changed(tx, &fix.id)?;
                }
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        to_value(FixPrepareApplyResult {
            approval_id,
            fix_id: fix.id,
            payload_hash,
            payload,
            requires_confirmations: requires,
        })
    }

    pub(crate) fn cmd_fix_revert(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: FixIdParams = parse_params(params)?;
        let fix = {
            let conn = self.db.conn();
            fixes_repo::get(&conn, &p.fix_id).map_err(map_store_error)?
        }
        .ok_or_else(|| fix_not_found(&p.fix_id))?;
        if fix.state != "applied" {
            return Err(fix_invalid_state(&fix, "revert"));
        }
        let snapshot_id = fix
            .snapshot_id
            .clone()
            .ok_or_else(|| ApiError::internal("applied fix has no snapshot_id"))?;
        let snapshot = {
            let conn = self.db.conn();
            snapshots::get(&conn, &snapshot_id).map_err(map_store_error)?
        }
        .ok_or_else(|| ApiError::internal("snapshot row of the fix is missing"))?;
        let finding = match &fix.finding_id {
            Some(fid) => {
                let conn = self.db.conn();
                findings::get(&conn, fid).map_err(map_store_error)?
            }
            None => None,
        };
        let is_update_fix = fix.origin == "ai_update_fix";
        let is_test_fix = !is_update_fix
            && (fix.origin == "ai_test_fix"
                || (fix.finding_id.is_none() && fix.test_result_id.is_some()));
        let workspace = if let Some(finding) = &finding {
            let conn = self.db.conn();
            workspaces::get(&conn, &finding.workspace_id)
                .map_err(map_store_error)?
                .ok_or_else(|| ApiError::internal("workspace of the fix is missing"))?
        } else if is_test_fix || is_update_fix {
            // Test/update fixes have no finding; the workspace comes from the session (#16/#20).
            let (_session, workspace) =
                crate::test_fix_cmd::load_session_workspace(self, &fix.session_id)?;
            workspace
        } else {
            return Err(ApiError::internal("applied fix has no finding"));
        };
        let root = Path::new(&workspace.path);
        let manifest: Vec<duyarga_wsops::ManifestEntry> = serde_json::from_str(&snapshot.manifest_json)
            .map_err(|e| ApiError::internal(format!("snapshots.manifest_json invalid: {e}")))?;
        let changed = verify_files(root, &manifest, VerifyPhase::After)
            .map_err(|e| ApiError::internal(e.message))?;
        if !changed.is_empty() {
            return Err(ApiError::with_details(
                ErrorCode::FixRevertConflict,
                "The workspace files changed after the fix was applied; revert refused.",
                json!({ "fix_id": fix.id, "files": changed }),
            ));
        }
        let snapshot_dir = self.data_dir.join(&snapshot.dir_path);
        restore_snapshot(&snapshot_dir, root, &manifest).map_err(|e| {
            ApiError::with_details(
                ErrorCode::FixApplyFailed,
                format!("Restoring the snapshot failed: {}", e.message),
                json!({ "fix_id": fix.id, "action": "revert" }),
            )
        })?;
        let now = now_utc();
        let decision_option = fix_option_for_origin(&fix.origin);
        let own_text = fix_own_proposal_text(&fix);
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                snapshots::mark_restored(tx, &snapshot_id, &now)?;
                fixes_repo::mark_reverted(tx, &fix.id, &now)?;
                // Finding fixes reopen the finding and record the decision history;
                // test fixes (#16) have no finding (record lives in fixes + report).
                if let Some(finding) = &finding {
                    findings::reopen(tx, &finding.id, &now)?;
                    decisions::insert(
                        tx,
                        &NewDecisionRow {
                            id: &new_id(),
                            finding_id: &finding.id,
                            session_id: &finding.session_id,
                            option: decision_option,
                            status_before: finding.status,
                            status_after: FindingStatus::Open,
                            user_note: None,
                            own_proposal_text: own_text.as_deref(),
                            ai_call_id: fix.ai_call_id.as_deref(),
                            fix_id: Some(&fix.id),
                            approval_id: fix.approval_id.as_deref(),
                            rescan_scan_id: fix.rescan_scan_id.as_deref(),
                            outcome: Some("reverted"),
                            is_bulk: false,
                            decided_by: LOCAL_USER,
                            decided_at: &now,
                            client_request_id: None,
                        },
                    )?;
                }
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        self.emit(Event::FixUpdated(FixUpdatedEvent {
            fix_id: fix.id.clone(),
            state: "reverted".to_string(),
            rescan_outcome: fix.rescan_outcome.clone(),
        }));
        if let Some(finding) = &finding {
            self.emit(Event::FindingsUpdated(FindingsUpdatedEvent {
                session_id: finding.session_id.clone(),
            }));
        }
        let updated = {
            let conn = self.db.conn();
            fixes_repo::get(&conn, &fix.id).map_err(map_store_error)?
        }
        .ok_or_else(|| fix_not_found(&p.fix_id))?;
        to_value(fix_row_to_detail(&updated)?)
    }

    /// `fix.composeUserEdit` (#09): read-only helper returning the editable
    /// content of a `proposed` fix (current base content + proposed content per
    /// file) so the UI can let the user edit an AI-proposed change by hand.
    /// It never saves or mutates anything; `fix.prepareUserDiff` is the
    /// canonical save path.
    pub(crate) fn cmd_fix_compose_user_edit(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: FixIdParams = parse_params(params)?;
        let fix = {
            let conn = self.db.conn();
            fixes_repo::get(&conn, &p.fix_id).map_err(map_store_error)?
        }
        .ok_or_else(|| fix_not_found(&p.fix_id))?;
        if fix.state != "proposed" {
            return Err(fix_invalid_state(&fix, "compose_user_edit"));
        }
        let finding_id = fix.finding_id.clone().ok_or_else(|| {
            ApiError::with_details(
                ErrorCode::FixNotApplicable,
                "Manual editing is not available for test fixes.",
                json!({ "fix_id": fix.id, "reason": "test_fix_no_manual_edit" }),
            )
        })?;
        let (_finding, workspace) = {
            let conn = self.db.conn();
            let finding = findings::get(&conn, &finding_id)
                .map_err(map_store_error)?
                .ok_or_else(|| crate::engine::finding_not_found(&finding_id))?;
            let workspace = workspaces::get(&conn, &finding.workspace_id)
                .map_err(map_store_error)?
                .ok_or_else(|| fix_not_applicable(&finding_id, "workspace_missing"))?;
            (finding, workspace)
        };
        let root = Path::new(&workspace.path);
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
            return Err(ApiError::with_details(
                ErrorCode::ApprovalContextChanged,
                "The workspace files changed since the fix was proposed.",
                json!({ "fix_id": fix.id, "reason": "file_hash_changed", "files": changed, "retryable": true }),
            ));
        }
        let patch = rebuild_patch(root, &fix.diff_json).map_err(|e| {
            ApiError::with_details(
                ErrorCode::ApprovalContextChanged,
                format!("The stored fix edits no longer apply: {}", e.message),
                json!({ "fix_id": fix.id, "reason": "edits_unapplicable", "retryable": false }),
            )
        })?;
        let files = patch
            .files
            .iter()
            .map(|f| UserEditFile {
                path: f.path.clone(),
                before: f.before.clone(),
                after: f.after.clone(),
                is_test_file: f.is_test_file,
            })
            .collect();
        to_value(ComposeUserEditResult {
            fix_id: fix.id.clone(),
            finding_id: fix.finding_id.clone(),
            origin: fix.origin.clone(),
            state: fix.state.clone(),
            summary: patch.summary.clone(),
            base_manifest,
            files,
        })
    }

    /// `fix.getUserEditBase` (#09, QA-R4-01): read-only helper returning the
    /// complete, unmasked current text of the finding's file so the no-AI
    /// editor starts from the real file instead of the masked snippet. Nothing
    /// is written or snapshotted; allowed for any decision status of the finding.
    pub(crate) fn cmd_fix_get_user_edit_base(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: FixUserEditBaseParams = parse_params(params)?;
        let finding_id = p.finding_id.trim();
        if finding_id.is_empty() {
            return Err(ApiError::param("finding_id", "finding_id must not be empty"));
        }
        let finding = {
            let conn = self.db.conn();
            findings::get(&conn, finding_id).map_err(map_store_error)?
        }
        .ok_or_else(|| crate::engine::finding_not_found(finding_id))?;
        let file_path = finding
            .file_path
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                ApiError::with_details(
                    ErrorCode::FixNoFileLocation,
                    format!("Finding {finding_id} has no file location to edit."),
                    json!({ "finding_id": finding_id }),
                )
            })?;
        let workspace = {
            let conn = self.db.conn();
            workspaces::get(&conn, &finding.workspace_id).map_err(map_store_error)?
        };
        let Some(workspace) = workspace else {
            return Err(ApiError::with_details(
                ErrorCode::FixFileUnreadable,
                format!("The workspace of finding {finding_id} is missing."),
                json!({ "finding_id": finding_id, "file_path": file_path, "reason": "workspace_missing" }),
            ));
        };
        let root = Path::new(&workspace.path);
        let content = read_text(root, &file_path, MAX_USER_EDIT_BASE_BYTES)
            .map_err(|e| map_user_edit_base_error(finding_id, &file_path, e))?;
        if content.as_bytes().contains(&0) {
            return Err(ApiError::with_details(
                ErrorCode::FixUnsupportedFile,
                format!("The file of finding {finding_id} is binary (contains NUL bytes)."),
                json!({ "finding_id": finding_id, "file_path": file_path, "reason": "binary" }),
            ));
        }
        let sha256 = sha256_hex(content.as_bytes());
        let byte_len = content.len() as u64;
        to_value(UserEditBase {
            finding_id: finding.id.clone(),
            file_path,
            content,
            sha256,
            byte_len,
        })
    }

    /// `fix.prepareUserDiff` (#09): the user's own edited file contents become
    /// a `proposed` fix (`origin='user_edited'`, no `ai_call`) with diff, base
    /// manifest and the `wsops` test-guard decision. Nothing is written to the
    /// workspace; the change still goes through `fix.prepareApply` →
    /// `approvals.decide`. Blocked test edits return `FIX_GUARD_BLOCKED` and
    /// create no fix (all-or-nothing). An optional `instruction` is stored as
    /// the fix's own-proposal text and carried into the decision history.
    pub(crate) fn cmd_fix_prepare_user_diff(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: FixPrepareUserDiffParams = parse_params(params)?;
        let finding_id = p.finding_id.trim();
        if finding_id.is_empty() {
            return Err(ApiError::param("finding_id", "finding_id must not be empty"));
        }
        let instruction = match p.instruction.as_deref() {
            Some(raw) => Some(validate_instruction(raw)?),
            None => None,
        };
        if p.files.is_empty() {
            return Err(ApiError::param("files", "files must not be empty"));
        }
        if p.files.len() > MAX_USER_FILES {
            return Err(ApiError::param(
                "files",
                format!("at most {MAX_USER_FILES} files can be edited per call"),
            ));
        }
        let finding = {
            let conn = self.db.conn();
            findings::get(&conn, finding_id).map_err(map_store_error)?
        }
        .ok_or_else(|| crate::engine::finding_not_found(finding_id))?;
        if finding.status != FindingStatus::Open {
            return Err(fix_not_applicable(finding_id, "finding_not_open"));
        }
        let workspace = {
            let conn = self.db.conn();
            workspaces::get(&conn, &finding.workspace_id).map_err(map_store_error)?
        }
        .ok_or_else(|| fix_not_applicable(finding_id, "workspace_missing"))?;
        let root = Path::new(&workspace.path);

        let param_error = |index: usize, reason: &str, message: String, path: Option<&str>| {
            let mut details = json!({ "field": "files", "index": index, "reason": reason });
            if let Some(path) = path {
                details["path"] = json!(path);
            }
            ApiError::with_details(ErrorCode::InvalidParams, message, details)
        };

        let mut edits: Vec<StructuredEdit> = Vec::with_capacity(p.files.len());
        let mut paths: Vec<String> = Vec::with_capacity(p.files.len());
        for (idx, file) in p.files.iter().enumerate() {
            let rel = normalize_rel_path(file.path.trim()).map_err(|e| {
                param_error(idx, "invalid_path", format!("file {idx}: {}", e.message), None)
            })?;
            if paths.iter().any(|p| p == &rel) {
                return Err(param_error(
                    idx,
                    "duplicate_path",
                    format!("file {rel} is listed more than once"),
                    Some(&rel),
                ));
            }
            if file.content_after.len() as u64 > duyarga_wsops::path::MAX_EDIT_FILE_BYTES {
                return Err(param_error(
                    idx,
                    "too_large",
                    format!("new content of {rel} exceeds the 1 MiB edit limit"),
                    Some(&rel),
                ));
            }
            if file.content_after.as_bytes().iter().take(1024).any(|b| *b == 0) {
                return Err(param_error(
                    idx,
                    "not_text",
                    format!("new content of {rel} is binary"),
                    Some(&rel),
                ));
            }
            let before = read_text(root, &rel, duyarga_wsops::path::MAX_EDIT_FILE_BYTES).map_err(|e| {
                let reason = match e.kind {
                    duyarga_wsops::WsErrorKind::InvalidPath => "invalid_path",
                    duyarga_wsops::WsErrorKind::OutsideWorkspace => "outside_workspace",
                    duyarga_wsops::WsErrorKind::NotFound => "not_found",
                    duyarga_wsops::WsErrorKind::NotAFile => "not_a_file",
                    duyarga_wsops::WsErrorKind::NotText => "not_text",
                    duyarga_wsops::WsErrorKind::TooLarge => "too_large",
                    _ => "unreadable",
                };
                param_error(idx, reason, format!("file {rel} is not editable: {}", e.message), Some(&rel))
            })?;
            if before == file.content_after {
                return Err(param_error(
                    idx,
                    "no_change",
                    format!("new content of {rel} does not differ from the current file"),
                    Some(&rel),
                ));
            }
            if before.is_empty() {
                return Err(param_error(
                    idx,
                    "empty_file",
                    format!("file {rel} is empty and cannot be edited as a whole-file replacement"),
                    Some(&rel),
                ));
            }
            paths.push(rel.clone());
            edits.push(StructuredEdit {
                path: rel,
                find: before,
                replace: file.content_after.clone(),
            });
        }
        let summary_raw = format!("Kullanıcı düzenlemesi: {}", paths.join(", "));
        let summary: String = if summary_raw.chars().count() > duyarga_fix::proposal::MAX_SUMMARY_CHARS {
            summary_raw
                .chars()
                .take(duyarga_fix::proposal::MAX_SUMMARY_CHARS)
                .collect()
        } else {
            summary_raw
        };
        let proposal = StructuredProposal { summary, edits };
        let patch = prepare_patch(root, &proposal).map_err(|e| match e.kind {
            FixErrorKind::NotApplicable => fix_not_applicable(finding_id, &e.message),
            _ => ApiError::with_details(
                ErrorCode::InvalidParams,
                e.message,
                json!({ "field": "files", "reason": "unapplicable_edit" }),
            ),
        })?;
        let guard = patch.guard.clone();
        let guard_result = guard.result.as_str().to_string();
        if guard_result.starts_with("blocked_") {
            return Err(ApiError::with_details(
                ErrorCode::FixGuardBlocked,
                "The test guard blocked this edit (test deletion, skip or removal).",
                json!({ "guard_result": guard_result, "files": paths }),
            ));
        }
        let base_manifest_json = serde_json::to_string(&patch.base_manifest())
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let rules = self.rules_snapshot();
        let files_json = serde_json::to_string(&crate::engine::redacted_fix_file_items(
            &rules,
            patch.file_items(),
        ))
        .map_err(|e| ApiError::internal(e.to_string()))?;
        let mut diff_value = json!({
            "schema": "duyarga.fixdiff/v1",
            "summary": patch.summary,
            "edits": patch.edits.iter().map(|e| json!({"path": e.path, "find": e.find, "replace": e.replace})).collect::<Vec<_>>(),
        });
        if let Some(text) = &instruction {
            diff_value["own_proposal_text"] = json!(text);
        }
        let diff_json = serde_json::to_string(&diff_value)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let fix_id = new_id();
        let now = now_utc();
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                fixes_repo::insert(
                    tx,
                    &NewFixRow {
                        id: &fix_id,
                        session_id: &finding.session_id,
                        finding_id: Some(&finding.id),
                        test_result_id: None,
                        update_id: None,
                        origin: "user_edited",
                        ai_call_id: None,
                        state: "proposed",
                        base_manifest_json: &base_manifest_json,
                        files_json: &files_json,
                        diff_json: &diff_json,
                        summary_added: patch.summary_added(),
                        summary_removed: patch.summary_removed(),
                        guard_result: &guard_result,
                        touches_tests: guard.touches_tests,
                        test_expectation_changed: guard.test_expectation_changed,
                        created_at: &now,
                        root_cause: None,
                    },
                )?;
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        self.emit(Event::FixUpdated(FixUpdatedEvent {
            fix_id: fix_id.clone(),
            state: "proposed".to_string(),
            rescan_outcome: None,
        }));
        let fix = {
            let conn = self.db.conn();
            fixes_repo::get(&conn, &fix_id).map_err(map_store_error)?
        }
        .ok_or_else(|| ApiError::internal("fix row vanished after insert"))?;
        to_value(fix_row_to_detail(&fix)?)
    }
}

/// Used by the approval executor: applies the stored structured edits to the
/// current file content (base hash already verified) via `duyarga_fix`.
pub(crate) fn rebuild_patch(
    root: &Path,
    diff_json: &str,
) -> Result<duyarga_fix::PreparedPatch, ApiError> {
    let value: Value = serde_json::from_str(diff_json)
        .map_err(|e| ApiError::internal(format!("fixes.diff_json invalid: {e}")))?;
    let summary = value
        .get("summary")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .to_string();
    let edits_value = value
        .get("edits")
        .and_then(|e| e.as_array())
        .cloned()
        .unwrap_or_default();
    let mut edits = Vec::with_capacity(edits_value.len());
    for raw in edits_value {
        let path = raw.get("path").and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let find = raw.get("find").and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let replace = raw.get("replace").and_then(|v| v.as_str()).unwrap_or_default().to_string();
        edits.push(duyarga_fix::StructuredEdit { path, find, replace });
    }
    let proposal = duyarga_fix::StructuredProposal { summary, edits };
    prepare_patch(root, &proposal).map_err(|e| {
        ApiError::with_details(
            ErrorCode::FixApplyFailed,
            e.message,
            json!({ "reason": "rebuild_failed" }),
        )
    })
}
