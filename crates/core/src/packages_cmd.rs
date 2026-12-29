//! Package inventory, advisories, approved updates and post-update AI fixes
//! (#18/#19/#20).
//!
//! * `packages.inventory.refresh` is read-only and AI-free: it extracts the
//!   .NET/Angular inventory (`duyarga_packages::inventory`), matches KB
//!   advisories, looks up latest versions (registry, offline KB fallback) and
//!   persists the snapshot to the session; it never writes a workspace file.
//! * `packages.prepareUpdate` → `approvals.decide` (kind `package_update`)
//!   runs the update in a background task: snapshot → deterministic dependency
//!   file edit → restore → build → existing tests → deterministic
//!   `updates.state` rule (skipped tests are never "verified").
//! * `packages.update.revert` needs no approval (it is the rollback point):
//!   it validates the post-update hashes and restores the snapshot.
//! * `packages.fix.prepareAi` → `ai.decide` → `fix.prepareApply` →
//!   `approvals.decide` (kind `update_fix_apply`) proposes, applies and
//!   re-verifies an AI fix for an `unverified` update; the update itself stays
//!   `unverified` and `fix.revert` / `packages.update.revert` stay separate.

use crate::ai_cmd::{
    ai_call_already_decided, build_provider_request, manifest_json_and_hash, parse_provider_ref,
};
use crate::approval_cmd::{approval_already_decided, approval_confirmations_json};
use crate::engine::{
    approval_not_found, new_id, normalize_client_request_id, now_utc, parse_params,
    session_not_found, to_value, Engine, LOCAL_USER,
};
use crate::mapping::{map_ai_error, map_store_error, map_write_error};
use crate::fix_cmd::rebuild_patch;
use crate::test_fix_cmd::load_session_workspace;
use crate::tests_cmd::{start_test_run_with, StartRunSpec, TestRuntime, TestRunEnv};
use duyarga_ai::context::{
    build_item, public_items, render_context, StoredContext, StoredItem, CONTEXT_SCHEMA,
};
use duyarga_ai::{local, ProviderRef};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{
    AiUpdatedEvent, Event, FindingsUpdatedEvent, FixUpdatedEvent, PackagesProgressEvent,
    PackagesUpdatedEvent,
};
use duyarga_contract::finding::DependencyInfo;
use duyarga_contract::vocab::{AiCallDecision, SessionStatus, TestFramework};
use duyarga_fix::proposal::parse_test_fix_proposal;
use duyarga_fix::{prepare_patch, FixErrorKind, StructuredProposal};
use duyarga_packages::advisory::{item_knowledge, match_advisories};
use duyarga_packages::edit::{edit_manifest, FileEdit};
use duyarga_packages::inventory::{extract, DotnetProbe, SdkGuidanceResult};
use duyarga_packages::proposal::propose;
use duyarga_packages::registry::{
    RegistryFetcher, ReqwestRegistryFetcher, UnavailableRegistryFetcher,
};
use duyarga_packages::runner::{
    PackageProcessRunner, SystemDotnetProbe, SystemPackageRunner, DEFAULT_BUILD_TIMEOUT_SECS,
    DEFAULT_RESTORE_TIMEOUT_SECS,
};
use duyarga_packages::version::{compare, normalize_target, update_type, UpdateType};
use duyarga_report::redact;
use duyarga_store::db::immediate_transaction;
use duyarga_contract::EventSink;
use duyarga_store::repos::packages::CompleteUpdate;
use duyarga_store::repos::{
    ai as ai_repo, approvals, findings, fixes as fixes_repo, packages as pkg_repo, sessions,
    snapshots, tests as tests_repo, workspaces,
};
use duyarga_store::rows::*;
use duyarga_store::Database;
use duyarga_testkit::angular::{discover_angular, resolve_angular_project, unsupported_project_error};
use duyarga_testkit::dotnet::discover_dotnet;
use duyarga_testkit::model::CancelToken as TestCancelToken;
use duyarga_wsops::diff::unified_diff;
use duyarga_wsops::path::MAX_EDIT_FILE_BYTES;
use duyarga_wsops::snapshot::{
    apply_writes, file_sha256, restore_snapshot, take_snapshot, verify_files, ManifestEntry,
    VerifyPhase,
};
use duyarga_wsops::read_text;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) const PACKAGE_SESSION_PREFIX: &str = "Paket oturumu";
pub(crate) const MAX_UPDATE_ITEMS: usize = 50;
const MAX_DIFF_CHARS: usize = 64 * 1024;
const MAX_ERROR_EXCERPT_CHARS: usize = 2000;
const MAX_MANIFEST_ITEM_CHARS: usize = 4096;
const MAX_FAILED_TESTS_IN_MANIFEST: usize = 20;
const MAX_FILE_WINDOWS: usize = 3;
const MAX_TEST_WAIT_SECS: u64 = 600;
const TEST_WAIT_POLL_MS: u64 = 5;

/// Injectable dependencies of the packages module. Production uses the real
/// blocking reqwest registry client, the `SystemPackageRunner` (`dotnet`/`npm`/`ng`)
/// and `SystemDotnetProbe` (`dotnet --list-sdks/--list-runtimes`); tests inject fakes.
pub struct PackageRuntime {
    pub registry: Arc<dyn RegistryFetcher>,
    pub runner: Arc<dyn PackageProcessRunner>,
    pub probe: Arc<dyn DotnetProbe>,
}

impl PackageRuntime {
    pub fn production() -> Self {
        let registry: Arc<dyn RegistryFetcher> = match ReqwestRegistryFetcher::new() {
            Ok(f) => Arc::new(f),
            Err(_) => Arc::new(UnavailableRegistryFetcher),
        };
        Self {
            registry,
            runner: Arc::new(SystemPackageRunner),
            probe: Arc::new(SystemDotnetProbe),
        }
    }
}

impl Default for PackageRuntime {
    fn default() -> Self {
        Self::production()
    }
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

fn inventory_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::InventoryNotFound,
        format!("No package inventory with id {id}"),
        json!({ "inventory_id": id }),
    )
}

fn update_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::UpdateNotFound,
        format!("No package update with id {id}"),
        json!({ "update_id": id }),
    )
}

fn update_invalid_state(update_id: &str, state: &str, action: &str, allowed: &[&str]) -> ApiError {
    ApiError::with_details(
        ErrorCode::UpdateInvalidState,
        format!("Update {update_id} cannot be {action}d in state '{state}'."),
        json!({ "update_id": update_id, "state": state, "action": action, "allowed_states": allowed }),
    )
}

fn update_fix_not_applicable(update_id: &str, state: &str, reason: &str, message: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::UpdateFixNotApplicable,
        message,
        json!({ "update_id": update_id, "state": state, "reason": reason }),
    )
}

