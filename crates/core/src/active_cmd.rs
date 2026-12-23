//! `authorization.*`, `run.*` command handlers and the authorized active-test
//! run pipeline (#11/#12, architecture A6).
//!
//! Commands: `authorization.save`, `authorization.get`, `run.prepare` (opens a
//! pending `active_run` approval; E-23), `run.get`, `run.list`, `run.stop`
//! (idempotent, no approval needed). Approving the `active_run` approval in
//! `approvals.decide` re-validates the authorization/scope and starts the run
//! on a background thread.
//!
//! The run thread only talks to `crates/active` (scope, budget, rate, stop,
//! closed catalog, injected transport/resolver/TLS/clock/sleeper). All
//! persistence and event emission happens here through `CoreRunSink`; response
//! excerpts are masked with `RuleEngine::redact` before anything is stored.

use crate::approval_cmd::approval_already_decided;
use crate::engine::{
    new_id, now_utc, parse_params, sha256_hex, to_value, Engine, LOCAL_USER,
};
use crate::mapping::{map_store_error, map_write_error};
use crate::scan_cmd::new_finding_row;
use duyarga_active::catalog::{self, FindingCandidate};
use duyarga_active::client::ScopedClient;
use duyarga_active::engine::{
    self as active_engine, ReflectionProbeSpec, RequestRecord, RequestSummary, ResponseSummary, RunDeps,
    RunOutcome, RunPlan, RunSink, STOP_STOPPED_BY_USER,
};
use duyarga_active::scope::{self as active_scope};
use duyarga_active::{CancellationToken, Connectivity, ActiveError};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{
    ActiveProgressEvent, ActiveUpdatedEvent, Event, FindingsUpdatedEvent,
};
use duyarga_contract::finding::Location;
use duyarga_contract::vocab::{ActiveCheckClass, ActiveRunStatus, Origin, SessionStatus};
use duyarga_contract::ACTIVE_STATEMENT_VERSION;
use duyarga_scan::rules::RuleEngine;
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{active as active_repo, approvals, findings, sessions};
use duyarga_store::rows::*;
use duyarga_store::Database;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// `approvals.kind` / `subject_type` of a run approval (E-23).
pub(crate) const ACTIVE_RUN_APPROVAL_KIND: &str = "active_run";

/// Fixed statement shown on the E-23 run approval screen (part of the hashed payload).
pub(crate) const ACTIVE_RUN_STATEMENT: &str = "Yıkıcı veya DoS payload gönderilmez; kapsam dışı hedefe istek gönderilmez; istek bütçesi ve hız sınırı aşılmaz; çalıştırma tek işlemle durdurulabilir.";

fn no_active_workspace() -> ApiError {
    ApiError::new(ErrorCode::NoActiveWorkspace, "No active workspace is selected.")
}

pub(crate) fn active_run_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::ActiveRunNotFound,
        format!("No active test run with id {id}"),
        json!({ "run_id": id }),
    )
}

pub(crate) fn active_offline_error() -> ApiError {
    ApiError::with_details(
        ErrorCode::Offline,
        "Active testing requires an internet connection.",
        json!({ "reason": "active_requires_connectivity", "retryable": true }),
    )
}

/// Maps a scope/param error from the `active` crate to `INVALID_PARAMS { field }`.
pub(crate) fn map_active_scope_error(err: ActiveError) -> ApiError {
    let field = err.field.unwrap_or("params");
    ApiError::with_details(ErrorCode::InvalidParams, err.message, json!({ "field": field }))
}

// ---------------------------------------------------------------------------
// Row → DTO mapping
// ---------------------------------------------------------------------------

pub(crate) fn authorization_dto(row: &AuthorizationRow) -> Result<Authorization, ApiError> {
    let targets = active_scope::targets_from_json(&row.targets_json).map_err(map_active_scope_error)?;
    Ok(Authorization {
        id: row.id.clone(),
        workspace_id: row.workspace_id.clone(),
        targets: targets
            .iter()
            .map(|t| ActiveTarget {
                origin: t.origin.clone(),
                path_prefix: t.path_prefix.clone(),
            })
            .collect(),
        scope_hash: row.scope_hash.clone(),
        statement_version: row.statement_version.clone(),
        accepted_by: row.accepted_by.clone(),
        accepted_at: row.accepted_at.clone(),
    })
}

fn parse_json_column<T: serde::de::DeserializeOwned>(raw: &str, column: &str) -> Result<T, ApiError> {
    serde_json::from_str(raw).map_err(|e| ApiError::internal(format!("database column {column} is invalid: {e}")))
}

pub(crate) fn run_dto(row: &ActiveRunRow) -> Result<ActiveRun, ApiError> {
    let check_classes: Vec<ActiveCheckClass> = parse_json_column(&row.check_classes_json, "active_runs.check_classes_json")?;
    let status: ActiveRunStatus = row
        .status
        .parse()
        .map_err(|e: String| ApiError::internal(format!("active_runs.status: {e}")))?;
    Ok(ActiveRun {
        id: row.id.clone(),
        session_id: row.session_id.clone(),
        workspace_id: row.workspace_id.clone(),
        authorization_id: row.authorization_id.clone(),
        scope_hash: row.scope_hash.clone(),
        check_classes,
        budget_requests: row.budget_requests,
        rate_limit_per_sec: row.rate_limit_per_sec,
        requests_sent: row.requests_sent,
        findings_count: row.findings_count,
        status,
        stop_reason: row.stop_reason.clone(),
        started_at: row.started_at.clone(),
        finished_at: row.finished_at.clone(),
        last_request_summary: row.last_request_summary.clone(),
    })
}

