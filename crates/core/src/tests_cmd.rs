//! `tests.*` command handlers (#13/#15): running the user's existing .NET and
//! Angular tests without AI. Discovery is file-based; `tests.run` starts a
//! background task (one active test run per process) that drives the injected
//! `DotnetTestRunner` / `RunnerClient` seam, persists the results in one
//! transaction and emits `evt.tests.progress` / `evt.tests.updated`.
//!
//! `tests.run` changes no workspace file and needs no approval: the user's own
//! tests run with the user's rights; stdout/TRX/sidecar logs go to
//! `<appdata>/runs/<run_id>/`. Commands never call an AI provider or the network.

use crate::engine::{new_id, now_utc, parse_params, to_value, Engine};
use crate::mapping::{map_scan_error, map_store_error, map_write_error};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{Event, TestsProgressEvent, TestsUpdatedEvent};
use duyarga_contract::vocab::{SessionStatus, TestFramework, TestOutcome, TestRunStatus, TestRunner};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{sessions, tests as tests_repo};
use duyarga_store::rows::*;
use duyarga_store::StoreError;
use duyarga_testkit::angular::{
    discover_angular, resolve_angular_project, unsupported_project_error, AngularDiscovery, AngularProject,
};
use duyarga_testkit::dotnet::{
    discover_dotnet, has_dotnet_files, resolve_dotnet_target, DotnetDiscovery, DotnetRunRequest,
    DotnetRunStatus, DotnetTestRunner, ProcessDotnetRunner, DEFAULT_DOTNET_TIMEOUT_MS,
};
use duyarga_testkit::model::{disambiguate_keys, CancelToken, RunTotals, TestResultData};
use duyarga_testkit::sidecar::{
    NodeRunnerClient, RunE2eRequest, RunUnitOutcome, RunUnitRequest, RunnerClient, RunnerEvent,
    SidecarStatus, DEFAULT_ANGULAR_TIMEOUT_MS,
};
use duyarga_testkit::{TestkitError, TestkitErrorKind};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

const DEFAULT_LIST_LIMIT: u32 = 50;
const MAX_LIST_LIMIT: u32 = 200;
/// Maximum `evt.tests.progress` notifications emitted per run (deduplicated).
const MAX_PROGRESS_EVENTS: u32 = 20;
/// Default Playwright e2e run timeout (10 minutes).
const DEFAULT_E2E_TIMEOUT_MS: u64 = 600_000;
/// Maximum screenshot size read by `tests.screenshot` (5 MiB, matches the sidecar copy limit).
const MAX_SCREENSHOT_BYTES: u64 = 5 * 1024 * 1024;

/// The supported first set, in display order (criteria #13/#15: the product
/// says which set it supports when a project is not runnable).
pub const SUPPORTED_FRAMEWORKS: [TestFramework; 2] = [TestFramework::Dotnet, TestFramework::Angular];
/// Human-readable label of the supported set (the UI owns the exact Turkish copy).
pub const SUPPORTED_LABEL: &str = ".NET/C# + Angular/TypeScript";

/// Dependencies of the test-execution pipeline (production: real `dotnet` and
/// the Node sidecar; tests inject fakes so no real process ever runs).
pub struct TestRuntime {
    pub dotnet: Arc<dyn DotnetTestRunner>,
    pub sidecar: Arc<dyn RunnerClient>,
}

impl TestRuntime {
    pub fn production() -> Self {
        Self {
            dotnet: Arc::new(ProcessDotnetRunner),
            sidecar: Arc::new(NodeRunnerClient::new()),
        }
    }
}

impl Default for TestRuntime {
    fn default() -> Self {
        Self::production()
    }
}

fn no_active_workspace() -> ApiError {
    ApiError::new(ErrorCode::NoActiveWorkspace, "No active workspace is selected.")
}

fn test_run_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::TestRunNotFound,
        format!("No test run with id {id}"),
        json!({ "run_id": id }),
    )
}

fn supported_frameworks_json() -> Value {
    json!(["dotnet", "angular"])
}

fn playwright_unavailable() -> ApiError {
    ApiError::with_details(
        ErrorCode::PlaywrightUnavailable,
        format!("Playwright is not available for this workspace. Supported frameworks: {SUPPORTED_LABEL}."),
        json!({
            "framework": "angular_e2e",
            "target": "angular_e2e",
            "reason": "NO_PLAYWRIGHT",
            "supported_frameworks": supported_frameworks_json(),
            "supported_label": SUPPORTED_LABEL,
        }),
    )
}

fn test_result_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::TestResultNotFound,
        format!("No test result with id {id}"),
        json!({ "test_result_id": id }),
    )
}

fn screenshot_not_found(test_result_id: &str, reason: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::TestScreenshotNotFound,
        "The screenshot of this test result is not available in the run directory.",
        json!({ "test_result_id": test_result_id, "reason": reason }),
    )
}

/// Typed error when the workspace has no runnable tests of the requested
/// framework: names the supported first set (.NET/C# + Angular/TypeScript).
fn framework_unsupported(framework: TestFramework, reason: &str, message: String) -> ApiError {
    ApiError::with_details(
        ErrorCode::TestFrameworkUnsupported,
        format!("{message} Supported frameworks: {SUPPORTED_LABEL}."),
        json!({
            "framework": framework.as_str(),
            "reason": reason,
            "supported_frameworks": supported_frameworks_json(),
            "supported_label": SUPPORTED_LABEL,
        }),
    )
}

