//! `tests.fix.prepareAi` (#16) and the failed-.NET-test fix helpers: E-13
//! context manifest (failed test info + bounded source window), strict
//! `{summary, root_cause?, edits}` parsing through the existing fix patch +
//! guard pipeline (`fixes` row `origin='ai_test_fix'`), and the synchronous
//! single-test rerun (`trigger='fix_rerun'`, exact `FullyQualifiedName` filter)
//! that yields `verified` / `still_open` / `unverified`.

use crate::ai_cmd::{
    ai_call_already_decided, build_provider_request, manifest_json_and_hash, parse_provider_ref,
};
use crate::engine::{
    new_id, normalize_client_request_id, now_utc, parse_params, session_not_found, to_value,
    Engine,
};
use crate::mapping::{map_ai_error, map_store_error, map_write_error};
use crate::tests_cmd::StartRunSpec;
use duyarga_ai::context::{
    build_item, public_items, render_context, StoredContext, StoredItem, CONTEXT_SCHEMA,
};
use duyarga_ai::{local, ProviderRef};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{AiUpdatedEvent, Event, FixUpdatedEvent};
use duyarga_contract::vocab::{AiCallDecision, TestFramework};
use duyarga_fix::proposal::parse_test_fix_proposal;
use duyarga_fix::{prepare_patch, FixErrorKind, StructuredProposal};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{
    ai as ai_repo, fixes as fixes_repo, sessions, tests as tests_repo, workspaces,
};
use duyarga_store::rows::{
    AiCallRow, NewFixRow, SessionRow, TestResultRow, TestRunRow, WorkspaceRow,
};
use duyarga_wsops::path::MAX_EDIT_FILE_BYTES;
use duyarga_wsops::read_text;
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};

pub(crate) const TEST_FIX_INSTRUCTION: &str = "Sen Duyarga'nın başarısız test düzeltme asistanısın. Sana gönderilen başarısız .NET testi bilgisi (ad, hata mesajı, konum, yığın izi özeti) ve ilgili dosya bölümüne göre hatanın kök nedenini açıkla ve testi geçirecek en küçük düzeltmeyi öner. Yalnızca şu biçimde tek bir JSON nesnesi döndür: {\"summary\": \"<kısa Türkçe özet>\", \"root_cause\": \"<kök neden paragrafı>\", \"edits\": [{\"path\": \"<göreli dosya yolu>\", \"find\": \"<dosyada tam olarak bir kez geçen mevcut metin>\", \"replace\": \"<yeni metin>\"}]}. Başka açıklama, markdown veya kod bloğu ekleme. Testi silme, atlama, devre dışı bırakma veya beklenen değerini değiştirme; mümkünse test dosyası dışındaki üretim kodunu düzelt. Yalnızca gönderilen dosya bölümüyle ilgili dosyaları düzenle.";

pub(crate) const RERUN_SKIPPED_NOTE: &str = "Test atlandı; geçti sayılmaz ve doğrulanmış sayılmaz.";
pub(crate) const RERUN_STILL_FAILED_NOTE: &str = "Test hâlâ başarısız.";

const MAX_FAILURE_MESSAGE_CHARS: usize = 2000;
const MAX_STACK_CHARS: usize = 1500;
const MAX_STACK_LINES: usize = 12;
const WINDOW_RADIUS: usize = 20;
const WINDOW_MAX_LINES: usize = 120;
const RERUN_WAIT_TIMEOUT_SECS: u64 = 620;

pub(crate) fn test_result_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::TestResultNotFound,
        format!("No test result with id {id}"),
        json!({ "test_result_id": id }),
    )
}

fn test_fix_not_applicable(test_result_id: &str, reason: &str, message: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::FixNotApplicable,
        message,
        json!({ "test_result_id": test_result_id, "reason": reason }),
    )
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn summarize_stack(trace: &str) -> String {
    let lines: Vec<&str> = trace.lines().collect();
    let mut out = lines
        .iter()
        .take(MAX_STACK_LINES)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    if lines.len() > MAX_STACK_LINES {
        out.push_str(&format!("\n… ({} satır daha)", lines.len() - MAX_STACK_LINES));
    }
    truncate_chars(&out, MAX_STACK_CHARS)
}