/// Formats a device-local summary of one recorded HTTP response (Turkish labels
/// so evidence and reports read the same way).
pub fn format_response_summary(summary: &ResponseSummary) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(status) = summary.status {
        parts.push(format!("HTTP {status}"));
    }
    if let Some(ct) = summary.content_type.as_deref().filter(|s| !s.is_empty()) {
        parts.push(format!("content-type: {ct}"));
    }
    if summary.status.is_some() {
        parts.push(format!("{} bayt", summary.length));
    }
    if let Some(note) = summary.note.as_deref().filter(|s| !s.is_empty()) {
        parts.push(note.to_string());
    }
    if !summary.headers.is_empty() {
        let headers = summary
            .headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("; ");
        parts.push(format!("başlıklar: {headers}"));
    }
    if let Some(excerpt) = summary.excerpt.as_deref().filter(|s| !s.is_empty()) {
        parts.push(format!("özet: \"{excerpt}\""));
    }
    if parts.is_empty() {
        "—".to_string()
    } else {
        parts.join(" · ")
    }
}

fn format_request_summary(summary: &RequestSummary) -> String {
    let accept = summary.headers.get("accept").map(String::as_str).unwrap_or("");
    let ua = summary.headers.get("user-agent").map(String::as_str).unwrap_or("");
    if summary.method == "TLS" {
        return format!("TLS el sıkışma: {}", summary.path);
    }
    let mut out = format!("{} {}", summary.method, summary.path);
    if !accept.is_empty() {
        out.push_str(&format!(" · Accept: {accept}"));
    }
    if !ua.is_empty() {
        out.push_str(&format!(" · User-Agent: {ua}"));
    }
    out
}

/// Maps an evidence view row (evidence ⋈ request) to the contract DTO.
pub(crate) fn evidence_dto(view: &ActiveEvidenceViewRow) -> Result<ActiveEvidence, ApiError> {
    let check_class: ActiveCheckClass = view
        .check_class
        .parse()
        .map_err(|e: String| ApiError::internal(format!("active_test_evidence.check_class: {e}")))?;
    let reproduction_steps: Vec<String> =
        parse_json_column(&view.reproduction_steps_json, "active_test_evidence.reproduction_steps_json")?;
    let method = view.method.clone().unwrap_or_else(|| "GET".to_string());
    let url = view.url.clone().unwrap_or_default();
    let request_summary = match view.request_summary_json.as_deref() {
        Some(raw) => match serde_json::from_str::<RequestSummary>(raw) {
            Ok(summary) => format_request_summary(&summary),
            Err(_) => "—".to_string(),
        },
        None => "—".to_string(),
    };
    let response_summary = match view.response_summary_json.as_deref() {
        Some(raw) => match serde_json::from_str::<ResponseSummary>(raw) {
            Ok(summary) => format_response_summary(&summary),
            Err(_) => view.summary.clone(),
        },
        None => view.summary.clone(),
    };
    Ok(ActiveEvidence {
        check_class,
        method,
        url,
        request_summary,
        response_summary,
        reproduction_steps,
    })
}

// ---------------------------------------------------------------------------
// CoreRunSink — persistence + progress events of one run
// ---------------------------------------------------------------------------

struct CoreRunSink {
    run_id: String,
    session_id: String,
    workspace_id: String,
    budget_requests: u32,
    db: Arc<Database>,
    events: Arc<dyn duyarga_contract::EventSink>,
    rules: Arc<RuleEngine>,
    request_ids: Mutex<HashMap<u32, String>>,
    findings_inserted: AtomicU32,
    /// First persistence error (if any) — the task marks the run failed when set.
    error: Mutex<Option<String>>,
}

impl CoreRunSink {
    fn set_error(&self, message: String) {
        let mut guard = self.error.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(message);
        }
    }
}

fn mask_excerpt(rules: &RuleEngine, excerpt: Option<&str>) -> Option<String> {
    excerpt.map(|e| catalog::truncate_chars(&rules.redact(e), 512))
}