fn invalid_param_details(field: &str, reason: &str, message: impl Into<String>) -> ApiError {
    ApiError::with_details(
        ErrorCode::InvalidParams,
        message,
        json!({ "field": field, "reason": reason }),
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

/// Masks secrets and bounds a message stored in the database / DTOs.
fn masked_bounded(text: &str, max_chars: usize) -> String {
    truncate_chars(&redact(text), max_chars)
}

// ---------------------------------------------------------------------------
// Update task context (shared by the background update run and fix apply)
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct UpdateTask {
    pub db: Arc<Database>,
    pub sink: Arc<dyn EventSink>,
    pub data_dir: PathBuf,
    pub runner: Arc<dyn PackageProcessRunner>,
    pub test_runtime: Arc<TestRuntime>,
    pub test_running: Arc<Mutex<HashMap<String, Arc<TestCancelToken>>>>,
}

impl UpdateTask {
    fn test_env(&self) -> TestRunEnv {
        TestRunEnv {
            db: self.db.clone(),
            sink: self.sink.clone(),
            runtime: self.test_runtime.clone(),
            running: self.test_running.clone(),
            data_dir: self.data_dir.clone(),
        }
    }

    fn progress(&self, update_id: &str, inventory_id: &str, step: &str, status: &str) {
        self.sink.emit(&Event::PackagesProgress(PackagesProgressEvent {
            update_id: update_id.to_string(),
            step: step.to_string(),
            inventory_id: inventory_id.to_string(),
            status: status.to_string(),
        }));
    }

    fn inventory_updated(&self, inventory_id: &str) {
        self.sink.emit(&Event::PackagesUpdated(PackagesUpdatedEvent {
            inventory_id: inventory_id.to_string(),
        }));
    }
}

impl Engine {
    pub(crate) fn update_task(&self) -> UpdateTask {
        UpdateTask {
            db: self.db.clone(),
            sink: self.sink.clone(),
            data_dir: self.data_dir.clone(),
            runner: self.package_runtime.runner.clone(),
            test_runtime: self.test_runtime.clone(),
            test_running: self.test_running.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Persistence helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PlanFileRecord {
    path: String,
    change_type: String,
    #[serde(default)]
    before_sha256: Option<String>,
}

fn parse_json_col<T: serde::de::DeserializeOwned>(raw: &str, column: &str) -> Result<T, ApiError> {
    serde_json::from_str(raw).map_err(|e| ApiError::internal(format!("{column} invalid: {e}")))
}

fn opt_json_col<T: serde::de::DeserializeOwned>(
    raw: &Option<String>,
    column: &str,
) -> Result<T, ApiError>
where
    T: Default,
{
    match raw {
        Some(text) => parse_json_col(text, column),
        None => Ok(T::default()),
    }
}

fn advisory_row_to_dto(row: &PackageAdvisoryRow) -> Result<PackageAdvisory, ApiError> {
    Ok(PackageAdvisory {
        id: row.id.clone(),
        osv_id: row.osv_id.clone(),
        aliases: parse_json_col(&row.aliases_json, "package_advisories.aliases_json")?,
        cve_ids: parse_json_col(&row.cve_ids_json, "package_advisories.cve_ids_json")?,
        summary: row.summary.clone(),
        severity: row.severity.clone(),
        severity_source: row.severity_source.clone(),
        cvss_score: row.cvss_score,
        cvss_vector: row.cvss_vector.clone(),
        kev: row.kev,
        kev_due_date: row.kev_due_date.clone(),
        epss_score: row.epss_score,
        epss_percentile: row.epss_percentile,
        fixed_versions: parse_json_col(
            &row.fixed_versions_json,
            "package_advisories.fixed_versions_json",
        )?,
        kb_snapshot_version: row.kb_snapshot_version.clone(),
        knowledge: row.knowledge.clone(),
    })
}

fn load_inventory_dto(engine: &Engine, inventory_id: &str) -> Result<PackageInventory, ApiError> {
    let (row, items, mut advisories_by_item) = {
        let conn = engine.db.conn();
        let row = pkg_repo::get_inventory(&conn, inventory_id)
            .map_err(map_store_error)?
            .ok_or_else(|| inventory_not_found(inventory_id))?;
        let items = pkg_repo::list_items(&conn, inventory_id).map_err(map_store_error)?;
        let mut advisories: HashMap<String, Vec<PackageAdvisoryRow>> = HashMap::new();
        for item in &items {
            let rows = pkg_repo::list_advisories(&conn, &item.id).map_err(map_store_error)?;
            advisories.insert(item.id.clone(), rows);
        }
        (row, items, std::mem::take(&mut advisories))
    };
    let _ = &mut advisories_by_item;
    let dotnet_tfm: Vec<PackageTfms> =
        opt_json_col(&row.dotnet_tfm_json, "dotnet_tfm_json")?;
    let dotnet_sdk: PackageDotnetSdk = match &row.dotnet_sdk_json {
        Some(raw) => parse_json_col(raw, "dotnet_sdk_json")?,
        None => PackageDotnetSdk {
            global_json_pin: None,
            installed_sdks: Vec::new(),
            installed_runtimes: Vec::new(),
        },
    };
    let sdk_guidance: SdkGuidance = match &row.sdk_guidance_json {
        Some(raw) => parse_json_col(raw, "sdk_guidance_json")?,
        None => SdkGuidance {
            status: "ok".into(),
            message: String::new(),
            guidance: None,
        },
    };
    let lockfiles: Vec<String> = opt_json_col(&row.lockfiles_json, "lockfiles_json")?;
    let summary: PackageInventorySummary = opt_json_col(&row.summary_json, "summary_json")?;
    let mut out_items = Vec::with_capacity(items.len());
    for item in &items {
        let advisories = advisories_by_item
            .remove(&item.id)
            .unwrap_or_default()
            .iter()
            .map(advisory_row_to_dto)
            .collect::<Result<Vec<_>, _>>()?;
        out_items.push(InventoryItem {
            id: item.id.clone(),
            ecosystem: item.ecosystem.clone(),
            name: item.name.clone(),
            installed_version: item.installed_version.clone(),
            requested_range: item.requested_range.clone(),
            is_direct: item.is_direct,
            is_dev: item.is_dev,
            latest_version: item.latest_version.clone(),
            latest_source: item.latest_source.clone(),
            proposed_version: item.proposed_version.clone(),
            update_type: item.update_type.clone(),
            is_outdated: item.is_outdated,
            advisory_count: item.advisory_count,
            source_file: item.source_file.clone(),
            dependency_kind: item.dependency_kind.clone(),
            knowledge: item.knowledge.clone(),
            advisories,
        });
    }
    Ok(PackageInventory {
        id: row.id,
        session_id: row.session_id,
        workspace_id: row.workspace_id,
        state: row.state,
        dotnet_tfm,
        dotnet_sdk,
        sdk_guidance,
        angular_version: row.angular_version,
        lockfiles,
        summary,
        created_at: row.created_at,
        items: out_items,
    })
}

fn load_update_dto(engine: &Engine, update_id: &str) -> Result<PackageUpdate, ApiError> {
    let conn = engine.db.conn();
    let row = pkg_repo::get_update(&conn, update_id)
        .map_err(map_store_error)?
        .ok_or_else(|| update_not_found(update_id))?;
    let fix_id = fixes_repo::latest_for_update(&conn, update_id)
        .map_err(map_store_error)?
        .map(|f| f.id);
    drop(conn);
    let items: Vec<PackageUpdateItem> = parse_json_col(&row.items_json, "updates.items_json")?;
    let files: Vec<PackageUpdateFile> = parse_json_col(&row.files_json, "updates.files_json")?;
    let steps: Vec<PackageUpdateStep> = parse_json_col(&row.steps_json, "updates.steps_json")?;
    let test_summary: Option<PackageUpdateTestSummary> = match &row.test_summary_json {
        Some(raw) => Some(parse_json_col(raw, "updates.test_summary_json")?),
        None => None,
    };
    Ok(PackageUpdate {
        id: row.id,
        inventory_id: row.inventory_id,
        session_id: row.session_id,
        state: row.state,
        has_major: row.has_major,
        items,
        files,
        steps,
        diff: row.diff,
        build_ok: row.build_ok,
        test_summary,
        error_message: row.error_message,
        guidance: row.guidance,
        fix_id,
        created_at: row.created_at,
        started_at: row.started_at,
        finished_at: row.finished_at,
        reverted_at: row.reverted_at,
    })
}

fn ensure_package_session(engine: &Engine, workspace_id: &str, now: &str) -> Result<String, ApiError> {
    let conn = engine.db.conn();
    match sessions::find_latest_active(&conn, workspace_id).map_err(map_store_error)? {
        Some(session) if session.status == SessionStatus::Active => Ok(session.id),
        _ => {
            let sid = new_id();
            let date = &now[..10.min(now.len())];
            let title = format!("{PACKAGE_SESSION_PREFIX} — {date}");
            let kb = engine.kb_snapshot();
            let rule_pack_versions: std::collections::BTreeMap<String, String> = engine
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
                    workspace_id,
                    title: &title,
                    started_at: now,
                    app_version: &engine.app_version,
                    kb_snapshot_version: Some(kb.version()),
                    rule_pack_versions_json: Some(&rule_pack_versions_json),
                },
            )
            .map_err(map_write_error)?;
            Ok(sid)
        }
    }
}

// ---------------------------------------------------------------------------
// #18 - inventory, advisories, proposals
// ---------------------------------------------------------------------------

struct ComputedItem {
    extracted: duyarga_packages::inventory::ExtractedItem,
    is_outdated: bool,
    latest_version: Option<String>,
    latest_source: &'static str,
    proposed_version: Option<String>,
    update_type: &'static str,
    knowledge: &'static str,
    matched: Vec<duyarga_packages::advisory::MatchedAdvisory>,
    cve_enrichment: Vec<AdvisoryEnrichment>,
}

struct AdvisoryEnrichment {
    kev: Option<bool>,
    kev_due_date: Option<String>,
    epss_score: Option<f64>,
    epss_percentile: Option<f64>,
}

impl Engine {
    pub(crate) fn cmd_packages_inventory_refresh(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: PackagesInventoryRefreshParams = parse_params(params)?;
        let requested_session = p
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let workspace = self
            .active_workspace_row()?
            .ok_or_else(|| ApiError::new(ErrorCode::NoActiveWorkspace, "No active workspace is selected."))?;
        let now = now_utc();
        let session_id = match requested_session {
            Some(sid) => {
                let conn = self.db.conn();
                let session = sessions::get(&conn, &sid)
                    .map_err(map_store_error)?
                    .ok_or_else(|| session_not_found(&sid))?;
                if session.workspace_id != workspace.id {
                    return Err(invalid_param_details(
                        "session_id",
                        "workspace_mismatch",
                        "session_id does not belong to the active workspace",
                    ));
                }
                sid
            }
            None => ensure_package_session(self, &workspace.id, &now)?,
        };

        let root = Path::new(&workspace.path);
        let mut extracted = extract(root, self.package_runtime.probe.as_ref());
        let kb = self.kb_snapshot();
        let kb_version = kb.version().to_string();

        let mut computed: Vec<ComputedItem> = Vec::with_capacity(extracted.items.len());
        for item in std::mem::take(&mut extracted.items) {
            let kb_advisories = kb.lookup(item.ecosystem, &item.name).unwrap_or_default();
            let mut enrichments: Vec<AdvisoryEnrichment> = Vec::new();
            // Enrichment is collected in the same order `match_advisories` iterates
            // the KB advisories; a lookup closure records KEV/EPSS per advisory id.
            let mut enrichment_by_id: HashMap<String, AdvisoryEnrichment> = HashMap::new();
            for advisory in &kb_advisories {
                let cve = advisory
                    .cve_ids
                    .first()
                    .cloned()
                    .or_else(|| {
                        advisory
                            .osv_id
                            .strip_prefix("CVE-")
                            .map(|rest| format!("CVE-{rest}"))
                    });
                // KEV: true when listed; false only when the snapshot carries KEV
                // data and the CVE is absent; unknown (null) when the snapshot has
                // no KEV feed at all (same rule as the dependency finding scanner).
                let kev_data_present = kb.meta().counts.kev > 0;
                let (kev, kev_due_date, epss_score, epss_percentile) = match &cve {
                    Some(cve) => {
                        let kev_entry = kb.kev(cve).ok().flatten();
                        let epss_entry = kb.epss(cve).ok().flatten();
                        let kev = if kev_entry.is_some() {
                            Some(true)
                        } else if kev_data_present {
                            Some(false)
                        } else {
                            None
                        };
                        (
                            kev,
                            kev_entry.and_then(|k| k.due_date),
                            epss_entry.as_ref().map(|e| e.epss),
                            epss_entry.and_then(|e| e.percentile),
                        )
                    }
                    None => (None, None, None, None),
                };
                enrichment_by_id.insert(
                    advisory.osv_id.clone(),
                    AdvisoryEnrichment {
                        kev,
                        kev_due_date,
                        epss_score,
                        epss_percentile,
                    },
                );
            }
            let (matched, kb_total) =
                match_advisories(item.ecosystem, item.installed_version.as_deref(), &kb_advisories, |a| {
                    let e = enrichment_by_id.get(&a.osv_id);
                    (
                        e.and_then(|e| e.kev),
                        e.and_then(|e| e.epss_score),
                    )
                });
            for m in &matched {
                if let Some(e) = enrichment_by_id.remove(&m.advisory.osv_id) {
                    enrichments.push(e);
                }
            }
            let mut fixed_versions: Vec<String> = Vec::new();
            for m in &matched {
                for v in &m.advisory.fixed_versions {
                    if !fixed_versions.contains(v) {
                        fixed_versions.push(v.clone());
                    }
                }
            }
            let registry_latest = match item.installed_version.as_deref() {
                Some(installed) if duyarga_packages::version::is_valid_version(item.ecosystem, installed) => {
                    self.package_runtime
                        .registry
                        .latest_version(item.ecosystem, &item.name)
                        .ok()
                }
                _ => None,
            };
            let proposal = propose(
                item.ecosystem,
                item.installed_version.as_deref(),
                registry_latest.as_deref(),
                &fixed_versions,
            );
            let knowledge = item_knowledge(kb_total, matched.len(), item.installed_version.is_some());
            computed.push(ComputedItem {
                extracted: item,
                is_outdated: proposal.is_outdated,
                latest_version: proposal.latest_version,
                latest_source: proposal.latest_source,
                proposed_version: proposal.proposed_version,
                update_type: proposal.update_type,
                knowledge,
                matched,
                cve_enrichment: enrichments,
            });
        }

        let summary = PackageInventorySummary {
            total_items: computed.len() as u32,
            vuln_items: computed.iter().filter(|c| !c.matched.is_empty()).count() as u32,
            outdated_items: computed.iter().filter(|c| c.is_outdated).count() as u32,
        };
        let state = extracted.state();
        let inventory_id = new_id();
        let dotnet_tfm: Vec<PackageTfms> = extracted
            .tfms
            .iter()
            .map(|(project, tfms)| PackageTfms {
                project: project.clone(),
                tfms: tfms.clone(),
            })
            .collect();
        let dotnet_sdk = PackageDotnetSdk {
            global_json_pin: extracted.global_json_pin.clone(),
            installed_sdks: extracted.installed_sdks.clone(),
            installed_runtimes: extracted.installed_runtimes.clone(),
        };
        let SdkGuidanceResult {
            status: g_status,
            message: g_message,
            guidance: g_guidance,
        } = extracted.sdk_guidance.clone();
        let sdk_guidance = SdkGuidance {
            status: g_status.to_string(),
            message: g_message,
            guidance: g_guidance,
        };

        let dotnet_tfm_json = serde_json::to_string(&dotnet_tfm).map_err(|e| ApiError::internal(e.to_string()))?;
        let dotnet_sdk_json = serde_json::to_string(&dotnet_sdk).map_err(|e| ApiError::internal(e.to_string()))?;
        let sdk_guidance_json = serde_json::to_string(&sdk_guidance).map_err(|e| ApiError::internal(e.to_string()))?;
        let lockfiles_json = serde_json::to_string(&extracted.lockfiles).map_err(|e| ApiError::internal(e.to_string()))?;
        let summary_json = serde_json::to_string(&summary).map_err(|e| ApiError::internal(e.to_string()))?;
        let notes_json = serde_json::to_string(&extracted.notes).map_err(|e| ApiError::internal(e.to_string()))?;

        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                pkg_repo::insert_inventory(
                    tx,
                    &NewPackageInventoryRow {
                        id: &inventory_id,
                        session_id: &session_id,
                        workspace_id: &workspace.id,
                        state,
                        dotnet_tfm_json: Some(&dotnet_tfm_json),
                        dotnet_sdk_json: Some(&dotnet_sdk_json),
                        sdk_guidance_json: Some(&sdk_guidance_json),
                        angular_version: extracted.angular_version.as_deref(),
                        lockfiles_json: Some(&lockfiles_json),
                        summary_json: Some(&summary_json),
                        notes_json: Some(&notes_json),
                        created_at: &now,
                    },
                )?;
                for (seq, item) in computed.iter().enumerate() {
                    let item_id = new_id();
                    let installed = item.extracted.installed_version.as_deref();
                    pkg_repo::insert_item(
                        tx,
                        &NewInventoryItemRow {
                            id: &item_id,
                            inventory_id: &inventory_id,
                            ecosystem: item.extracted.ecosystem,
                            name: &item.extracted.name,
                            installed_version: installed,
                            requested_range: item.extracted.requested_range.as_deref(),
                            is_direct: item.extracted.is_direct,
                            is_dev: item.extracted.is_dev,
                            latest_version: item.latest_version.as_deref(),
                            latest_source: item.latest_source,
                            proposed_version: item.proposed_version.as_deref(),
                            update_type: item.update_type,
                            is_outdated: item.is_outdated,
                            advisory_count: item.matched.len() as u32,
                            source_file: item.extracted.source_file.as_deref(),
                            dependency_kind: item.extracted.dependency_kind.as_deref(),
                            knowledge: item.knowledge,
                            seq: seq as u32,
                        },
                    )?;
                    for (idx, m) in item.matched.iter().enumerate() {
                        let adv = &m.advisory;
                        let enrichment = item.cve_enrichment.get(idx);
                        let aliases_json =
                            serde_json::to_string(&adv.aliases).unwrap_or_else(|_| "[]".into());
                        let cve_ids_json =
                            serde_json::to_string(&adv.cve_ids).unwrap_or_else(|_| "[]".into());
                        let fixed_json = serde_json::to_string(&adv.fixed_versions)
                            .unwrap_or_else(|_| "[]".into());
                        let summary_text = if adv.summary.trim().is_empty() {
                            None
                        } else {
                            Some(adv.summary.clone())
                        };
                        pkg_repo::insert_advisory(
                            tx,
                            &NewPackageAdvisoryRow {
                                id: &new_id(),
                                inventory_item_id: &item_id,
                                osv_id: &adv.osv_id,
                                aliases_json: &aliases_json,
                                cve_ids_json: &cve_ids_json,
                                summary: summary_text.as_deref(),
                                severity: adv.severity.as_str(),
                                severity_source: Some(&adv.severity_source),
                                cvss_score: adv.cvss_score,
                                cvss_vector: adv.cvss_vector.as_deref(),
                                kev: enrichment.and_then(|e| e.kev),
                                kev_due_date: enrichment.and_then(|e| e.kev_due_date.as_deref()),
                                epss_score: enrichment.and_then(|e| e.epss_score),
                                epss_percentile: enrichment.and_then(|e| e.epss_percentile),
                                fixed_versions_json: &fixed_json,
                                kb_snapshot_version: &kb_version,
                                knowledge: m.knowledge,
                            },
                        )?;
                    }
                }
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        self.emit(Event::PackagesUpdated(PackagesUpdatedEvent {
            inventory_id: inventory_id.clone(),
        }));
        let inventory = load_inventory_dto(self, &inventory_id)?;
        to_value(InventoryRefreshResult { inventory })
    }

    pub(crate) fn cmd_packages_inventory_latest(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: PackagesInventoryLatestParams = parse_params(params)?;
        let requested_session = p
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let row = match requested_session {
            Some(sid) => {
                let conn = self.db.conn();
                if sessions::get(&conn, &sid).map_err(map_store_error)?.is_none() {
                    return Err(session_not_found(&sid));
                }
                pkg_repo::latest_inventory_for_session(&conn, &sid).map_err(map_store_error)?
            }
            None => match self.active_workspace_row()? {
                Some(workspace) => {
                    let conn = self.db.conn();
                    pkg_repo::latest_inventory_for_workspace(&conn, &workspace.id)
                        .map_err(map_store_error)?
                }
                None => None,
            },
        };
        let inventory = match row {
            Some(row) => Some(load_inventory_dto(self, &row.id)?),
            None => None,
        };
        to_value(InventoryLatestResult { inventory })
    }

    pub(crate) fn cmd_packages_inventory_get(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: PackagesInventoryGetParams = parse_params(params)?;
        let id = p.inventory_id.trim();
        if id.is_empty() {
            return Err(ApiError::param("inventory_id", "inventory_id must not be empty"));
        }
        let inventory = load_inventory_dto(self, id)?;
        to_value(InventoryGetResult { inventory })
    }

    // -----------------------------------------------------------------------
    // #19 - prepare update → approval → background run → revert
    // -----------------------------------------------------------------------

    pub(crate) fn cmd_packages_prepare_update(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: PackagesPrepareUpdateParams = parse_params(params)?;
        let inventory_id = p.inventory_id.trim().to_string();
        if inventory_id.is_empty() {
            return Err(ApiError::param("inventory_id", "inventory_id must not be empty"));
        }
        let client_request_id = normalize_client_request_id(p.client_request_id.as_deref())?;
        let workspace = self
            .active_workspace_row()?
            .ok_or_else(|| ApiError::new(ErrorCode::NoActiveWorkspace, "No active workspace is selected."))?;
        let inventory = {
            let conn = self.db.conn();
            pkg_repo::get_inventory(&conn, &inventory_id)
                .map_err(map_store_error)?
                .ok_or_else(|| inventory_not_found(&inventory_id))?
        };
        if inventory.workspace_id != workspace.id {
            return Err(invalid_param_details(
                "inventory_id",
                "workspace_mismatch",
                "the inventory does not belong to the active workspace",
            ));
        }
        if p.items.is_empty() {
            return Err(ApiError::param("items", "items must contain at least one package update"));
        }
        if p.items.len() > MAX_UPDATE_ITEMS {
            return Err(ApiError::param(
                "items",
                format!("items must contain at most {MAX_UPDATE_ITEMS} entries"),
            ));
        }
        // Idempotency on client_request_id (§5.5).
        if let Some(cid) = &client_request_id {
            let existing = {
                let conn = self.db.conn();
                approvals::get_by_client_request(&conn, cid).map_err(map_store_error)?
            };
            if let Some(row) = existing {
                if row.kind == "package_update" && row.subject_type == "update" {
                    if row.status == "pending" {
                        let payload: PackageUpdateApprovalPayload =
                            parse_json_col(&row.payload_json, "approvals.payload_json")?;
                        return to_value(PackageUpdatePrepareResult {
                            approval_id: row.id.clone(),
                            payload_hash: row.payload_hash.clone(),
                            payload,
                        });
                    }
                    return Err(approval_already_decided(&row));
                }
                return Err(ApiError::param(
                    "client_request_id",
                    "client_request_id was already used for another approval",
                ));
            }
        }

        let inv_items = {
            let conn = self.db.conn();
            pkg_repo::list_items(&conn, &inventory_id).map_err(map_store_error)?
        };
        let inv_by_id: HashMap<&str, &InventoryItemRow> =
            inv_items.iter().map(|i| (i.id.as_str(), i)).collect();
        let mut seen_items: Vec<&str> = Vec::new();
        let mut seen_packages: Vec<String> = Vec::new();
        let mut plan_items: Vec<PackageUpdatePlanItem> = Vec::new();
        for (idx, req) in p.items.iter().enumerate() {
            let item_id = req.inventory_item_id.trim();
            if item_id.is_empty() {
                return Err(invalid_param_details(
                    "items",
                    "inventory_item_id_empty",
                    format!("items[{idx}].inventory_item_id must not be empty"),
                ));
            }
            if seen_items.contains(&item_id) {
                return Err(invalid_param_details(
                    "items",
                    "duplicate_item",
                    format!("items[{idx}].inventory_item_id is duplicated"),
                ));
            }
            seen_items.push(item_id);
            let Some(item) = inv_by_id.get(item_id) else {
                return Err(invalid_param_details(
                    "items",
                    "item_not_in_inventory",
                    format!("items[{idx}].inventory_item_id does not belong to inventory {inventory_id}"),
                ));
            };
            let Some(installed) = item.installed_version.as_deref() else {
                return Err(invalid_param_details(
                    "items",
                    "installed_version_missing",
                    format!("items[{idx}]: item '{}' has no installed version to update from", item.name),
                ));
            };
            let Some(to_version) = normalize_target(&item.ecosystem, &req.to_version) else {
                return Err(invalid_param_details(
                    "to_version",
                    "invalid_version",
                    format!("items[{idx}].to_version is not a valid {} version", item.ecosystem),
                ));
            };
            if compare(&item.ecosystem, &to_version, installed) != Some(std::cmp::Ordering::Greater) {
                return Err(invalid_param_details(
                    "to_version",
                    "not_newer",
                    format!("items[{idx}].to_version must be greater than the installed version {installed}"),
                ));
            }
            let kind = update_type(&item.ecosystem, installed, &to_version);
            if !matches!(kind, UpdateType::Patch | UpdateType::Minor | UpdateType::Major) {
                return Err(invalid_param_details(
                    "to_version",
                    "update_type_unknown",
                    format!("items[{idx}]: update type from {installed} to {to_version} could not be determined"),
                ));
            }
            let pkg_key = format!("{}:{}", item.ecosystem, item.name.to_ascii_lowercase());
            if seen_packages.contains(&pkg_key) {
                return Err(invalid_param_details(
                    "items",
                    "duplicate_package",
                    format!("items[{idx}]: package '{}' is listed more than once", item.name),
                ));
            }
            seen_packages.push(pkg_key);
            if item.source_file.as_deref().map(str::trim).filter(|s| !s.is_empty()).is_none() {
                return Err(invalid_param_details(
                    "items",
                    "source_file_missing",
                    format!("items[{idx}]: item '{}' has no dependency file to change", item.name),
                ));
            }
            plan_items.push(PackageUpdatePlanItem {
                inventory_item_id: item.id.clone(),
                package: item.name.clone(),
                ecosystem: item.ecosystem.clone(),
                from_version: installed.to_string(),
                to_version,
                update_type: kind.as_str().to_string(),
            });
        }

        // Files to change: unique dependency files of the selected items, verified on disk.
        let root = Path::new(&workspace.path);
        let mut file_paths: Vec<String> = Vec::new();
        for plan_item in &plan_items {
            let item = inv_by_id.get(plan_item.inventory_item_id.as_str()).expect("validated above");
            let path = item.source_file.clone().unwrap_or_default();
            if !file_paths.contains(&path) {
                file_paths.push(path);
            }
        }
        file_paths.sort();
        let mut plan_files: Vec<PlanFileRecord> = Vec::new();
        for path in &file_paths {
            let sha = file_sha256(root, path).map_err(|e| {
                ApiError::param("items", format!("dependency file {path} is not readable: {}", e.message))
            })?;
            let Some(sha) = sha else {
                return Err(ApiError::param(
                    "items",
                    format!("dependency file {path} does not exist in the workspace"),
                ));
            };
            plan_files.push(PlanFileRecord {
                path: path.clone(),
                change_type: "modify".to_string(),
                before_sha256: Some(sha),
            });
        }

        let has_major = plan_items.iter().any(|i| i.update_type == "major");
        let payload_files: Vec<PackageUpdatePlanFile> = plan_files
            .iter()
            .map(|f| PackageUpdatePlanFile {
                path: f.path.clone(),
                change_type: f.change_type.clone(),
            })
            .collect();
        let steps = vec![
            "Geri dönüş noktası: değişecek bağımlılık dosyaları, kilit dosyaları ve global.json kopyalanır.".to_string(),
            "Bağımlılık dosyaları güncellenir (NuGet: PackageReference/PackageVersion sürümü; npm: package.json içinde tam sürüm).".to_string(),
            "Paketler geri yüklenir (dotnet restore; npm install --package-lock-only ve npm ci).".to_string(),
            "Proje derlenir (dotnet build --no-restore -c Debug; npm run build veya ng build --configuration development).".to_string(),
            "Mevcut testler çalıştırılır; atlanan testler geçti sayılmaz.".to_string(),
            "Sonuç: derleme başarılı ve tüm testler geçtiyse 'doğrulandı', aksi halde 'güncelleme doğrulanmadı' (geri alma önerilir).".to_string(),
        ];
        let mut statements = vec![
            "Yalnız onaylanan bağımlılık dosyaları değişir; diğer dosyalara dokunulmaz.".to_string(),
            "AI anahtarı gerekmez; güncelleme akışı AI olmadan çalışır.".to_string(),
            "Atlanan testler geçti sayılmaz; doğrulama derleme ve mevcut testlerin sonucuna göre hesaplanır.".to_string(),
        ];
        if has_major {
            statements.push(
                "Major güncelleme uyarısı: kırılma riski vardır; onay için major_ack=true gerekir.".to_string(),
            );
        }
        let payload = PackageUpdateApprovalPayload {
            update_id: String::new(),
            inventory_id: inventory_id.clone(),
            items: plan_items.clone(),
            files: payload_files,
            has_major,
            steps,
            reversibility_note: "Geri alınabilir: onaydan önce geri dönüş noktası (snapshot) alınır; 'Güncellemeyi geri al' tek işlemle dosyaları ve paket durumunu güncelleme öncesine döndürür (dosyalar sonradan sizde değiştiyse geri alma reddedilir).".to_string(),
            statements,
        };
        let update_id = new_id();
        let mut payload = payload;
        payload.update_id = update_id.clone();
        let payload_json = serde_json::to_string(&payload).map_err(|e| ApiError::internal(e.to_string()))?;
        let payload_hash = duyarga_ai::canonical::hash_canonical(&json!(payload))
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let plan_id = new_id();
        let approval_id = new_id();
        let now = now_utc();
        let plan_files_json =
            serde_json::to_string(&plan_files).map_err(|e| ApiError::internal(e.to_string()))?;
        let item_rows: Vec<PackageUpdateItem> = plan_items
            .iter()
            .map(|i| PackageUpdateItem {
                item_id: Some(i.inventory_item_id.clone()),
                package: i.package.clone(),
                ecosystem: i.ecosystem.clone(),
                from_version: i.from_version.clone(),
                to_version: i.to_version.clone(),
                update_type: i.update_type.clone(),
            })
            .collect();
        let items_json = serde_json::to_string(&item_rows).map_err(|e| ApiError::internal(e.to_string()))?;
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                pkg_repo::insert_plan(
                    tx,
                    &NewUpdatePlanRow {
                        id: &plan_id,
                        session_id: &inventory.session_id,
                        inventory_id: &inventory_id,
                        state: "proposed",
                        has_major,
                        files_json: &plan_files_json,
                        created_at: &now,
                    },
                )?;
                for item in &plan_items {
                    pkg_repo::insert_plan_item(
                        tx,
                        &NewUpdatePlanItemRow {
                            id: &new_id(),
                            plan_id: &plan_id,
                            inventory_item_id: &item.inventory_item_id,
                            package: &item.package,
                            ecosystem: &item.ecosystem,
                            from_version: &item.from_version,
                            to_version: &item.to_version,
                            update_type: &item.update_type,
                        },
                    )?;
                }
                // The approval row is inserted before the update because
                // `updates.approval_id` references it.
                approvals::insert(
                    tx,
                    &NewApprovalRow {
                        id: &approval_id,
                        session_id: Some(&inventory.session_id),
                        kind: "package_update",
                        subject_type: "update",
                        subject_id: &update_id,
                        payload_json: &payload_json,
                        payload_hash: &payload_hash,
                        confirmations_json: None,
                        client_request_id: client_request_id.as_deref(),
                        requested_at: &now,
                    },
                )?;
                pkg_repo::insert_update(
                    tx,
                    &NewUpdateRow {
                        id: &update_id,
                        plan_id: &plan_id,
                        session_id: &inventory.session_id,
                        inventory_id: &inventory_id,
                        approval_id: Some(&approval_id),
                        state: "proposed",
                        has_major,
                        items_json: &items_json,
                        created_at: &now,
                    },
                )?;
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        to_value(PackageUpdatePrepareResult {
            approval_id,
            payload_hash,
            payload,
        })
    }

    pub(crate) fn cmd_packages_update_get(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: PackagesUpdateIdParams = parse_params(params)?;
        let id = p.update_id.trim();
        if id.is_empty() {
            return Err(ApiError::param("update_id", "update_id must not be empty"));
        }
        to_value(load_update_dto(self, id)?)
    }

    pub(crate) fn cmd_packages_update_revert(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: PackagesUpdateIdParams = parse_params(params)?;
        let update_id = p.update_id.trim();
        if update_id.is_empty() {
            return Err(ApiError::param("update_id", "update_id must not be empty"));
        }
        let update = {
            let conn = self.db.conn();
            pkg_repo::get_update(&conn, update_id)
                .map_err(map_store_error)?
                .ok_or_else(|| update_not_found(update_id))?
        };
        if !matches!(update.state.as_str(), "verified" | "unverified" | "applied") {
            return Err(update_invalid_state(
                update_id,
                &update.state,
                "revert",
                &["verified", "unverified", "applied"],
            ));
        }
        let snapshot_id = update
            .snapshot_id
            .clone()
            .ok_or_else(|| ApiError::internal("update has no snapshot_id"))?;
        let snapshot = {
            let conn = self.db.conn();
            snapshots::get(&conn, &snapshot_id).map_err(map_store_error)?
        }
        .ok_or_else(|| ApiError::internal("snapshot row of the update is missing"))?;
        if snapshot.state != "available" {
            return Err(ApiError::with_details(
                ErrorCode::UpdateInvalidState,
                format!("The snapshot of update {update_id} is not available (state '{}').", snapshot.state),
                json!({ "update_id": update_id, "state": update.state, "reason": "snapshot_unavailable", "snapshot_state": snapshot.state }),
            ));
        }
        let (_session, workspace) = load_session_workspace(self, &update.session_id)?;
        let root = Path::new(&workspace.path);
        let manifest: Vec<ManifestEntry> = parse_json_col(&snapshot.manifest_json, "snapshots.manifest_json")?;
        let linked_fixes = {
            let conn = self.db.conn();
            fixes_repo::list_for_update(&conn, update_id).map_err(map_store_error)?
        };
        // Applied update fixes are reverted logically as part of the update
        // revert: their own snapshots are validated and restored first, so a
        // file changed by our applied fix is not treated as a user edit.
        let mut applied_fix_snapshots: Vec<(String, String, Vec<ManifestEntry>)> = Vec::new();
        let mut fix_covered: HashMap<String, Vec<String>> = HashMap::new();
        for fix in linked_fixes.iter().filter(|f| f.state == "applied") {
            let Some(fix_snapshot_id) = fix.snapshot_id.clone() else { continue };
            let fix_snapshot = {
                let conn = self.db.conn();
                snapshots::get(&conn, &fix_snapshot_id).map_err(map_store_error)?
            };
            let Some(fix_snapshot) = fix_snapshot else { continue };
            if fix_snapshot.state != "available" {
                return Err(ApiError::with_details(
                    ErrorCode::UpdateInvalidState,
                    format!("The snapshot of applied fix {} is not available.", fix.id),
                    json!({ "update_id": update_id, "fix_id": fix.id, "state": update.state, "reason": "snapshot_unavailable" }),
                ));
            }
            let fix_manifest: Vec<ManifestEntry> =
                parse_json_col(&fix_snapshot.manifest_json, "snapshots.manifest_json")?;
            applied_fix_snapshots.push((fix.id.clone(), fix_snapshot.dir_path.clone(), fix_manifest));
        }
        for (_, _, fix_manifest) in &applied_fix_snapshots {
            for entry in fix_manifest {
                if let Some(after) = &entry.sha256_after {
                    fix_covered
                        .entry(entry.path.clone())
                        .or_default()
                        .push(after.clone());
                }
            }
        }
        // The current files must still match the post-update state (or the
        // post-fix state of an applied update fix we are reverting with it);
        // otherwise a user edit would be silently overwritten.
        let mut changed: Vec<String> = Vec::new();
        for entry in &manifest {
            let current = file_sha256(root, &entry.path).map_err(|e| ApiError::internal(e.message))?;
            if current.as_deref() == entry.sha256_after.as_deref() {
                continue;
            }
            let covered = current
                .as_deref()
                .map(|hash| fix_covered.get(&entry.path).map(|v| v.iter().any(|h| h == hash)).unwrap_or(false))
                .unwrap_or(false);
            if !covered {
                changed.push(entry.path.clone());
            }
        }
        if changed.is_empty() {
            for (_, _, fix_manifest) in &applied_fix_snapshots {
                let fix_changed = verify_files(root, fix_manifest, VerifyPhase::After)
                    .map_err(|e| ApiError::internal(e.message))?;
                for path in fix_changed {
                    if !changed.contains(&path) {
                        changed.push(path);
                    }
                }
            }
        }
        if !changed.is_empty() {
            return Err(ApiError::with_details(
                ErrorCode::UpdateRevertConflict,
                "The workspace files changed after the update was applied; revert refused.",
                json!({ "update_id": update_id, "files": changed, "retryable": false }),
            ));
        }
        // Restore applied-fix snapshots first (files back to the post-update
        // state), then the update snapshot (files back to the pre-update state).
        for (_, fix_dir_path, fix_manifest) in &applied_fix_snapshots {
            let fix_dir = self.data_dir.join(fix_dir_path);
            restore_snapshot(&fix_dir, root, fix_manifest).map_err(|e| {
                ApiError::internal(format!("Restoring an update-fix snapshot failed: {}", e.message))
            })?;
        }
        let snapshot_dir = self.data_dir.join(&snapshot.dir_path);
        restore_snapshot(&snapshot_dir, root, &manifest).map_err(|e| {
            ApiError::internal(format!("Restoring the update snapshot failed: {}", e.message))
        })?;

        // Sync the installed packages back through the same runner as the update run.
        let items: Vec<PackageUpdateItem> = parse_json_col(&update.items_json, "updates.items_json")?;
        let has_nuget = items.iter().any(|i| i.ecosystem == "nuget");
        let has_npm = items.iter().any(|i| i.ecosystem == "npm");
        let mut sync_errors: Vec<String> = Vec::new();
        if has_nuget {
            if let Err(msg) = run_tool(
                self.package_runtime.runner.as_ref(),
                "dotnet",
                &["restore".to_string()],
                root,
                DEFAULT_RESTORE_TIMEOUT_SECS,
            ) {
                sync_errors.push(format!("dotnet restore: {msg}"));
            }
        }
        if has_npm {
            if let Err(msg) = run_tool(
                self.package_runtime.runner.as_ref(),
                "npm",
                &["ci".to_string()],
                root,
                DEFAULT_RESTORE_TIMEOUT_SECS,
            ) {
                sync_errors.push(format!("npm ci: {msg}"));
            }
        }
        let now = now_utc();
        let sync_note = if sync_errors.is_empty() {
            None
        } else {
            Some(masked_bounded(
                &format!("Dosyalar geri alındı; paket eşitleme komutu başarısız: {}", sync_errors.join("; ")),
                MAX_ERROR_EXCERPT_CHARS,
            ))
        };
        let mut reopened_findings: Vec<String> = Vec::new();
        let mut reverted_fix_ids: Vec<String> = Vec::new();
        let package_names: Vec<String> = items.iter().map(|i| i.package.to_ascii_lowercase()).collect();
        {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                for (fix_id, _, _) in &applied_fix_snapshots {
                    if let Some(fix) = linked_fixes.iter().find(|f| &f.id == fix_id) {
                        if let Some(fix_snapshot_id) = fix.snapshot_id.as_deref() {
                            snapshots::mark_restored(tx, fix_snapshot_id, &now)?;
                        }
                    }
                }
                snapshots::mark_restored(tx, &snapshot_id, &now)?;
                pkg_repo::mark_reverted(tx, update_id, &now, sync_note.as_deref())?;
                pkg_repo::set_plan_state(tx, &update.plan_id, "reverted", Some(&now))?;
                for fix in &linked_fixes {
                    if fix.state == "applied" && fixes_repo::mark_reverted(tx, &fix.id, &now)? {
                        reverted_fix_ids.push(fix.id.clone());
                    }
                }
                // Linked dependency findings go back to `open` (only verified /
                // fixed_unverified ones; user decisions like risk_accepted stay).
                for finding in pkg_repo::dependency_findings_for_session(tx, &update.session_id)? {
                    if !matches!(finding.status.as_str(), "verified" | "fixed_unverified") {
                        continue;
                    }
                    if let Some(dep_raw) = &finding.dependency_json {
                        if let Ok(dep) = serde_json::from_str::<DependencyInfo>(dep_raw) {
                            if package_names.contains(&dep.name.to_ascii_lowercase())
                                && findings::reopen(tx, &finding.id, &now)?
                            {
                                reopened_findings.push(finding.id.clone());
                            }
                        }
                    }
                }
                Ok(())
            })
            .map_err(map_write_error)?;
        }
        for fix_id in &reverted_fix_ids {
            self.emit(Event::FixUpdated(FixUpdatedEvent {
                fix_id: fix_id.clone(),
                state: "reverted".to_string(),
                rescan_outcome: None,
            }));
        }
        if !reopened_findings.is_empty() {
            self.emit(Event::FindingsUpdated(FindingsUpdatedEvent {
                session_id: update.session_id.clone(),
            }));
        }
        self.emit(Event::PackagesUpdated(PackagesUpdatedEvent {
            inventory_id: update.inventory_id.clone(),
        }));
        to_value(load_update_dto(self, update_id)?)
    }
}

// ---------------------------------------------------------------------------
// Process helpers
// ---------------------------------------------------------------------------

fn run_tool(
    runner: &dyn PackageProcessRunner,
    program: &str,
    args: &[String],
    cwd: &Path,
    timeout_secs: u64,
) -> Result<duyarga_packages::runner::ProcessOutput, String> {
    runner
        .run(program, args, cwd, timeout_secs)
        .map_err(|e| e.message)
}

fn error_excerpt(stderr: &str, stdout: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for stream in [stderr, stdout] {
        for line in stream.lines() {
            let lower = line.to_ascii_lowercase();
            if lower.contains("error") || lower.contains("hata") {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    lines.push(trimmed.to_string());
                }
            }
        }
    }
    if lines.is_empty() {
        for stream in [stderr, stdout] {
            for line in stream.lines().rev() {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    lines.push(trimmed.to_string());
                    if lines.len() >= 10 {
                        break;
                    }
                }
            }
        }
        lines.reverse();
    }
    lines.truncate(15);
    truncate_chars(&lines.join("\n"), MAX_ERROR_EXCERPT_CHARS)
}

fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(idx) => path[..idx].to_string(),
        None => String::new(),
    }
}

fn join_rel(dir: &str, file: &str) -> String {
    if dir.is_empty() {
        file.to_string()
    } else {
        format!("{dir}/{file}")
    }
}

// ---------------------------------------------------------------------------
// Build + existing tests (shared by the update run and the update fix apply)
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct BuildTestOutcome {
    build_ok: Option<bool>,
    build_errors: Vec<String>,
    build_note: Option<String>,
    test_summary: PackageUpdateTestSummary,
    test_notes: Vec<String>,
    test_error: Option<String>,
    dotnet_test_run_id: Option<String>,
    angular_test_run_id: Option<String>,
    tests_attempted: bool,
}

fn start_and_wait_test_run(
    env: &TestRunEnv,
    workspace: &WorkspaceRow,
    session_id: &str,
    framework: TestFramework,
) -> Result<TestRunRow, String> {
    let spec = StartRunSpec {
        workspace: workspace.clone(),
        framework,
        explicit_target: None,
        filter: None,
        filter_exact: false,
        trigger: "update_verification",
        is_generated: false,
        session_id: Some(session_id.to_string()),
    };
    let started = start_test_run_with(
        env,
        |_, _| Err(ApiError::internal("update test run needs an explicit session")),
        spec,
    )
    .map_err(|err| format!("Test koşusu başlatılamadı ({}).", err.code_str()))?;
    let deadline = Instant::now() + Duration::from_secs(MAX_TEST_WAIT_SECS);
    loop {
        let current = {
            let conn = env.db.conn();
            tests_repo::get_run(&conn, &started.id).map_err(|e| e.message)?
        };
        match current {
            Some(row) if row.status != "running" => return Ok(row),
            Some(_) => {}
            None => return Err("Test koşusu kaydı bulunamadı.".to_string()),
        }
        if Instant::now() >= deadline {
            return Err("Test koşusu zaman aşımına uğradı.".to_string());
        }
        std::thread::sleep(Duration::from_millis(TEST_WAIT_POLL_MS));
    }
}

