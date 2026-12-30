//! `scan.*` and `runtime.stopAll` command handlers (passive scan, ticket #02).
//!
//! Concurrency model: `scan.start` runs the pipeline synchronously in the
//! calling thread. `scan.cancel` / `runtime.stopAll` are non-blocking: they set
//! the scan's cancel flag and atomically flip the row from `running` to
//! `cancelled` (`UPDATE … WHERE status='running'`). The scan's completion
//! transaction only writes findings when the same conditional update succeeds,
//! so a cancelled scan never persists partial findings and there is no race
//! between the two writers.

use crate::engine::{new_id, now_utc, parse_params, sha256_hex, Engine};
use crate::mapping::{map_scan_error, map_store_error, map_write_error, scan_row_to_summary};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{Event, FindingsUpdatedEvent, ScanProgressEvent, ScanUpdatedEvent};
use duyarga_contract::finding::FindingDraft;
use duyarga_contract::vocab::{ScanKind, ScanStatus, ScanTrigger, SessionStatus};
use duyarga_scan::pipeline::{run_passive, PassiveScanInput};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{findings, scans, sessions};
use duyarga_store::rows::{NewFindingRow, ScanSummaryData};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const DEFAULT_LIST_LIMIT: u32 = 50;
const MAX_LIST_LIMIT: u32 = 200;

fn to_value<T: serde::Serialize>(value: T) -> Result<Value, ApiError> {
    serde_json::to_value(value).map_err(|e| ApiError::internal(e.to_string()))
}

fn scan_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::ScanNotFound,
        format!("No scan with id {id}"),
        serde_json::json!({ "scan_id": id }),
    )
}

fn session_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::SessionNotFound,
        format!("No session with id {id}"),
        serde_json::json!({ "session_id": id }),
    )
}

pub(crate) fn new_finding_row(
    draft: &FindingDraft,
    session_id: &str,
    workspace_id: &str,
    scan_id: &str,
    supersedes_finding_id: Option<String>,
) -> Result<NewFindingRow, ApiError> {
    let location_json =
        serde_json::to_string(&draft.location).map_err(|e| ApiError::internal(e.to_string()))?;
    let fix_guidance_json = draft
        .fix_guidance
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let dependency_json = draft
        .dependency
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    // Hash of the *masked* snippet only; the raw snippet is never persisted.
    let snippet_sha256 = draft
        .snippet_masked
        .as_ref()
        .map(|s| sha256_hex(s.as_bytes()));
    Ok(NewFindingRow {
        id: new_id(),
        session_id: session_id.to_string(),
        workspace_id: workspace_id.to_string(),
        origin: draft.origin,
        rule_id: Some(draft.rule_id.clone()),
        rule_pack_version: draft.rule_pack_version.clone(),
        title: draft.title.clone(),
        description: draft.description.clone(),
        why: draft.why.clone(),
        fix_guidance_json,
        cwe_id: draft.cwe_id.clone(),
        cwe_title: draft.cwe_title.clone(),
        category: draft.category.clone(),
        severity: draft.severity,
        severity_source: draft.severity_source.clone(),
        confidence: draft.confidence,
        file_path: draft.location.file_path().map(|s| s.to_string()),
        start_line: draft.location.start_line(),
        end_line: draft.location.end_line(),
        location_json,
        snippet_masked: draft.snippet_masked.clone(),
        snippet_sha256,
        dependency_json,
        fingerprint: draft.fingerprint.clone(),
        scan_id: scan_id.to_string(),
        supersedes_finding_id,
    })
}

