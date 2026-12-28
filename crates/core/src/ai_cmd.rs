//! `ai.*` commands (#07, #33): provider catalog, BYOK key lifecycle, local AI
//! discovery/connections (allowlisted CLI agents + fixed loopback endpoints)
//! and the per-call context approval gate.
//!
//! Key handling rules: the raw API key is validated with a tiny provider call
//! first, then written ONLY to the injected OS secret store; SQLite, events,
//! errors and responses only ever see the masked hint (`••••••••7kQ2`). CLI and
//! local connections have no key at all (keyring is never written; masked_hint
//! is NULL) and no live call is made when connecting.

use crate::engine::{new_id, now_utc, parse_params, to_value, Engine, LOCAL_USER};
use crate::fix_cmd::{call_own_instruction, finish_fix_ai_call};
use crate::mapping::{ai_connection_to_status, map_ai_error, map_store_error, map_write_error};
use duyarga_ai::canonical::sha256_hex;
use duyarga_ai::cli::run_with;
use duyarga_ai::context::{
    build_item, compute_hash, render_cli_prompt, render_context, verify_manifest, StoredContext,
    CONTEXT_SCHEMA,
};
use duyarga_ai::local::{self, validate_local_base_url, MAX_MODEL_CHARS};
use duyarga_ai::provider::{auth_header, build_http_request, validate_base_url, validate_model};
use duyarga_ai::secret::{account_for, mask_key, redact_secret, validate_api_key};
use duyarga_ai::transport::{execute, AiHttpRequest};
use duyarga_ai::{AiError, AiErrorKind, ProviderRef};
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