/// Maps a typed `testkit` error to the command error envelope.
fn map_testkit_error(err: &TestkitError, framework: TestFramework) -> ApiError {
    let mut details = err.details();
    details["framework"] = json!(framework.as_str());
    match err.kind {
        TestkitErrorKind::DotnetSdkNotFound => ApiError::with_details(ErrorCode::DotnetSdkNotFound, err.message.clone(), details),
        TestkitErrorKind::NodeNotFound => ApiError::with_details(ErrorCode::NodeNotFound, err.message.clone(), details),
        TestkitErrorKind::RunnerMissing => ApiError::with_details(ErrorCode::RunnerMissing, err.message.clone(), details),
        TestkitErrorKind::KarmaUnsupported => {
            details["supported_frameworks"] = supported_frameworks_json();
            details["supported_label"] = json!(SUPPORTED_LABEL);
            ApiError::with_details(ErrorCode::KarmaUnsupported, err.message.clone(), details)
        }
        TestkitErrorKind::UnsupportedRunner => {
            details["supported_frameworks"] = supported_frameworks_json();
            details["supported_label"] = json!(SUPPORTED_LABEL);
            ApiError::with_details(ErrorCode::UnsupportedRunner, err.message.clone(), details)
        }
        TestkitErrorKind::NotAngular | TestkitErrorKind::NoTestTarget | TestkitErrorKind::NoTestProjects => {
            details["supported_frameworks"] = supported_frameworks_json();
            details["supported_label"] = json!(SUPPORTED_LABEL);
            ApiError::with_details(ErrorCode::TestFrameworkUnsupported, err.message.clone(), details)
        }
        TestkitErrorKind::TargetRequired => {
            details["field"] = json!("target");
            details["reason"] = json!("target_required");
            ApiError::with_details(ErrorCode::InvalidParams, err.message.clone(), details)
        }
        TestkitErrorKind::NpmDepsMissing => ApiError::with_details(ErrorCode::NpmDepsMissing, err.message.clone(), details),
        TestkitErrorKind::Timeout => ApiError::with_details(ErrorCode::InternalError, err.message.clone(), details),
        TestkitErrorKind::SidecarCrashed | TestkitErrorKind::SidecarError => {
            ApiError::with_details(ErrorCode::InternalError, err.message.clone(), details)
        }
        TestkitErrorKind::SpawnFailed | TestkitErrorKind::Io => {
            ApiError::with_details(ErrorCode::InternalError, err.message.clone(), details)
        }
    }
}

// ---------------------------------------------------------------------------
// Row → DTO mapping
// ---------------------------------------------------------------------------

pub(crate) fn test_run_dto(row: &TestRunRow) -> TestRun {
    TestRun {
        id: row.id.clone(),
        session_id: row.session_id.clone(),
        workspace_id: row.workspace_id.clone(),
        framework: row.framework_enum(),
        target: row.target.clone(),
        filter: row.filter.clone(),
        trigger: Some(row.trigger.clone()),
        status: row.status_enum(),
        totals_passed: row.totals_passed,
        totals_failed: row.totals_failed,
        totals_skipped: row.totals_skipped,
        totals_total: row.totals_total,
        started_at: row.started_at.clone(),
        finished_at: row.finished_at.clone(),
        duration_ms: row.duration_ms.map(|d| d.max(0) as u64),
        error_code: row.error_code.clone(),
        error_message: row.error_message.clone(),
    }
}

fn parse_json_column<T: serde::de::DeserializeOwned>(raw: &str, column: &str) -> Result<T, ApiError> {
    serde_json::from_str(raw).map_err(|e| ApiError::internal(format!("database column {column} is invalid: {e}")))
}

pub(crate) fn test_result_dto(row: &TestResultRow) -> Result<TestResultItem, ApiError> {
    let framework: TestFramework = row
        .framework
        .parse()
        .map_err(|e: String| ApiError::internal(format!("test_results.framework: {e}")))?;
    let status: TestOutcome = row
        .status
        .parse()
        .map_err(|e: String| ApiError::internal(format!("test_results.status: {e}")))?;
    let remaining_steps = match &row.remaining_steps_json {
        Some(raw) => Some(parse_json_column::<Vec<String>>(raw, "test_results.remaining_steps_json")?),
        None => None,
    };
    Ok(TestResultItem {
        id: row.id.clone(),
        run_id: row.run_id.clone(),
        test_key: row.test_key.clone(),
        name: row.name.clone(),
        framework,
        status,
        duration_ms: row.duration_ms.map(|d| d.max(0) as u64),
        failure_message: row.failure_message.clone(),
        location_file: row.location_file.clone(),
        location_line: row.location_line.map(|l| l.max(0) as u32),
        stack_trace: row.stack_trace.clone(),
        remaining_steps,
        screenshot_path: row.screenshot_path.clone(),
        output_excerpt: row.output_excerpt.clone(),
        is_generated: if row.is_generated { Some(true) } else { None },
    })
}

fn map_cursor_error(err: StoreError) -> ApiError {
    if err.kind == duyarga_store::StoreErrorKind::InvalidData {
        ApiError::param("cursor", err.message)
    } else {
        map_store_error(err)
    }
}

// ---------------------------------------------------------------------------
// Discovery helpers (file-based, no process is spawned)
// ---------------------------------------------------------------------------

fn dotnet_project_infos(discovery: &DotnetDiscovery) -> Vec<TestProjectInfo> {
    discovery
        .test_projects
        .iter()
        .map(|p| TestProjectInfo {
            framework: TestFramework::Dotnet,
            name: p.name.clone(),
            path: p.rel_path.clone(),
            runner: Some(p.runner),
            supported: true,
            reason: None,
        })
        .collect()
}

fn angular_project_info(project: &AngularProject) -> TestProjectInfo {
    TestProjectInfo {
        framework: TestFramework::Angular,
        name: project.name.clone(),
        path: "angular.json".to_string(),
        runner: project.runner,
        supported: project.supported,
        reason: project.reason.map(|r| r.to_string()),
    }
}

