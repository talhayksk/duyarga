//! Knowledge-base and rule-pack update commands (ticket #05, architecture §6.3 A5):
//! `kb.status` enrichment, `kb.checkNow`, `kb.updateNow`, `kb.history`, the
//! `evt.kb.updated` event and the automatic-update tick.
//!
//! Invariants:
//!  - nothing is fetched before the privacy consent is granted (`kb.status` and
//!    `kb.history` are local metadata and stay available without consent);
//!  - every download goes through the allowlisted `FeedFetcher` in
//!    `duyarga-knowledge`; the scan path never touches it;
//!  - a new snapshot only becomes active after it is staged, validated and
//!    `kb/active.json` is atomically replaced; rule packs only become active
//!    after signature + hash + format verification;
//!  - any failure leaves the previous snapshot and rule packs active, records an
//!    `update_runs` row and emits `evt.kb.updated` with the error code.

use crate::engine::{new_id, now_utc, parse_params, sha256_hex, Engine};
use crate::mapping::{map_knowledge_error, map_store_error, map_write_error};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{Event, KbUpdatedEvent};
use duyarga_knowledge::kb::Kb;
use duyarga_knowledge::rulepack::RulePack;
use duyarga_knowledge::schedule::{is_auto_check_due, parse_utc_timestamp};
use duyarga_knowledge::signing::TrustedRuleKey;
use duyarga_knowledge::update::{
    download_channel_packs, download_feeds, load_installed_rule_pack, read_active_pointer,
    stage_snapshot, version_is_newer, write_active_pointer_atomic, ActivePointer, ActiveRulePackRef,
    SnapshotManifest, UpdateError, UpdateErrorKind, VerifiedChannelPack,
};
use duyarga_scan::rules::RuleEngine;
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{consents, kb as kb_repo, settings as settings_repo};
use duyarga_store::rows::{KbSnapshotRow, NewUpdateRun, RulePackRow, UpdateRunRow};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DEFAULT_HISTORY_LIMIT: u32 = 20;
const MAX_HISTORY_LIMIT: u32 = 100;

/// Persisted update state (`settings` table, internal key — never exposed via `settings.get`).
pub(crate) const KB_RUNTIME_KEY: &str = "internal.kb_runtime";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct KbRuntime {
    /// `up_to_date` | `update_available` | `updating` | `error` | `offline`
    pub state: String,
    pub update_available: bool,
    pub available_version: Option<String>,
    pub last_checked_at: Option<String>,
    pub last_success_at: Option<String>,
    pub last_error_code: Option<String>,
    pub last_error_message: Option<String>,
}

impl Default for KbRuntime {
    fn default() -> Self {
        Self {
            state: "up_to_date".to_string(),
            update_available: false,
            available_version: None,
            last_checked_at: None,
            last_success_at: None,
            last_error_code: None,
            last_error_message: None,
        }
    }
}

/// Result of one automatic-update tick (test-facing and used by the app timer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoTickOutcome {
    /// Privacy onboarding consent has not been granted; nothing fetched.
    SkippedNoConsent,
    /// Both `auto_update_kb` and `auto_update_rules` are disabled.
    SkippedDisabled,
    /// Neither the 10-minute initial delay nor the 24-hour interval has elapsed.
    NotDue,
    /// An update attempt ran: `updated` tells whether anything new was activated.
    /// `error_code` is set when the attempt failed (the last good version stays active).
    Attempted { updated: bool, error_code: Option<String> },
}

pub(crate) fn iso_ts(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Snapshot version for a build time: UTC date as `YYYY.MM.DD`.
pub(crate) fn snapshot_version_for(now: DateTime<Utc>) -> String {
    now.format("%Y.%m.%d").to_string()
}

pub(crate) fn is_downloaded_kb_path(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("snapshots"))
}

fn map_update_error(err: UpdateError) -> ApiError {
    let is_rule = err.source == "rule_channel" || err.source == "installed_rule_pack";
    let details = serde_json::json!({
        "source": err.source,
        "retryable": err.retryable(),
    });
    match err.kind {
        UpdateErrorKind::Offline => ApiError::with_details(
            ErrorCode::Offline,
            err.message,
            serde_json::json!({ "source": err.source, "retryable": true }),
        ),
        UpdateErrorKind::Network => ApiError::with_details(
            if is_rule { ErrorCode::RulePackNetwork } else { ErrorCode::KbNetwork },
            err.message,
            details,
        ),
        UpdateErrorKind::HttpStatus(status) => {
            let code = if is_rule { ErrorCode::RulePackNetwork } else { ErrorCode::KbHttpStatus };
            ApiError::with_details(
                code,
                err.message,
                serde_json::json!({ "source": err.source, "status": status, "retryable": status >= 500 }),
            )
        }
        UpdateErrorKind::TooLarge | UpdateErrorKind::BlockedHost | UpdateErrorKind::BadFormat => {
            ApiError::with_details(
                if is_rule { ErrorCode::RulePackBadFormat } else { ErrorCode::KbBadFormat },
                err.message,
                details,
            )
        }
        UpdateErrorKind::RulePackBadFormat => {
            ApiError::with_details(ErrorCode::RulePackBadFormat, err.message, details)
        }
        UpdateErrorKind::RulePackBadSignature => {
            ApiError::with_details(ErrorCode::RulePackBadSignature, err.message, details)
        }
        UpdateErrorKind::Io => ApiError::with_details(ErrorCode::KbUnavailable, err.message, details),
    }
}