impl RunSink for CoreRunSink {
    fn request_recorded(&self, record: &RequestRecord) {
        let now = now_utc();
        let request_id = new_id();
        let request_summary_json = match serde_json::to_string(&record.request_summary) {
            Ok(s) => s,
            Err(e) => {
                self.set_error(format!("request summary serialization failed: {e}"));
                return;
            }
        };
        // Mask the excerpt BEFORE it is serialized anywhere (DB, evidence, report).
        let response_summary = record.response_summary.clone().map(|mut s| {
            s.excerpt = mask_excerpt(&self.rules, s.excerpt.as_deref());
            s
        });
        let response_summary_json = match response_summary.as_ref().map(serde_json::to_string).transpose() {
            Ok(v) => v,
            Err(e) => {
                self.set_error(format!("response summary serialization failed: {e}"));
                return;
            }
        };
        let last_summary = match record.method.as_str() {
            "TLS" => format!(
                "TLS {} → {}",
                record.request_summary.path,
                response_summary
                    .as_ref()
                    .and_then(|s| s.note.clone())
                    .unwrap_or_else(|| "—".to_string())
            ),
            method => match record.status_code {
                Some(status) => format!("{method} {} → {status}", record.request_summary.path),
                None => format!("{method} {} → bağlantı hatası", record.request_summary.path),
            },
        };
        {
            let conn = self.db.conn();
            let inserted = active_repo::insert_request(
                &conn,
                &NewActiveRequestRow {
                    id: &request_id,
                    run_id: &self.run_id,
                    seq: record.seq,
                    check_class: record.check_class.as_str(),
                    method: &record.method,
                    url: &record.url,
                    host: &record.host,
                    request_summary_json: &request_summary_json,
                    response_summary_json: response_summary_json.as_deref(),
                    status_code: record.status_code,
                    duration_ms: record.duration_ms,
                    created_at: &now,
                },
            );
            if inserted.is_ok() {
                if let Err(e) = active_repo::update_progress(&conn, &self.run_id, record.seq, &last_summary) {
                    self.set_error(format!("updating run progress failed: {}", e.message));
                }
            } else if let Err(e) = inserted {
                self.set_error(format!("recording request failed: {}", e.message));
            }
        }
        self.request_ids
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(record.seq, request_id);
        self.events.emit(&Event::ActiveProgress(ActiveProgressEvent {
            run_id: self.run_id.clone(),
            requests_sent: record.seq,
            budget_requests: self.budget_requests,
            last_request_summary: last_summary,
        }));
    }

    fn finding_found(&self, candidate: &FindingCandidate) {
        let now = now_utc();
        let masked_excerpt = mask_excerpt(&self.rules, candidate.excerpt.as_deref());
        let draft = duyarga_contract::finding::FindingDraft {
            origin: Origin::Active,
            rule_id: candidate.rule_id.clone(),
            rule_pack_version: None,
            title: candidate.title.clone(),
            description: candidate.description.clone(),
            why: Some(candidate.why.clone()),
            cwe_id: Some(candidate.cwe_id.clone()),
            cwe_title: Some(candidate.cwe_title.clone()),
            category: Some("active".to_string()),
            severity: candidate.severity,
            severity_source: Some("active_catalog".to_string()),
            confidence: Some(candidate.confidence),
            location: Location::Active {
                url: candidate.url.clone(),
                host: candidate.host.clone(),
            },
            snippet_masked: masked_excerpt.clone(),
            dependency: None,
            fix_guidance: Some(candidate.fix_guidance.clone()),
            fingerprint: sha256_hex(
                format!("{}|{}|{}", candidate.rule_id, candidate.url, candidate.discriminator).as_bytes(),
            ),
        };
        // `findings.rule_pack_version` stays NULL for active findings (closed code catalog).
        let finding_id = new_id();
        let row = match new_finding_row(&draft, &self.session_id, &self.workspace_id, "", None) {
            Ok(mut row) => {
                row.id = finding_id.clone();
                row
            }
            Err(e) => {
                self.set_error(format!("building active finding failed: {}", e.message));
                return;
            }
        };
        let evidence_id = new_id();
        let request_id = self
            .request_ids
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&candidate.request_seq)
            .cloned()
            .or_else(|| {
                let conn = self.db.conn();
                active_repo::request_by_seq(&conn, &self.run_id, candidate.request_seq)
                    .ok()
                    .flatten()
                    .map(|r| r.id)
            });
        let steps_json = match serde_json::to_string(&candidate.reproduction_steps) {
            Ok(s) => s,
            Err(e) => {
                self.set_error(format!("reproduction steps serialization failed: {e}"));
                return;
            }
        };
        let summary = masked_excerpt
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| candidate.title.clone());
        let summary = catalog::truncate_chars(&summary, 512);
        let mut conn = self.db.conn();
        let result: Result<(), duyarga_store::StoreError> = immediate_transaction(&mut conn, |tx| {
            findings::insert_active(tx, &[row.clone()], &now)?;
            active_repo::insert_evidence(
                tx,
                &NewActiveEvidenceRow {
                    id: &evidence_id,
                    run_id: &self.run_id,
                    request_id: request_id.as_deref(),
                    finding_id: &finding_id,
                    check_class: candidate.check_class.as_str(),
                    summary: &summary,
                    reproduction_steps_json: &steps_json,
                    created_at: &now,
                },
            )?;
            active_repo::increment_findings_count(tx, &self.run_id)?;
            Ok(())
        });
        match result {
            Ok(()) => {
                self.findings_inserted.fetch_add(1, Ordering::SeqCst);
            }
            Err(e) => self.set_error(format!("persisting active finding failed: {}", e.message)),
        }
    }
}

fn finalize_run(
    db: &Arc<Database>,
    events: &Arc<dyn duyarga_contract::EventSink>,
    running: &Arc<Mutex<HashMap<String, Arc<CancellationToken>>>>,
    ctx: &CoreRunSink,
    outcome: &RunOutcome,
) {
    running.lock().unwrap_or_else(|e| e.into_inner()).remove(&ctx.run_id);
    let finished = now_utc();
    let changed = {
        let conn = db.conn();
        match active_repo::finish_run(
            &conn,
            &ctx.run_id,
            outcome.status.as_str(),
            outcome.stop_reason.as_deref(),
            &finished,
        ) {
            Ok(changed) => changed,
            Err(e) => {
                ctx.set_error(format!("finalizing run failed: {}", e.message));
                false
            }
        }
    };
    if ctx.findings_inserted.load(Ordering::SeqCst) > 0 {
        events.emit(&Event::FindingsUpdated(FindingsUpdatedEvent {
            session_id: ctx.session_id.clone(),
        }));
    }
    if changed {
        events.emit(&Event::ActiveUpdated(ActiveUpdatedEvent {
            run_id: ctx.run_id.clone(),
            status: outcome.status,
        }));
    }
}