/// Bounded source window around the failure location (≤120 lines, ±20 lines
/// before the line, architecture §8.3). Path stays in the label so the model
/// knows which relative file the window belongs to.
fn file_window_item(
    root: &Path,
    file: &str,
    line: Option<i64>,
    rules: &duyarga_scan::rules::RuleEngine,
) -> Option<StoredItem> {
    let content = read_text(root, file, MAX_EDIT_FILE_BYTES).ok()?;
    // S2-01: canonical secret redaction before the window enters the manifest.
    let content = crate::engine::redact_ai_context(rules, &content);
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() {
        return None;
    }
    let total = lines.len();
    let center = (line.unwrap_or(1).max(1) as usize).min(total);
    let from = center.saturating_sub(WINDOW_RADIUS).max(1);
    let to = (from + WINDOW_MAX_LINES - 1).min(total).max(from);
    let window = lines
        .get(from - 1..to)
        .map(|slice| slice.join("\n"))
        .unwrap_or_default();
    Some(build_item(
        "file",
        &format!("Dosya bölümü: {file} satır {from}–{to}"),
        "file",
        &window,
    ))
}

fn test_result_item_content(result: &TestResultRow) -> String {
    let message = result
        .failure_message
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(|m| truncate_chars(m, MAX_FAILURE_MESSAGE_CHARS));
    let stack = result
        .stack_trace
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(summarize_stack);
    let value = json!({
        "test_key": result.test_key,
        "test_name": result.name,
        "status": result.status,
        "failure_message": message,
        "location_file": result.location_file,
        "location_line": result.location_line,
        "stack_summary": stack,
    });
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string())
}