/// `tests.discover` e2e entry (#17): the sidecar resolves Playwright/config/
/// spec files; `tests.discover` never spawns Playwright itself.
fn e2e_project_info(sidecar: &dyn RunnerClient, workspace_path: &Path) -> TestProjectInfo {
    match sidecar.discover_e2e(workspace_path) {
        Ok(discovery) => TestProjectInfo {
            framework: TestFramework::AngularE2e,
            name: "e2e".to_string(),
            path: discovery
                .config_path
                .clone()
                .unwrap_or_else(|| "playwright.config.ts".to_string()),
            runner: Some(TestRunner::Playwright),
            supported: discovery.supported,
            reason: if discovery.supported {
                None
            } else {
                discovery.reason.or_else(|| Some("NO_PLAYWRIGHT".to_string()))
            },
        },
        Err(err) => TestProjectInfo {
            framework: TestFramework::AngularE2e,
            name: "e2e".to_string(),
            path: "playwright.config.ts".to_string(),
            runner: Some(TestRunner::Playwright),
            supported: false,
            reason: Some(err.reason_code().to_string()),
        },
    }
}

fn discover_for_workspace(
    workspace_path: &Path,
    framework: Option<TestFramework>,
) -> (TestDiscoveryResult, DotnetDiscovery, AngularDiscovery) {
    let dotnet = discover_dotnet(workspace_path);
    let angular = discover_angular(workspace_path);
    let mut projects: Vec<TestProjectInfo> = Vec::new();
    if matches!(framework, None | Some(TestFramework::Dotnet)) {
        projects.extend(dotnet_project_infos(&dotnet));
    }
    if matches!(framework, None | Some(TestFramework::Angular)) {
        projects.extend(angular.projects.iter().map(angular_project_info));
    }
    (
        TestDiscoveryResult {
            supported_frameworks: SUPPORTED_FRAMEWORKS.to_vec(),
            workspace_kind: duyarga_contract::vocab::WorkspaceKind::Unsupported,
            projects,
        },
        dotnet,
        angular,
    )
}

fn validate_filter(raw: Option<&str>) -> Result<Option<String>, ApiError> {
    match raw.map(str::trim) {
        None | Some("") => Ok(None),
        Some(text) => {
            if text.chars().count() > 200 {
                return Err(ApiError::with_details(
                    ErrorCode::InvalidParams,
                    "filter must be at most 200 characters",
                    json!({ "field": "filter" }),
                ));
            }
            if text.chars().any(|c| c.is_control()) {
                return Err(ApiError::with_details(
                    ErrorCode::InvalidParams,
                    "filter must not contain control characters",
                    json!({ "field": "filter" }),
                ));
            }
            Ok(Some(text.to_string()))
        }
    }
}

// ---------------------------------------------------------------------------
// Run outcome → persisted status/error mapping
// ---------------------------------------------------------------------------

struct RunOutcomeData {
    status: TestRunStatus,
    error_code: Option<String>,
    error_message: Option<String>,
    results: Vec<TestResultData>,
}

fn map_dotnet_outcome(result: Result<duyarga_testkit::dotnet::DotnetRunResult, TestkitError>) -> RunOutcomeData {
    match result {
        Ok(out) => {
            let results = out.results;
            let (status, error_code, error_message) = match out.status {
                DotnetRunStatus::Completed => (TestRunStatus::Completed, None, None),
                DotnetRunStatus::BuildFailed => (
                    TestRunStatus::BuildFailed,
                    Some(out.error_code.clone().unwrap_or_else(|| "BUILD_FAILED".to_string())),
                    out.error_message.clone(),
                ),
                DotnetRunStatus::Failed => (
                    TestRunStatus::Failed,
                    out.error_code.clone().or_else(|| Some("RUNNER_ERROR".to_string())),
                    out.error_message.clone(),
                ),
                DotnetRunStatus::Cancelled => (TestRunStatus::Cancelled, None, None),
                DotnetRunStatus::Crashed => (
                    TestRunStatus::Crashed,
                    Some(out.error_code.clone().unwrap_or_else(|| "RUNNER_CRASHED".to_string())),
                    out.error_message.clone(),
                ),
            };
            RunOutcomeData {
                status,
                error_code,
                error_message,
                results,
            }
        }
        Err(err) => match err.kind {
            TestkitErrorKind::DotnetSdkNotFound => RunOutcomeData {
                status: TestRunStatus::RunnerMissing,
                error_code: Some("DOTNET_SDK_NOT_FOUND".to_string()),
                error_message: Some(err.message.clone()),
                results: Vec::new(),
            },
            _ => RunOutcomeData {
                status: TestRunStatus::Failed,
                error_code: Some(err.reason_code().to_string()),
                error_message: Some(err.message.clone()),
                results: Vec::new(),
            },
        },
    }
}

fn map_sidecar_outcome(outcome: Result<RunUnitOutcome, TestkitError>) -> RunOutcomeData {
    match outcome {
        Ok(out) => {
            let (status, error_code, error_message) = match out.status {
                SidecarStatus::Completed => (TestRunStatus::Completed, None, None),
                SidecarStatus::BuildFailed => (
                    TestRunStatus::BuildFailed,
                    Some(out.error_code.clone().unwrap_or_else(|| "BUILD_FAILED".to_string())),
                    out.error_message.clone(),
                ),
                SidecarStatus::Cancelled => (TestRunStatus::Cancelled, None, None),
                SidecarStatus::Failed => (
                    TestRunStatus::Failed,
                    out.error_code.clone().or_else(|| Some("RUNNER_ERROR".to_string())),
                    out.error_message.clone(),
                ),
                SidecarStatus::Crashed => (
                    TestRunStatus::Crashed,
                    out.error_code.clone().or_else(|| Some("RUNNER_CRASHED".to_string())),
                    out.error_message.clone(),
                ),
                SidecarStatus::RunnerMissing => (
                    TestRunStatus::RunnerMissing,
                    out.error_code.clone().or_else(|| Some("NPM_DEPS_MISSING".to_string())),
                    out.error_message.clone(),
                ),
                SidecarStatus::Unsupported => (
                    TestRunStatus::Unsupported,
                    out.error_code.clone().or_else(|| Some("UNSUPPORTED_RUNNER".to_string())),
                    out.error_message.clone(),
                ),
            };
            RunOutcomeData {
                status,
                error_code,
                error_message,
                results: out.results,
            }
        }
        Err(err) => match err.kind {
            TestkitErrorKind::NodeNotFound => RunOutcomeData {
                status: TestRunStatus::RunnerMissing,
                error_code: Some("NODE_NOT_FOUND".to_string()),
                error_message: Some(err.message.clone()),
                results: Vec::new(),
            },
            TestkitErrorKind::RunnerMissing => RunOutcomeData {
                status: TestRunStatus::RunnerMissing,
                error_code: Some("RUNNER_MISSING".to_string()),
                error_message: Some(err.message.clone()),
                results: Vec::new(),
            },
            TestkitErrorKind::KarmaUnsupported | TestkitErrorKind::UnsupportedRunner => RunOutcomeData {
                status: TestRunStatus::Unsupported,
                error_code: Some(err.reason_code().to_string()),
                error_message: Some(err.message.clone()),
                results: Vec::new(),
            },
            _ => RunOutcomeData {
                status: TestRunStatus::Failed,
                error_code: Some(err.reason_code().to_string()),
                error_message: Some(err.message.clone()),
                results: Vec::new(),
            },
        },
    }
}

