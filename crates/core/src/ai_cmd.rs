//! `ai.*` commands (#07): provider catalog, BYOK key lifecycle and the per-call
//! context approval gate.
//!
//! Key handling rules: the raw API key is validated with a tiny provider call
//! first, then written ONLY to the injected OS secret store; SQLite, events,
//! errors and responses only ever see the masked hint (`••••••••7kQ2`).

use crate::engine::{new_id, now_utc, parse_params, to_value, Engine, LOCAL_USER};
use crate::fix_cmd::{call_own_instruction, finish_fix_ai_call};
use crate::mapping::{ai_connection_to_status, map_ai_error, map_store_error, map_write_error};
use duyarga_ai::context::{
    build_item, compute_hash, render_context, verify_manifest, StoredContext, CONTEXT_SCHEMA,
};
use duyarga_ai::provider::{auth_header, build_http_request, validate_base_url, validate_model};
use duyarga_ai::secret::{account_for, mask_key, redact_secret, validate_api_key};
use duyarga_ai::transport::{execute, AiHttpRequest};
use duyarga_ai::{AiError, AiErrorKind};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{AiUpdatedEvent, Event, FindingsUpdatedEvent};
use duyarga_contract::vocab::{AiCallDecision, AiProvider};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{ai as ai_repo, decisions, findings};
use duyarga_store::rows::{AiCallRow, NewAiCallRow, NewDecisionRow};
use serde_json::{json, Value};

pub(crate) const KEY_VERIFY_PROMPT: &str = "Reply with the single word OK.";

pub(crate) fn ai_call_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::AiCallNotFound,
        format!("No AI call with id {id}"),
        json!({ "ai_call_id": id }),
    )
}

pub(crate) fn ai_call_already_decided(call: &AiCallRow) -> ApiError {
    let decision = if call.status == "denied" { "deny" } else { "approve" };
    ApiError::with_details(
        ErrorCode::AiCallAlreadyDecided,
        format!("AI call {} is no longer awaiting a decision (status '{}').", call.id, call.status),
        json!({ "ai_call_id": call.id, "status": call.status, "decision": decision }),
    )
}

pub(crate) fn ai_key_missing(provider: Option<&str>) -> ApiError {
    let mut details = json!({});
    if let Some(p) = provider {
        details["provider"] = json!(p);
    }
    ApiError::with_details(
        ErrorCode::AiKeyMissing,
        "No AI provider key is connected. Connect a key in Settings first.",
        details,
    )
}

pub(crate) fn parse_provider(wire: &str) -> Result<AiProvider, ApiError> {
    wire.parse::<AiProvider>()
        .map_err(|e| ApiError::internal(format!("stored AI provider is invalid: {e}")))
}

/// Serializable manifest JSON plus its canonical hash and canonical byte length.
pub(crate) fn manifest_json_and_hash(ctx: &StoredContext) -> Result<(String, String, u32), ApiError> {
    let json = serde_json::to_string(ctx).map_err(|e| ApiError::internal(e.to_string()))?;
    let (hash, bytes) = compute_hash(ctx).map_err(map_ai_error)?;
    Ok((json, hash, bytes))
}

/// Verifies the stored manifest against `context_hash`, then renders and builds
/// the provider request. The request body comes from manifest items only.
pub(crate) fn build_provider_request(
    provider: AiProvider,
    model: &str,
    base_url: Option<&str>,
    api_key: &str,
    ctx: &StoredContext,
    expected_hash: &str,
) -> Result<AiHttpRequest, AiError> {
    verify_manifest(ctx, expected_hash)?;
    if ctx.provider != provider || ctx.model != model {
        return Err(AiError::new(
            AiErrorKind::BadResponse,
            "context manifest provider/model does not match the AI call",
        ));
    }
    let rendered = render_context(ctx)?;
    let mut request = build_http_request(provider, model, base_url, &rendered)?;
    let (name, value) = auth_header(provider, api_key);
    request.headers.push((name, value));
    Ok(request)
}

fn verify_call_context(call: &AiCallRow) -> Result<StoredContext, AiError> {
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json).map_err(|e| {
        AiError::new(
            AiErrorKind::BadResponse,
            format!("stored context manifest is invalid: {e}"),
        )
    })?;
    verify_manifest(&ctx, &call.context_hash)?;
    let provider = call.provider.parse::<AiProvider>().map_err(|e| {
        AiError::new(AiErrorKind::BadResponse, format!("stored provider is invalid: {e}"))
    })?;
    if ctx.provider != provider || ctx.model != call.model {
        return Err(AiError::new(
            AiErrorKind::BadResponse,
            "stored context manifest provider/model does not match the AI call",
        ));
    }
    Ok(ctx)
}