fn execute_build_and_tests(
    task: &UpdateTask,
    workspace: &WorkspaceRow,
    session_id: &str,
    has_nuget: bool,
    has_npm: bool,
) -> BuildTestOutcome {
    let root = Path::new(&workspace.path);
    let mut out = BuildTestOutcome::default();
    let mut build_ok_all = true;
    let mut build_attempted = false;

    if has_nuget {
        build_attempted = true;
        let args: Vec<String> = ["build", "--no-restore", "-c", "Debug"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        match run_tool(task.runner.as_ref(), "dotnet", &args, root, DEFAULT_BUILD_TIMEOUT_SECS) {
            Ok(o) if o.success => {}
            Ok(o) => {
                build_ok_all = false;
                out.build_errors.push(format!(
                    "dotnet build başarısız (çıkış kodu {:?}): {}",
                    o.exit_code,
                    error_excerpt(&o.stderr, &o.stdout)
                ));
            }
            Err(msg) => {
                build_ok_all = false;
                out.build_errors.push(format!("dotnet build çalıştırılamadı: {msg}"));
            }
        }
    }
    if has_npm {
        let has_build_script = std::fs::read_to_string(root.join("package.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| {
                v.get("scripts")
                    .and_then(|s| s.get("build"))
                    .and_then(|b| b.as_str())
                    .map(|_| ())
            })
            .is_some();
        let has_angular_json = root.join("angular.json").is_file();
        if has_build_script || has_angular_json {
            build_attempted = true;
            let (program, args): (&str, Vec<String>) = if has_build_script {
                ("npm", vec!["run".to_string(), "build".to_string()])
            } else {
                (
                    "ng",
                    vec![
                        "build".to_string(),
                        "--configuration".to_string(),
                        "development".to_string(),
                    ],
                )
            };
            match run_tool(task.runner.as_ref(), program, &args, root, DEFAULT_BUILD_TIMEOUT_SECS) {
                Ok(o) if o.success => {}
                Ok(o) => {
                    build_ok_all = false;
                    out.build_errors.push(format!(
                        "{program} {} başarısız (çıkış kodu {:?}): {}",
                        args.join(" "),
                        o.exit_code,
                        error_excerpt(&o.stderr, &o.stdout)
                    ));
                }
                Err(msg) => {
                    build_ok_all = false;
                    out.build_errors
                        .push(format!("{program} {} çalıştırılamadı: {msg}", args.join(" ")));
                }
            }
        } else {
            out.build_note =
                Some("Angular derleme adımı atlandı (build betiği veya angular.json yok).".to_string());
        }
    }
    if !build_attempted {
        out.build_note =
            Some("Derleme adımı yok (uygulanabilir derleme komutu bulunamadı).".to_string());
    }
    out.build_ok = Some(build_ok_all);
    if !build_ok_all {
        // A failed build makes the verification deterministically `unverified`;
        // existing tests are not run (they could not build either).
        out.test_notes
            .push("Derleme başarısız olduğu için testler çalıştırılmadı.".to_string());
        return out;
    }

    let run_dotnet = has_nuget && !discover_dotnet(root).test_projects.is_empty();
    let run_angular = has_npm && {
        let disc = discover_angular(root);
        disc.has_angular_json
            && resolve_angular_project(&disc, None)
                .map(|p| unsupported_project_error(&p).is_none())
                .unwrap_or(false)
    };
    if !run_dotnet && !run_angular {
        out.test_notes
            .push("Projede çalıştırılabilir test bulunamadı; yalnız derleme.".to_string());
        return out;
    }
    out.tests_attempted = true;
    let env = task.test_env();
    let mut frameworks: Vec<TestFramework> = Vec::new();
    if run_dotnet {
        frameworks.push(TestFramework::Dotnet);
    }
    if run_angular {
        frameworks.push(TestFramework::Angular);
    }
    for framework in frameworks {
        match start_and_wait_test_run(&env, workspace, session_id, framework) {
            Err(msg) => {
                out.test_error = Some(match out.test_error.take() {
                    Some(prev) => format!("{prev} {msg}"),
                    None => msg,
                });
            }
            Ok(row) => {
                match framework {
                    TestFramework::Dotnet => out.dotnet_test_run_id = Some(row.id.clone()),
                    TestFramework::Angular => out.angular_test_run_id = Some(row.id.clone()),
                    TestFramework::AngularE2e => {}
                }
                if row.status == "completed" {
                    out.test_summary.passed += row.totals_passed;
                    out.test_summary.failed += row.totals_failed;
                    out.test_summary.skipped += row.totals_skipped;
                    out.test_summary.total =
                        out.test_summary.passed + out.test_summary.failed + out.test_summary.skipped;
                } else {
                    let msg = format!("Test koşusu tamamlanamadı ({}).", row.status);
                    out.test_error = Some(match out.test_error.take() {
                        Some(prev) => format!("{prev} {msg}"),
                        None => msg,
                    });
                }
            }
        }
    }
    out
}

const GUIDANCE_BUILD: &str = "Güncelleme doğrulanmadı. 1) Derleme hatasını inceleyip düzeltin. 2) AI anahtarı bağlıysa 'AI ile analiz et' (E-29) ile düzeltme önerisi alın. 3) Sorun sürerse 'Güncellemeyi geri al' ile güncelleme öncesi duruma dönün.";
const GUIDANCE_TESTS: &str = "Güncelleme doğrulanmadı. 1) Başarısız testlerin çıktısını inceleyin. 2) AI anahtarı bağlıysa 'AI ile analiz et' (E-29) ile düzeltme önerisi alın. 3) Sorun sürerse 'Güncellemeyi geri al' ile güncelleme öncesi duruma dönün.";
const GUIDANCE_SKIPPED: &str = "Güncelleme doğrulanmadı: atlanan testler geçti sayılmaz. 1) Atlanan testleri çalıştırılabilir hale getirin veya kapsam dışı bırakın. 2) Sorun sürerse 'Güncellemeyi geri al' ile güncelleme öncesi duruma dönün.";
const GUIDANCE_TEST_RUN: &str = "Güncelleme doğrulanmadı: test koşusu tamamlanamadı. 1) Testleri elle çalıştırın (dotnet test / ng test). 2) Sorun sürerse 'Güncellemeyi geri al' ile güncelleme öncesi duruma dönün.";
pub(crate) const BUILD_ONLY_NOTE: &str = "Doğrulandı (yalnız derleme - projede test bulunamadı).";

struct UpdateVerdict {
    state: &'static str,
    error_code: Option<&'static str>,
    error_message: Option<String>,
    guidance: Option<&'static str>,
    note: Option<String>,
}

fn compute_update_verdict(outcome: &BuildTestOutcome) -> UpdateVerdict {
    if let Some(err) = &outcome.test_error {
        return UpdateVerdict {
            state: "unverified",
            error_code: Some("TEST_RUN_FAILED"),
            error_message: Some(masked_bounded(err, MAX_ERROR_EXCERPT_CHARS)),
            guidance: Some(GUIDANCE_TEST_RUN),
            note: Some(err.clone()),
        };
    }
    if outcome.build_ok == Some(false) {
        let joined = outcome.build_errors.join(" | ");
        return UpdateVerdict {
            state: "unverified",
            error_code: Some("BUILD_FAILED"),
            error_message: Some(masked_bounded(&joined, MAX_ERROR_EXCERPT_CHARS)),
            guidance: Some(GUIDANCE_BUILD),
            note: Some("Derleme başarısız.".to_string()),
        };
    }
    let s = &outcome.test_summary;
    if s.failed > 0 {
        return UpdateVerdict {
            state: "unverified",
            error_code: Some("TESTS_FAILED"),
            error_message: Some(format!(
                "{} test başarısız ({} geçti, {} atlandı).",
                s.failed, s.passed, s.skipped
            )),
            guidance: Some(GUIDANCE_TESTS),
            note: Some(format!("{} test başarısız.", s.failed)),
        };
    }
    if s.skipped > 0 {
        return UpdateVerdict {
            state: "unverified",
            error_code: Some("TESTS_SKIPPED"),
            error_message: Some(format!(
                "{} test atlandı; atlanan testler geçti sayılmaz.",
                s.skipped
            )),
            guidance: Some(GUIDANCE_SKIPPED),
            note: Some(format!("{} test atlandı; atlanan testler geçti sayılmaz.", s.skipped)),
        };
    }
    if s.total == 0 {
        return UpdateVerdict {
            state: "verified",
            error_code: None,
            error_message: None,
            guidance: None,
            note: Some(BUILD_ONLY_NOTE.to_string()),
        };
    }
    UpdateVerdict {
        state: "verified",
        error_code: None,
        error_message: None,
        guidance: None,
        note: Some(format!("{} test geçti.", s.passed)),
    }
}

// ---------------------------------------------------------------------------
// Background update run
// ---------------------------------------------------------------------------

fn step_set(steps: &mut [PackageUpdateStep], idx: usize, status: &str, message: Option<String>) {
    if let Some(step) = steps.get_mut(idx) {
        step.status = status.to_string();
        step.message = message.map(|m| masked_bounded(&m, MAX_ERROR_EXCERPT_CHARS));
    }
}

fn persist_steps(
    task: &UpdateTask,
    update_id: &str,
    steps: &[PackageUpdateStep],
    files: Option<&[PackageUpdateFile]>,
    diff: Option<&str>,
) {
    let steps_json = serde_json::to_string(steps).unwrap_or_else(|_| "[]".to_string());
    let files_json = files.map(|f| serde_json::to_string(f).unwrap_or_else(|_| "[]".to_string()));
    let conn = task.db.conn();
    let _ = pkg_repo::set_steps(&conn, update_id, &steps_json, files_json.as_deref(), diff);
}

struct SnapshotPrep {
    snapshot_id: String,
    snapshot_dir: PathBuf,
    manifest: Vec<ManifestEntry>,
}

pub(crate) fn run_update_task(task: UpdateTask, update_id: String, approval_id: String) {
    let (update, plan) = {
        let conn = task.db.conn();
        let update = pkg_repo::get_update(&conn, &update_id).ok().flatten();
        let plan = update
            .as_ref()
            .and_then(|u| pkg_repo::get_plan(&conn, &u.plan_id).ok().flatten());
        (update, plan)
    };
    let (Some(update), Some(plan)) = (update, plan) else {
        return;
    };
    let inventory_id = update.inventory_id.clone();
    let items: Vec<PackageUpdateItem> =
        parse_json_col(&update.items_json, "updates.items_json").unwrap_or_default();
    let plan_files: Vec<PlanFileRecord> =
        parse_json_col(&plan.files_json, "update_plans.files_json").unwrap_or_default();
    let inv_items = {
        let conn = task.db.conn();
        pkg_repo::list_items(&conn, &inventory_id).unwrap_or_default()
    };
    let inv_by_id: HashMap<String, InventoryItemRow> =
        inv_items.into_iter().map(|i| (i.id.clone(), i)).collect();
    let workspace = {
        let conn = task.db.conn();
        sessions::get(&conn, &update.session_id)
            .ok()
            .flatten()
            .and_then(|s| workspaces::get(&conn, &s.workspace_id).ok().flatten())
    };
    let Some(workspace) = workspace else {
        fail_update_before_run(
            &task,
            &update,
            &approval_id,
            "workspace_missing",
            "Çalışma klasörü bulunamadı.",
        );
        return;
    };
    let root = PathBuf::from(&workspace.path);
    let has_nuget = items.iter().any(|i| i.ecosystem == "nuget");
    let has_npm = items.iter().any(|i| i.ecosystem == "npm");

    let mut steps: Vec<PackageUpdateStep> = ["snapshot", "edit", "restore", "build", "test"]
        .iter()
        .map(|s| PackageUpdateStep {
            step: (*s).to_string(),
            status: "pending".to_string(),
            message: None,
        })
        .collect();

    // ---- 1) snapshot ------------------------------------------------------
    step_set(&mut steps, 0, "running", None);
    persist_steps(&task, &update_id, &steps, None, None);
    task.progress(&update_id, &inventory_id, "snapshot", "running");
    let mut snapshot_paths: Vec<String> = plan_files.iter().map(|f| f.path.clone()).collect();
    for item in &items {
        let Some(inv) = item.item_id.as_deref().and_then(|id| inv_by_id.get(id)) else {
            continue;
        };
        let Some(src) = inv.source_file.as_deref() else { continue };
        let dir = parent_dir(&src.replace('\\', "/"));
        let lock = match item.ecosystem.as_str() {
            "nuget" => join_rel(&dir, "packages.lock.json"),
            "npm" => join_rel(&dir, "package-lock.json"),
            _ => continue,
        };
        if !snapshot_paths.contains(&lock) {
            snapshot_paths.push(lock);
        }
    }
    if root.join("global.json").is_file() && !snapshot_paths.iter().any(|p| p == "global.json") {
        snapshot_paths.push("global.json".to_string());
    }
    let snapshot_id = new_id();
    let snapshot_dir = task.data_dir.join("snapshots").join(&snapshot_id);
    let taken = match take_snapshot(&snapshot_dir, &root, &snapshot_paths) {
        Ok(t) => t,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&snapshot_dir);
            step_set(&mut steps, 0, "failed", Some(e.message.clone()));
            task.progress(&update_id, &inventory_id, "snapshot", "failed");
            fail_update_before_run(&task, &update, &approval_id, "SNAPSHOT_FAILED", &e.message);
            return;
        }
    };
    let manifest_json = match serde_json::to_string(&taken.manifest) {
        Ok(j) => j,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&snapshot_dir);
            fail_update_before_run(&task, &update, &approval_id, "SNAPSHOT_FAILED", &e.to_string());
            return;
        }
    };
    let started_at = now_utc();
    let running = {
        let mut conn = task.db.conn();
        immediate_transaction(&mut conn, |tx| {
            snapshots::insert(
                tx,
                &NewSnapshotRow {
                    id: &snapshot_id,
                    session_id: &update.session_id,
                    workspace_id: &workspace.id,
                    purpose: "package_update",
                    ref_id: &update_id,
                    dir_path: &format!("snapshots/{snapshot_id}"),
                    manifest_json: &manifest_json,
                    file_count: taken.file_count,
                    bytes: taken.bytes,
                    created_at: &started_at,
                },
            )?;
            let ok = pkg_repo::mark_running(tx, &update_id, &snapshot_id, &approval_id, &started_at)?;
            pkg_repo::set_plan_state(tx, &update.plan_id, "running", Some(&started_at))?;
            Ok(ok)
        })
        .unwrap_or(false)
    };
    if !running {
        let _ = std::fs::remove_dir_all(&snapshot_dir);
        return;
    }
    let prep = SnapshotPrep {
        snapshot_id,
        snapshot_dir,
        manifest: taken.manifest.clone(),
    };
    step_set(
        &mut steps,
        0,
        "done",
        Some(format!("{} dosya geri dönüş noktasına kopyalandı.", taken.file_count)),
    );
    persist_steps(&task, &update_id, &steps, None, None);
    task.progress(&update_id, &inventory_id, "snapshot", "done");

    // ---- 2) edit dependency files ----------------------------------------
    step_set(&mut steps, 1, "running", None);
    persist_steps(&task, &update_id, &steps, None, None);
    task.progress(&update_id, &inventory_id, "edit", "running");
    let mut edits_by_path: HashMap<String, Vec<FileEdit>> = HashMap::new();
    for item in &items {
        let Some(inv) = item.item_id.as_deref().and_then(|id| inv_by_id.get(id)) else {
            continue;
        };
        let Some(src) = inv.source_file.as_deref() else { continue };
        edits_by_path
            .entry(src.replace('\\', "/"))
            .or_default()
            .push(FileEdit {
                ecosystem: item.ecosystem.clone(),
                name: item.package.clone(),
                to_version: item.to_version.clone(),
            });
    }
    let mut writes: Vec<(String, Vec<u8>)> = Vec::new();
    let mut diff_text = String::new();
    let mut edit_error: Option<(String, String)> = None;
    for file in &plan_files {
        let path = file.path.replace('\\', "/");
        let Some(edits) = edits_by_path.get(&path) else {
            edit_error = Some(("EDIT_FAILED".to_string(), format!("{path}: planlı düzenleme yok")));
            break;
        };
        let content = match read_text(&root, &path, MAX_EDIT_FILE_BYTES) {
            Ok(c) => c,
            Err(e) => {
                edit_error = Some(("EDIT_FAILED".to_string(), format!("{path}: {}", e.message)));
                break;
            }
        };
        match edit_manifest(&path, &content, edits) {
            Ok(new_content) => {
                let line_diff = unified_diff(&path, &content, &new_content);
                if diff_text.len() < MAX_DIFF_CHARS {
                    let remaining = MAX_DIFF_CHARS.saturating_sub(diff_text.len());
                    let part: String = line_diff.unified.chars().take(remaining).collect();
                    diff_text.push_str(&part);
                }
                writes.push((path, new_content.into_bytes()));
            }
            Err(e) => {
                edit_error = Some(("EDIT_FAILED".to_string(), format!("{path}: {}", e.message)));
                break;
            }
        }
    }
    let mut files_out: Vec<PackageUpdateFile> = plan_files
        .iter()
        .map(|f| PackageUpdateFile {
            path: f.path.clone(),
            change_type: f.change_type.clone(),
            before_sha256: f.before_sha256.clone(),
            after_sha256: None,
        })
        .collect();
    if edit_error.is_none() {
        match apply_writes(&root, &writes) {
            Ok(written) => {
                let map: HashMap<String, String> = written.into_iter().collect();
                for file in &mut files_out {
                    file.after_sha256 = map.get(&file.path).cloned();
                }
            }
            Err(e) => {
                edit_error = Some(("WRITE_FAILED".to_string(), e.message.clone()));
            }
        }
    }
    if let Some((code, message)) = edit_error {
        // Restore the snapshot so the workspace stays in its pre-update state.
        let _ = restore_snapshot(&prep.snapshot_dir, &root, &prep.manifest);
        {
            let conn = task.db.conn();
            let _ = snapshots::mark_restored(&conn, &prep.snapshot_id, &now_utc());
        }
        let _ = std::fs::remove_dir_all(&prep.snapshot_dir);
        step_set(&mut steps, 1, "failed", Some(message.clone()));
        task.progress(&update_id, &inventory_id, "edit", "failed");
        let final_steps = serde_json::to_string(&steps).unwrap_or_else(|_| "[]".to_string());
        let final_files = serde_json::to_string(&files_out).unwrap_or_else(|_| "[]".to_string());
        fail_running_update(
            &task,
            &update,
            &approval_id,
            "failed",
            &final_steps,
            &final_files,
            None,
            Some(&code),
            Some(&message),
        );
        return;
    }
    let diff_opt = if diff_text.trim().is_empty() {
        None
    } else {
        Some(redact(&diff_text))
    };
    step_set(
        &mut steps,
        1,
        "done",
        Some(format!("{} bağımlılık dosyası güncellendi.", files_out.len())),
    );
    persist_steps(&task, &update_id, &steps, Some(&files_out), diff_opt.as_deref());
    task.progress(&update_id, &inventory_id, "edit", "done");

    // ---- 3) restore -------------------------------------------------------
    step_set(&mut steps, 2, "running", None);
    persist_steps(&task, &update_id, &steps, Some(&files_out), diff_opt.as_deref());
    task.progress(&update_id, &inventory_id, "restore", "running");
    let mut restore_messages: Vec<String> = Vec::new();
    let mut restore_failed = false;
    if has_nuget {
        let force_evaluate = plan_files.iter().any(|f| {
            let dir = parent_dir(&f.path.replace('\\', "/"));
            root.join(join_rel(&dir, "packages.lock.json")).is_file()
        });
        let mut args = vec!["restore".to_string()];
        if force_evaluate {
            args.push("--force-evaluate".to_string());
        }
        match run_tool(task.runner.as_ref(), "dotnet", &args, &root, DEFAULT_RESTORE_TIMEOUT_SECS) {
            Ok(o) if o.success => restore_messages.push(format!("dotnet {}", args.join(" "))),
            Ok(o) => {
                restore_failed = true;
                restore_messages.push(format!(
                    "dotnet {} başarısız (çıkış kodu {:?}): {}",
                    args.join(" "),
                    o.exit_code,
                    error_excerpt(&o.stderr, &o.stdout)
                ));
            }
            Err(msg) => {
                restore_failed = true;
                restore_messages.push(format!("dotnet {} çalıştırılamadı: {msg}", args.join(" ")));
            }
        }
    }
    if has_npm {
        for args in [
            vec!["install".to_string(), "--package-lock-only".to_string()],
            vec!["ci".to_string()],
        ] {
            match run_tool(task.runner.as_ref(), "npm", &args, &root, DEFAULT_RESTORE_TIMEOUT_SECS) {
                Ok(o) if o.success => restore_messages.push(format!("npm {}", args.join(" "))),
                Ok(o) => {
                    restore_failed = true;
                    restore_messages.push(format!(
                        "npm {} başarısız (çıkış kodu {:?}): {}",
                        args.join(" "),
                        o.exit_code,
                        error_excerpt(&o.stderr, &o.stdout)
                    ));
                    break;
                }
                Err(msg) => {
                    restore_failed = true;
                    restore_messages.push(format!("npm {} çalıştırılamadı: {msg}", args.join(" ")));
                    break;
                }
            }
        }
    }
    let restore_message = restore_messages.join("; ");
    step_set(
        &mut steps,
        2,
        if restore_failed { "failed" } else { "done" },
        Some(restore_message.clone()),
    );
    persist_steps(&task, &update_id, &steps, Some(&files_out), diff_opt.as_deref());
    task.progress(
        &update_id,
        &inventory_id,
        "restore",
        if restore_failed { "failed" } else { "done" },
    );

    // ---- 4+5) build + existing tests + verdict ----------------------------
    step_set(&mut steps, 3, "running", None);
    persist_steps(&task, &update_id, &steps, Some(&files_out), diff_opt.as_deref());
    task.progress(&update_id, &inventory_id, "build", "running");
    let outcome = execute_build_and_tests(&task, &workspace, &update.session_id, has_nuget, has_npm);
    let verdict = compute_update_verdict(&outcome);
    let mut build_msg = Vec::new();
    if let Some(note) = &outcome.build_note {
        build_msg.push(note.clone());
    }
    if !outcome.build_errors.is_empty() {
        build_msg.push(outcome.build_errors.join(" | "));
    }
    if restore_failed {
        build_msg.push(format!("Geri yükleme adımı başarısız: {restore_message}"));
    }
    let build_status = if outcome.build_ok == Some(false) { "failed" } else { "done" };
    step_set(
        &mut steps,
        3,
        build_status,
        if build_msg.is_empty() { None } else { Some(build_msg.join(" ")) },
    );
    task.progress(&update_id, &inventory_id, "build", build_status);

    let test_status = if outcome.test_error.is_some() {
        "failed"
    } else if !outcome.tests_attempted {
        "skipped"
    } else if outcome.test_summary.failed > 0 || outcome.test_summary.skipped > 0 {
        "failed"
    } else {
        "done"
    };
    let mut test_msg: Vec<String> = Vec::new();
    test_msg.extend(outcome.test_notes.clone());
    if outcome.tests_attempted {
        test_msg.push(format!(
            "{} geçti, {} başarısız, {} atlandı (toplam {}). Atlanan testler geçti sayılmaz.",
            outcome.test_summary.passed,
            outcome.test_summary.failed,
            outcome.test_summary.skipped,
            outcome.test_summary.total
        ));
    }
    if let Some(err) = &outcome.test_error {
        test_msg.push(err.clone());
    }
    if verdict.state == "verified" && outcome.test_summary.total == 0 {
        if let Some(note) = &verdict.note {
            test_msg.push(note.clone());
        }
    }
    step_set(&mut steps, 4, test_status, Some(test_msg.join(" ")));
    task.progress(&update_id, &inventory_id, "test", test_status);

    // Record the post-update hashes (after restore/build/tests) for revert validation.
    let mut final_manifest: Vec<ManifestEntry> = prep.manifest.clone();
    for entry in &mut final_manifest {
        entry.sha256_after = file_sha256(&root, &entry.path).ok().flatten();
    }
    if let Ok(manifest_json) = serde_json::to_string(&final_manifest) {
        let conn = task.db.conn();
        let _ = snapshots::set_manifest(&conn, &prep.snapshot_id, &manifest_json);
    }

    let finished = now_utc();
    let steps_json = serde_json::to_string(&steps).unwrap_or_else(|_| "[]".to_string());
    let files_json = serde_json::to_string(&files_out).unwrap_or_else(|_| "[]".to_string());
    let summary_json =
        serde_json::to_string(&outcome.test_summary).unwrap_or_else(|_| "{}".to_string());
    let error_message = verdict.error_message.clone();
    let guidance = verdict.guidance.map(|s| s.to_string());
    let inventory_for_event = inventory_id.clone();
    let update_id_for_event = update_id.clone();
    {
        let mut conn = task.db.conn();
        let result: Result<(), duyarga_store::StoreError> = immediate_transaction(&mut conn, |tx| {
            pkg_repo::complete_run(
                tx,
                &CompleteUpdate {
                    id: &update_id,
                    final_state: verdict.state,
                    files_json: &files_json,
                    steps_json: &steps_json,
                    diff: diff_opt.as_deref(),
                    build_ok: outcome.build_ok,
                    test_summary_json: Some(&summary_json),
                    error_code: verdict.error_code,
                    error_message: error_message.as_deref(),
                    guidance: guidance.as_deref(),
                    dotnet_test_run_id: outcome.dotnet_test_run_id.as_deref(),
                    angular_test_run_id: outcome.angular_test_run_id.as_deref(),
                    finished_at: &finished,
                },
            )?;
            pkg_repo::set_plan_state(tx, &update.plan_id, verdict.state, Some(&finished))?;
            let result_json = json!({
                "update_id": update_id,
                "state": verdict.state,
                "build_ok": outcome.build_ok,
                "test_summary": outcome.test_summary,
                "error_code": verdict.error_code,
            })
            .to_string();
            approvals::mark_executed(tx, &approval_id, &finished, &result_json)?;
            Ok(())
        });
        let _ = result;
    }
    task.progress(&update_id_for_event, &inventory_for_event, "test", test_status);
    task.inventory_updated(&inventory_for_event);
}