// ---------------------------------------------------------------------------
// Command handlers
// ---------------------------------------------------------------------------

impl Engine {
    pub(crate) fn active_is_online(&self) -> bool {
        if !self.active_runtime.connectivity.is_online() {
            return false;
        }
        // Existing persisted connectivity signal: the KB updater records
        // `offline` when its last attempt found no network.
        let kb_offline = self
            .kb_runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .state
            .as_str()
            == "offline";
        !kb_offline
    }

    pub(crate) fn cmd_authorization_save(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: AuthorizationSaveParams = parse_params(params)?;
        let workspace = self.active_workspace_row()?.ok_or_else(no_active_workspace)?;
        if !p.confirm_ownership {
            return Err(ApiError::param(
                "confirm_ownership",
                "The ownership/authority declaration must be confirmed before saving the scope.",
            ));
        }
        if !p.confirm_terms {
            return Err(ApiError::param(
                "confirm_terms",
                "The terms of use must be confirmed before saving the scope.",
            ));
        }
        let statement_version = p.statement_version.trim();
        if statement_version != ACTIVE_STATEMENT_VERSION {
            return Err(ApiError::with_details(
                ErrorCode::InvalidParams,
                format!("statement_version must equal the current statement version '{ACTIVE_STATEMENT_VERSION}'."),
                json!({ "field": "statement_version", "expected": ACTIVE_STATEMENT_VERSION }),
            ));
        }
        let raw: Vec<(String, String)> = p
            .targets
            .iter()
            .map(|t| (t.origin.clone(), t.path_prefix.clone()))
            .collect();
        let targets = active_scope::normalize_targets(&raw).map_err(map_active_scope_error)?;
        let dto_targets: Vec<ActiveTarget> = targets
            .iter()
            .map(|t| ActiveTarget {
                origin: t.origin.clone(),
                path_prefix: t.path_prefix.clone(),
            })
            .collect();
        let targets_json = serde_json::to_string(&dto_targets).map_err(|e| ApiError::internal(e.to_string()))?;
        let scope_hash = active_scope::scope_hash(&targets);
        let now = now_utc();
        let existing = {
            let conn = self.db.conn();
            active_repo::get_authorization(&conn, &workspace.id).map_err(map_store_error)?
        };
        let id = existing.map(|r| r.id).unwrap_or_else(new_id);
        let row = {
            let conn = self.db.conn();
            active_repo::upsert_authorization(
                &conn,
                &NewAuthorizationRow {
                    id: &id,
                    workspace_id: &workspace.id,
                    targets_json: &targets_json,
                    scope_hash: &scope_hash,
                    statement_version: ACTIVE_STATEMENT_VERSION,
                    accepted_by: LOCAL_USER,
                    accepted_at: &now,
                },
            )
            .map_err(map_write_error)?
        };
        to_value(authorization_dto(&row)?)
    }

    pub(crate) fn cmd_authorization_get(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: AuthorizationGetParams = parse_params(params)?;
        let workspace_id = p.workspace_id.trim();
        if workspace_id.is_empty() {
            return Err(ApiError::param("workspace_id", "workspace_id must not be empty"));
        }
        let row = {
            let conn = self.db.conn();
            active_repo::get_authorization(&conn, workspace_id).map_err(map_store_error)?
        };
        let authorization = row.as_ref().map(authorization_dto).transpose()?;
        to_value(AuthorizationGetResult {
            authorization,
            statement_version: ACTIVE_STATEMENT_VERSION.to_string(),
        })
    }