/// Everything the background task needs (an `Arc` snapshot; no `Engine` handle).
struct RunTaskContext {
    run_id: String,
    framework: TestFramework,
    workspace_path: std::path::PathBuf,
    target: String,
    filter: Option<String>,
    filter_exact: bool,
    /// All results of this run are marked `is_generated` (trigger `generated_tests`, #14).
    is_generated: bool,
    run_dir: std::path::PathBuf,
    db: Arc<duyarga_store::Database>,
    events: Arc<dyn duyarga_contract::EventSink>,
    runtime: Arc<TestRuntime>,
    running: Arc<Mutex<std::collections::HashMap<String, Arc<CancelToken>>>>,
}

fn finalize_task(
    ctx: &RunTaskContext,
    outcome: RunOutcomeData,
    duration_ms: u64,
    emit_progress: Option<(u32, u32, u32, u32, u32)>,
) {
    let mut results = outcome.results;
    disambiguate_keys(&mut results);
    let totals = RunTotals::from_results(&results);
    let finished = now_utc();
    let now = finished.clone();
    let ids: Vec<String> = (0..results.len()).map(|_| new_id()).collect();
    let remaining_json: Vec<Option<String>> = results
        .iter()
        .map(|r| r.remaining_steps.as_ref().and_then(|steps| serde_json::to_string(steps).ok()))
        .collect();
    let rows: Vec<NewTestResultRow<'_>> = results
        .iter()
        .enumerate()
        .map(|(i, r)| NewTestResultRow {
            id: &ids[i],
            run_id: &ctx.run_id,
            test_key: &r.test_key,
            name: &r.name,
            framework: ctx.framework.as_str(),
            status: r.outcome.as_str(),
            duration_ms: r.duration_ms,
            failure_message: r.failure_message.as_deref(),
            location_file: r.location_file.as_deref(),
            location_line: r.location_line,
            stack_trace: r.stack_trace.as_deref(),
            remaining_steps_json: remaining_json[i].as_deref(),
            screenshot_path: r.screenshot_path.as_deref(),
            output_excerpt: r.output_excerpt.as_deref(),
            created_at: &now,
            is_generated: ctx.is_generated,
        })
        .collect();
    let cancelled = outcome.status == TestRunStatus::Cancelled;
    let persisted: Result<(bool, bool), duyarga_store::StoreError> = (|| {
        let mut conn = ctx.db.conn();
        immediate_transaction(&mut conn, |tx| {
            if !rows.is_empty() {
                tests_repo::insert_results(tx, &rows)?;
            }
            if cancelled {
                // The row was already moved to `cancelled` by tests.cancel /
                // runtime.stopAll; fill in whatever completed before the stop.
                let filled = tests_repo::finalize_cancelled(tx, &ctx.run_id, totals.as_tuple(), &finished, Some(duration_ms))?;
                if filled {
                    return Ok((false, true));
                }
                // Defensive: a cancel token set without the DB transition still ends the row.
                let changed = tests_repo::finish_run(
                    tx,
                    &ctx.run_id,
                    TestRunStatus::Cancelled.as_str(),
                    totals.as_tuple(),
                    &finished,
                    Some(duration_ms),
                    None,
                    None,
                )?;
                Ok((changed, false))
            } else {
                let changed = tests_repo::finish_run(
                    tx,
                    &ctx.run_id,
                    outcome.status.as_str(),
                    totals.as_tuple(),
                    &finished,
                    Some(duration_ms),
                    outcome.error_code.as_deref(),
                    outcome.error_message.as_deref(),
                )?;
                if !changed {
                    // A concurrent cancel already finalised the row: fill totals only.
                    let filled =
                        tests_repo::finalize_cancelled(tx, &ctx.run_id, totals.as_tuple(), &finished, Some(duration_ms))?;
                    return Ok((false, filled));
                }
                Ok((true, false))
            }
        })
    })();
    let changed = persisted.unwrap_or((false, false)).0;
    if let Some((passed, failed, skipped, completed, total)) = emit_progress {
        ctx.events.emit(&Event::TestsProgress(TestsProgressEvent {
            run_id: ctx.run_id.clone(),
            passed,
            failed,
            skipped,
            completed,
            total,
        }));
    }
    if changed {
        ctx.events.emit(&Event::TestsUpdated(TestsUpdatedEvent {
            run_id: ctx.run_id.clone(),
            status: outcome.status,
        }));
    }
    ctx.running
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&ctx.run_id);
}