fn context_changed_error(call_id: &str, message: impl Into<String>) -> ApiError {
    ApiError::with_details(
        ErrorCode::ApprovalContextChanged,
        message,
        json!({ "ai_call_id": call_id, "reason": "context_changed", "retryable": false }),
    )
}

impl Engine {
    pub(crate) fn cmd_ai_providers_list(&self) -> Result<Value, ApiError> {
        let providers = duyarga_ai::catalog()
            .into_iter()
            .map(|spec| AiProviderInfo {
                id: spec.provider,
                display_name: spec.display_name.to_string(),
                needs_model: spec.needs_model,
                needs_base_url: spec.needs_base_url,
                default_model: spec.default_model.map(|s| s.to_string()),
            })
            .collect();
        to_value(AiProvidersListResult { providers })
    }

    pub(crate) fn cmd_ai_key_status(&self) -> Result<Value, ApiError> {
        let row = {
            let conn = self.db.conn();
            ai_repo::get_connection(&conn).map_err(map_store_error)?
        };
        to_value(ai_connection_to_status(row.as_ref()))
    }

    pub(crate) fn cmd_ai_key_set(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: AiKeySetParams = parse_params(params)?;
        validate_api_key(&p.api_key).map_err(|e| ApiError::param("api_key", e.message))?;
        let model = p.model.trim().to_string();
        validate_model(&model).map_err(|e| ApiError::param("model", e.message))?;
        let base_url = validate_base_url(p.provider, p.base_url.as_deref())
            .map_err(|e| ApiError::param("base_url", e.message))?;
        let masked = mask_key(&p.api_key);
        let now = now_utc();
        let call_id = new_id();
        let ctx = StoredContext {
            schema: CONTEXT_SCHEMA.to_string(),
            provider: p.provider,
            model: model.clone(),
            request_kind: "key_verify".to_string(),
            items: vec![build_item("prompt", "Sağlayıcı doğrulama", "prompt", KEY_VERIFY_PROMPT)],
            not_sent: Vec::new(),
        };
        let (manifest_json, hash, bytes) = manifest_json_and_hash(&ctx)?;

        // §8.3 exception: key verification is a user-clicked tiny call recorded
        // in `ai_calls` (`key_verify`, approved → sent → succeeded/failed).
        {
            let conn = self.db.conn();
            ai_repo::insert_call(
                &conn,
                &NewAiCallRow {
                    id: &call_id,
                    session_id: None,
                    workspace_id: None,
                    provider: p.provider.as_str(),
                    model: &model,
                    base_url: base_url.as_deref(),
                    purpose: "key_verify",
                    linked_entity_type: None,
                    linked_entity_id: None,
                    context_manifest_json: &manifest_json,
                    context_hash: &hash,
                    context_bytes: bytes as i64,
                    status: "approved",
                    decided_at: Some(&now),
                    decided_by: Some(LOCAL_USER),
                    client_request_id: None,
                    created_at: &now,
                },
            )
            .map_err(map_write_error)?;
        }

        let fail_call = |err: &AiError, http_status: Option<i64>, response_sha256: Option<&str>| -> ApiError {
            let msg = redact_secret(&err.message, &p.api_key);
            let code = err.error_code().code_str();
            let at = now_utc();
            {
                let conn = self.db.conn();
                let _ = ai_repo::mark_failed(&conn, &call_id, &at, http_status, code, &msg, response_sha256);
            }
            self.emit(Event::AiUpdated(AiUpdatedEvent {
                ai_call_id: Some(call_id.clone()),
                status: "failed".to_string(),
                fix_id: None,
            }));
            let mut details = err.details();
            if let Some(details_map) = details.as_object_mut() {
                details_map.insert("ai_call_id".to_string(), json!(call_id));
            }
            ApiError::with_details(err.error_code(), msg, details)
        };

        let request = match build_provider_request(p.provider, &model, base_url.as_deref(), &p.api_key, &ctx, &hash) {
            Ok(req) => req,
            Err(err) => return Err(fail_call(&err, None, None)),
        };
        {
            let conn = self.db.conn();
            ai_repo::mark_sent(&conn, &call_id, &now).map_err(map_write_error)?;
        }
        let sent = match execute(self.ai_runtime.transport.as_ref(), &request, p.provider, &p.api_key) {
            Ok(sent) => sent,
            Err(err) => return Err(fail_call(&err, err.provider_status.map(|s| s as i64), None)),
        };

        let account = account_for(p.provider);
        if let Err(err) = self.ai_runtime.secrets.set(&account, &p.api_key) {
            let http_status = Some(sent.http_status as i64);
            return Err(fail_call(&err, http_status, Some(&sent.body_sha256)));
        }
        let existing = {
            let conn = self.db.conn();
            ai_repo::get_connection(&conn).map_err(map_store_error)?
        };
        let finished = now_utc();
        let stored: Result<(), ApiError> = (|| {
            let conn = self.db.conn();
            ai_repo::mark_succeeded(
                &conn,
                &call_id,
                &finished,
                Some(sent.http_status as i64),
                Some(&sent.body_sha256),
            )
            .map_err(map_write_error)?;
            ai_repo::upsert_connection(
                &conn,
                p.provider.as_str(),
                &model,
                base_url.as_deref(),
                &masked,
                &finished,
            )
            .map_err(map_write_error)?;
            Ok(())
        })();
        if let Err(err) = stored {
            // Keep keychain and DB consistent: no connection row means no key.
            let _ = self.ai_runtime.secrets.delete(&account);
            return Err(err);
        }
        if let Some(old) = existing {
            if old.provider != p.provider.as_str() {
                if let Ok(old_provider) = old.provider.parse::<AiProvider>() {
                    let _ = self.ai_runtime.secrets.delete(&account_for(old_provider));
                }
            }
        }
        self.emit(Event::AiUpdated(AiUpdatedEvent {
            ai_call_id: Some(call_id),
            status: "succeeded".to_string(),
            fix_id: None,
        }));
        let status = {
            let conn = self.db.conn();
            ai_connection_to_status(ai_repo::get_connection(&conn).map_err(map_store_error)?.as_ref())
        };
        to_value(status)
    }