    pub(crate) fn cmd_run_prepare(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ActiveRunPrepareParams = parse_params(params)?;
        let workspace = self.active_workspace_row()?.ok_or_else(no_active_workspace)?;
        let client_request_id = crate::engine::normalize_client_request_id(p.client_request_id.as_deref())?;

        // Current written authorization of the active workspace.
        let auth_row = {
            let conn = self.db.conn();
            active_repo::get_authorization(&conn, &workspace.id).map_err(map_store_error)?
        }
        .ok_or_else(|| {
            ApiError::with_details(
                ErrorCode::AuthorizationRequired,
                "No written active-testing authorization exists for the active workspace.",
                json!({ "workspace_id": workspace.id }),
            )
        })?;
        if p.authorization_id.trim() != auth_row.id {
            return Err(ApiError::with_details(
                ErrorCode::AuthorizationScopeMismatch,
                "The given authorization_id is not the current authorization of the active workspace.",
                json!({
                    "authorization_id": p.authorization_id,
                    "current_authorization_id": auth_row.id,
                    "retryable": false,
                }),
            ));
        }
        let targets = active_scope::targets_from_json(&auth_row.targets_json).map_err(map_active_scope_error)?;

        // Idempotency (§5.5 pattern): same client_request_id → same pending approval.
        if let Some(cid) = &client_request_id {
            let existing = {
                let conn = self.db.conn();
                approvals::get_by_client_request(&conn, cid).map_err(map_store_error)?
            };
            if let Some(row) = existing {
                if row.kind == ACTIVE_RUN_APPROVAL_KIND {
                    if row.status != "pending" {
                        return Err(approval_already_decided(&row));
                    }
                    let payload: Value = serde_json::from_str(&row.payload_json)
                        .map_err(|e| ApiError::internal(format!("approvals.payload_json invalid: {e}")))?;
                    let payload: ActiveRunApprovalPayload = serde_json::from_value(payload)
                        .map_err(|e| ApiError::internal(format!("active_run approval payload invalid: {e}")))?;
                    return to_value(ActiveRunPrepareResult {
                        approval_id: row.id,
                        payload,
                    });
                }
                return Err(ApiError::param(
                    "client_request_id",
                    "client_request_id was already used for another approval",
                ));
            }
        }

        // Control classes: non-empty subset of the closed catalog (canonical order).
        if p.check_classes.is_empty() {
            return Err(ApiError::param(
                "check_classes",
                "at least one control class must be selected",
            ));
        }
        let check_classes: Vec<ActiveCheckClass> = ActiveCheckClass::ALL
            .iter()
            .copied()
            .filter(|c| p.check_classes.contains(c))
            .collect();
        if check_classes.is_empty() {
            return Err(ApiError::param("check_classes", "no known control class selected"));
        }
        if !(1..=1000).contains(&p.budget_requests) {
            return Err(ApiError::param("budget_requests", "budget_requests must be between 1 and 1000"));
        }
        if !(1..=20).contains(&p.rate_limit_per_sec) {
            return Err(ApiError::param(
                "rate_limit_per_sec",
                "rate_limit_per_sec must be between 1 and 20",
            ));
        }

        // protected_paths (required for auth_required_probe, each inside some target's path_prefix).
        let mut protected_paths: Vec<String> = Vec::new();
        for raw in p.protected_paths.clone().unwrap_or_default() {
            let path = active_scope::validate_scope_path(&raw).map_err(|e| {
                ApiError::param(
                    "protected_paths",
                    format!("protected_paths entry '{}' is invalid: {}", raw, e.message),
                )
            })?;
            if !active_scope::scope_covers_path(&targets, &path) {
                return Err(ApiError::param(
                    "protected_paths",
                    format!("protected path '{}' is outside every authorized target's path_prefix", path),
                ));
            }
            if !protected_paths.contains(&path) {
                if protected_paths.len() >= 50 {
                    return Err(ApiError::param("protected_paths", "at most 50 protected paths are allowed"));
                }
                protected_paths.push(path);
            }
        }
        if check_classes.contains(&ActiveCheckClass::AuthRequiredProbe) && protected_paths.is_empty() {
            return Err(ApiError::param(
                "protected_paths",
                "protected_paths is required when auth_required_probe is selected",
            ));
        }

        // reflection_probes (required for input_reflection_probe).
        let mut reflection_probes: Vec<ActiveReflectionProbe> = Vec::new();
        for raw in p.reflection_probes.clone().unwrap_or_default() {
            let path = active_scope::validate_scope_path(&raw.path).map_err(|e| {
                ApiError::param(
                    "reflection_probes",
                    format!("reflection probe path '{}' is invalid: {}", raw.path, e.message),
                )
            })?;
            if !active_scope::scope_covers_path(&targets, &path) {
                return Err(ApiError::param(
                    "reflection_probes",
                    format!("reflection probe path '{}' is outside every authorized target's path_prefix", path),
                ));
            }
            let param = active_scope::validate_param_name(&raw.param).map_err(|e| {
                ApiError::param(
                    "reflection_probes",
                    format!("reflection probe param '{}' is invalid: {}", raw.param, e.message),
                )
            })?;
            let probe = ActiveReflectionProbe { path, param };
            if !reflection_probes.contains(&probe) {
                if reflection_probes.len() >= 50 {
                    return Err(ApiError::param("reflection_probes", "at most 50 reflection probes are allowed"));
                }
                reflection_probes.push(probe);
            }
        }
        if check_classes.contains(&ActiveCheckClass::InputReflectionProbe) && reflection_probes.is_empty() {
            return Err(ApiError::param(
                "reflection_probes",
                "reflection_probes is required when input_reflection_probe is selected",
            ));
        }

        // Offline check: no approval row is created while offline.
        if !self.active_is_online() {
            return Err(active_offline_error());
        }

        let dto_targets: Vec<ActiveTarget> = targets
            .iter()
            .map(|t| ActiveTarget {
                origin: t.origin.clone(),
                path_prefix: t.path_prefix.clone(),
            })
            .collect();
        let includes_plain_http_targets = targets
            .iter()
            .any(|t| active_scope::is_plain_http_origin(&t.origin));
        let payload = ActiveRunApprovalPayload {
            authorization_id: auth_row.id.clone(),
            scope_hash: auth_row.scope_hash.clone(),
            targets: dto_targets,
            check_classes: check_classes.clone(),
            budget_requests: p.budget_requests,
            rate_limit_per_sec: p.rate_limit_per_sec,
            protected_paths: protected_paths.clone(),
            reflection_probes: reflection_probes.clone(),
            statement_version: auth_row.statement_version.clone(),
            accepted_by: auth_row.accepted_by.clone(),
            accepted_at: auth_row.accepted_at.clone(),
            statement: ACTIVE_RUN_STATEMENT.to_string(),
            destructive_payloads: false,
            out_of_scope_requests: false,
            includes_plain_http_targets,
        };
        let payload_value = to_value(&payload)?;
        let payload_hash = duyarga_ai::canonical::hash_canonical(&payload_value)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let payload_json = serde_json::to_string(&payload).map_err(|e| ApiError::internal(e.to_string()))?;

        let now = now_utc();
        let approval_id = new_id();
        let run_id = new_id();
        // The approval attaches to the workspace's latest active session; a
        // session is opened when none exists (same rule as passive scans).
        let session_id = {
            let conn = self.db.conn();
            match sessions::find_latest_active(&conn, &workspace.id).map_err(map_store_error)? {
                Some(session) if session.status == SessionStatus::Active => session.id,
                _ => {
                    let sid = new_id();
                    let title = format!("Aktif test oturumu — {}", &now[..10.min(now.len())]);
                    let kb = self.kb_snapshot();
                    let rule_pack_versions: std::collections::BTreeMap<String, String> = self
                        .rules_snapshot()
                        .packs
                        .iter()
                        .map(|(pack_id, version, _)| (pack_id.clone(), version.clone()))
                        .collect();
                    let rule_pack_versions_json =
                        serde_json::to_string(&rule_pack_versions).unwrap_or_else(|_| "{}".to_string());
                    sessions::insert(
                        &conn,
                        &sessions::NewSession {
                            id: &sid,
                            workspace_id: &workspace.id,
                            title: &title,
                            started_at: &now,
                            app_version: &self.app_version,
                            kb_snapshot_version: Some(kb.version()),
                            rule_pack_versions_json: Some(&rule_pack_versions_json),
                        },
                    )
                    .map_err(map_write_error)?;
                    sid
                }
            }
        };
        {
            let conn = self.db.conn();
            approvals::insert(
                &conn,
                &NewApprovalRow {
                    id: &approval_id,
                    session_id: Some(&session_id),
                    kind: ACTIVE_RUN_APPROVAL_KIND,
                    subject_type: ACTIVE_RUN_APPROVAL_KIND,
                    subject_id: &run_id,
                    payload_json: &payload_json,
                    payload_hash: &payload_hash,
                    confirmations_json: None,
                    client_request_id: client_request_id.as_deref(),
                    requested_at: &now,
                },
            )
            .map_err(map_write_error)?;
        }
        to_value(ActiveRunPrepareResult {
            approval_id,
            payload,
        })
    }