impl Engine {
    pub(crate) fn cmd_scan_start(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ScanStartParams = parse_params(params)?;
        let kind = p.kind.unwrap_or(ScanKind::Passive);
        if kind != ScanKind::Passive {
            return Err(ApiError::with_details(
                ErrorCode::InvalidParams,
                "Only 'passive' scans are supported in this build.",
                serde_json::json!({ "field": "kind", "reason": "unsupported_scan_kind" }),
            ));
        }
        if p.parents.as_ref().map(|v| !v.is_empty()).unwrap_or(false) {
            return Err(ApiError::param(
                "parents",
                "parents are only valid for a 'rescan'",
            ));
        }

        let workspace = self.active_workspace_row()?.ok_or_else(|| {
            ApiError::new(
                ErrorCode::NoActiveWorkspace,
                "No active workspace is selected.",
            )
        })?;
        // Fail early (before creating a scan row) when the workspace path is gone.
        duyarga_scan::walk::normalize_root(Path::new(&workspace.path)).map_err(map_scan_error)?;

        let now = now_utc();
        // Snapshot the active rule engine and KB once so a concurrent KB update
        // cannot mix versions inside a single scan.
        let rules = self.rules_snapshot();
        let kb = self.kb_snapshot();
        let rule_pack_versions: BTreeMap<String, String> = rules
            .packs
            .iter()
            .map(|(pack_id, version, _)| (pack_id.clone(), version.clone()))
            .collect();
        let rule_pack_versions_json =
            serde_json::to_string(&rule_pack_versions).unwrap_or_else(|_| "{}".to_string());
        let scan_id = new_id();
        let flag = Arc::new(AtomicBool::new(false));

        // Reserve the single running slot atomically with the emptiness check so
        // two concurrent `scan.start` calls cannot both pass the check and run
        // at the same time (the loser must get SCAN_ALREADY_RUNNING).
        {
            let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
            if !running.is_empty() {
                return Err(ApiError::new(
                    ErrorCode::ScanAlreadyRunning,
                    "Another scan is already running.",
                ));
            }
            running.insert(scan_id.clone(), flag.clone());
        }

        let prepared: Result<String, ApiError> = (|| {
            let conn = self.db.conn();
            let session_id = match &p.session_id {
                Some(sid) => {
                    let session = sessions::get(&conn, sid)
                        .map_err(map_store_error)?
                        .ok_or_else(|| session_not_found(sid))?;
                    if session.workspace_id != workspace.id {
                        return Err(ApiError::param(
                            "session_id",
                            "session does not belong to the active workspace",
                        ));
                    }
                    if session.status != SessionStatus::Active {
                        return Err(ApiError::param("session_id", "session is not active"));
                    }
                    session.id
                }
                None => match sessions::find_latest_active(&conn, &workspace.id)
                    .map_err(map_store_error)?
                {
                    Some(session) => session.id,
                    None => {
                        let sid = new_id();
                        let title = format!("Tarama oturumu — {}", &now[..10.min(now.len())]);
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
                },
            };
            scans::insert_running(
                &conn,
                &scans::NewScan {
                    id: &scan_id,
                    session_id: &session_id,
                    workspace_id: &workspace.id,
                    kind,
                    trigger: ScanTrigger::User,
                    parents_json: None,
                    started_at: &now,
                    kb_snapshot_version: kb.version(),
                    rule_pack_versions_json: &rule_pack_versions_json,
                },
            )
            .map_err(map_write_error)?;
            Ok(session_id)
        })();
        let session_id = match prepared {
            Ok(id) => id,
            Err(err) => {
                // Release the reserved slot when the scan could not be prepared.
                self.running
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&scan_id);
                return Err(err);
            }
        };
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

        {
            self.running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&scan_id);
        }

        let out = match outcome {
            Ok(out) => out,
            Err(err) => {
                let api_err = map_scan_error(err);
                let code = api_err.code_str().to_string();
                let finished = now_utc();
                let changed = {
                    let conn = self.db.conn();
                    scans::mark_failed(&conn, &scan_id, &finished, &code, &api_err.message)
                        .map_err(map_write_error)?
                };
                if changed {
                    self.emit(Event::ScanUpdated(ScanUpdatedEvent {
                        scan_id: scan_id.clone(),
                        status: ScanStatus::Failed,
                    }));
                }
                return Err(api_err);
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
                .map_err(map_write_error)?
            };
            // When the scan was cancelled through scan.cancel/runtime.stopAll the
            // row and the evt.scan.updated event already exist — avoid duplicates.
            if changed {
                self.emit(Event::ScanUpdated(ScanUpdatedEvent {
                    scan_id: scan_id.clone(),
                    status: ScanStatus::Cancelled,
                }));
            }
            return to_value(ScanStartResult {
                scan_id,
                session_id,
                status: ScanStatus::Cancelled,
            });
        }

        let finished = now_utc();
        let skipped_json = serde_json::to_string(&out.skipped).map_err(|e| ApiError::internal(e.to_string()))?;
        let summary_data = ScanSummaryData {
            findings_total: out.findings.len() as u32,
            by_class: out.by_class.clone(),
            by_severity: out.by_severity.clone(),
            unsupported_files: out.unsupported_files,
            skipped_rules: out.skipped_rules.clone(),
            secret_scan_skipped_files: out.secret_scan_skipped_files,
        };
        let summary_json =
            serde_json::to_string(&summary_data).map_err(|e| ApiError::internal(e.to_string()))?;
        let new_rows = out
            .findings
            .iter()
            .map(|draft| new_finding_row(draft, &session_id, &workspace.id, &scan_id, None))
            .collect::<Result<Vec<_>, _>>()?;