struct UpdateFailure {
    api: ApiError,
    state: &'static str,
    run_status: &'static str,
    cleanup_staging: Option<PathBuf>,
}

impl UpdateFailure {
    fn from_update(err: UpdateError, cleanup_staging: Option<PathBuf>) -> Self {
        let offline = err.kind == UpdateErrorKind::Offline;
        let api = map_update_error(err);
        Self {
            api,
            state: if offline { "offline" } else { "error" },
            run_status: if offline { "offline" } else { "failed" },
            cleanup_staging,
        }
    }

    fn internal(api: ApiError, cleanup_staging: Option<PathBuf>) -> Self {
        Self {
            api,
            state: "error",
            run_status: "failed",
            cleanup_staging,
        }
    }
}

fn update_run_item(row: &UpdateRunRow) -> UpdateRunItem {
    UpdateRunItem {
        id: row.id.clone(),
        kind: row.kind.clone(),
        trigger: row.trigger.clone(),
        started_at: row.started_at.clone(),
        finished_at: row.finished_at.clone(),
        status: row.status.clone(),
        from_version: row.from_version.clone(),
        to_version: row.to_version.clone(),
        source: row.source.clone(),
        bytes_in: row.bytes_in.max(0) as u32,
        error_code: row.error_code.clone(),
        error_message: row.error_message.clone(),
    }
}