fn run_sidecar_with_progress(
    ctx: &RunTaskContext,
    call: impl FnOnce(&mut dyn FnMut(RunnerEvent)) -> Result<RunUnitOutcome, TestkitError>,
) -> (RunOutcomeData, Option<(u32, u32, u32, u32, u32)>) {
    let mut emitted: u32 = 0;
    let mut last: Option<(u32, u32, u32, u32, u32)> = None;
    let run_id = ctx.run_id.clone();
    let events = ctx.events.clone();
    let mut on_event = |event: RunnerEvent| {
        let RunnerEvent::Progress {
            run_id: event_run,
            passed,
            failed,
            skipped,
            completed,
            total,
        } = event;
        let run_id_for_event = if event_run.is_empty() { run_id.clone() } else { event_run };
        let key = (passed, failed, skipped, completed, total);
        if last == Some(key) {
            return;
        }
        let is_final = total > 0 && completed >= total;
        if emitted > 0 && !is_final && emitted >= MAX_PROGRESS_EVENTS {
            return;
        }
        last = Some(key);
        emitted += 1;
        events.emit(&Event::TestsProgress(TestsProgressEvent {
            run_id: run_id_for_event,
            passed,
            failed,
            skipped,
            completed,
            total,
        }));
    };
    let result = call(&mut on_event);
    let outcome = map_sidecar_outcome(result);
    let totals = RunTotals::from_results(&outcome.results);
    let final_key = (totals.passed, totals.failed, totals.skipped, totals.total, totals.total);
    let emit_progress = if last != Some(final_key) { Some(final_key) } else { None };
    (outcome, emit_progress)
}

fn run_task(ctx: RunTaskContext, token: Arc<CancelToken>) {
    let started = Instant::now();
    let (outcome, emit_progress): (RunOutcomeData, Option<(u32, u32, u32, u32, u32)>) = match ctx.framework {
        TestFramework::Dotnet => {
            let request = DotnetRunRequest {
                run_id: ctx.run_id.clone(),
                workspace: ctx.workspace_path.clone(),
                target: ctx.target.clone(),
                filter: ctx.filter.clone(),
                filter_exact: ctx.filter_exact,
                results_dir: ctx.run_dir.clone(),
                timeout_ms: DEFAULT_DOTNET_TIMEOUT_MS,
            };
            let outcome = map_dotnet_outcome(ctx.runtime.dotnet.run(&request, &token));
            let totals = RunTotals::from_results(&outcome.results);
            // .NET results are only known when dotnet exits: one final progress count.
            (
                outcome,
                Some((totals.passed, totals.failed, totals.skipped, totals.total, totals.total)),
            )
        }
        TestFramework::Angular => {
            let request = RunUnitRequest {
                run_id: ctx.run_id.clone(),
                workspace: ctx.workspace_path.clone(),
                project: ctx.target.clone(),
                filter: ctx.filter.clone(),
                timeout_ms: DEFAULT_ANGULAR_TIMEOUT_MS,
                run_dir: ctx.run_dir.clone(),
            };
            run_sidecar_with_progress(&ctx, |on_event| {
                ctx.runtime.sidecar.run_unit(&request, &token, on_event)
            })
        }
        TestFramework::AngularE2e => {
            let request = RunE2eRequest {
                run_id: ctx.run_id.clone(),
                workspace: ctx.workspace_path.clone(),
                config_path: ctx.target.clone(),
                filter: ctx.filter.clone(),
                base_url: None,
                timeout_ms: DEFAULT_E2E_TIMEOUT_MS,
                run_dir: ctx.run_dir.clone(),
            };
            run_sidecar_with_progress(&ctx, |on_event| {
                ctx.runtime.sidecar.run_e2e(&request, &token, on_event)
            })
        }
    };
    let duration_ms = started.elapsed().as_millis() as u64;
    finalize_task(&ctx, outcome, duration_ms, emit_progress);
}

/// Internal start request shared by `tests.run` and the approved flows of
/// #14/#16 (generated-tests auto-run, single-test fix rerun).
pub(crate) struct StartRunSpec {
    pub workspace: WorkspaceRow,
    pub framework: TestFramework,
    /// Explicit target (`.csproj`/`.sln` path or Angular project name); `None`
    /// resolves from discovery.
    pub explicit_target: Option<String>,
    pub filter: Option<String>,
    /// True when `filter` is an exact `FullyQualifiedName` (fix rerun).
    pub filter_exact: bool,
    /// `manual` | `generated_tests` | `fix_rerun`
    pub trigger: &'static str,
    /// Mark all results of the run as `is_generated`.
    pub is_generated: bool,
    /// Attach to this session; `None` opens/uses the workspace's test session.
    pub session_id: Option<String>,
}

/// Cloneable dependencies of the test-run pipeline. Background tasks (the
/// package update run, #19) use this to start and wait for test runs without
/// holding an `&Engine`.
#[derive(Clone)]
pub(crate) struct TestRunEnv {
    pub db: Arc<duyarga_store::Database>,
    pub sink: Arc<dyn duyarga_contract::EventSink>,
    pub runtime: Arc<TestRuntime>,
    pub running: Arc<Mutex<HashMap<String, Arc<CancelToken>>>>,
    pub data_dir: std::path::PathBuf,
}