/// Failure before the update run itself starts (snapshot / workspace missing):
/// the update becomes `failed` and the approval `failed`.
fn fail_update_before_run(
    task: &UpdateTask,
    update: &UpdateRow,
    approval_id: &str,
    error_code: &str,
    message: &str,
) {
    let finished = now_utc();
    let steps_json = serde_json::to_string(&vec![PackageUpdateStep {
        step: "snapshot".to_string(),
        status: "failed".to_string(),
        message: Some(masked_bounded(message, MAX_ERROR_EXCERPT_CHARS)),
    }])
    .unwrap_or_else(|_| "[]".to_string());
    {
        let mut conn = task.db.conn();
        let _ = immediate_transaction(&mut conn, |tx| {
            let _ = pkg_repo::complete_failed_from_approved(
                tx,
                &update.id,
                "failed",
                error_code,
                &masked_bounded(message, MAX_ERROR_EXCERPT_CHARS),
                &steps_json,
                &finished,
            )?;
            pkg_repo::set_plan_state(tx, &update.plan_id, "failed", Some(&finished))?;
            let result_json = json!({ "update_id": update.id, "state": "failed", "error_code": error_code })
                .to_string();
            approvals::mark_failed(tx, approval_id, &finished, error_code, &result_json)?;
            Ok(())
        });
    }
    task.inventory_updated(&update.inventory_id);
}