fn pack_versions_label(versions: &BTreeMap<String, String>) -> String {
    versions
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Reads the snapshot manifest of `version` when a downloaded snapshot exists.
pub(crate) fn read_snapshot_manifest(kb_dir: &Path, version: &str) -> Option<SnapshotManifest> {
    let path = kb_dir.join("snapshots").join(version).join("manifest.json");
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Effective rule packs = seed packs, overridden per `pack_id` by verified
/// installed packs listed in the active pointer. Returns the loaded packs plus
/// any load errors (the caller falls back to the seed pack for those).
pub(crate) fn load_effective_rule_packs(
    seed_packs: &[RulePack],
    kb_dir: &Path,
    pointer: &ActivePointer,
    trusted_keys: &[TrustedRuleKey],
) -> (Vec<RulePack>, Vec<UpdateError>) {
    let mut packs: Vec<RulePack> = seed_packs.to_vec();
    let mut errors: Vec<UpdateError> = Vec::new();
    for (pack_id, pack_ref) in &pointer.rule_packs {
        match load_installed_rule_pack(kb_dir, pack_ref, trusted_keys) {
            Ok(installed) if installed.pack_id == *pack_id => {
                if let Some(slot) = packs.iter_mut().find(|p| p.pack_id == *pack_id) {
                    *slot = installed;
                } else {
                    packs.push(installed);
                }
            }
            Ok(_) => errors.push(UpdateError::new(
                UpdateErrorKind::RulePackBadSignature,
                "installed_rule_pack",
                format!("installed pack {pack_id} declares a different pack_id"),
            )),
            Err(e) => errors.push(e),
        }
    }
    (packs, errors)
}

impl Engine {
    pub(crate) fn kb_snapshot(&self) -> Arc<Kb> {
        self.kb.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn rules_snapshot(&self) -> Arc<RuleEngine> {
        self.rules.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn load_runtime(&self) -> KbRuntime {
        self.kb_runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn store_runtime(&self, runtime: &KbRuntime) -> Result<(), ApiError> {
        self.kb_runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone_from(runtime);
        let value = serde_json::to_value(runtime).map_err(|e| ApiError::internal(e.to_string()))?;
        let conn = self.db.conn();
        settings_repo::set(&conn, KB_RUNTIME_KEY, &value, &now_utc()).map_err(map_write_error)
    }

    pub(crate) fn emit_kb_updated(&self, state: &str, active_version: &str, error_code: Option<&str>) {
        self.emit(Event::KbUpdated(KbUpdatedEvent {
            state: state.to_string(),
            active_version: active_version.to_string(),
            error_code: error_code.map(|s| s.to_string()),
        }));
    }

    /// Enriched `kb.status` (local metadata; no network, no consent gate).
    pub(crate) fn build_kb_status(&self) -> Result<KbStatus, ApiError> {
        let packs = {
            let conn = self.db.conn();
            kb_repo::list_active_rule_packs(&conn).map_err(map_store_error)?
        };
        let active_snapshot_activated_at: Option<String> = {
            let conn = self.db.conn();
            kb_repo::get_active_snapshot(&conn)
                .map_err(map_store_error)?
                .and_then(|s| s.activated_at)
        };
        let kb = self.kb_snapshot();
        let path = self.kb_db_path();
        let downloaded = is_downloaded_kb_path(&path);
        let meta = kb.meta();
        let runtime = self.load_runtime();
        Ok(KbStatus {
            active_version: meta.version.clone(),
            built_at: meta.built_at.clone(),
            origin: if downloaded { "downloaded".into() } else { "bundled_seed".into() },
            signature_status: if downloaded { "unsigned_https".into() } else { "bundled_seed".into() },
            source_label: meta.source_label.clone(),
            ecosystems: meta.ecosystems.clone(),
            counts: KbCounts {
                advisories: meta.counts.advisories,
                kev: meta.counts.kev,
                epss: meta.counts.epss,
            },
            rule_packs: packs.iter().map(|p| p.to_contract()).collect(),
            state: runtime.state.clone(),
            update_available: runtime.update_available,
            last_checked_at: runtime.last_checked_at.clone(),
            last_success_at: runtime.last_success_at.or(active_snapshot_activated_at),
            last_error_code: runtime.last_error_code,
        })
    }

    fn kb_dir(&self) -> PathBuf {
        self.data_dir.join("kb")
    }

    // -----------------------------------------------------------------------
    // kb.history
    // -----------------------------------------------------------------------

    pub(crate) fn cmd_kb_history(&self, params: Value) -> Result<Value, ApiError> {
        let p: KbHistoryParams = parse_params(params)?;
        let limit = p
            .limit
            .unwrap_or(DEFAULT_HISTORY_LIMIT)
            .clamp(1, MAX_HISTORY_LIMIT);
        let rows = {
            let conn = self.db.conn();
            kb_repo::list_update_runs(&conn, limit).map_err(map_store_error)?
        };
        let items: Vec<UpdateRunItem> = rows.iter().map(update_run_item).collect();
        serde_json::to_value(KbHistoryResult { items }).map_err(|e| ApiError::internal(e.to_string()))
    }

    // -----------------------------------------------------------------------
    // kb.checkNow
    // -----------------------------------------------------------------------

    pub(crate) fn cmd_kb_check_now(&self) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let _guard = self.update_lock.lock().unwrap_or_else(|e| e.into_inner());
        let now = Utc::now();
        let now_iso = iso_ts(now);
        let kb_dir = self.kb_dir();
        let kb = self.kb_snapshot();
        let active_version = kb.version().to_string();
        let rules = self.rules_snapshot();
        let active_rule_versions: BTreeMap<String, String> = rules
            .packs
            .iter()
            .map(|(id, version, _)| (id.clone(), version.clone()))
            .collect();
        let pointer = read_active_pointer(&kb_dir).unwrap_or_default();
        let active_hashes = pointer
            .snapshot_dir()
            .and_then(|dir_name| read_snapshot_manifest(&kb_dir, dir_name))
            .map(|m| m.check_hashes);

        let run_id = new_id();
        {
            let conn = self.db.conn();
            kb_repo::insert_update_run(
                &conn,
                &NewUpdateRun {
                    id: &run_id,
                    kind: "version_metadata",
                    trigger: "manual",
                    started_at: &now_iso,
                    from_version: Some(&active_version),
                },
            )
            .map_err(map_write_error)?;
        }

        let outcome = match duyarga_knowledge::update::check_for_updates(
            self.config.fetcher.as_ref(),
            &self.config.channel_base,
            active_hashes.as_ref(),
            &active_rule_versions,
            &self.config.rule_keys,
        ) {
            Ok(o) => o,
            Err(err) => {
                let api = map_update_error(err);
                let offline = api.code == ErrorCode::Offline;
                let (run_status, state) = if offline { ("offline", "offline") } else { ("failed", "error") };
                {
                    let conn = self.db.conn();
                    let _ = kb_repo::finish_update_run(
                        &conn,
                        &run_id,
                        run_status,
                        &now_iso,
                        None,
                        Some("version_metadata"),
                        0,
                        Some(api.code_str()),
                        Some(&api.message),
                    );
                }
                let mut rt = self.load_runtime();
                rt.state = state.to_string();
                rt.update_available = false;
                rt.available_version = None;
                rt.last_checked_at = Some(now_iso.clone());
                rt.last_error_code = Some(api.code_str().to_string());
                rt.last_error_message = Some(api.message.clone());
                let _ = self.store_runtime(&rt);
                self.emit_kb_updated(state, &active_version, Some(api.code_str()));
                return Err(api);
            }
        };

        let available_version = if outcome.kb_update_available {
            Some(snapshot_version_for(now))
        } else {
            None
        };
        let anything = outcome.kb_update_available || outcome.rules_update_available;
        let run_status = if anything { "succeeded" } else { "no_update" };
        {
            let conn = self.db.conn();
            kb_repo::finish_update_run(
                &conn,
                &run_id,
                run_status,
                &now_iso,
                available_version.as_deref(),
                Some("osv_modified+kev+rule_channel"),
                0,
                None,
                None,
            )
            .map_err(map_write_error)?;
        }
        let mut rt = self.load_runtime();
        rt.state = if anything { "update_available".into() } else { "up_to_date".into() };
        rt.update_available = anything;
        rt.available_version = available_version.clone();
        rt.last_checked_at = Some(now_iso.clone());
        rt.last_error_code = None;
        rt.last_error_message = None;
        self.store_runtime(&rt)?;
        self.emit_kb_updated(&rt.state, &active_version, None);

        serde_json::to_value(KbCheckResult {
            checked_at: now_iso,
            active_version,
            available_version,
            kb_update_available: outcome.kb_update_available,
            rules_update_available: outcome.rules_update_available,
            newer_rule_packs: outcome.newer_rule_packs,
        })
        .map_err(|e| ApiError::internal(e.to_string()))
    }

    // -----------------------------------------------------------------------
    // kb.updateNow
    // -----------------------------------------------------------------------

    pub(crate) fn cmd_kb_update_now(&self) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let result = self.perform_update("manual", true, true, Utc::now())?;
        serde_json::to_value(result).map_err(|e| ApiError::internal(e.to_string()))
    }

    /// Automatic update tick: honours `auto_update_kb` / `auto_update_rules`,
    /// the privacy consent gate and the 10-minute / 24-hour schedule. Never
    /// panics; failures keep the last good version and are recorded.
    pub fn auto_update_tick(&self, now: DateTime<Utc>) -> AutoTickOutcome {
        let consented = {
            let conn = self.db.conn();
            matches!(
                consents::latest_granted(&conn, duyarga_contract::vocab::ConsentKind::PrivacyOnboarding),
                Ok(Some(_))
            )
        };
        if !consented {
            return AutoTickOutcome::SkippedNoConsent;
        }
        let (auto_kb, auto_rules) = {
            let conn = self.db.conn();
            let get_bool = |key: &str, default: bool| -> bool {
                settings_repo::get(&conn, key)
                    .ok()
                    .flatten()
                    .and_then(|v| v.as_bool())
                    .unwrap_or(default)
            };
            (get_bool("auto_update_kb", true), get_bool("auto_update_rules", true))
        };
        if !auto_kb && !auto_rules {
            return AutoTickOutcome::SkippedDisabled;
        }
        let last_checked = self
            .load_runtime()
            .last_checked_at
            .as_deref()
            .and_then(parse_utc_timestamp);
        if !is_auto_check_due(now, self.started_at, last_checked) {
            return AutoTickOutcome::NotDue;
        }
        match self.perform_update("auto", auto_kb, auto_rules, now) {
            Ok(result) => AutoTickOutcome::Attempted {
                updated: result.updated,
                error_code: None,
            },
            Err(err) => AutoTickOutcome::Attempted {
                updated: false,
                error_code: Some(err.code_str().to_string()),
            },
        }
    }

    /// Convenience for the desktop shell timer (uses the wall clock).
    pub fn auto_update_tick_now(&self) -> AutoTickOutcome {
        self.auto_update_tick(Utc::now())
    }

    fn perform_update(
        &self,
        trigger: &'static str,
        update_kb: bool,
        update_rules: bool,
        now: DateTime<Utc>,
    ) -> Result<KbUpdateResult, ApiError> {
        let now_iso = iso_ts(now);
        let _guard = self.update_lock.lock().unwrap_or_else(|e| e.into_inner());

        let kb_dir = self.kb_dir();
        let kb = self.kb_snapshot();
        let active_version = kb.version().to_string();
        let rules = self.rules_snapshot();
        let active_rule_versions: BTreeMap<String, String> = rules
            .packs
            .iter()
            .map(|(id, version, _)| (id.clone(), version.clone()))
            .collect();
        let previous_pointer = read_active_pointer(&kb_dir).unwrap_or_default();
        let active_check_hashes = if update_kb {
            previous_pointer
                .snapshot_dir()
                .and_then(|dir_name| read_snapshot_manifest(&kb_dir, dir_name))
                .map(|m| m.check_hashes)
        } else {
            None
        };

        let kb_run_id = if update_kb { Some(new_id()) } else { None };
        let rule_run_id = if update_rules { Some(new_id()) } else { None };
        let rule_from_label = pack_versions_label(&active_rule_versions);
        {
            let conn = self.db.conn();
            if let Some(id) = &kb_run_id {
                kb_repo::insert_update_run(
                    &conn,
                    &NewUpdateRun {
                        id,
                        kind: "kb",
                        trigger,
                        started_at: &now_iso,
                        from_version: Some(&active_version),
                    },
                )
                .map_err(map_write_error)?;
            }
            if let Some(id) = &rule_run_id {
                kb_repo::insert_update_run(
                    &conn,
                    &NewUpdateRun {
                        id,
                        kind: "rule_pack",
                        trigger,
                        started_at: &now_iso,
                        from_version: Some(&rule_from_label),
                    },
                )
                .map_err(map_write_error)?;
            }
        }

        // Mark the runtime state as "updating" and notify the UI.
        let mut runtime = self.load_runtime();
        runtime.state = "updating".to_string();
        runtime.last_error_code = None;
        runtime.last_error_message = None;
        let _ = self.store_runtime(&runtime);
        self.emit_kb_updated("updating", &active_version, None);

        let body: Result<KbUpdateResult, UpdateFailure> = (|| {
            // 1) Download + validate everything before touching the live state.
            let feeds = if update_kb {
                Some(
                    download_feeds(self.config.fetcher.as_ref(), &self.config.channel_base, &now_iso)
                        .map_err(|e| UpdateFailure::from_update(e, None))?,
                )
            } else {
                None
            };
            let channel_packs: Vec<VerifiedChannelPack> = if update_rules {
                download_channel_packs(
                    self.config.fetcher.as_ref(),
                    &self.config.channel_base,
                    &self.config.rule_keys,
                )
                .map_err(|e| UpdateFailure::from_update(e, None))?
            } else {
                Vec::new()
            };

            let kb_changed = match &feeds {
                None => false,
                Some(f) => match &active_check_hashes {
                    None => true,
                    Some(recorded) => {
                        recorded.is_empty()
                            || f.check_hashes
                                .iter()
                                .any(|(url, hash)| recorded.get(url) != Some(hash))
                    }
                },
            };
            let new_packs: Vec<&VerifiedChannelPack> = channel_packs
                .iter()
                .filter(|p| match active_rule_versions.get(&p.manifest.pack_id) {
                    Some(current) => version_is_newer(&p.manifest.version, current),
                    None => true,
                })
                .collect();

            // 2) Stage the new snapshot (no live file touched yet).
            let mut staging_dir: Option<PathBuf> = None;
            let mut new_version: Option<String> = None;
            let mut new_snapshot_dir: Option<String> = None;
            let mut staged_manifest: Option<SnapshotManifest> = None;
            if kb_changed {
                let version = snapshot_version_for(now);
                let dir_name = unique_snapshot_dir(&kb_dir, &version, now);
                let staging = kb_dir.join("staging").join(&dir_name);
                let staged = stage_snapshot(&staging, &version, &now_iso, feeds.as_ref().expect("feeds"))
                    .map_err(|e| UpdateFailure::from_update(e, None))?;
                staging_dir = Some(staging);
                new_version = Some(version);
                new_snapshot_dir = Some(dir_name);
                staged_manifest = Some(staged.manifest);
            }

            // 3) Install verified rule-pack files (new version only; not active yet).
            let rules_dir = kb_dir.join("rules");
            if !new_packs.is_empty() {
                fs::create_dir_all(&rules_dir).map_err(|e| {
                    UpdateFailure::internal(
                        map_update_error(UpdateError::new(
                            UpdateErrorKind::Io,
                            "stage",
                            format!("cannot create rules dir: {e}"),
                        )),
                        staging_dir.clone(),
                    )
                })?;
            }
            let mut installed: Vec<(String, ActiveRulePackRef)> = Vec::new();
            for pack in &new_packs {
                let pack_id = pack.manifest.pack_id.clone();
                let version = pack.manifest.version.clone();
                let pack_file = format!("rules/{pack_id}-{version}.rulepack.json");
                let manifest_file = format!("rules/{pack_id}-{version}.manifest.json");
                let manifest_json = serde_json::to_string_pretty(&pack.manifest)
                    .map_err(|e| UpdateFailure::internal(ApiError::internal(e.to_string()), staging_dir.clone()))?;
                let write = || -> std::io::Result<()> {
                    fs::write(kb_dir.join(&pack_file), &pack.bytes)?;
                    fs::write(kb_dir.join(&manifest_file), manifest_json.as_bytes())?;
                    Ok(())
                };
                if let Err(e) = write() {
                    let _ = fs::remove_file(kb_dir.join(&pack_file));
                    let _ = fs::remove_file(kb_dir.join(&manifest_file));
                    let failure = || {
                        UpdateFailure::from_update(
                            UpdateError::new(UpdateErrorKind::Io, "stage", format!("cannot write rule pack: {e}")),
                            staging_dir.clone(),
                        )
                    };
                    for (_, r) in &installed {
                        let _ = fs::remove_file(kb_dir.join(&r.pack_file));
                        let _ = fs::remove_file(kb_dir.join(&r.manifest_file));
                    }
                    return Err(failure());
                }
                installed.push((
                    pack_id,
                    ActiveRulePackRef {
                        version,
                        pack_file,
                        manifest_file,
                        sha256: pack.manifest.sha256.clone(),
                        key_id: pack.manifest.key_id.clone(),
                    },
                ));
            }

            // 4) Compose the new active pointer (still not written).
            let mut new_pointer = previous_pointer.clone();
            if let (Some(version), Some(dir_name)) = (&new_version, &new_snapshot_dir) {
                new_pointer.kb_version = Some(version.clone());
                new_pointer.origin = Some("downloaded".to_string());
                new_pointer.kb_dir = Some(dir_name.clone());
                new_pointer.kb_manifest = Some(format!("snapshots/{dir_name}/manifest.json"));
            }
            for (pack_id, r) in &installed {
                new_pointer.rule_packs.insert(pack_id.clone(), r.clone());
            }

            // Pre-build the new rule engine so a load failure cannot leave a
            // pointer referencing an unusable pack.
            let new_rule_engine: Option<Arc<RuleEngine>> = if !installed.is_empty() {
                let (packs, errors) = load_effective_rule_packs(
                    &self.seed_packs,
                    &kb_dir,
                    &new_pointer,
                    &self.config.rule_keys,
                );
                if let Some(issue) = errors.into_iter().next() {
                    for (_, r) in &installed {
                        let _ = fs::remove_file(kb_dir.join(&r.pack_file));
                        let _ = fs::remove_file(kb_dir.join(&r.manifest_file));
                    }
                    return Err(UpdateFailure::from_update(issue, staging_dir.clone()));
                }
                Some(Arc::new(RuleEngine::compile(&packs)))
            } else {
                None
            };
            // 5) Activate: move the staged snapshot into place (its directory
            //    name is unique, so no live directory is overwritten), open it,
            //    then atomically replace kb/active.json.
            let mut activated_dir: Option<PathBuf> = None;
            if let (Some(staging), Some(dir_name)) = (&staging_dir, &new_snapshot_dir) {
                let snapshots_dir = kb_dir.join("snapshots");
                fs::create_dir_all(&snapshots_dir).map_err(|e| {
                    UpdateFailure::from_update(
                        UpdateError::new(UpdateErrorKind::Io, "stage", format!("cannot create snapshots dir: {e}")),
                        staging_dir.clone(),
                    )
                })?;
                let final_dir = snapshots_dir.join(dir_name);
                if let Err(e) = fs::rename(staging, &final_dir) {
                    return Err(UpdateFailure::from_update(
                        UpdateError::new(UpdateErrorKind::Io, "stage", format!("cannot move snapshot into place: {e}")),
                        None,
                    ));
                }
                activated_dir = Some(final_dir);
            }

            let rollback_activation = |activated_dir: &mut Option<PathBuf>| {
                if let Some(dir) = activated_dir.take() {
                    let _ = fs::remove_dir_all(&dir);
                }
                for (_, r) in &installed {
                    let _ = fs::remove_file(kb_dir.join(&r.pack_file));
                    let _ = fs::remove_file(kb_dir.join(&r.manifest_file));
                }
            };

            // Open the new snapshot before publishing the pointer: if the
            // SQLite file is unreadable, roll the file moves back while the
            // previous pointer is still in place.
            let mut new_kb: Option<(Arc<Kb>, PathBuf)> = None;
            if let Some(dir) = &activated_dir {
                let db_path = dir.join("kb.db");
                match Kb::open_readonly(&db_path) {
                    Ok(k) => new_kb = Some((Arc::new(k), db_path)),
                    Err(e) => {
                        rollback_activation(&mut activated_dir);
                        return Err(UpdateFailure::internal(map_knowledge_error(e), None));
                    }
                }
            }

            if let Err(e) = write_active_pointer_atomic(&kb_dir, &new_pointer) {
                rollback_activation(&mut activated_dir);
                return Err(UpdateFailure::from_update(e, staging_dir.clone()));
            }

            // 6) Persist the new rows in one transaction (snapshot, rule packs, update_runs).
            let manifest_sha256 = new_snapshot_dir.as_ref().and_then(|dir_name| {
                fs::read(kb_dir.join("snapshots").join(dir_name).join("manifest.json"))
                    .ok()
                    .map(|b| sha256_hex(&b))
            });
            let kb_source = Some("osv+kev+epss");
            let rule_to_label = if installed.is_empty() {
                None
            } else {
                let mut versions = BTreeMap::new();
                for (pack_id, r) in &installed {
                    versions.insert(pack_id.clone(), r.version.clone());
                }
                Some(pack_versions_label(&versions))
            };
            let kb_bytes_in: u64 = feeds
                .as_ref()
                .map(|f| f.sources.iter().map(|s| s.bytes).sum())
                .unwrap_or(0);
            let rule_bytes_in: u64 = new_packs.iter().map(|p| p.bytes.len() as u64).sum();
            let db_result: Result<(), ApiError> = {
                let mut guard = self.db.conn();
                immediate_transaction(&mut guard, |tx| {
                    if let (Some(version), Some(manifest)) = (&new_version, &staged_manifest) {
                        let existing = kb_repo::get_snapshot(tx, version)?;
                        let id = existing.map(|r| r.id).unwrap_or_else(new_id);
                        let row = KbSnapshotRow {
                            id,
                            version: version.clone(),
                            built_at: manifest.built_at.clone(),
                            activated_at: Some(now_iso.clone()),
                            state: "active".to_string(),
                            origin: "downloaded".to_string(),
                            source_manifest_json: serde_json::to_string(&manifest.sources)
                                .unwrap_or_else(|_| "[]".to_string()),
                            ecosystems_json: serde_json::to_string(&manifest.ecosystems)
                                .unwrap_or_else(|_| "[]".to_string()),
                            counts_json: serde_json::to_string(&manifest.counts)
                                .unwrap_or_else(|_| "{}".to_string()),
                            manifest_sha256: manifest_sha256.clone().unwrap_or_default(),
                            signature_status: "unsigned_https".to_string(),
                            db_path: format!(
                                "kb/snapshots/{}/kb.db",
                                new_snapshot_dir.as_deref().unwrap_or(version)
                            ),
                        };
                        kb_repo::upsert_snapshot(tx, &row)?;
                        kb_repo::mark_snapshots_superseded_except(tx, version)?;
                    }
                    for (pack_id, r) in &installed {
                        let Some(pack) = new_packs.iter().find(|p| p.manifest.pack_id == *pack_id) else {
                            continue;
                        };
                        let row = RulePackRow {
                            id: new_id(),
                            pack_id: pack_id.clone(),
                            version: r.version.clone(),
                            language: if pack_id == "dotnet_csharp" { "csharp".into() } else { "typescript".into() },
                            engine_min_version: pack.manifest.engine_min_version.clone(),
                            rule_count: pack.pack.rules.len() as u32,
                            sha256: r.sha256.clone(),
                            signature_status: "verified".to_string(),
                            signer_key_id: Some(r.key_id.clone()),
                            installed_at: now_iso.clone(),
                            activated_at: Some(now_iso.clone()),
                            state: "active".to_string(),
                        };
                        kb_repo::upsert_rule_pack(tx, &row)?;
                        kb_repo::mark_rule_packs_superseded_except(tx, pack_id, &r.version)?;
                    }
                    if let Some(id) = &kb_run_id {
                        let status = if kb_changed { "succeeded" } else { "no_update" };
                        kb_repo::finish_update_run(
                            tx,
                            id,
                            status,
                            &now_iso,
                            new_version.as_deref(),
                            kb_source,
                            kb_bytes_in,
                            None,
                            None,
                        )?;
                    }
                    if let Some(id) = &rule_run_id {
                        let status = if installed.is_empty() { "no_update" } else { "succeeded" };
                        kb_repo::finish_update_run(
                            tx,
                            id,
                            status,
                            &now_iso,
                            rule_to_label.as_deref(),
                            Some("rule_channel"),
                            rule_bytes_in,
                            None,
                            None,
                        )?;
                    }
                    Ok(())
                })
                .map_err(map_write_error)
            };
            if let Err(e) = db_result {
                // Roll the pointer back and remove the activated snapshot files.
                let _ = write_active_pointer_atomic(&kb_dir, &previous_pointer);
                rollback_activation(&mut activated_dir);
                return Err(UpdateFailure::internal(e, staging_dir.clone()));
            }

            // 7) Success: prune superseded snapshots / rule files (the previous
            //    snapshot directory stays readable until the next update), then
            //    swap the in-memory readers.
            prune_snapshots(
                &kb_dir,
                new_pointer.snapshot_dir(),
                previous_pointer.snapshot_dir(),
            );
            prune_rule_files(&kb_dir, &new_pointer);

            if let Some((new_kb, db_path)) = new_kb {
                *self.kb.lock().unwrap_or_else(|e| e.into_inner()) = new_kb;
                *self.kb_db_path.lock().unwrap_or_else(|e| e.into_inner()) = db_path;
            }
            if let Some(engine) = new_rule_engine {
                *self.rules.lock().unwrap_or_else(|e| e.into_inner()) = engine;
            }

            // 8) Runtime state + event.
            let updated = kb_changed || !installed.is_empty();
            let new_active_version = self.kb_snapshot().version().to_string();
            let mut rt = self.load_runtime();
            rt.state = "up_to_date".to_string();
            rt.update_available = false;
            rt.available_version = None;
            rt.last_checked_at = Some(now_iso.clone());
            if updated {
                rt.last_success_at = Some(now_iso.clone());
            }
            rt.last_error_code = None;
            rt.last_error_message = None;
            self.store_runtime(&rt)
                .map_err(|e| UpdateFailure::internal(e, staging_dir.clone()))?;
            self.emit_kb_updated("up_to_date", &new_active_version, None);

            Ok(KbUpdateResult {
                updated,
                kb_updated: kb_changed,
                rules_updated: installed.iter().map(|(id, _)| id.clone()).collect(),
                previous_version: active_version.clone(),
                status: self
                    .build_kb_status()
                    .map_err(|e| UpdateFailure::internal(e, staging_dir.clone()))?,
            })
        })();

        match body {
            Ok(result) => Ok(result),
            Err(failure) => {
                if let Some(staging) = &failure.cleanup_staging {
                    let _ = fs::remove_dir_all(staging);
                }
                let code = failure.api.code_str();
                {
                    let conn = self.db.conn();
                    for id in [kb_run_id.as_deref(), rule_run_id.as_deref()].into_iter().flatten() {
                        let _ = kb_repo::finish_update_run(
                            &conn,
                            id,
                            failure.run_status,
                            &now_iso,
                            None,
                            None,
                            0,
                            Some(code),
                            Some(&failure.api.message),
                        );
                    }
                }
                let mut rt = self.load_runtime();
                rt.state = failure.state.to_string();
                rt.update_available = false;
                rt.available_version = None;
                rt.last_checked_at = Some(now_iso.clone());
                rt.last_error_code = Some(code.to_string());
                rt.last_error_message = Some(failure.api.message.clone());
                let _ = self.store_runtime(&rt);
                self.emit_kb_updated(failure.state, &active_version, Some(code));
                Err(failure.api)
            }
        }
    }
}

/// Keeps only the current and the previous snapshot directories.
fn prune_snapshots(kb_dir: &Path, current: Option<&str>, previous: Option<&str>) {
    let dir = kb_dir.join("snapshots");
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let keep = Some(name.as_str()) == current || Some(name.as_str()) == previous;
        if !keep && entry.path().is_dir() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Directory name for a staged snapshot. Usually the version (`YYYY.MM.DD`);
/// when that directory already exists (a second build on the same day) a
/// `-HHMMSS[-n]` suffix keeps the previously active directory untouched until
/// the next successful update prunes it.
fn unique_snapshot_dir(kb_dir: &Path, version: &str, now: DateTime<Utc>) -> String {
    let snapshots = kb_dir.join("snapshots");
    if !snapshots.join(version).exists() {
        return version.to_string();
    }
    let stamp = now.format("%H%M%S").to_string();
    let mut candidate = format!("{version}-{stamp}");
    let mut n = 2;
    while snapshots.join(&candidate).exists() {
        candidate = format!("{version}-{stamp}-{n}");
        n += 1;
    }
    candidate
}

/// Removes installed rule-pack files no longer referenced by the active pointer.
fn prune_rule_files(kb_dir: &Path, pointer: &ActivePointer) {
    let dir = kb_dir.join("rules");
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let mut keep: Vec<String> = Vec::new();
    for r in pointer.rule_packs.values() {
        keep.push(r.pack_file.trim_start_matches("rules/").to_string());
        keep.push(r.manifest_file.trim_start_matches("rules/").to_string());
    }
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !keep.contains(&name) {
            let _ = fs::remove_file(entry.path());
        }
    }
}
