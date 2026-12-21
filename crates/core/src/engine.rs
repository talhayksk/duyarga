//! The engine: opens storage + embedded knowledge/rule packs, dispatches
//! commands by method name and wraps results in the contract envelope.

use crate::mapping::*;
use crate::settings;
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{Event, EventSink};
use duyarga_contract::vocab::ConsentKind;
use duyarga_contract::{Request, Response, CONTRACT_VERSION, PRIVACY_TEXT_ID, PRIVACY_TEXT_VERSION};
use duyarga_knowledge::kb::Kb;
use duyarga_knowledge::seed::{parse_seed_rulepacks, KB_SEED_BYTES, KB_SEED_VERSION, RULE_PACKS};
use duyarga_scan::rules::RuleEngine;
use duyarga_store::repos::{consents, findings, kb as kb_repo, scans, sessions, settings as settings_repo, workspaces};
use duyarga_store::rows::*;
use duyarga_store::{Database, StoreError, StoreErrorKind};
use serde::de::DeserializeOwned;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// UTC ISO-8601 with millisecond precision: `2026-12-21T14:36:05.123Z`.
pub fn now_utc() -> String {
    chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

pub fn new_id() -> String {
    Uuid::now_v7().to_string()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Parses command params; missing/null params behave like an empty object.
/// Any other non-object params value is rejected as `INVALID_PARAMS` (even for
/// commands whose parameter struct would accept an empty sequence).
pub(crate) fn parse_params<T: DeserializeOwned>(params: Value) -> Result<T, ApiError> {
    let value = match params {
        Value::Null => Value::Object(Map::new()),
        Value::Object(_) => params,
        _ => {
            return Err(ApiError::param(
                "params",
                "params must be a JSON object (or null for commands without parameters)",
            ));
        }
    };
    serde_json::from_value(value).map_err(|e| ApiError::param("params", e.to_string()))
}

fn to_value<T: serde::Serialize>(value: T) -> Result<Value, ApiError> {
    serde_json::to_value(value).map_err(|e| ApiError::internal(e.to_string()))
}

fn map_cursor_error(err: StoreError) -> ApiError {
    if err.kind == StoreErrorKind::InvalidData {
        ApiError::param("cursor", err.message)
    } else {
        map_store_error(err)
    }
}

fn session_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::SessionNotFound,
        format!("No session with id {id}"),
        json!({ "session_id": id }),
    )
}

fn finding_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::FindingNotFound,
        format!("No finding with id {id}"),
        json!({ "finding_id": id }),
    )
}

pub struct Engine {
    pub(crate) db: Database,
    pub(crate) kb: Kb,
    pub(crate) rules: RuleEngine,
    pub(crate) sink: Arc<dyn EventSink>,
    pub(crate) app_version: String,
    pub(crate) platform: String,
    /// Cancel flags of scans currently executing in this process.
    pub(crate) running: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub(crate) kb_db_path: PathBuf,
}