/// Failure after the run started and marked itself running (edit failed,
/// snapshot restored).
#[allow(clippy::too_many_arguments)]
fn fail_running_update(
    task: &UpdateTask,
    update: &UpdateRow,
    approval_id: &str,
    final_state: &str,
    steps_json: &str,
    files_json: &str,
    diff: Option<&str>,
    error_code: Option<&str>,
    message: Option<&str>,
) {
    let finished = now_utc();
    let masked = message.map(|m| masked_bounded(m, MAX_ERROR_EXCERPT_CHARS));
    {
        let mut conn = task.db.conn();
        let _ = immediate_transaction(&mut conn, |tx| {
            pkg_repo::complete_run(
                tx,
                &CompleteUpdate {
                    id: &update.id,
                    final_state,
                    files_json,
                    steps_json,
                    diff,
                    build_ok: None,
                    test_summary_json: None,
                    error_code,
                    error_message: masked.as_deref(),
                    guidance: Some(GUIDANCE_BUILD),
                    dotnet_test_run_id: None,
                    angular_test_run_id: None,
                    finished_at: &finished,
                },
            )?;
            pkg_repo::set_plan_state(tx, &update.plan_id, final_state, Some(&finished))?;
            let result_json = json!({ "update_id": update.id, "state": final_state, "error_code": error_code })
                .to_string();
            approvals::mark_executed(tx, approval_id, &finished, &result_json)?;
            Ok(())
        });
    }
    task.inventory_updated(&update.inventory_id);
}