/// Parses the stored provider wire string into a `ProviderRef` for display
/// paths; a corrupt stored value is an internal error (same as before #33).
pub(crate) fn parse_provider_ref(wire: &str) -> Result<ProviderRef, ApiError> {
    ProviderRef::parse(wire).map_err(|e| ApiError::internal(e.message))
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
    if ctx.provider != provider.as_str() || ctx.model != model {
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

fn verify_call_context(call: &AiCallRow) -> Result<(StoredContext, ProviderRef), AiError> {
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json).map_err(|e| {
        AiError::new(
            AiErrorKind::BadResponse,
            format!("stored context manifest is invalid: {e}"),
        )
    })?;
    verify_manifest(&ctx, &call.context_hash)?;
    let provider = ProviderRef::parse(&call.provider)?;
    if ctx.provider != call.provider || ctx.model != call.model {
        return Err(AiError::new(
            AiErrorKind::BadResponse,
            "stored context manifest provider/model does not match the AI call",
        ));
    }
    Ok((ctx, provider))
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

    /// `ai.discover` (#33): PATH lookup of the four allowlisted CLI agents and
    /// `/models` probing of the four fixed loopback candidates. No privacy
    /// consent gate, no approval, no project data sent, no binary executed.
    pub(crate) fn cmd_ai_discover(&self) -> AiDiscoveryResult {
        duyarga_ai::discover::discover(self.ai_runtime.cli.as_ref(), self.ai_runtime.local_probe.as_ref())
    }

    /// Deletes a replaced BYOK key from the secret store (cli/local rows have
    /// no key; replacing any other kind is a no-op). Failures are ignored like
    /// the provider switch in `ai.keySet`: the connection row is authoritative.
    fn delete_replaced_byok_key(&self, old_provider: &str, new_provider: &str) {
        if old_provider == new_provider {
            return;
        }
        if let Ok(ProviderRef::Byok(old)) = ProviderRef::parse(old_provider) {
            let _ = self.ai_runtime.secrets.delete(&account_for(old));
        }
    }

    fn connection_status(&self) -> Result<AiKeyStatusResult, ApiError> {
        let conn = self.db.conn();
        Ok(ai_connection_to_status(
            ai_repo::get_connection(&conn).map_err(map_store_error)?.as_ref(),
        ))
    }

    /// `ai.connectCli` (#33): connects one allowlisted CLI agent as the single
    /// active connection. No live call, no keyring write; replacing a BYOK
    /// connection removes its key from the secret store.
    pub(crate) fn cmd_ai_connect_cli(&self, params: Value) -> Result<Value, ApiError> {
        let p: AiConnectCliParams = parse_params(params)?;
        let agent = p.agent_id;
        if self.ai_runtime.cli.locate(agent).is_none() {
            let err = AiError::new(
                AiErrorKind::CliNotFound,
                "The selected CLI agent was not found on PATH.",
            )
            .with_detail("agent_id", json!(agent.as_str()));
            return Err(map_ai_error(err));
        }
        let now = now_utc();
        let provider_wire = format!("cli:{}", agent.as_str());
        let existing = {
            let conn = self.db.conn();
            ai_repo::get_connection(&conn).map_err(map_store_error)?
        };
        {
            let conn = self.db.conn();
            ai_repo::upsert_connection(&conn, &provider_wire, "cli-default", None, None, &now)
                .map_err(map_write_error)?;
        }
        if let Some(old) = existing {
            self.delete_replaced_byok_key(&old.provider, &provider_wire);
        }
        self.emit(Event::AiUpdated(AiUpdatedEvent {
            ai_call_id: None,
            status: "connected".to_string(),
            fix_id: None,
        }));
        to_value(self.connection_status()?)
    }

    /// `ai.connectLocal` (#33): re-probes one fixed loopback candidate, checks
    /// the model against its `/models` list and stores the connection. No
    /// keyring write; replacing a BYOK connection removes its key.
    pub(crate) fn cmd_ai_connect_local(&self, params: Value) -> Result<Value, ApiError> {
        let p: AiConnectLocalParams = parse_params(params)?;
        let endpoint = validate_local_base_url(&p.base_url)
            .map_err(|e| ApiError::param("base_url", e.message))?;
        let (endpoint, models) =
            local::probe_endpoint(self.ai_runtime.local_probe.as_ref(), endpoint.base_url)
                .map_err(map_ai_error)?;
        let model = p.model;
        if model.is_empty()
            || model.chars().count() > MAX_MODEL_CHARS
            || !models.iter().any(|m| m == &model)
        {
            return Err(ApiError::with_details(
                ErrorCode::AiModelNotFound,
                format!("The model '{}' is not offered by the local endpoint.", model),
                json!({
                    "base_url": endpoint.base_url,
                    "model": model,
                    "retryable": false,
                }),
            ));
        }
        let now = now_utc();
        let provider_wire = format!("local:{}", endpoint.base_url);
        let existing = {
            let conn = self.db.conn();
            ai_repo::get_connection(&conn).map_err(map_store_error)?
        };
        {
            let conn = self.db.conn();
            ai_repo::upsert_connection(
                &conn,
                &provider_wire,
                &model,
                Some(endpoint.base_url),
                None,
                &now,
            )
            .map_err(map_write_error)?;
        }
        if let Some(old) = existing {
            self.delete_replaced_byok_key(&old.provider, &provider_wire);
        }
        self.emit(Event::AiUpdated(AiUpdatedEvent {
            ai_call_id: None,
            status: "connected".to_string(),
            fix_id: None,
        }));
        to_value(self.connection_status()?)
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
            provider: p.provider.as_str().to_string(),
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
            let http_status = sent.http_status.map(|s| s as i64);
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
                sent.http_status.map(|s| s as i64),
                Some(&sent.body_sha256),
            )
            .map_err(map_write_error)?;
            ai_repo::upsert_connection(
                &conn,
                p.provider.as_str(),
                &model,
                base_url.as_deref(),
                Some(&masked),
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
        // Only BYOK connections hold a keyring entry; cli/local rows have none.
        if let Ok(ProviderRef::Byok(provider)) = ProviderRef::parse(&row.provider) {
            self.ai_runtime
                .secrets
                .delete(&account_for(provider))
                .map_err(map_ai_error)?;
        }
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
                    generated_test_id: None,
                })
            }
            AiCallDecision::Approve => {
                let provider_ref = parse_provider_ref(&call.provider)?;
                let connection = {
                    let conn = self.db.conn();
                    ai_repo::get_connection(&conn).map_err(map_store_error)?
                };
                if connection.filter(|c| c.provider == call.provider).is_none() {
                    return Err(ai_key_missing(Some(call.provider.as_str())));
                }
                match provider_ref {
                    ProviderRef::Byok(provider) => self.decide_approve_byok(&call, provider, &now),
                    ProviderRef::Cli(agent) => self.decide_approve_cli(&call, agent, &now),
                    ProviderRef::Local(endpoint) => self.decide_approve_local(&call, endpoint, &now),
                }
            }
        }
    }

    /// Consumes the single-use approval (awaiting_approval → approved) and marks
    /// the call sent; returns `AI_CALL_ALREADY_DECIDED` when it was consumed
    /// concurrently. Called only after every local check passed.
    fn consume_approval_and_mark_sent(&self, call_id: &str, now: &str) -> Result<(), ApiError> {
        let approved = {
            let conn = self.db.conn();
            ai_repo::mark_approved(&conn, call_id, now, LOCAL_USER).map_err(map_write_error)?
        };
        if !approved {
            let current = {
                let conn = self.db.conn();
                ai_repo::get_call(&conn, call_id).map_err(map_store_error)?
            }
            .ok_or_else(|| ai_call_not_found(call_id))?;
            return Err(ai_call_already_decided(&current));
        }
        let sent_at = now_utc();
        {
            let conn = self.db.conn();
            ai_repo::mark_sent(&conn, call_id, &sent_at).map_err(map_write_error)?;
        }
        Ok(())
    }

    /// Completes an approved AI call whose provider/runner response arrived:
    /// touches `last_used_at`, then finishes the fix flow or records success.
    /// `http_status` is `None` for CLI calls (`ai_calls.http_status` NULL).
    fn finish_ai_call_outcome(
        &self,
        call: &AiCallRow,
        response_text: &str,
        http_status: Option<i64>,
        response_sha256: &str,
        finished: &str,
    ) -> Result<Value, ApiError> {
        {
            let conn = self.db.conn();
            ai_repo::touch_last_used(&conn, finished).map_err(map_write_error)?;
        }
        match call.purpose.as_str() {
            "finding_fix" | "own_proposal_to_diff" => finish_fix_ai_call(
                self,
                call,
                response_text,
                http_status,
                response_sha256,
                finished,
            ),
            "generate_tests" => crate::generate_cmd::finish_generation_ai_call(
                self,
                call,
                response_text,
                http_status,
                response_sha256,
                finished,
            ),
            "test_fix" => crate::test_fix_cmd::finish_test_fix_ai_call(
                self,
                call,
                response_text,
                http_status,
                response_sha256,
                finished,
            ),
            "update_fix" => crate::packages_cmd::finish_update_fix_ai_call(
                self,
                call,
                response_text,
                http_status,
                response_sha256,
                finished,
            ),
            _ => {
                {
                    let conn = self.db.conn();
                    ai_repo::mark_succeeded(
                        &conn,
                        &call.id,
                        finished,
                        http_status,
                        Some(response_sha256),
                    )
                    .map_err(map_write_error)?;
                }
                self.emit(Event::AiUpdated(AiUpdatedEvent {
                    ai_call_id: Some(call.id.clone()),
                    status: "succeeded".to_string(),
                    fix_id: None,
                }));
                to_value(AiDecideResult {
                    ai_call_id: call.id.clone(),
                    status: "succeeded".to_string(),
                    decision: AiCallDecision::Approve,
                    fix_id: None,
                    guard_result: None,
                    summary: None,
                    generated_test_id: None,
                })
            }
        }
    }

    /// BYOK approval path (unchanged from #08): the key is required and the
    /// body is built from the approved manifest only.
    fn decide_approve_byok(
        &self,
        call: &AiCallRow,
        provider: AiProvider,
        now: &str,
    ) -> Result<Value, ApiError> {
        let api_key = self
            .ai_runtime
            .secrets
            .get(&account_for(provider))
            .map_err(map_ai_error)?;
        let Some(api_key) = api_key else {
            return Err(ai_key_missing(Some(call.provider.as_str())));
        };
        let (ctx, _) = match verify_call_context(call) {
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
        self.consume_approval_and_mark_sent(&call.id, now)?;
        match execute(self.ai_runtime.transport.as_ref(), &request, provider, &api_key) {
            Err(err) => {
                let msg = redact_secret(&err.message, &api_key);
                let code = err.error_code();
                self.fail_ai_call(&call.id, code, &msg, err.provider_status.map(|s| s as i64));
                Err(ApiError::with_details(code, msg, err.details()))
            }
            Ok(sent) => {
                let finished = now_utc();
                self.finish_ai_call_outcome(
                    call,
                    &sent.text,
                    sent.http_status.map(|s| s as i64),
                    &sent.body_sha256,
                    &finished,
                )
            }
        }
    }

    /// CLI approval path (#33): only after approval, the approved manifest body
    /// (`<system>\n\n<user>`, or user only) is piped to the allowlisted agent's
    /// stdin. The binary is re-resolved from PATH at call time. `ai_calls`
    /// records `http_status = NULL` and the stdout SHA-256.
    fn decide_approve_cli(
        &self,
        call: &AiCallRow,
        agent: duyarga_contract::vocab::CliAgentId,
        now: &str,
    ) -> Result<Value, ApiError> {
        let Some(binary) = self.ai_runtime.cli.locate(agent) else {
            let err = AiError::new(
                AiErrorKind::CliNotFound,
                "The selected CLI agent was not found on PATH.",
            )
            .with_detail("agent_id", json!(agent.as_str()));
            let api = map_ai_error(err);
            self.fail_ai_call(&call.id, api.code, &api.message, None);
            return Err(api);
        };
        let (ctx, _) = match verify_call_context(call) {
            Ok(ctx) => ctx,
            Err(err) => {
                self.fail_ai_call(&call.id, ErrorCode::ApprovalContextChanged, &err.message, None);
                return Err(context_changed_error(&call.id, err.message));
            }
        };
        let prompt = match render_context(&ctx) {
            Ok(rendered) => render_cli_prompt(&rendered),
            Err(err) => {
                self.fail_ai_call(&call.id, ErrorCode::ApprovalContextChanged, &err.message, None);
                return Err(context_changed_error(&call.id, err.message));
            }
        };
        self.consume_approval_and_mark_sent(&call.id, now)?;
        match run_with(
            self.ai_runtime.cli.as_ref(),
            agent,
            binary,
            &prompt,
            &call.id,
            &self.data_dir,
        ) {
            Err(err) => {
                let api = map_ai_error(err);
                self.fail_ai_call(&call.id, api.code, &api.message, None);
                Err(api)
            }
            Ok(text) => {
                let finished = now_utc();
                let sha = sha256_hex(text.as_bytes());
                self.finish_ai_call_outcome(call, &text, None, &sha, &finished)
            }
        }
    }

    /// Local loopback approval path (#33): `build_local_request` (same body as
    /// BYOK, no auth header) sent through the injected transport. Only the four
    /// fixed candidates are accepted at call time.
    fn decide_approve_local(
        &self,
        call: &AiCallRow,
        endpoint: duyarga_ai::LocalEndpoint,
        now: &str,
    ) -> Result<Value, ApiError> {
        let (ctx, _) = match verify_call_context(call) {
            Ok(ctx) => ctx,
            Err(err) => {
                self.fail_ai_call(&call.id, ErrorCode::ApprovalContextChanged, &err.message, None);
                return Err(context_changed_error(&call.id, err.message));
            }
        };
        let rendered = match render_context(&ctx) {
            Ok(rendered) => rendered,
            Err(err) => {
                self.fail_ai_call(&call.id, ErrorCode::ApprovalContextChanged, &err.message, None);
                return Err(context_changed_error(&call.id, err.message));
            }
        };
        let request = match local::build_local_request(endpoint.base_url, &call.model, &rendered) {
            Ok(req) => req,
            Err(err) => {
                let api = map_ai_error(err);
                self.fail_ai_call(&call.id, api.code, &api.message, None);
                return Err(api);
            }
        };
        self.consume_approval_and_mark_sent(&call.id, now)?;
        match execute(self.ai_runtime.transport.as_ref(), &request, AiProvider::OpenAiCompatible, "") {
            Err(err) => {
                let mut err = err;
                if err.kind == AiErrorKind::Timeout {
                    err = err.with_detail("base_url", json!(endpoint.base_url));
                }
                let msg = err.message.clone();
                let code = err.error_code();
                self.fail_ai_call(&call.id, code, &msg, err.provider_status.map(|s| s as i64));
                Err(ApiError::with_details(code, msg, err.details()))
            }
            Ok(sent) => {
                let finished = now_utc();
                self.finish_ai_call_outcome(
                    call,
                    &sent.text,
                    sent.http_status.map(|s| s as i64),
                    &sent.body_sha256,
                    &finished,
                )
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