impl Engine {
    /// Snapshot of the test-run dependencies of this engine.
    pub(crate) fn test_run_env(&self) -> TestRunEnv {
        TestRunEnv {
            db: self.db.clone(),
            sink: self.sink.clone(),
            runtime: self.test_runtime.clone(),
            running: self.test_running.clone(),
            data_dir: self.data_dir.clone(),
        }
    }
}
pub(crate) fn start_test_run_with<F>(
    env: &TestRunEnv,
    resolve_session: F,
    spec: StartRunSpec,
) -> Result<TestRunRow, ApiError>
where
    F: Fn(&str, &str) -> Result<String, ApiError>,
{
        let framework = spec.framework;
        let workspace = spec.workspace;
        duyarga_scan::walk::normalize_root(Path::new(&workspace.path)).map_err(map_scan_error)?;

        let run_id = new_id();
        let token = Arc::new(CancelToken::new());
        // One active test run per process (reserve the slot atomically with the check).
        {
            let mut running = env.running.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((active_id, _)) = running.iter().next() {
                return Err(ApiError::with_details(
                    ErrorCode::TestRunAlreadyRunning,
                    "Another test run is already executing.",
                    json!({ "active_run_id": active_id }),
                ));
            }
            running.insert(run_id.clone(), token.clone());
        }
        let release_slot = |env: &TestRunEnv| {
            env.running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&run_id);
        };

        let resolved: Result<(String, Option<TestRunner>), ApiError> = (|| {
            let workspace_path = Path::new(&workspace.path);
            match framework {
                TestFramework::Dotnet => {
                    let discovery = discover_dotnet(workspace_path);
                    if discovery.test_projects.is_empty() {
                        let reason = if has_dotnet_files(&discovery) { "no_test_projects" } else { "not_detected" };
                        return Err(framework_unsupported(
                            framework,
                            reason,
                            "No runnable .NET/C# test project was found in this workspace.".to_string(),
                        ));
                    }
                    let target = resolve_dotnet_target(workspace_path, &discovery, spec.explicit_target.as_deref())
                        .map_err(|err| map_testkit_error(&err, framework))?;
                    Ok((target.rel_path, target.runner))
                }
                TestFramework::Angular => {
                    let discovery = discover_angular(workspace_path);
                    if !discovery.has_angular_json {
                        return Err(framework_unsupported(
                            framework,
                            "not_angular",
                            "This workspace has no angular.json (Angular/TypeScript project).".to_string(),
                        ));
                    }
                    let project = resolve_angular_project(&discovery, spec.explicit_target.as_deref())
                        .map_err(|err| map_testkit_error(&err, framework))?;
                    if let Some(err) = unsupported_project_error(&project) {
                        return Err(map_testkit_error(&err, framework));
                    }
                    Ok((project.name, project.runner))
                }
                TestFramework::AngularE2e => {
                    let discovery = discover_angular(workspace_path);
                    if !discovery.has_angular_json {
                        return Err(framework_unsupported(
                            framework,
                            "not_angular",
                            "This workspace has no angular.json (Angular/TypeScript project).".to_string(),
                        ));
                    }
                    let e2e = env
                        .runtime
                        .sidecar
                        .discover_e2e(workspace_path)
                        .map_err(|err| map_testkit_error(&err, framework))?;
                    if !e2e.supported {
                        let reason = e2e.reason.unwrap_or_else(|| "NO_PLAYWRIGHT".to_string());
                        if reason == "NO_PLAYWRIGHT" {
                            return Err(playwright_unavailable());
                        }
                        let message = match reason.as_str() {
                            "NO_E2E_CONFIG" => {
                                "No Playwright config (playwright.config.ts) was found in this workspace."
                            }
                            "NO_E2E_TESTS" => "No Playwright e2e tests were found in this workspace.",
                            _ => "Playwright e2e tests cannot run in this workspace.",
                        };
                        return Err(framework_unsupported(framework, &reason, message.to_string()));
                    }
                    let config_path = e2e.config_path.ok_or_else(|| {
                        ApiError::internal("the runner reported a supported e2e project without a config path")
                    })?;
                    Ok((config_path, Some(TestRunner::Playwright)))
                }
            }
        })();
        let (target, _runner) = match resolved {
            Ok(v) => v,
            Err(err) => {
                release_slot(env);
                return Err(err);
            }
        };

        let now = now_utc();
        let session_id = match spec.session_id.clone() {
            Some(sid) => sid,
            None => match resolve_session(&workspace.id, &now) {
                Ok(sid) => sid,
                Err(err) => {
                    release_slot(env);
                    return Err(err);
                }
            },
        };
        let insert = {
            let conn = env.db.conn();
            tests_repo::insert_run(
                &conn,
                &NewTestRunRow {
                    id: &run_id,
                    session_id: &session_id,
                    workspace_id: &workspace.id,
                    framework: framework.as_str(),
                    target: Some(&target),
                    filter: spec.filter.as_deref(),
                    trigger: spec.trigger,
                    started_at: &now,
                    created_at: &now,
                },
            )
        };
        if let Err(err) = insert {
            release_slot(env);
            return Err(map_write_error(err));
        }
        let run_dir = env.data_dir.join("runs").join(&run_id);
        env.sink.emit(&Event::TestsUpdated(TestsUpdatedEvent {
            run_id: run_id.clone(),
            status: TestRunStatus::Running,
        }));

        let ctx = RunTaskContext {
            run_id: run_id.clone(),
            framework,
            workspace_path: std::path::PathBuf::from(&workspace.path),
            target,
            filter: spec.filter,
            filter_exact: spec.filter_exact,
            is_generated: spec.is_generated,
            run_dir,
            db: env.db.clone(),
            events: env.sink.clone(),
            runtime: env.runtime.clone(),
            running: env.running.clone(),
        };
        let token_for_thread = token;
        let spawn_result = std::thread::Builder::new()
            .name(format!("test-run-{}", &run_id[..8.min(run_id.len())]))
            .spawn(move || run_task(ctx, token_for_thread));
        if spawn_result.is_err() {
            release_slot(env);
            let finished = now_utc();
            let changed = {
                let conn = env.db.conn();
                tests_repo::finish_run(
                    &conn,
                    &run_id,
                    TestRunStatus::Failed.as_str(),
                    (0, 0, 0, 0),
                    &finished,
                    Some(0),
                    Some("SPAWN_FAILED"),
                    Some("The test run task could not be started."),
                )
                .unwrap_or(false)
            };
            if changed {
                env.sink.emit(&Event::TestsUpdated(TestsUpdatedEvent {
                    run_id: run_id.clone(),
                    status: TestRunStatus::Failed,
                }));
            }
        }
        let conn = env.db.conn();
        tests_repo::get_run(&conn, &run_id)
            .map_err(map_store_error)?
            .ok_or_else(|| test_run_not_found(&run_id))
    }