    pub(crate) fn cmd_run_get(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ActiveRunIdParams = parse_params(params)?;
        let run_id = p.run_id.trim();
        if run_id.is_empty() {
            return Err(ApiError::param("run_id", "run_id must not be empty"));
        }
        to_value(self.active_run_detail(run_id)?)
    }

    pub(crate) fn cmd_run_list(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ActiveRunListParams = parse_params(params)?;
        let session_id = p.session_id.trim();
        if session_id.is_empty() {
            return Err(ApiError::param("session_id", "session_id must not be empty"));
        }
        let conn = self.db.conn();
        if sessions::get(&conn, session_id).map_err(map_store_error)?.is_none() {
            return Err(crate::engine::session_not_found(session_id));
        }
        let rows = active_repo::list_runs_for_session(&conn, session_id).map_err(map_store_error)?;
        let runs = rows.iter().map(run_dto).collect::<Result<Vec<_>, _>>()?;
        drop(conn);
        to_value(ActiveRunListResult { runs })
    }

    pub(crate) fn cmd_run_stop(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ActiveRunIdParams = parse_params(params)?;
        let run_id = p.run_id.trim();
        if run_id.is_empty() {
            return Err(ApiError::param("run_id", "run_id must not be empty"));
        }
        let row = {
            let conn = self.db.conn();
            active_repo::get_run(&conn, run_id)
                .map_err(map_store_error)?
                .ok_or_else(|| active_run_not_found(run_id))?
        };
        if row.status == ActiveRunStatus::Running.as_str() {
            // Signal the live task first so it stops before the next request.
            if let Some(token) = self
                .active_running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(run_id)
                .cloned()
            {
                token.cancel();
            }
            let now = now_utc();
            let changed = {
                let conn = self.db.conn();
                active_repo::mark_stopped(&conn, run_id, STOP_STOPPED_BY_USER, &now).map_err(map_write_error)?
            };
            if changed {
                self.emit(Event::ActiveUpdated(ActiveUpdatedEvent {
                    run_id: run_id.to_string(),
                    status: ActiveRunStatus::Stopped,
                }));
            }
        }
        to_value(self.active_run_detail(run_id)?)
    }