impl Engine {
    /// Approves a `package_update` approval (#19): re-validates the planned file
    /// hashes, requires `major_ack` for major updates, consumes the approval and
    /// spawns the background update run. Returns the update id.
    pub(crate) fn approve_package_update(
        &self,
        approval: &ApprovalRow,
        payload: &Value,
        merged: &ApprovalConfirmations,
        now: &str,
    ) -> Result<String, ApiError> {
        let update_id = payload
            .get("update_id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| approval.subject_id.clone());
        let update = {
            let conn = self.db.conn();
            pkg_repo::get_update(&conn, &update_id).map_err(map_store_error)?
        }
        .ok_or_else(|| update_not_found(&update_id))?;
        if update.state != "proposed" {
            {
                let conn = self.db.conn();
                let _ = approvals::invalidate(&conn, &approval.id, now, "update_not_proposed");
            }
            return Err(ApiError::with_details(
                ErrorCode::ApprovalContextChanged,
                "The update is no longer proposed; the approval was invalidated.",
                json!({ "approval_id": approval.id, "update_id": update_id, "reason": "update_not_proposed", "retryable": false }),
            ));
        }
        if update.has_major && merged.major_ack != Some(true) {
            return Err(ApiError::with_details(
                ErrorCode::ApprovalConfirmationRequired,
                "This package update includes a major update; confirm with major_ack=true.",
                json!({
                    "approval_id": approval.id,
                    "update_id": update_id,
                    "has_major": true,
                    "required": ["major_ack"],
                }),
            ));
        }
        let plan = {
            let conn = self.db.conn();
            pkg_repo::get_plan(&conn, &update.plan_id).map_err(map_store_error)?
        }
        .ok_or_else(|| ApiError::internal("update plan is missing"))?;
        let plan_files: Vec<PlanFileRecord> =
            parse_json_col(&plan.files_json, "update_plans.files_json")?;
        let (_session, workspace) = load_session_workspace(self, &update.session_id)?;
        let root = Path::new(&workspace.path);
        let mut changed: Vec<String> = Vec::new();
        for f in &plan_files {
            let current = file_sha256(root, &f.path).map_err(|e| ApiError::internal(e.message))?;
            if current.as_deref() != f.before_sha256.as_deref() {
                changed.push(f.path.clone());
            }
        }
        if !changed.is_empty() {
            let message = "The workspace files changed after the update was planned; the approval was invalidated.";
            {
                let mut conn = self.db.conn();
                let _ = immediate_transaction(&mut conn, |tx| {
                    approvals::invalidate(tx, &approval.id, now, "file_hash_changed")?;
                    pkg_repo::abort(
                        tx,
                        &update_id,
                        "cancelled",
                        Some("APPROVAL_CONTEXT_CHANGED"),
                        Some(message),
                        now,
                    )?;
                    pkg_repo::set_plan_state(tx, &update.plan_id, "cancelled", Some(now))?;
                    Ok(())
                });
            }
            self.emit(Event::PackagesUpdated(PackagesUpdatedEvent {
                inventory_id: update.inventory_id.clone(),
            }));
            return Err(ApiError::with_details(
                ErrorCode::ApprovalContextChanged,
                message,
                json!({
                    "approval_id": approval.id,
                    "update_id": update_id,
                    "reason": "file_hash_changed",
                    "files": changed,
                    "retryable": true,
                }),
            ));
        }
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
                if changed {
                    pkg_repo::mark_approved(tx, &update_id, &approval.id, now)?;
                    pkg_repo::set_plan_state(tx, &update.plan_id, "approved", Some(now))?;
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
        let task = self.update_task();
        let update_for_thread = update_id.clone();
        let approval_for_thread = approval.id.clone();
        let spawn_result = std::thread::Builder::new()
            .name(format!("package-update-{}", &update_id[..8.min(update_id.len())]))
            .spawn(move || {
                run_update_task(task, update_for_thread, approval_for_thread);
            });
        if spawn_result.is_err() {
            let finished = now_utc();
            {
                let mut conn = self.db.conn();
                let _ = immediate_transaction(&mut conn, |tx| {
                    pkg_repo::abort(
                        tx,
                        &update_id,
                        "failed",
                        Some("SPAWN_FAILED"),
                        Some("Güncelleme görevi başlatılamadı."),
                        &finished,
                    )?;
                    pkg_repo::set_plan_state(tx, &update.plan_id, "failed", Some(&finished))?;
                    let result_json =
                        json!({ "update_id": update_id, "state": "failed", "error": "spawn_failed" })
                            .to_string();
                    approvals::mark_executed(tx, &approval.id, &finished, &result_json)?;
                    Ok(())
                });
            }
            self.emit(Event::PackagesUpdated(PackagesUpdatedEvent {
                inventory_id: update.inventory_id.clone(),
            }));
        }
        Ok(update_id)
    }

    /// Reject / cancel: the update becomes `cancelled`, no file is touched.
    pub(crate) fn abort_package_update(&self, update_id: &str, error_code: &str, now: &str) {
        let Ok(Some(update)) = (|| {
            let conn = self.db.conn();
            pkg_repo::get_update(&conn, update_id)
        })() else {
            return;
        };
        {
            let mut conn = self.db.conn();
            let _ = immediate_transaction(&mut conn, |tx| {
                pkg_repo::abort(tx, update_id, "cancelled", Some(error_code), None, now)?;
                pkg_repo::set_plan_state(tx, &update.plan_id, "cancelled", Some(now))?;
                Ok(())
            });
        }
        self.emit(Event::PackagesUpdated(PackagesUpdatedEvent {
            inventory_id: update.inventory_id,
        }));
    }
}

// ---------------------------------------------------------------------------
// #20 - post-update AI error analysis + approved fix
// ---------------------------------------------------------------------------

pub(crate) const UPDATE_FIX_INSTRUCTION: &str = "Sen Duyarga'nın paket güncellemesi sonrası hata analizi asistanısın. Sana gönderilen güncelleme özeti (paketler, eski → yeni sürüm), derleme/test hata kesiti, başarısız test özetleri ve ilgili dosya bölümlerine göre hatanın kök nedenini açıkla ve hatayı giderecek en küçük düzeltmeyi öner. Yalnızca şu biçimde tek bir JSON nesnesi döndür: {\"summary\": \"<kısa Türkçe özet>\", \"root_cause\": \"<kök neden paragrafı>\", \"edits\": [{\"path\": \"<göreli dosya yolu>\", \"find\": \"<dosyada tam olarak bir kez geçen mevcut metin>\", \"replace\": \"<yeni metin>\"}]}. Başka açıklama, markdown veya kod bloğu ekleme. Testleri silme, atlama, devre dışı bırakma veya beklenen değerini değiştirme; test beklentisi değişikliği yalnız açık kullanıcı onayıyla ve raporda ayrı kalem olarak yapılır. Yalnızca gönderilen dosya bölümleriyle ilgili dosyaları düzenle.";

const MAX_FAILURE_MESSAGE_CHARS: usize = 2000;
const MAX_STACK_LINES: usize = 12;
const MAX_STACK_CHARS: usize = 1500;
const WINDOW_RADIUS: usize = 20;
const WINDOW_MAX_LINES: usize = 120;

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

/// Extracts `(file, line)` locations of compiler/build errors from a text
/// excerpt (`.NET` `file(line,col): error CSxxxx` and TypeScript
/// `file:line:col - error TSxxxx` forms).
fn error_locations(text: &str) -> Vec<(String, Option<i64>)> {
    let mut out: Vec<(String, Option<i64>)> = Vec::new();
    let Ok(dotnet_re) = Regex::new(r"([A-Za-z0-9_./\\-]+\.(?:cs|ts|html|json|scss))\((\d+)[,)]") else {
        return out;
    };
    let Ok(ts_re) = Regex::new(r"([A-Za-z0-9_./\\-]+\.(?:cs|ts|html|json|scss)):(\d+):\d+") else {
        return out;
    };
    for re in [&dotnet_re, &ts_re] {
        for cap in re.captures_iter(text) {
            let file = cap[1].replace('\\', "/");
            let line = cap[2].parse::<i64>().ok();
            if !out.iter().any(|(f, l)| f == &file && *l == line) {
                out.push((file, line));
            }
        }
    }
    out
}

fn fail_update_fix_call(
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

fn update_fix_prepare_result(call: &AiCallRow) -> Result<UpdateFixPrepareAiResult, ApiError> {
    let ctx: StoredContext = serde_json::from_str(&call.context_manifest_json)
        .map_err(|e| ApiError::internal(format!("ai_calls.context_manifest_json invalid: {e}")))?;
    let provider_ref = parse_provider_ref(&call.provider)?;
    let provider_label = provider_ref.e13_label();
    Ok(UpdateFixPrepareAiResult {
        ai_call_id: call.id.clone(),
        update_id: call.linked_entity_id.clone().unwrap_or_default(),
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

impl Engine {
    pub(crate) fn cmd_packages_fix_prepare_ai(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: PackagesFixPrepareAiParams = parse_params(params)?;
        let update_id = p.update_id.trim();
        if update_id.is_empty() {
            return Err(ApiError::param("update_id", "update_id must not be empty"));
        }
        let client_request_id = normalize_client_request_id(p.client_request_id.as_deref())?;
        let update = {
            let conn = self.db.conn();
            pkg_repo::get_update(&conn, update_id).map_err(map_store_error)?
        }
        .ok_or_else(|| update_not_found(update_id))?;
        if update.state != "unverified" {
            return Err(update_fix_not_applicable(
                update_id,
                &update.state,
                "update_not_unverified",
                "AI error analysis is available only for an unverified (failed verification) package update.",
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
                if existing.purpose == "update_fix"
                    && existing.linked_entity_id.as_deref() == Some(update_id)
                {
                    if existing.status == "awaiting_approval" {
                        return to_value(update_fix_prepare_result(&existing)?);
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
            ai_repo::pending_call_for_entity(&conn, "update", update_id).map_err(map_store_error)?
        } {
            if existing.purpose == "update_fix" {
                return to_value(update_fix_prepare_result(&existing)?);
            }
            return Err(ApiError::param(
                "update_id",
                "another AI call for this update is still awaiting approval",
            ));
        }
        let (_session, workspace) = load_session_workspace(self, &update.session_id)?;
        let root = Path::new(&workspace.path);

        let update_items: Vec<PackageUpdateItem> =
            parse_json_col(&update.items_json, "updates.items_json")?;
        let steps: Vec<PackageUpdateStep> = parse_json_col(&update.steps_json, "updates.steps_json")?;
        let test_summary: Option<PackageUpdateTestSummary> = match &update.test_summary_json {
            Some(raw) => Some(parse_json_col(raw, "updates.test_summary_json")?),
            None => None,
        };

        let mut items: Vec<StoredItem> = vec![build_item(
            "instruction",
            "Talimat",
            "system",
            UPDATE_FIX_INSTRUCTION,
        )];
        let summary_value = json!({
            "items": update_items.iter().map(|i| json!({
                "package": i.package,
                "ecosystem": i.ecosystem,
                "from_version": i.from_version,
                "to_version": i.to_version,
                "update_type": i.update_type,
            })).collect::<Vec<_>>(),
            "state": update.state,
            "build_ok": update.build_ok,
            "error_code": update.error_code,
            "test_summary": test_summary,
        });
        items.push(build_item(
            "update_summary",
            "Güncelleme özeti",
            "update_summary",
            &serde_json::to_string_pretty(&summary_value).unwrap_or_else(|_| "{}".to_string()),
        ));

        let mut raw_errors = String::new();
        if let Some(message) = &update.error_message {
            raw_errors.push_str(message);
            raw_errors.push('\n');
        }
        for step in &steps {
            if step.status == "failed" {
                if let Some(message) = &step.message {
                    raw_errors.push_str(message);
                    raw_errors.push('\n');
                }
            }
        }
        let error_text = truncate_chars(&redact(&raw_errors), MAX_MANIFEST_ITEM_CHARS);
        if !error_text.trim().is_empty() {
            items.push(build_item(
                "build_error",
                "Hata çıktısı (kesit)",
                "build_error",
                &error_text,
            ));
        }

        // Failed test results of the verification runs (bounded).
        let mut failed_tests: Vec<Value> = Vec::new();
        let mut failed_locations: Vec<(String, Option<i64>)> = Vec::new();
        for run_id in [&update.dotnet_test_run_id, &update.angular_test_run_id]
            .into_iter()
            .flatten()
        {
            let results = {
                let conn = self.db.conn();
                tests_repo::results_for_run(&conn, run_id).unwrap_or_default()
            };
            for result in results.into_iter().filter(|r| r.status == "failed") {
                if failed_tests.len() >= MAX_FAILED_TESTS_IN_MANIFEST {
                    break;
                }
                if let Some(file) = result.location_file.as_deref() {
                    let normalized = file.replace('\\', "/");
                    if !failed_locations.iter().any(|(f, _)| f == &normalized) {
                        failed_locations.push((normalized, result.location_line));
                    }
                }
                failed_tests.push(json!({
                    "test_key": result.test_key,
                    "name": result.name,
                    "failure_message": result.failure_message.as_deref().map(|m| truncate_chars(m.trim(), MAX_FAILURE_MESSAGE_CHARS)),
                    "location_file": result.location_file,
                    "location_line": result.location_line,
                    "stack_summary": result.stack_trace.as_deref().map(|s| summarize_stack(s.trim())),
                }));
            }
        }
        if !failed_tests.is_empty() {
            let text = serde_json::to_string_pretty(&failed_tests).unwrap_or_else(|_| "[]".to_string());
            items.push(build_item(
                "failed_tests",
                "Başarısız testler",
                "failed_tests",
                &truncate_chars(&redact(&text), 12 * 1024),
            ));
        }

        // Related source windows around error locations (≤3 windows, ≤120 lines each).
        let mut locations = error_locations(&raw_errors);
        for loc in failed_locations {
            if !locations.iter().any(|(f, _)| f == &loc.0) {
                locations.push(loc);
            }
        }
        let mut windows_added = 0usize;
        let rules = self.rules_snapshot();
        for (file, line) in locations {
            if windows_added >= MAX_FILE_WINDOWS {
                break;
            }
            if let Some(item) = file_window_item(root, &file, line, &rules) {
                items.push(item);
                windows_added += 1;
            }
        }

        let ctx = StoredContext {
            schema: CONTEXT_SCHEMA.to_string(),
            provider: connection.provider.clone(),
            model: connection.model.clone(),
            request_kind: "update_fix".to_string(),
            items,
            not_sent: vec![
                "projenin geri kalanı".to_string(),
                "diğer dosyalar".to_string(),
                "geçen test sonuçları (yalnız başarısızlar gönderilir)".to_string(),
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
                &NewAiCallRow {
                    id: &call_id,
                    session_id: Some(&update.session_id),
                    workspace_id: Some(&workspace.id),
                    provider: &connection.provider,
                    model: &connection.model,
                    base_url: connection.base_url.as_deref(),
                    purpose: "update_fix",
                    linked_entity_type: Some("update"),
                    linked_entity_id: Some(update_id),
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
        to_value(update_fix_prepare_result(&call)?)
    }
}

/// Completes an `update_fix` AI call whose provider response arrived: parses
/// `{summary, root_cause?, edits}` through the existing fix parser + guard
/// pipeline and stores a `proposed` fix (`origin='ai_update_fix'`, linked to
/// the update). Never writes workspace files.
pub(crate) fn finish_update_fix_ai_call(
    engine: &Engine,
    call: &AiCallRow,
    response_text: &str,
    http_status: Option<i64>,
    response_sha256: &str,
    finished: &str,
) -> Result<Value, ApiError> {
    let update_id = call.linked_entity_id.clone().unwrap_or_default();
    let update = {
        let conn = engine.db.conn();
        pkg_repo::get_update(&conn, &update_id).map_err(map_store_error)?
    };
    let Some(update) = update else {
        return Err(fail_update_fix_call(
            engine,
            &call.id,
            ErrorCode::FixNotApplicable,
            "The package update of this AI call no longer exists.",
            http_status,
            Some(response_sha256),
            None,
            None,
        ));
    };
    let proposal = match parse_test_fix_proposal(response_text) {
        Ok(p) => p,
        Err(err) => {
            return Err(fail_update_fix_call(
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
        return Err(fail_update_fix_call(
            engine,
            &call.id,
            ErrorCode::FixNotApplicable,
            "The workspace of this update fix no longer exists.",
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
            return Err(fail_update_fix_call(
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
        "update_id": update_id,
    });
    if let Some(root_cause) = &proposal.root_cause {
        diff_value["root_cause"] = json!(root_cause);
    }
    let diff_json = serde_json::to_string(&diff_value).map_err(|e| ApiError::internal(e.to_string()))?;
    let fix_id = new_id();
    let session_id = call
        .session_id
        .clone()
        .ok_or_else(|| ApiError::internal("update_fix AI call has no session_id"))?;
    {
        let mut conn = engine.db.conn();
        immediate_transaction(&mut conn, |tx| {
            fixes_repo::insert(
                tx,
                &NewFixRow {
                    id: &fix_id,
                    session_id: &session_id,
                    finding_id: None,
                    test_result_id: None,
                    update_id: Some(&update_id),
                    origin: "ai_update_fix",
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
            json!({ "ai_call_id": call.id, "fix_id": fix_id, "guard_result": guard_result, "update_id": update_id }),
        ));
    }
    let _ = update;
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

impl Engine {
    /// Applies an approved update fix (`kind='update_fix_apply'`): snapshot
    /// (`purpose='update_fix_apply'`) → atomic write → full build + existing
    /// tests rerun → `verified` / `still_open` / `unverified`. The update itself
    /// stays `unverified`; `fix.revert` and `packages.update.revert` stay
    /// separate actions. Returns `(test_run_id, update_id)`.
    pub(crate) fn approve_update_fix_apply(
        &self,
        approval: &ApprovalRow,
        fix: &FixRow,
        merged: &ApprovalConfirmations,
        now: &str,
    ) -> Result<(Option<String>, String), ApiError> {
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
        let update_id = fix
            .update_id
            .clone()
            .ok_or_else(|| ApiError::internal("update fix has no update_id"))?;
        let update = {
            let conn = self.db.conn();
            pkg_repo::get_update(&conn, &update_id).map_err(map_store_error)?
        }
        .ok_or_else(|| update_not_found(&update_id))?;
        if update.state != "unverified" {
            {
                let mut conn = self.db.conn();
                let _ = immediate_transaction(&mut conn, |tx| {
                    approvals::invalidate(tx, &approval.id, now, "update_not_unverified")?;
                    fixes_repo::mark_invalidated(tx, &fix.id, "update_not_unverified")?;
                    Ok(())
                });
            }
            self.emit(Event::FixUpdated(FixUpdatedEvent {
                fix_id: fix.id.clone(),
                state: "invalidated".to_string(),
                rescan_outcome: None,
            }));
            return Err(ApiError::with_details(
                ErrorCode::UpdateInvalidState,
                "The update is no longer unverified; the update-fix approval was invalidated.",
                json!({
                    "approval_id": approval.id,
                    "fix_id": fix.id,
                    "update_id": update_id,
                    "state": update.state,
                    "reason": "update_not_unverified",
                }),
            ));
        }
        let (_session, workspace) = load_session_workspace(self, &fix.session_id)?;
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
                let _ = immediate_transaction(&mut conn, |tx| {
                    approvals::invalidate(tx, &approval.id, now, "context_changed")?;
                    fixes_repo::mark_invalidated(tx, &fix.id, "context_changed")?;
                    Ok(())
                });
            }
            self.emit(Event::FixUpdated(FixUpdatedEvent {
                fix_id: fix.id.clone(),
                state: "invalidated".to_string(),
                rescan_outcome: None,
            }));
            return Err(ApiError::with_details(
                ErrorCode::ApprovalContextChanged,
                "The workspace files changed after the fix was prepared; the approval was invalidated.",
                json!({
                    "approval_id": approval.id,
                    "fix_id": fix.id,
                    "update_id": update_id,
                    "reason": "file_hash_changed",
                    "files": changed,
                    "retryable": true,
                }),
            ));
        }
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
        let patch = match rebuild_patch(root, &fix.diff_json) {
            Ok(p) => p,
            Err(err) => {
                return Err(self.fail_fix_apply(&approval.id, &fix.id, now, "rebuild_failed", &err.message))
            }
        };
        for file in &patch.files {
            let expected = base_manifest.iter().find(|b| b.path == file.path);
            if expected.map(|b| b.sha256.as_str()) != Some(file.before_sha256.as_str()) {
                {
                    let mut conn = self.db.conn();
                    let _ = immediate_transaction(&mut conn, |tx| {
                        approvals::invalidate(tx, &approval.id, now, "context_changed")?;
                        fixes_repo::mark_invalidated(tx, &fix.id, "context_changed")?;
                        Ok(())
                    });
                }
                self.emit(Event::FixUpdated(FixUpdatedEvent {
                    fix_id: fix.id.clone(),
                    state: "invalidated".to_string(),
                    rescan_outcome: None,
                }));
                return Err(ApiError::with_details(
                    ErrorCode::ApprovalContextChanged,
                    "The workspace files changed after the fix was prepared; the approval was invalidated.",
                    json!({
                        "approval_id": approval.id,
                        "fix_id": fix.id,
                        "update_id": update_id,
                        "reason": "file_hash_changed",
                        "files": [file.path],
                        "retryable": true,
                    }),
                ));
            }
        }
        // Consume the single-use approval (pending → approved).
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
        // Snapshot → atomic write → record snapshot → fix applied.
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
            let inserted: Result<(), duyarga_store::StoreError> =
                immediate_transaction(&mut conn, |tx| {
                    snapshots::insert(
                        tx,
                        &NewSnapshotRow {
                            id: &snapshot_id,
                            session_id: &fix.session_id,
                            workspace_id: &workspace.id,
                            purpose: "update_fix_apply",
                            ref_id: &fix.id,
                            dir_path: &format!("snapshots/{snapshot_id}"),
                            manifest_json: &manifest_json,
                            file_count: taken.file_count,
                            bytes: taken.bytes,
                            created_at: now,
                        },
                    )?;
                    let changed =
                        fixes_repo::mark_applied(tx, &fix.id, &approval.id, &snapshot_id, now)?;
                    if !changed {
                        return Err(duyarga_store::StoreError::invalid("fix is no longer proposed"));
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

        // Re-run the full build + existing tests (same rule as #19).
        let task = self.update_task();
        let update_items: Vec<PackageUpdateItem> =
            parse_json_col(&update.items_json, "updates.items_json")?;
        let has_nuget = update_items.iter().any(|i| i.ecosystem == "nuget");
        let has_npm = update_items.iter().any(|i| i.ecosystem == "npm");
        let outcome = execute_build_and_tests(&task, &workspace, &update.session_id, has_nuget, has_npm);
        let (outcome_label, note): (&str, String) = if let Some(err) = &outcome.test_error {
            (
                "unverified",
                format!("Yeniden çalıştırma tamamlanamadı: {err}"),
            )
        } else if outcome.build_ok == Some(false) {
            (
                "still_open",
                format!(
                    "Derleme hâlâ başarısız: {}",
                    masked_bounded(&outcome.build_errors.join(" | "), 1500)
                ),
            )
        } else if outcome.test_summary.failed > 0 {
            (
                "still_open",
                format!(
                    "Testler hâlâ başarısız ({} başarısız, {} geçti, {} atlandı).",
                    outcome.test_summary.failed,
                    outcome.test_summary.passed,
                    outcome.test_summary.skipped
                ),
            )
        } else if outcome.test_summary.skipped > 0 {
            (
                "still_open",
                "Atlanan testler geçti sayılmaz; düzeltme doğrulanmadı.".to_string(),
            )
        } else if outcome.test_summary.total == 0 {
            (
                "verified",
                "Düzeltildi ve doğrulandı (yalnız derleme - projede test bulunamadı).".to_string(),
            )
        } else {
            ("verified", "Düzeltildi ve doğrulandı.".to_string())
        };
        let test_run_id = outcome
            .dotnet_test_run_id
            .clone()
            .or_else(|| outcome.angular_test_run_id.clone());
        {
            let conn = self.db.conn();
            fixes_repo::set_rerun(
                &conn,
                &fix.id,
                test_run_id.as_deref(),
                None,
                Some(&masked_bounded(&note, MAX_ERROR_EXCERPT_CHARS)),
                outcome_label,
            )
            .map_err(map_write_error)?;
        }
        self.emit(Event::FixUpdated(FixUpdatedEvent {
            fix_id: fix.id.clone(),
            state: "applied".to_string(),
            rescan_outcome: Some(outcome_label.to_string()),
        }));
        let executed_at = now_utc();
        let result_json = json!({
            "fix_id": fix.id,
            "snapshot_id": snapshot_id,
            "update_id": update_id,
            "outcome": outcome_label,
            "build_ok": outcome.build_ok,
            "test_summary": outcome.test_summary,
            "test_run_id": test_run_id,
            "rerun_note": note,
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
        self.emit(Event::PackagesUpdated(PackagesUpdatedEvent {
            inventory_id: update.inventory_id.clone(),
        }));
        Ok((test_run_id, update_id))
    }
}