impl Engine {
    /// Opens the data directory: materialises the embedded seed KB, opens/migrates
    /// `duyarga.db`, registers the seed KB snapshot and rule packs, recovers
    /// interrupted scans. Everything happens offline.
    pub fn open(data_dir: &Path, sink: Arc<dyn EventSink>) -> Result<Engine, ApiError> {
        std::fs::create_dir_all(data_dir).map_err(|e| {
            ApiError::new(
                ErrorCode::DbError,
                format!("cannot create data directory {}: {e}", data_dir.display()),
            )
        })?;

        let packs = parse_seed_rulepacks().map_err(map_knowledge_error)?;
        let rules = RuleEngine::compile(&packs);

        // Materialise the bundled seed KB under <data>/kb/seed/<version>/kb.db.
        let kb_path = data_dir
            .join("kb")
            .join("seed")
            .join(KB_SEED_VERSION)
            .join("kb.db");
        let needs_write = match std::fs::read(&kb_path) {
            Ok(existing) => existing != KB_SEED_BYTES,
            Err(_) => true,
        };
        if needs_write {
            if let Some(parent) = kb_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    ApiError::new(ErrorCode::KbUnavailable, format!("cannot create kb directory: {e}"))
                })?;
            }
            std::fs::write(&kb_path, KB_SEED_BYTES).map_err(|e| {
                ApiError::new(ErrorCode::KbUnavailable, format!("cannot write seed kb.db: {e}"))
            })?;
        }
        let kb = Kb::open_readonly(&kb_path).map_err(map_knowledge_error)?;
        if kb.version() != KB_SEED_VERSION {
            return Err(ApiError::new(
                ErrorCode::KbUnavailable,
                format!(
                    "seed kb.db version {} does not match the embedded version {KB_SEED_VERSION}",
                    kb.version()
                ),
            ));
        }

        let now = now_utc();
        let db = Database::open(&data_dir.join("duyarga.db"), &now).map_err(map_store_error)?;

        {
            let conn = db.conn();
            let existing = kb_repo::get_active_snapshot(&conn).map_err(map_store_error)?;
            let id = existing
                .as_ref()
                .filter(|s| s.version == kb.version())
                .map(|s| s.id.clone())
                .unwrap_or_else(new_id);
            let meta = kb.meta();
            let snapshot = KbSnapshotRow {
                id,
                version: kb.version().to_string(),
                built_at: meta.built_at.clone(),
                activated_at: Some(now.clone()),
                state: "active".into(),
                origin: "bundled_seed".into(),
                source_manifest_json: meta.sources_json.clone(),
                ecosystems_json: serde_json::to_string(&meta.ecosystems)
                    .unwrap_or_else(|_| "[]".to_string()),
                counts_json: meta.counts_json.clone(),
                manifest_sha256: sha256_hex(KB_SEED_BYTES),
                signature_status: "bundled_seed".into(),
                db_path: format!("kb/seed/{}/kb.db", kb.version()),
            };
            kb_repo::upsert_snapshot(&conn, &snapshot).map_err(map_write_error)?;

            let existing_packs = kb_repo::list_active_rule_packs(&conn).map_err(map_store_error)?;
            for embedded in RULE_PACKS {
                let Some(pack) = packs.iter().find(|p| p.pack_id == embedded.name) else {
                    continue;
                };
                let existing_id = existing_packs
                    .iter()
                    .find(|r| r.pack_id == pack.pack_id && r.version == pack.version)
                    .map(|r| r.id.clone())
                    .unwrap_or_else(new_id);
                let row = RulePackRow {
                    id: existing_id,
                    pack_id: pack.pack_id.clone(),
                    version: pack.version.clone(),
                    language: pack.language.clone(),
                    engine_min_version: pack.engine_min_version.clone(),
                    rule_count: pack.rules.len() as u32,
                    sha256: sha256_hex(embedded.json.as_bytes()),
                    signature_status: "bundled_seed".into(),
                    signer_key_id: None,
                    installed_at: now.clone(),
                    activated_at: Some(now.clone()),
                    state: "active".into(),
                };
                kb_repo::upsert_rule_pack(&conn, &row).map_err(map_write_error)?;
            }

            scans::recover_interrupted(&conn, &now).map_err(map_store_error)?;
        }

        Ok(Engine {
            db,
            kb,
            rules,
            sink,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            platform: std::env::consts::OS.to_string(),
            running: Mutex::new(HashMap::new()),
            kb_db_path: kb_path,
        })
    }

    pub fn schema_version(&self) -> u32 {
        self.db.schema_version()
    }

    pub fn kb_db_path(&self) -> &Path {
        &self.kb_db_path
    }

    pub fn rule_engine(&self) -> &RuleEngine {
        &self.rules
    }

    pub fn kb(&self) -> &Kb {
        &self.kb
    }

    pub(crate) fn emit(&self, event: Event) {
        self.sink.emit(&event);
    }

    /// Parses a raw request envelope JSON and returns the raw response envelope.
    pub fn handle_json(&self, request_json: &str) -> String {
        let response = match serde_json::from_str::<Request>(request_json) {
            Ok(req) => self.handle_request(req),
            Err(e) => Response::err(
                "",
                ApiError::new(
                    ErrorCode::InvalidRequest,
                    format!("Malformed request envelope: {e}"),
                ),
            ),
        };
        serde_json::to_string(&response).unwrap_or_else(|e| {
            format!(
                r#"{{"id":"","error":{{"code":"INTERNAL_ERROR","message":"{}"}}}}"#,
                e.to_string().replace('"', "'")
            )
        })
    }

    pub fn handle_request(&self, req: Request) -> Response {
        match self.dispatch(&req.method, req.params) {
            Ok(result) => Response::ok(req.id, result),
            Err(err) => Response::err(req.id, err),
        }
    }

    /// Convenience for tests: a request with a fixed correlation id.
    pub fn call(&self, method: &str, params: Value) -> Response {
        self.handle_request(Request::new("test-request", method, params))
    }

    pub fn dispatch(&self, method: &str, params: Value) -> Result<Value, ApiError> {
        // The envelope contract (architecture §5.1) types `params` as a JSON
        // object (null is accepted as an empty object). Commands that ignore
        // their params must not silently accept arrays or scalars either.
        if !params.is_null() && !params.is_object() {
            return Err(ApiError::param(
                "params",
                "params must be a JSON object (or null for commands without parameters)",
            ));
        }
        match method {
            "app.info" => to_value(self.cmd_app_info()),
            "app.bootstrap" => to_value(self.cmd_app_bootstrap()?),
            "consents.list" => to_value(self.cmd_consents_list()?),
            "consents.grant" => to_value(self.cmd_consents_grant(params)?),
            "consents.revoke" => to_value(self.cmd_consents_revoke(params)?),
            "workspace.detect" => to_value(self.cmd_workspace_detect(params)?),
            "workspace.choose" => to_value(self.cmd_workspace_choose(params)?),
            "workspace.setActive" => to_value(self.cmd_workspace_set_active(params)?),
            "workspace.getActive" => to_value(self.cmd_workspace_get_active()?),
            "settings.get" => to_value(self.cmd_settings_get(params)?),
            "settings.set" => to_value(self.cmd_settings_set(params)?),
            "settings.setMany" => to_value(self.cmd_settings_set_many(params)?),
            "kb.status" => to_value(self.kb_status()?),
            "scan.start" => self.cmd_scan_start(params),
            "scan.cancel" => self.cmd_scan_cancel(params),
            "scan.get" => self.cmd_scan_get(params),
            "scan.summary" => self.cmd_scan_get(params),
            "scan.list" => self.cmd_scan_list(params),
            "findings.list" => to_value(self.cmd_findings_list(params)?),
            "findings.get" => to_value(self.cmd_findings_get(params)?),
            "findings.counts" => to_value(self.cmd_findings_counts(params)?),
            "runtime.stopAll" => self.cmd_runtime_stop_all(),
            other => Err(ApiError::with_details(
                ErrorCode::UnknownMethod,
                format!("Unknown method: {other}"),
                json!({ "method": other }),
            )),
        }
    }

    // -----------------------------------------------------------------------
    // consent gate & shared lookups
    // -----------------------------------------------------------------------

    /// Fails with `CONSENT_REQUIRED` until the privacy onboarding consent has
    /// been granted. No workspace, scan or finding command runs before that.
    pub(crate) fn require_privacy_consent(&self) -> Result<Option<Consent>, ApiError> {
        let conn = self.db.conn();
        let row = consents::latest_granted(&conn, ConsentKind::PrivacyOnboarding)
            .map_err(map_store_error)?;
        match row {
            Some(r) => Ok(Some(r.to_contract())),
            None => Err(ApiError::with_details(
                ErrorCode::ConsentRequired,
                "Privacy onboarding consent has not been granted.",
                json!({ "consent_kind": "privacy_onboarding" }),
            )),
        }
    }

    pub(crate) fn active_workspace_row(&self) -> Result<Option<WorkspaceRow>, ApiError> {
        let conn = self.db.conn();
        let Some(value) = settings_repo::get(&conn, settings::ACTIVE_WORKSPACE_KEY)
            .map_err(map_store_error)?
        else {
            return Ok(None);
        };
        let Some(id) = value.as_str() else {
            return Ok(None);
        };
        workspaces::get(&conn, id).map_err(map_store_error)
    }

    pub(crate) fn kb_status(&self) -> Result<KbStatus, ApiError> {
        let packs = {
            let conn = self.db.conn();
            kb_repo::list_active_rule_packs(&conn).map_err(map_store_error)?
        };
        let meta = self.kb.meta();
        Ok(KbStatus {
            active_version: meta.version.clone(),
            built_at: meta.built_at.clone(),
            origin: "bundled_seed".into(),
            signature_status: "bundled_seed".into(),
            source_label: meta.source_label.clone(),
            ecosystems: meta.ecosystems.clone(),
            counts: KbCounts {
                advisories: meta.counts.advisories,
                kev: meta.counts.kev,
                epss: meta.counts.epss,
            },
            rule_packs: packs.iter().map(|p| p.to_contract()).collect(),
        })
    }

    // -----------------------------------------------------------------------
    // app.*
    // -----------------------------------------------------------------------

    fn cmd_app_info(&self) -> AppInfo {
        AppInfo {
            app_version: self.app_version.clone(),
            contract_version: CONTRACT_VERSION,
            db_schema: self.db.schema_version(),
            platform: self.platform.clone(),
        }
    }

    fn cmd_app_bootstrap(&self) -> Result<AppBootstrap, ApiError> {
        let (consent, active) = {
            let conn = self.db.conn();
            let consent = consents::latest_granted(&conn, ConsentKind::PrivacyOnboarding)
                .map_err(map_store_error)?
                .map(|r| r.to_contract());
            let active = match settings_repo::get(&conn, settings::ACTIVE_WORKSPACE_KEY)
                .map_err(map_store_error)?
            {
                Some(Value::String(id)) => {
                    workspaces::get(&conn, &id).map_err(map_store_error)?.map(|w| w.to_contract())
                }
                _ => None,
            };
            (consent, active)
        };
        Ok(AppBootstrap {
            app: self.cmd_app_info(),
            consent_required: consent.is_none(),
            privacy_consent: consent,
            active_workspace: active,
            kb: self.kb_status()?,
            ai: AiSummary {
                connected: false,
                provider: None,
            },
            d: DSummary {
                state: "disabled".into(),
                available: false,
                reason_code: "device_level_disabled_by_default".into(),
            },
            privacy_text_id: PRIVACY_TEXT_ID.to_string(),
            privacy_text_version: PRIVACY_TEXT_VERSION.to_string(),
        })
    }

    // -----------------------------------------------------------------------
    // consents.*
    // -----------------------------------------------------------------------

    fn cmd_consents_list(&self) -> Result<ConsentsListResult, ApiError> {
        let conn = self.db.conn();
        let rows = consents::list(&conn).map_err(map_store_error)?;
        Ok(ConsentsListResult {
            items: rows.iter().map(|r| r.to_contract()).collect(),
        })
    }

    fn cmd_consents_grant(&self, params: Value) -> Result<Consent, ApiError> {
        let p: ConsentGrantParams = parse_params(params)?;
        let text_id = p.text_id.trim();
        let text_version = p.text_version.trim();
        let text_sha256 = p.text_sha256.trim().to_ascii_lowercase();
        let subject_label = p.subject_label.trim();
        if p.text_id.trim().is_empty() {
            return Err(ApiError::param("text_id", "text_id must not be empty"));
        }
        if text_version.is_empty() {
            return Err(ApiError::param("text_version", "text_version must not be empty"));
        }
        if text_sha256.len() != 64 || !text_sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(ApiError::param(
                "text_sha256",
                "text_sha256 must be a 64-character hex SHA-256 digest",
            ));
        }
        if subject_label.is_empty() || subject_label.chars().count() > 200 {
            return Err(ApiError::param(
                "subject_label",
                "subject_label must be between 1 and 200 characters",
            ));
        }

        let conn = self.db.conn();
        if let Some(existing) = consents::find_active(&conn, p.kind, text_id, text_version)
            .map_err(map_store_error)?
        {
            return Ok(existing.to_contract());
        }
        let now = now_utc();
        let new = consents::NewConsent {
            id: &new_id(),
            kind: p.kind,
            text_id,
            text_version,
            text_sha256: &text_sha256,
            subject_label,
            granted_at: &now,
            related_session_id: None,
        };
        consents::insert(&conn, &new).map_err(map_write_error)?;
        let row = consents::get(&conn, new.id)
            .map_err(map_store_error)?
            .ok_or_else(|| ApiError::internal("consent row vanished after insert"))?;
        Ok(row.to_contract())
    }

    fn cmd_consents_revoke(&self, params: Value) -> Result<Consent, ApiError> {
        let p: ConsentRevokeParams = parse_params(params)?;
        let conn = self.db.conn();
        let row = consents::get(&conn, &p.id).map_err(map_store_error)?.ok_or_else(|| {
            ApiError::with_details(
                ErrorCode::ConsentNotFound,
                format!("No consent with id {}", p.id),
                json!({ "consent_id": p.id }),
            )
        })?;
        if row.granted {
            let now = now_utc();
            consents::revoke(&conn, &p.id, &now).map_err(map_write_error)?;
        }
        let updated = consents::get(&conn, &p.id)
            .map_err(map_store_error)?
            .ok_or_else(|| ApiError::internal("consent row vanished after revoke"))?;
        Ok(updated.to_contract())
    }

    // -----------------------------------------------------------------------
    // workspace.*
    // -----------------------------------------------------------------------

    fn cmd_workspace_detect(&self, params: Value) -> Result<WorkspaceDetection, ApiError> {
        self.require_privacy_consent()?;
        let p: WorkspacePathParams = parse_params(params)?;
        let path = p.path.trim();
        if path.is_empty() {
            return Err(ApiError::param("path", "path must not be empty"));
        }
        let mut detection =
            duyarga_scan::detect::detect(Path::new(path)).map_err(map_scan_error)?;
        let conn = self.db.conn();
        if let Some(row) = workspaces::get_by_path(&conn, &detection.path).map_err(map_store_error)? {
            detection.saved_workspace_id = Some(row.id);
        }
        Ok(detection)
    }

    fn cmd_workspace_choose(&self, params: Value) -> Result<WorkspaceChooseResult, ApiError> {
        self.require_privacy_consent()?;
        let p: WorkspacePathParams = parse_params(params)?;
        let path = p.path.trim();
        if path.is_empty() {
            return Err(ApiError::param("path", "path must not be empty"));
        }
        let mut detection =
            duyarga_scan::detect::detect(Path::new(path)).map_err(map_scan_error)?;
        let now = now_utc();
        let conn = self.db.conn();
        let existing = workspaces::get_by_path(&conn, &detection.path).map_err(map_store_error)?;
        let row = match existing {
            Some(ex) => {
                let row = workspace_row_from_detection(&detection, ex.id, ex.created_at, &now);
                workspaces::update(&conn, &row).map_err(map_write_error)?;
                row
            }
            None => {
                let row = workspace_row_from_detection(&detection, new_id(), now.clone(), &now);
                workspaces::insert(&conn, &row).map_err(map_write_error)?;
                row
            }
        };
        settings_repo::set(&conn, settings::ACTIVE_WORKSPACE_KEY, &json!(row.id), &now)
            .map_err(map_write_error)?;
        detection.saved_workspace_id = Some(row.id.clone());
        Ok(WorkspaceChooseResult {
            workspace: row.to_contract(),
            detection,
        })
    }

    fn cmd_workspace_set_active(&self, params: Value) -> Result<Workspace, ApiError> {
        self.require_privacy_consent()?;
        let p: WorkspaceSetActiveParams = parse_params(params)?;
        let now = now_utc();
        let conn = self.db.conn();
        let mut row = workspaces::get(&conn, &p.id).map_err(map_store_error)?.ok_or_else(|| {
            ApiError::with_details(
                ErrorCode::WorkspaceNotFound,
                format!("No workspace with id {}", p.id),
                json!({ "workspace_id": p.id }),
            )
        })?;
        row.last_opened_at = Some(now.clone());
        row.updated_at = now.clone();
        workspaces::update(&conn, &row).map_err(map_write_error)?;
        settings_repo::set(&conn, settings::ACTIVE_WORKSPACE_KEY, &json!(row.id), &now)
            .map_err(map_write_error)?;
        Ok(row.to_contract())
    }

    fn cmd_workspace_get_active(&self) -> Result<WorkspaceGetActiveResult, ApiError> {
        self.require_privacy_consent()?;
        let row = self.active_workspace_row()?;
        Ok(WorkspaceGetActiveResult {
            workspace: row.map(|r| r.to_contract()),
        })
    }

    // -----------------------------------------------------------------------
    // settings.*
    // -----------------------------------------------------------------------

    fn cmd_settings_get(&self, params: Value) -> Result<SettingsGetResult, ApiError> {
        let p: SettingsGetParams = parse_params(params)?;
        let conn = self.db.conn();
        let stored = settings_repo::get_all(&conn).map_err(map_store_error)?;
        let defaults = settings::defaults();
        let mut values = Map::new();
        match p.keys {
            Some(keys) => {
                for key in keys {
                    if !settings::is_known(&key) {
                        return Err(ApiError::with_details(
                            ErrorCode::SettingUnknown,
                            format!("Unknown setting key: {key}"),
                            json!({ "key": key }),
                        ));
                    }
                    let value = stored
                        .get(&key)
                        .cloned()
                        .or_else(|| defaults.iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone()))
                        .unwrap_or(Value::Null);
                    values.insert(key, value);
                }
            }
            None => {
                for (key, default) in &defaults {
                    let value = stored.get(*key).cloned().unwrap_or_else(|| default.clone());
                    values.insert((*key).to_string(), value);
                }
            }
        }
        Ok(SettingsGetResult { values })
    }

    fn cmd_settings_set(&self, params: Value) -> Result<SettingsSetResult, ApiError> {
        let p: SettingsSetParams = parse_params(params)?;
        settings::validate_setting(&p.key, &p.value)?;
        let now = now_utc();
        let conn = self.db.conn();
        settings_repo::set(&conn, &p.key, &p.value, &now).map_err(map_write_error)?;
        Ok(SettingsSetResult {
            key: p.key,
            value: p.value,
            updated_at: now,
        })
    }

    fn cmd_settings_set_many(&self, params: Value) -> Result<SettingsSetManyResult, ApiError> {
        let p: SettingsSetManyParams = parse_params(params)?;
        for (key, value) in &p.values {
            settings::validate_setting(key, value)?;
        }
        let now = now_utc();
        let conn = self.db.conn();
        let mut keys: Vec<String> = p.values.keys().cloned().collect();
        keys.sort();
        for (key, value) in &p.values {
            settings_repo::set(&conn, key, value, &now).map_err(map_write_error)?;
        }
        Ok(SettingsSetManyResult {
            keys,
            updated_at: now,
        })
    }

    // -----------------------------------------------------------------------
    // findings.*
    // -----------------------------------------------------------------------

    fn cmd_findings_list(&self, params: Value) -> Result<FindingsListResult, ApiError> {
        self.require_privacy_consent()?;
        let p: FindingsListParams = parse_params(params)?;
        if let Some(sort) = &p.sort {
            if sort != "severity_rank:desc" {
                return Err(ApiError::param(
                    "sort",
                    "only 'severity_rank:desc' is supported in this build",
                ));
            }
        }
        let conn = self.db.conn();
        if sessions::get(&conn, &p.session_id).map_err(map_store_error)?.is_none() {
            return Err(session_not_found(&p.session_id));
        }
        let filter = p.filter.unwrap_or_default();
        let query = findings::FindingQuery {
            session_id: p.session_id.clone(),
            severity: filter.severity.unwrap_or_default(),
            origin: filter.origin.unwrap_or_default(),
            status: filter.status.unwrap_or_default(),
            file: filter.file,
        };
        let page = findings::list(&conn, &query, p.cursor.as_deref(), p.limit).map_err(map_cursor_error)?;
        let items = page
            .rows
            .iter()
            .map(finding_row_to_item)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(FindingsListResult {
            items,
            next_cursor: page.next_cursor,
            total: page.total,
        })
    }

    fn cmd_findings_get(&self, params: Value) -> Result<FindingDetail, ApiError> {
        self.require_privacy_consent()?;
        let p: FindingsGetParams = parse_params(params)?;
        let conn = self.db.conn();
        let row = findings::get(&conn, &p.finding_id)
            .map_err(map_store_error)?
            .ok_or_else(|| finding_not_found(&p.finding_id))?;
        finding_row_to_detail(&row)
    }

    fn cmd_findings_counts(&self, params: Value) -> Result<FindingsCounts, ApiError> {
        self.require_privacy_consent()?;
        let p: FindingsCountsParams = parse_params(params)?;
        let conn = self.db.conn();
        if sessions::get(&conn, &p.session_id).map_err(map_store_error)?.is_none() {
            return Err(session_not_found(&p.session_id));
        }
        let counts = findings::counts(&conn, &p.session_id).map_err(map_store_error)?;
        Ok(FindingsCounts {
            total: counts.total,
            by_status: counts.by_status,
            by_severity: counts.by_severity,
            by_origin: counts.by_origin,
        })
    }
}

fn workspace_row_from_detection(
    detection: &WorkspaceDetection,
    id: String,
    created_at: String,
    now: &str,
) -> WorkspaceRow {
    let dotnet_tfm = detection
        .dotnet
        .as_ref()
        .map(|d| d.tfms.join(";"))
        .filter(|s| !s.is_empty());
    let dotnet_sdk_pin = detection.dotnet.as_ref().and_then(|d| d.sdk_pin.clone());
    let angular_version = detection
        .angular
        .as_ref()
        .and_then(|a| a.angular_version.clone());
    WorkspaceRow {
        id,
        name: detection.name.clone(),
        path: detection.path.clone(),
        kind: detection.kind,
        dotnet_tfm,
        dotnet_sdk_pin,
        angular_version,
        is_git_repo: detection.is_git_repo,
        git_remote_url: detection.git_remote_url.clone(),
        git_remote_provider: detection.git_remote_provider.clone(),
        git_default_branch: detection.git_default_branch.clone(),
        last_opened_at: Some(now.to_string()),
        created_at,
        updated_at: now.to_string(),
    }
}