    /// Called by `runtime.stopAll`: cancels and marks every live active run stopped.
    pub(crate) fn stop_all_active_runs(&self) -> Result<Vec<String>, ApiError> {
        let runs: Vec<(String, Arc<CancellationToken>)> = {
            let map = self.active_running.lock().unwrap_or_else(|e| e.into_inner());
            let mut items: Vec<(String, Arc<CancellationToken>)> = map
                .iter()
                .map(|(id, token)| (id.clone(), token.clone()))
                .collect();
            items.sort_by(|a, b| a.0.cmp(&b.0));
            items
        };
        let now = now_utc();
        let mut stopped: Vec<String> = Vec::new();
        for (run_id, token) in &runs {
            token.cancel();
            let changed = {
                let conn = self.db.conn();
                active_repo::mark_stopped(&conn, run_id, STOP_STOPPED_BY_USER, &now).map_err(map_write_error)?
            };
            if changed {
                stopped.push(run_id.clone());
            }
        }
        for run_id in &stopped {
            self.emit(Event::ActiveUpdated(ActiveUpdatedEvent {
                run_id: run_id.clone(),
                status: ActiveRunStatus::Stopped,
            }));
        }
        Ok(stopped)
    }

    pub(crate) fn active_run_detail(&self, run_id: &str) -> Result<ActiveRunDetail, ApiError> {
        let conn = self.db.conn();
        let row = active_repo::get_run(&conn, run_id)
            .map_err(map_store_error)?
            .ok_or_else(|| active_run_not_found(run_id))?;
        let auth_row = active_repo::get_authorization_by_id(&conn, &row.authorization_id)
            .map_err(map_store_error)?
            .ok_or_else(|| ApiError::internal("authorization row of the run is missing"))?;
        let views = active_repo::evidence_for_run(&conn, run_id).map_err(map_store_error)?;
        let mut findings_out: Vec<ActiveRunFinding> = Vec::with_capacity(views.len());
        for view in &views {
            let finding = findings::get(&conn, &view.finding_id)
                .map_err(map_store_error)?
                .ok_or_else(|| ApiError::internal("finding of active evidence is missing"))?;
            let url = view.url.clone().unwrap_or_default();
            findings_out.push(ActiveRunFinding {
                finding_id: finding.id.clone(),
                rule_id: finding.rule_id.clone().unwrap_or_default(),
                title: finding.title.clone(),
                severity: finding.severity,
                origin: finding.origin,
                status: finding.status,
                url,
                evidence: evidence_dto(view)?,
            });
        }
        Ok(ActiveRunDetail {
            run: run_dto(&row)?,
            authorization: authorization_dto(&auth_row)?,
            findings: findings_out,
        })
    }