fn test_fix_prepare_result(call: &AiCallRow) -> Result<TestFixPrepareAiResult, ApiError> {
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json)
        .map_err(|e| ApiError::internal(format!("ai_calls.context_manifest_json invalid: {e}")))?;
    let provider_ref = parse_provider_ref(&call.provider)?;
    let provider_label = provider_ref.e13_label();
    Ok(TestFixPrepareAiResult {
        ai_call_id: call.id.clone(),
        test_result_id: call.linked_entity_id.clone().unwrap_or_default(),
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

fn fail_test_fix_call(
    engine: &Engine,
    call_id: &str,
    code: ErrorCode,
    message: &str,
    http_status: Option<i64>,
    response_sha256: Option<&str>,
    fix_id: Option<&str>,
    guard_result: Option<&str>,
) -> ApiError {
    let at = now_utc();
    {
        let conn = engine.db.conn();
        let _ = ai_repo::mark_failed(&conn, call_id, &at, http_status, code.code_str(), message, response_sha256);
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
    if let Some(guard_result) = guard_result {
        details["guard_result"] = json!(guard_result);
    }
    ApiError::with_details(code, message, details)
}

/// Completes a `test_fix` AI call whose provider response arrived: parses
/// `{summary, root_cause?, edits}` (existing fix parser tolerance), applies
/// the existing patch + guard pipeline against the workspace and stores a
/// `proposed` fix (`origin='ai_test_fix'`, linked to the failed test result).
/// Never writes workspace files.
pub(crate) fn finish_test_fix_ai_call(
    engine: &Engine,
    call: &AiCallRow,
    response_text: &str,
    http_status: Option<i64>,
    response_sha256: &str,
    finished: &str,
) -> Result<Value, ApiError> {
    let result_id = call.linked_entity_id.clone().unwrap_or_default();
    let result = {
        let conn = engine.db.conn();
        tests_repo::get_result(&conn, &result_id).map_err(map_store_error)?
    };
    let Some(result) = result else {
        return Err(fail_test_fix_call(
            engine,
            &call.id,
            ErrorCode::FixNotApplicable,
            "The failed test result of this AI call no longer exists.",
            http_status,
            Some(response_sha256),
            None,
            None,
        ));
    };
    let proposal = match parse_test_fix_proposal(response_text) {
        Ok(p) => p,
        Err(err) => {
            return Err(fail_test_fix_call(
                engine,
                &call.id,
                ErrorCode::FixBadResponse,
                &err.message,
                http_status,
                Some(response_sha256),
                None,
                None,
            ))
        }
    };
    let workspace = {
        let conn = engine.db.conn();
        match call.workspace_id.as_deref() {
            Some(workspace_id) => workspaces::get(&conn, workspace_id).map_err(map_store_error)?,
            None => None,
        }
    };
    let Some(workspace) = workspace else {
        return Err(fail_test_fix_call(
            engine,
            &call.id,
            ErrorCode::FixNotApplicable,
            "The workspace of this test fix no longer exists.",
            http_status,
            Some(response_sha256),
            None,
            None,
        ));
    };
    let root = Path::new(&workspace.path);
    let structured = StructuredProposal {
        summary: proposal.summary.clone(),
        edits: proposal.edits.clone(),
    };
    let patch = match prepare_patch(root, &structured) {
        Ok(p) => p,
        Err(err) => {
            let code = match err.kind {
                FixErrorKind::NotApplicable => ErrorCode::FixNotApplicable,
                _ => ErrorCode::FixBadResponse,
            };
            return Err(fail_test_fix_call(
                engine,
                &call.id,
                code,
                &err.message,
                http_status,
                Some(response_sha256),
                None,
                None,
            ));
        }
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
        "test_key": result.test_key,
        "test_name": result.name,
    });
    if let Some(root_cause) = &proposal.root_cause {
        diff_value["root_cause"] = json!(root_cause);
    }
    let diff_json = serde_json::to_string(&diff_value).map_err(|e| ApiError::internal(e.to_string()))?;
    let fix_id = new_id();
    let session_id = call
        .session_id
        .clone()
        .ok_or_else(|| ApiError::internal("test_fix AI call has no session_id"))?;
    {
        let mut conn = engine.db.conn();
        immediate_transaction(&mut conn, |tx| {
            fixes_repo::insert(
                tx,
                &NewFixRow {
                    id: &fix_id,
                    session_id: &session_id,
                    finding_id: None,
                    test_result_id: Some(&result.id),
                    update_id: None,
                    origin: "ai_test_fix",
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
                    root_cause: proposal.root_cause.as_deref(),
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
    if guard_result.starts_with("blocked_") {
        return Err(ApiError::with_details(
            ErrorCode::FixGuardBlocked,
            "The test guard blocked the proposed patch (test deletion, skip, disable or only directive).",
            json!({ "ai_call_id": call.id, "fix_id": fix_id, "guard_result": guard_result }),
        ));
    }
    to_value(AiDecideResult {
        ai_call_id: call.id.clone(),
        status: "succeeded".to_string(),
        decision: AiCallDecision::Approve,
        fix_id: Some(fix_id),
        guard_result: Some(guard_result),
        summary: Some(patch.summary),
        generated_test_id: None,
    })
}

/// Loads the session and its workspace (workspace root for a test fix).
pub(crate) fn load_session_workspace(
    engine: &Engine,
    session_id: &str,
) -> Result<(SessionRow, WorkspaceRow), ApiError> {
    let conn = engine.db.conn();
    let session = sessions::get(&conn, session_id)
        .map_err(map_store_error)?
        .ok_or_else(|| session_not_found(session_id))?;
    let workspace = workspaces::get(&conn, &session.workspace_id)
        .map_err(map_store_error)?
        .ok_or_else(|| ApiError::internal("workspace of the session is missing"))?;
    Ok((session, workspace))
}

#[derive(Debug, Clone)]
pub(crate) struct TestFixRerunOutcome {
    pub rerun_run_id: Option<String>,
    pub rerun_outcome: Option<String>,
    pub rerun_note: Option<String>,
    /// `verified` | `still_open` | `unverified`
    pub rescan_outcome: String,
}

fn unverified_without_run(note: String) -> TestFixRerunOutcome {
    TestFixRerunOutcome {
        rerun_run_id: None,
        rerun_outcome: None,
        rerun_note: Some(note),
        rescan_outcome: "unverified".to_string(),
    }
}

/// Runs ONLY the related failed test (`filter_exact` on its `test_key`,
/// `trigger='fix_rerun'`, same target/session as the original run) and waits
/// for it to finish (synchronous like the finding-fix rescan). `passed` ⇒
/// `verified`; `failed`/`skipped` ⇒ `still_open` (skipped is never verified);
/// any run that cannot complete ⇒ `unverified`.
pub(crate) fn rerun_test_fix_test(
    engine: &Engine,
    result: &TestResultRow,
    workspace: &WorkspaceRow,
) -> TestFixRerunOutcome {
    let original_run: Option<TestRunRow> = {
        let conn = engine.db.conn();
        tests_repo::get_run(&conn, &result.run_id).ok().flatten()
    };
    let Some(original_run) = original_run else {
        return unverified_without_run("Orijinal test koşusu bulunamadı.".to_string());
    };
    let Some(target) = original_run.target.clone() else {
        return unverified_without_run("Orijinal test koşusunun hedefi yok.".to_string());
    };
    let started = engine.start_test_run_internal(StartRunSpec {
        workspace: workspace.clone(),
        framework: TestFramework::Dotnet,
        explicit_target: Some(target),
        filter: Some(result.test_key.clone()),
        filter_exact: true,
        trigger: "fix_rerun",
        is_generated: false,
        session_id: Some(original_run.session_id.clone()),
    });
    let run_row = match started {
        Ok(row) => row,
        Err(err) => {
            return unverified_without_run(format!(
                "Yeniden çalıştırma başlatılamadı: {}.",
                err.code_str()
            ))
        }
    };
    let deadline = Instant::now() + Duration::from_secs(RERUN_WAIT_TIMEOUT_SECS);
    let final_row: Option<TestRunRow> = loop {
        let current = {
            let conn = engine.db.conn();
            tests_repo::get_run(&conn, &run_row.id).ok().flatten()
        };
        match current {
            Some(row) if row.status != "running" => break Some(row),
            Some(_) => {}
            None => break None,
        }
        if Instant::now() >= deadline {
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let Some(final_row) = final_row else {
        return TestFixRerunOutcome {
            rerun_run_id: Some(run_row.id.clone()),
            rerun_outcome: None,
            rerun_note: Some("Yeniden çalıştırma zaman aşımına uğradı.".to_string()),
            rescan_outcome: "unverified".to_string(),
        };
    };
    if final_row.status != "completed" {
        return TestFixRerunOutcome {
            rerun_run_id: Some(final_row.id.clone()),
            rerun_outcome: None,
            rerun_note: Some(format!(
                "Yeniden çalıştırma tamamlanamadı ({}).",
                final_row.status
            )),
            rescan_outcome: "unverified".to_string(),
        };
    }
    let rerun_result = {
        let conn = engine.db.conn();
        tests_repo::result_for_run_key(&conn, &final_row.id, &result.test_key)
            .ok()
            .flatten()
    };
    let Some(rerun_result) = rerun_result else {
        return TestFixRerunOutcome {
            rerun_run_id: Some(final_row.id.clone()),
            rerun_outcome: None,
            rerun_note: Some("İlgili test yeniden çalıştırmada bulunamadı.".to_string()),
            rescan_outcome: "unverified".to_string(),
        };
    };
    match rerun_result.status.as_str() {
        "passed" => TestFixRerunOutcome {
            rerun_run_id: Some(final_row.id.clone()),
            rerun_outcome: Some("passed".to_string()),
            rerun_note: None,
            rescan_outcome: "verified".to_string(),
        },
        "failed" => TestFixRerunOutcome {
            rerun_run_id: Some(final_row.id.clone()),
            rerun_outcome: Some("failed".to_string()),
            rerun_note: Some(RERUN_STILL_FAILED_NOTE.to_string()),
            rescan_outcome: "still_open".to_string(),
        },
        _ => TestFixRerunOutcome {
            rerun_run_id: Some(final_row.id.clone()),
            rerun_outcome: Some("skipped".to_string()),
            rerun_note: Some(RERUN_SKIPPED_NOTE.to_string()),
            rescan_outcome: "still_open".to_string(),
        },
    }
}

impl Engine {
    pub(crate) fn cmd_tests_fix_prepare_ai(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: TestsFixPrepareAiParams = parse_params(params)?;
        let result_id = p.test_result_id.trim();
        if result_id.is_empty() {
            return Err(ApiError::param("test_result_id", "test_result_id must not be empty"));
        }
        let client_request_id = normalize_client_request_id(p.client_request_id.as_deref())?;
        let result = {
            let conn = self.db.conn();
            tests_repo::get_result(&conn, result_id).map_err(map_store_error)?
        }
        .ok_or_else(|| test_result_not_found(result_id))?;
        let run = {
            let conn = self.db.conn();
            tests_repo::get_run(&conn, &result.run_id).map_err(map_store_error)?
        }
        .ok_or_else(|| test_result_not_found(result_id))?;
        if result.status != "failed" {
            return Err(ApiError::with_details(
                ErrorCode::FixNotApplicable,
                format!(
                    "Test result {result_id} is '{}' (only failed .NET tests can be explained and fixed).",
                    result.status
                ),
                json!({
                    "test_result_id": result_id,
                    "reason": "test_not_failed",
                    "status": result.status,
                }),
            ));
        }
        if result.framework != "dotnet" || run.framework != "dotnet" {
            return Err(test_fix_not_applicable(
                result_id,
                "framework_not_supported",
                "AI test-fix proposals are supported for failed .NET tests in this build.",
            ));
        }
        let connection = {
            let conn = self.db.conn();
            ai_repo::get_connection(&conn).map_err(map_store_error)?
        };
        let Some(connection) = connection else {
            return Err(crate::ai_cmd::ai_key_missing(None));
        };
        let provider_ref = ProviderRef::parse(&connection.provider).map_err(map_ai_error)?;

        if let Some(cid) = &client_request_id {
            let existing = {
                let conn = self.db.conn();
                ai_repo::call_by_client_request(&conn, cid).map_err(map_store_error)?
            };
            if let Some(existing) = existing {
                if existing.purpose == "test_fix"
                    && existing.linked_entity_id.as_deref() == Some(result.id.as_str())
                {
                    if existing.status == "awaiting_approval" {
                        return to_value(test_fix_prepare_result(&existing)?);
                    }
                    return Err(ai_call_already_decided(&existing));
                }
                return Err(ApiError::param(
                    "client_request_id",
                    "client_request_id was already used for another AI call",
                ));
            }
        }
        if let Some(existing) = {
            let conn = self.db.conn();
            ai_repo::pending_call_for_entity(&conn, "test_result", &result.id)
                .map_err(map_store_error)?
        } {
            if existing.purpose == "test_fix" {
                return to_value(test_fix_prepare_result(&existing)?);
            }
            return Err(ApiError::param(
                "test_result_id",
                "another AI call for this test result is still awaiting approval",
            ));
        }
        let workspace = {
            let conn = self.db.conn();
            workspaces::get(&conn, &run.workspace_id).map_err(map_store_error)?
        }
        .ok_or_else(|| test_fix_not_applicable(result_id, "workspace_missing", "The workspace of the test run no longer exists."))?;
        let root = Path::new(&workspace.path);
        let mut items = vec![build_item(
            "instruction",
            "Talimat",
            "system",
            TEST_FIX_INSTRUCTION,
        )];
        items.push(build_item(
            "test_result",
            "Başarısız test bilgisi",
            "test_result",
            &test_result_item_content(&result),
        ));
        if let Some(file) = result.location_file.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
            let rules = self.rules_snapshot();
            if let Some(item) = file_window_item(root, file, result.location_line, &rules) {
                items.push(item);
            }
        }
        let ctx = StoredContext {
            schema: CONTEXT_SCHEMA.to_string(),
            provider: connection.provider.clone(),
            model: connection.model.clone(),
            request_kind: "test_fix".to_string(),
            items,
            not_sent: vec![
                "projenin geri kalanı".to_string(),
                "diğer dosyalar".to_string(),
                "diğer test sonuçları".to_string(),
            ],
        };
        let (manifest_json, hash, bytes) = manifest_json_and_hash(&ctx)?;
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
                    session_id: Some(&run.session_id),
                    workspace_id: Some(&run.workspace_id),
                    provider: &connection.provider,
                    model: &connection.model,
                    base_url: connection.base_url.as_deref(),
                    purpose: "test_fix",
                    linked_entity_type: Some("test_result"),
                    linked_entity_id: Some(&result.id),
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
        to_value(test_fix_prepare_result(&call)?)
    }
}