impl Engine {
    pub(crate) fn cmd_tests_discover(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: TestsDiscoverParams = parse_params(params)?;
        let workspace = self.active_workspace_row()?.ok_or_else(no_active_workspace)?;
        let workspace_path = Path::new(&workspace.path);
        let (mut result, _, angular) = discover_for_workspace(workspace_path, p.framework);
        result.workspace_kind = workspace.kind;
        if angular.has_angular_json
            && matches!(p.framework, None | Some(TestFramework::AngularE2e))
        {
            result
                .projects
                .push(e2e_project_info(self.test_runtime.sidecar.as_ref(), workspace_path));
        }
        to_value(result)
    }

    pub(crate) fn cmd_tests_run(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: TestsRunParams = parse_params(params)?;
        let framework = p.framework;
        let filter = validate_filter(p.filter.as_deref())?;
        let explicit_target = p.target.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string());
        if let Some(target) = &explicit_target {
            if target.chars().count() > 300 || target.chars().any(|c| c.is_control()) {
                return Err(ApiError::with_details(
                    ErrorCode::InvalidParams,
                    "target must be at most 300 characters without control characters",
                    json!({ "field": "target" }),
                ));
            }
        }
        let workspace = self.active_workspace_row()?.ok_or_else(no_active_workspace)?;
        let row = self.start_test_run_internal(StartRunSpec {
            workspace,
            framework,
            explicit_target,
            filter,
            filter_exact: false,
            trigger: "manual",
            is_generated: false,
            session_id: None,
        })?;
        to_value(TestRunDetail {
            run: test_run_dto(&row),
            results: Vec::new(),
        })
    }

    /// Shared start path of `tests.run` and the internal runs of #14/#16
    /// (`generated_tests` auto-run, `fix_rerun` single-test rerun). Callers
    /// validate consent/params first. Target resolution is file-based; an
    /// unsupported project never creates a run row.
    pub(crate) fn start_test_run_internal(&self, spec: StartRunSpec) -> Result<TestRunRow, ApiError> {
        let env = self.test_run_env();
        start_test_run_with(&env, |ws, now| self.ensure_test_session(ws, now), spec)
    }
    /// Attaches a test run to the workspace's latest active session, opening
    /// "Test oturumu — YYYY-MM-DD" when none exists (same rule as active runs).
    pub(crate) fn ensure_test_session(&self, workspace_id: &str, now: &str) -> Result<String, ApiError> {
        let conn = self.db.conn();
        match sessions::find_latest_active(&conn, workspace_id).map_err(map_store_error)? {
            Some(session) if session.status == SessionStatus::Active => Ok(session.id),
            _ => {
                let sid = new_id();
                let title = format!("Test oturumu — {}", &now[..10.min(now.len())]);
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
                        workspace_id,
                        title: &title,
                        started_at: now,
                        app_version: &self.app_version,
                        kb_snapshot_version: Some(kb.version()),
                        rule_pack_versions_json: Some(&rule_pack_versions_json),
                    },
                )
                .map_err(map_write_error)?;
                Ok(sid)
            }
        }
    }

    pub(crate) fn cmd_tests_cancel(&self, params: Value) -> Result<Value, ApiError> {
        let p: TestsRunIdParams = parse_params(params)?;
        let run_id = p.run_id.trim();
        if run_id.is_empty() {
            return Err(ApiError::param("run_id", "run_id must not be empty"));
        }
        let row = {
            let conn = self.db.conn();
            tests_repo::get_run(&conn, run_id)
                .map_err(map_store_error)?
                .ok_or_else(|| test_run_not_found(run_id))?
        };
        let current_status = row.status_enum();
        if current_status == TestRunStatus::Running {
            if let Some(token) = self
                .test_running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(run_id)
                .cloned()
            {
                token.cancel();
            }
            // Best effort: ask a live Angular / Playwright sidecar to stop its child now
            // (the Node client also observes the token itself).
            if matches!(row.framework_enum(), TestFramework::Angular | TestFramework::AngularE2e) {
                let _ = self.test_runtime.sidecar.cancel(run_id);
            }
            let now = now_utc();
            let changed = {
                let conn = self.db.conn();
                tests_repo::mark_cancelled(&conn, run_id, &now).map_err(map_write_error)?
            };
            if changed {
                self.emit(Event::TestsUpdated(TestsUpdatedEvent {
                    run_id: run_id.to_string(),
                    status: TestRunStatus::Cancelled,
                }));
            }
            let updated = {
                let conn = self.db.conn();
                tests_repo::get_run(&conn, run_id)
                    .map_err(map_store_error)?
                    .ok_or_else(|| test_run_not_found(run_id))?
            };
            return to_value(TestRunCancelResult {
                run_id: run_id.to_string(),
                cancelled: changed,
                status: updated.status_enum(),
            });
        }
        to_value(TestRunCancelResult {
            run_id: run_id.to_string(),
            cancelled: false,
            status: current_status,
        })
    }

    pub(crate) fn cmd_tests_get(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: TestsRunIdParams = parse_params(params)?;
        let run_id = p.run_id.trim();
        if run_id.is_empty() {
            return Err(ApiError::param("run_id", "run_id must not be empty"));
        }
        to_value(self.test_run_detail(run_id)?)
    }

    pub(crate) fn cmd_tests_results(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: TestsResultsParams = parse_params(params)?;
        let run_id = p.run_id.trim();
        if run_id.is_empty() {
            return Err(ApiError::param("run_id", "run_id must not be empty"));
        }
        let exists = {
            let conn = self.db.conn();
            tests_repo::get_run(&conn, run_id).map_err(map_store_error)?.is_some()
        };
        if !exists {
            return Err(test_run_not_found(run_id));
        }
        let outcomes: Option<Vec<String>> = p
            .filter
            .and_then(|f| f.outcome)
            .filter(|o| !o.is_empty())
            .map(|o| o.iter().map(|v| v.as_str().to_string()).collect());
        let limit = p.limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT);
        let (rows, next_cursor) = {
            let conn = self.db.conn();
            tests_repo::results_page(&conn, run_id, outcomes.as_deref(), limit, p.cursor.as_deref())
                .map_err(map_cursor_error)?
        };
        let items = rows
            .iter()
            .map(test_result_dto)
            .collect::<Result<Vec<_>, _>>()?;
        to_value(TestResultsResult { items, next_cursor })
    }

    pub(crate) fn cmd_tests_history(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: TestsHistoryParams = parse_params(params)?;
        let limit = p.limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT);
        let rows = {
            let conn = self.db.conn();
            tests_repo::list_history(&conn, p.framework.map(|f| f.as_str()), limit).map_err(map_store_error)?
        };
        to_value(TestHistoryResult {
            items: rows.iter().map(test_run_dto).collect(),
        })
    }

    /// `tests.screenshot` (#17): returns the stored failure screenshot of one
    /// e2e test result as a PNG data URL. Reads only `test_results.screenshot_path`,
    /// resolved strictly under `<appdata>/runs/<run_id>/shots/` (no traversal,
    /// absolute paths or symlink escapes), bounded to 5 MiB.
    pub(crate) fn cmd_tests_screenshot(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: TestsScreenshotParams = parse_params(params)?;
        let id = p.test_result_id.trim();
        if id.is_empty() {
            return Err(ApiError::param("test_result_id", "test_result_id must not be empty"));
        }
        let row = {
            let conn = self.db.conn();
            tests_repo::get_result(&conn, id)
                .map_err(map_store_error)?
                .ok_or_else(|| test_result_not_found(id))?
        };
        let Some(raw_rel) = row.screenshot_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(screenshot_not_found(id, "no_screenshot"));
        };
        let Ok(normalized) = duyarga_wsops::normalize_rel_path(raw_rel) else {
            return Err(screenshot_not_found(id, "invalid_path"));
        };
        if !normalized.starts_with("shots/") {
            return Err(screenshot_not_found(id, "outside_shots"));
        }
        let Ok(run_id) = duyarga_wsops::normalize_rel_path(&row.run_id) else {
            return Err(screenshot_not_found(id, "invalid_run_id"));
        };
        if run_id.contains('/') {
            return Err(screenshot_not_found(id, "invalid_run_id"));
        }
        let run_dir = self.data_dir.join("runs").join(&run_id);
        let path = duyarga_wsops::resolve_in_workspace(&run_dir, &normalized)
            .map_err(|_| screenshot_not_found(id, "missing"))?;
        let meta = std::fs::metadata(&path).map_err(|_| screenshot_not_found(id, "missing"))?;
        if !meta.is_file() {
            return Err(screenshot_not_found(id, "missing"));
        }
        let size = meta.len();
        if size > MAX_SCREENSHOT_BYTES {
            return Err(ApiError::with_details(
                ErrorCode::TestScreenshotTooLarge,
                format!("The screenshot is {size} bytes (limit {MAX_SCREENSHOT_BYTES})."),
                json!({ "test_result_id": id, "bytes": size, "max_bytes": MAX_SCREENSHOT_BYTES }),
            ));
        }
        let bytes = std::fs::read(&path).map_err(|_| screenshot_not_found(id, "missing"))?;
        if bytes.is_empty() {
            return Err(screenshot_not_found(id, "empty"));
        }
        if bytes.len() as u64 > MAX_SCREENSHOT_BYTES {
            return Err(ApiError::with_details(
                ErrorCode::TestScreenshotTooLarge,
                format!("The screenshot exceeds the {MAX_SCREENSHOT_BYTES} byte limit."),
                json!({ "test_result_id": id, "bytes": bytes.len(), "max_bytes": MAX_SCREENSHOT_BYTES }),
            ));
        }
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        to_value(TestScreenshotResult {
            test_result_id: id.to_string(),
            mime: "image/png".to_string(),
            data_url: format!("data:image/png;base64,{encoded}"),
            bytes: bytes.len() as u32,
        })
    }

    fn test_run_detail(&self, run_id: &str) -> Result<TestRunDetail, ApiError> {
        let conn = self.db.conn();
        let row = tests_repo::get_run(&conn, run_id)
            .map_err(map_store_error)?
            .ok_or_else(|| test_run_not_found(run_id))?;
        let results = tests_repo::results_for_run(&conn, run_id).map_err(map_store_error)?;
        let items = results
            .iter()
            .map(test_result_dto)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(TestRunDetail {
            run: test_run_dto(&row),
            results: items,
        })
    }

    /// Called by `runtime.stopAll`: cancels and marks every live test run cancelled.
    pub(crate) fn stop_all_test_runs(&self) -> Result<Vec<String>, ApiError> {
        let ids: Vec<(String, Arc<CancelToken>)> = {
            let map = self.test_running.lock().unwrap_or_else(|e| e.into_inner());
            let mut items: Vec<(String, Arc<CancelToken>)> = map
                .iter()
                .map(|(id, token)| (id.clone(), token.clone()))
                .collect();
            items.sort_by(|a, b| a.0.cmp(&b.0));
            items
        };
        let now = now_utc();
        let mut cancelled: Vec<String> = Vec::new();
        for (run_id, token) in &ids {
            token.cancel();
            let changed = {
                let conn = self.db.conn();
                if let Some(row) = tests_repo::get_run(&conn, run_id).map_err(map_store_error)? {
                    if matches!(row.framework_enum(), TestFramework::Angular | TestFramework::AngularE2e) {
                        let _ = self.test_runtime.sidecar.cancel(run_id);
                    }
                }
                tests_repo::mark_cancelled(&conn, run_id, &now).map_err(map_write_error)?
            };
            if changed {
                cancelled.push(run_id.clone());
            }
        }
        for run_id in &cancelled {
            self.emit(Event::TestsUpdated(TestsUpdatedEvent {
                run_id: run_id.clone(),
                status: TestRunStatus::Cancelled,
            }));
        }
        Ok(cancelled)
    }
}