    /// Approval-time execution of an `active_run` approval (§5.3): re-validates
    /// the authorization/scope, checks connectivity, creates the run row in the
    /// same transaction that consumes the approval, and starts the run thread.
    pub(crate) fn approve_active_run(
        &self,
        approval: &ApprovalRow,
        payload: &Value,
        now: &str,
    ) -> Result<String, ApiError> {
        let payload: ActiveRunApprovalPayload = serde_json::from_value(payload.clone())
            .map_err(|e| ApiError::internal(format!("active_run approval payload invalid: {e}")))?;
        let session_id = approval
            .session_id
            .clone()
            .ok_or_else(|| ApiError::internal("active_run approval has no session"))?;
        let workspace = {
            let conn = self.db.conn();
            let Some(session) = sessions::get(&conn, &session_id).map_err(map_store_error)? else {
                return Err(self.invalidate_active_approval(approval, now, "session_missing"));
            };
            let Some(workspace) = duyarga_store::repos::workspaces::get(&conn, &session.workspace_id)
                .map_err(map_store_error)?
            else {
                return Err(self.invalidate_active_approval(approval, now, "workspace_missing"));
            };
            workspace
        };
        // Re-validate the written authorization: still exists and same scope.
        let auth_row = {
            let conn = self.db.conn();
            active_repo::get_authorization(&conn, &workspace.id).map_err(map_store_error)?
        };
        let invalid_reason = match &auth_row {
            None => Some("authorization_missing"),
            Some(a) if a.id != payload.authorization_id => Some("authorization_id_changed"),
            Some(a) if a.scope_hash != payload.scope_hash => Some("scope_changed"),
            Some(a) if a.statement_version != payload.statement_version => Some("statement_version_changed"),
            Some(_) => None,
        };
        if let Some(reason) = invalid_reason {
            return Err(self.invalidate_active_approval(approval, now, reason));
        }
        if !self.active_is_online() {
            return Err(active_offline_error());
        }
        let payload_targets = active_scope::targets_from_json(
            &serde_json::to_string(&payload.targets).map_err(|e| ApiError::internal(e.to_string()))?,
        )
        .map_err(map_active_scope_error)?;
        let check_classes_json =
            serde_json::to_string(&payload.check_classes).map_err(|e| ApiError::internal(e.to_string()))?;
        let protected_paths_json =
            serde_json::to_string(&payload.protected_paths).map_err(|e| ApiError::internal(e.to_string()))?;
        let reflection_probes_json =
            serde_json::to_string(&payload.reflection_probes).map_err(|e| ApiError::internal(e.to_string()))?;
        let run_id = approval.subject_id.clone();
        let consumed = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                let changed = approvals::mark_approved(tx, &approval.id, now, LOCAL_USER, None)?;
                if !changed {
                    return Ok(false);
                }
                active_repo::insert_run(
                    tx,
                    &NewActiveRunRow {
                        id: &run_id,
                        session_id: &session_id,
                        workspace_id: &workspace.id,
                        authorization_id: &payload.authorization_id,
                        approval_id: &approval.id,
                        scope_hash: &payload.scope_hash,
                        check_classes_json: &check_classes_json,
                        budget_requests: payload.budget_requests,
                        rate_limit_per_sec: payload.rate_limit_per_sec,
                        protected_paths_json: &protected_paths_json,
                        reflection_probes_json: &reflection_probes_json,
                        started_at: now,
                    },
                )?;
                let result_json = json!({ "active_run_id": run_id }).to_string();
                approvals::mark_executed(tx, &approval.id, now, &result_json)?;
                Ok(true)
            })
            .map_err(map_write_error)?
        };
        if !consumed {
            let current = {
                let conn = self.db.conn();
                approvals::get(&conn, &approval.id).map_err(map_store_error)?
            }
            .ok_or_else(|| crate::engine::approval_not_found(&approval.id))?;
            return Err(approval_already_decided(&current));
        }

        // Start the run on a background thread with an Arc snapshot of what it needs.
        let plan = RunPlan {
            run_id: run_id.clone(),
            targets: payload_targets,
            check_classes: payload.check_classes.clone(),
            budget_requests: payload.budget_requests,
            rate_limit_per_sec: payload.rate_limit_per_sec,
            protected_paths: payload.protected_paths.clone(),
            reflection_probes: payload
                .reflection_probes
                .iter()
                .map(|p| ReflectionProbeSpec {
                    path: p.path.clone(),
                    param: p.param.clone(),
                })
                .collect(),
        };
        let cancel = Arc::new(CancellationToken::new());
        {
            self.active_running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(run_id.clone(), cancel.clone());
        }
        let sink_ctx = Arc::new(CoreRunSink {
            run_id: run_id.clone(),
            session_id: session_id.clone(),
            workspace_id: workspace.id.clone(),
            budget_requests: payload.budget_requests,
            db: self.db.clone(),
            events: self.sink.clone(),
            rules: self.rules_snapshot(),
            request_ids: Mutex::new(HashMap::new()),
            findings_inserted: AtomicU32::new(0),
            error: Mutex::new(None),
        });
        self.emit(Event::ActiveUpdated(ActiveUpdatedEvent {
            run_id: run_id.clone(),
            status: ActiveRunStatus::Running,
        }));
        let runtime = self.active_runtime.clone();
        let db = self.db.clone();
        let events = self.sink.clone();
        let running = self.active_running.clone();
        let ctx_for_thread = sink_ctx.clone();
        let cancel_for_thread = cancel.clone();
        let run_id_for_thread = run_id.clone();
        let spawn_result = std::thread::Builder::new()
            .name(format!("active-run-{}", &run_id[..8.min(run_id.len())]))
            .spawn(move || {
                let client = ScopedClient::new(
                    plan.targets.clone(),
                    runtime.resolver.clone(),
                    runtime.transport.clone(),
                );
                let deps = RunDeps {
                    client: &client,
                    tls: runtime.tls.as_ref(),
                    clock: runtime.clock.as_ref(),
                    sleeper: runtime.sleeper.as_ref(),
                    cancel: &cancel_for_thread,
                    sink: ctx_for_thread.as_ref(),
                };
                let outcome = active_engine::execute_run(&plan, deps);
                finalize_run(&db, &events, &running, &ctx_for_thread, &outcome);
            });
        if spawn_result.is_err() {
            self.active_running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&run_id_for_thread);
            {
                let conn = self.db.conn();
                let _ = active_repo::finish_run(&conn, &run_id_for_thread, "failed", Some("spawn_failed"), &now_utc());
            }
            self.emit(Event::ActiveUpdated(ActiveUpdatedEvent {
                run_id: run_id_for_thread,
                status: ActiveRunStatus::Failed,
            }));
        }
        Ok(run_id)
    }

    fn invalidate_active_approval(&self, approval: &ApprovalRow, now: &str, reason: &str) -> ApiError {
        {
            let conn = self.db.conn();
            let _ = approvals::invalidate(&conn, &approval.id, now, reason);
        }
        ApiError::with_details(
            ErrorCode::ApprovalContextChanged,
            "The active test authorization changed after the run was prepared; the approval was invalidated.",
            json!({
                "approval_id": approval.id,
                "reason": reason,
                "retryable": true,
            }),
        )
    }
}

/// Dependencies of the active-testing pipeline (production defaults; tests
/// inject fake transport, resolver, TLS prober, clock, sleeper and connectivity).
pub struct ActiveRuntime {
    pub resolver: Arc<dyn duyarga_active::transport::Resolver>,
    pub transport: Arc<dyn duyarga_active::transport::ScopedTransport>,
    pub tls: Arc<dyn duyarga_active::tls::TlsProber>,
    pub clock: Arc<dyn duyarga_active::rate::Clock>,
    pub sleeper: Arc<dyn duyarga_active::rate::Sleeper>,
    pub connectivity: Arc<dyn Connectivity>,
}

impl ActiveRuntime {
    pub fn production() -> Self {
        Self {
            resolver: Arc::new(duyarga_active::transport::SystemResolver),
            transport: Arc::new(duyarga_active::transport::ReqwestScopedTransport::new()),
            tls: Arc::new(duyarga_active::tls::RustlsTlsProber::new()),
            clock: Arc::new(duyarga_active::rate::SystemClock),
            sleeper: Arc::new(duyarga_active::rate::ThreadSleeper),
            connectivity: Arc::new(duyarga_active::AlwaysOnline),
        }
    }
}

impl Default for ActiveRuntime {
    fn default() -> Self {
        Self::production()
    }
}