        // Single atomic finalisation: findings are only inserted when the scan
        // row is still `running` at commit time.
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
                findings::insert_many(tx, &new_rows, &finished)?;
                Ok(true)
            })
            .map_err(map_write_error)?
        };
        if !committed {
            // Cancelled between the last pipeline step and finalisation: nothing was persisted.
            return to_value(ScanStartResult {
                scan_id,
                session_id,
                status: ScanStatus::Cancelled,
            });
        }

        self.emit(Event::FindingsUpdated(FindingsUpdatedEvent {
            session_id: session_id.clone(),
        }));
        self.emit(Event::ScanUpdated(ScanUpdatedEvent {
            scan_id: scan_id.clone(),
            status: ScanStatus::Completed,
        }));
        to_value(ScanStartResult {
            scan_id,
            session_id,
            status: ScanStatus::Completed,
        })
    }

    pub(crate) fn cmd_scan_cancel(&self, params: Value) -> Result<Value, ApiError> {
        let p: ScanIdParams = parse_params(params)?;
        let exists = {
            let conn = self.db.conn();
            scans::get(&conn, &p.scan_id).map_err(map_store_error)?.is_some()
        };
        if !exists {
            return Err(scan_not_found(&p.scan_id));
        }
        // Signal a running scan first (the pipeline checks the flag between files).
        let flag = {
            self.running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&p.scan_id)
                .cloned()
        };
        if let Some(flag) = flag {
            flag.store(true, Ordering::SeqCst);
        }
        let now = now_utc();
        let changed = {
            let conn = self.db.conn();
            scans::mark_cancelled(&conn, &p.scan_id, &now, None, None, None)
                .map_err(map_write_error)?
        };
        if changed {
            self.emit(Event::ScanUpdated(ScanUpdatedEvent {
                scan_id: p.scan_id.clone(),
                status: ScanStatus::Cancelled,
            }));
            return to_value(ScanCancelResult {
                scan_id: p.scan_id,
                cancelled: true,
                status: ScanStatus::Cancelled,
            });
        }
        let row = {
            let conn = self.db.conn();
            scans::get(&conn, &p.scan_id)
                .map_err(map_store_error)?
                .ok_or_else(|| scan_not_found(&p.scan_id))?
        };
        to_value(ScanCancelResult {
            scan_id: p.scan_id,
            cancelled: row.status == ScanStatus::Cancelled,
            status: row.status,
        })
    }

    pub(crate) fn cmd_scan_get(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ScanIdParams = parse_params(params)?;
        let row = {
            let conn = self.db.conn();
            scans::get(&conn, &p.scan_id)
                .map_err(map_store_error)?
                .ok_or_else(|| scan_not_found(&p.scan_id))?
        };
        to_value(scan_row_to_summary(&row)?)
    }

    pub(crate) fn cmd_scan_list(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ScanListParams = parse_params(params)?;
        let limit = p
            .limit
            .unwrap_or(DEFAULT_LIST_LIMIT)
            .clamp(1, MAX_LIST_LIMIT);
        let (rows, next_cursor) = {
            let conn = self.db.conn();
            scans::list(&conn, limit, p.cursor.as_deref()).map_err(|e| {
                if e.kind == duyarga_store::StoreErrorKind::InvalidData {
                    ApiError::param("cursor", e.message)
                } else {
                    map_store_error(e)
                }
            })?
        };
        let items = rows
            .iter()
            .map(scan_row_to_summary)
            .collect::<Result<Vec<_>, _>>()?;
        to_value(ScanListResult { items, next_cursor })
    }

    pub(crate) fn cmd_runtime_stop_all(&self) -> Result<Value, ApiError> {
        let ids: Vec<String> = {
            let running = self.running.lock().unwrap_or_else(|e| e.into_inner());
            let mut ids: Vec<String> = running.keys().cloned().collect();
            ids.sort();
            for id in &ids {
                if let Some(flag) = running.get(id) {
                    flag.store(true, Ordering::SeqCst);
                }
            }
            ids
        };
        let now = now_utc();
        let mut cancelled: Vec<String> = Vec::new();
        {
            let conn = self.db.conn();
            for id in &ids {
                let changed = scans::mark_cancelled(&conn, id, &now, None, None, None)
                    .map_err(map_write_error)?;
                if changed {
                    cancelled.push(id.clone());
                }
            }
        }
        for id in &cancelled {
            self.emit(Event::ScanUpdated(ScanUpdatedEvent {
                scan_id: id.clone(),
                status: ScanStatus::Cancelled,
            }));
        }
        // The top-bar "Durdur" also stops every running active test (#11).
        let stopped_active_run_ids = self.stop_all_active_runs()?;
        // ...and every running test run (#13/#15).
        let cancelled_test_run_ids = self.stop_all_test_runs()?;
        // ...and module D when it is enabled (D6).
        let d_stopped = self.stop_d_for_runtime_stop_all()?;
        to_value(RuntimeStopAllResult {
            cancelled_scan_ids: cancelled,
            stopped_active_run_ids,
            cancelled_test_run_ids,
            d_stopped,
        })
    }
}