    pub(crate) fn cmd_ai_key_remove(&self) -> Result<Value, ApiError> {
        // Disconnecting is always allowed (even before consent / without a key).
        let existing = {
            let conn = self.db.conn();
            ai_repo::get_connection(&conn).map_err(map_store_error)?
        };
        let Some(row) = existing else {
            return to_value(AiKeyRemoveResult {
                removed: false,
                connected: false,
            });
        };
        let provider = parse_provider(&row.provider)?;
        self.ai_runtime
            .secrets
            .delete(&account_for(provider))
            .map_err(map_ai_error)?;
        {
            let conn = self.db.conn();
            ai_repo::delete_connection(&conn).map_err(map_write_error)?;
        }
        self.emit(Event::AiUpdated(AiUpdatedEvent {
            ai_call_id: None,
            status: "disconnected".to_string(),
            fix_id: None,
        }));
        to_value(AiKeyRemoveResult {
            removed: true,
            connected: false,
        })
    }

    pub(crate) fn cmd_ai_decide(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: AiDecideParams = parse_params(params)?;
        let call = {
            let conn = self.db.conn();
            ai_repo::get_call(&conn, &p.ai_call_id).map_err(map_store_error)?
        }
        .ok_or_else(|| ai_call_not_found(&p.ai_call_id))?;
        if call.status != "awaiting_approval" {
            return Err(ai_call_already_decided(&call));
        }
        let now = now_utc();
        match p.decision {
            AiCallDecision::Deny => {
                let changed = {
                    let conn = self.db.conn();
                    ai_repo::mark_denied(&conn, &call.id, &now, LOCAL_USER).map_err(map_write_error)?
                };
                if !changed {
                    let current = {
                        let conn = self.db.conn();
                        ai_repo::get_call(&conn, &call.id).map_err(map_store_error)?
                    }
                    .ok_or_else(|| ai_call_not_found(&call.id))?;
                    return Err(ai_call_already_decided(&current));
                }
                self.emit(Event::AiUpdated(AiUpdatedEvent {
                    ai_call_id: Some(call.id.clone()),
                    status: "denied".to_string(),
                    fix_id: None,
                }));
                // #09: a denied own-proposal conversion is recorded in the
                // finding's decision history together with the user's text.
                if call.purpose == "own_proposal_to_diff" {
                    if let Some(finding_id) = call.linked_entity_id.as_deref() {
                        let own_text = call_own_instruction(&call);
                        let session_id = {
                            let mut conn = self.db.conn();
                            let mut session_id: Option<String> = None;
                            let _ = immediate_transaction(&mut conn, |tx| {
                                if let Some(finding) = findings::get(tx, finding_id)? {
                                    session_id = Some(finding.session_id.clone());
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
                                            ai_call_id: Some(&call.id),
                                            fix_id: None,
                                            approval_id: None,
                                            rescan_scan_id: None,
                                            outcome: Some("not_applicable"),
                                            is_bulk: false,
                                            decided_by: LOCAL_USER,
                                            decided_at: &now,
                                            client_request_id: None,
                                        },
                                    )?;
                                }
                                Ok(())
                            });
                            session_id
                        };
                        if let Some(session_id) = session_id {
                            self.emit(Event::FindingsUpdated(FindingsUpdatedEvent { session_id }));
                        }
                    }
                }
                to_value(AiDecideResult {
                    ai_call_id: call.id,
                    status: "denied".to_string(),
                    decision: AiCallDecision::Deny,
                    fix_id: None,
                    guard_result: None,
                    summary: None,
                })
            }
            AiCallDecision::Approve => {
                let provider = parse_provider(&call.provider)?;
                let connection = {
                    let conn = self.db.conn();
                    ai_repo::get_connection(&conn).map_err(map_store_error)?
                };
                let Some(connection) = connection.filter(|c| c.provider == call.provider) else {
                    return Err(ai_key_missing(Some(call.provider.as_str())));
                };
                let api_key = self
                    .ai_runtime
                    .secrets
                    .get(&account_for(provider))
                    .map_err(map_ai_error)?;
                let Some(api_key) = api_key else {
                    return Err(ai_key_missing(Some(call.provider.as_str())));
                };
                let ctx = match verify_call_context(&call) {
                    Ok(ctx) => ctx,
                    Err(err) => {
                        self.fail_ai_call(&call.id, ErrorCode::ApprovalContextChanged, &err.message, None);
                        return Err(context_changed_error(&call.id, err.message));
                    }
                };
                let request = match build_provider_request(
                    provider,
                    &call.model,
                    call.base_url.as_deref(),
                    &api_key,
                    &ctx,
                    &call.context_hash,
                ) {
                    Ok(req) => req,
                    Err(err) => {
                        self.fail_ai_call(&call.id, ErrorCode::ApprovalContextChanged, &err.message, None);
                        return Err(context_changed_error(&call.id, err.message));
                    }
                };
                // Consume the single-use approval only after every local check passed.
                let approved = {
                    let conn = self.db.conn();
                    ai_repo::mark_approved(&conn, &call.id, &now, LOCAL_USER).map_err(map_write_error)?
                };
                if !approved {
                    let current = {
                        let conn = self.db.conn();
                        ai_repo::get_call(&conn, &call.id).map_err(map_store_error)?
                    }
                    .ok_or_else(|| ai_call_not_found(&call.id))?;
                    return Err(ai_call_already_decided(&current));
                }
                let sent_at = now_utc();
                {
                    let conn = self.db.conn();
                    ai_repo::mark_sent(&conn, &call.id, &sent_at).map_err(map_write_error)?;
                }
                match execute(self.ai_runtime.transport.as_ref(), &request, provider, &api_key) {
                    Err(err) => {
                        let msg = redact_secret(&err.message, &api_key);
                        let code = err.error_code();
                        self.fail_ai_call(&call.id, code, &msg, err.provider_status.map(|s| s as i64));
                        Err(ApiError::with_details(code, msg, err.details()))
                    }
                    Ok(sent) => {
                        let finished = now_utc();
                        {
                            let conn = self.db.conn();
                            ai_repo::touch_last_used(&conn, &finished).map_err(map_write_error)?;
                        }
                        match call.purpose.as_str() {
                            "finding_fix" | "own_proposal_to_diff" => finish_fix_ai_call(
                                self,
                                &call,
                                &connection,
                                &sent.text,
                                sent.http_status,
                                &sent.body_sha256,
                                &finished,
                            ),
                            _ => {
                                {
                                    let conn = self.db.conn();
                                    ai_repo::mark_succeeded(
                                        &conn,
                                        &call.id,
                                        &finished,
                                        Some(sent.http_status as i64),
                                        Some(&sent.body_sha256),
                                    )
                                    .map_err(map_write_error)?;
                                }
                                self.emit(Event::AiUpdated(AiUpdatedEvent {
                                    ai_call_id: Some(call.id.clone()),
                                    status: "succeeded".to_string(),
                                    fix_id: None,
                                }));
                                to_value(AiDecideResult {
                                    ai_call_id: call.id,
                                    status: "succeeded".to_string(),
                                    decision: AiCallDecision::Approve,
                                    fix_id: None,
                                    guard_result: None,
                                    summary: None,
                                })
                            }
                        }
                    }
                }
            }
        }
    }

    /// Marks a consumed `ai_calls` row failed and emits `evt.ai.updated`.
    pub(crate) fn fail_ai_call(
        &self,
        call_id: &str,
        code: ErrorCode,
        message: &str,
        http_status: Option<i64>,
    ) {
        let at = now_utc();
        {
            let conn = self.db.conn();
            let _ = ai_repo::mark_failed(&conn, call_id, &at, http_status, code.code_str(), message, None);
        }
        self.emit(Event::AiUpdated(AiUpdatedEvent {
            ai_call_id: Some(call_id.to_string()),
            status: "failed".to_string(),
            fix_id: None,
        }));
    }
}

