//! The engine: opens storage + embedded knowledge/rule packs (or the active
//! downloaded snapshot / installed rule packs), dispatches commands by method
//! name and wraps results in the contract envelope.

use crate::active_cmd::ActiveRuntime;
use crate::d_cmd::DRuntime;
use crate::d_push::DPushController;
use crate::git_cmd::{DeviceFlowSession, ForgeRuntime};
use crate::kb_cmd::{load_effective_rule_packs, KbRuntime, KB_RUNTIME_KEY};
use crate::mapping::*;
use crate::packages_cmd::PackageRuntime;
use crate::settings;
use crate::tests_cmd::TestRuntime;
use crate::update_cmd::{self, UpdateRuntime};
use chrono::{DateTime, Utc};
use duyarga_active::CancellationToken;
use duyarga_testkit::model::CancelToken as TestCancelToken;
use duyarga_ai::cli::{CliExecutor, ProcessCliExecutor};
use duyarga_ai::local::{EndpointProbe, ReqwestEndpointProbe, UnavailableEndpointProbe};
use duyarga_ai::secret::KeyringSecretStore;
use duyarga_ai::transport::{HttpAiTransport, UnavailableAiTransport};
use duyarga_ai::{AiTransport, SecretStore};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{Event, EventSink};
use duyarga_contract::vocab::ConsentKind;
use duyarga_contract::{Request, Response, CONTRACT_VERSION, PRIVACY_TEXT_ID, PRIVACY_TEXT_VERSION};
use duyarga_knowledge::feeds::{
    FeedFetcher, FetchError, FetchErrorKind, FetchedBytes, FetchRequest, HttpFeedFetcher,
    RULE_PACK_CHANNEL_BASE_URL,
};
use duyarga_knowledge::kb::Kb;
use duyarga_knowledge::rulepack::RulePack;
use duyarga_knowledge::seed::{parse_seed_rulepacks, KB_SEED_BYTES, KB_SEED_VERSION, RULE_PACKS};
use duyarga_knowledge::signing::{default_trusted_keys, TrustedRuleKey};
use duyarga_knowledge::update::read_active_pointer;
use duyarga_scan::rules::RuleEngine;
use duyarga_store::repos::{
    active as active_repo, ai as ai_repo, approvals, consents, d as d_repo, decisions, findings,
    kb as kb_repo, scans, sessions, settings as settings_repo, tests as tests_repo, workspaces,
};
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

/// S3-13: Unix data directory permissions are tightened to 0700 (owner only).
#[cfg(unix)]
fn restrict_data_dir_permissions(data_dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(data_dir, std::fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn restrict_data_dir_permissions(_data_dir: &Path) {}

/// S3-13: the SQLite database file is tightened to 0600 on Unix (the `-wal` /
/// `-shm` sidecars appear later and inherit the directory's 0700 protection).
#[cfg(unix)]
fn restrict_database_file_permissions(db_path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(db_path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_database_file_permissions(_db_path: &Path) {}

/// Test-only endpoint override slot for the `app_ipc` listener (S3-04). The
/// production sources read no environment variable for this (QA invariant
/// `qa_r5_edges::production_sources_touch_no_foreign_credentials_and_read_only_path`):
/// tests call [`set_app_ipc_endpoint_for_tests`] instead. Default is `None`,
/// which keeps the production constants (`\\.\pipe\duyarga-app-ipc` /
/// `{data_dir}/app_ipc.sock`). Only debug builds store a value; release builds
/// ignore the setter.
#[cfg(debug_assertions)]
static APP_IPC_TEST_ENDPOINT: Mutex<
    Option<duyarga_d_client::nm_listener::ListenerEndpoint>,
> = Mutex::new(None);

/// Sets (or clears) the `app_ipc` listener endpoint used by subsequent
/// `Engine::open` calls in tests. A no-op in release builds (the production
/// endpoint is always used). `#[doc(hidden)]`: not part of the product API.
#[doc(hidden)]
pub fn set_app_ipc_endpoint_for_tests(
    endpoint: Option<duyarga_d_client::nm_listener::ListenerEndpoint>,
) {
    #[cfg(debug_assertions)]
    {
        *APP_IPC_TEST_ENDPOINT
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = endpoint;
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = endpoint;
    }
}

fn app_ipc_test_endpoint() -> Option<duyarga_d_client::nm_listener::ListenerEndpoint> {
    #[cfg(debug_assertions)]
    {
        APP_IPC_TEST_ENDPOINT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

/// S3-04: ingests `extension-spool.ndjson` (validated lines land in
/// `d_extension_events`) and starts the core-side `app_ipc` listener with the
/// store-backed `DbAppIpcSink`. Errors are swallowed (returning `None`): a
/// second engine in the same process or a stale listener must not break
/// opening the application and D keeps working.
fn start_app_ipc_listener(
    db: Arc<Database>,
    data_dir: &Path,
) -> Option<duyarga_d_client::nm_listener::ListenerHandle> {
    let sink: Arc<dyn duyarga_d_client::nm_listener::AppIpcSink> =
        Arc::new(duyarga_d_client::nm_listener::DbAppIpcSink::new(db));
    // Spool ingest runs even when binding the endpoint fails.
    let _ = duyarga_d_client::nm_listener::ingest_spool(data_dir, &*sink);
    let result = match app_ipc_test_endpoint() {
        Some(endpoint) => {
            duyarga_d_client::nm_listener::listener_handle_at(endpoint, data_dir, sink)
        }
        None => duyarga_d_client::nm_listener::listener_handle(data_dir, sink),
    };
    result.ok()
}

/// Canonical redaction for any file content placed into an AI context manifest
/// (architecture §8.2, §8.3-3, security S2-01): the active scan rule engine's
/// secret rules (seed + installed rule packs) followed by the report mask layer
/// (which also covers AI-provider key shapes outside the seed packs). Every
/// file-content manifest item passes through this BEFORE it is hashed,
/// persisted in `ai_calls.context_manifest_json` and rendered into a provider
/// request or CLI prompt; non-secret code is left unchanged.
pub(crate) fn redact_ai_context(rules: &RuleEngine, text: &str) -> String {
    duyarga_report::redact(&rules.redact(text))
}

/// Redacts the unified-diff display items stored in `fixes.files_json` (the
/// diff context around an edit can quote incidental secrets from the file,
/// S2-01). The exact `find`/`replace` edits used for applying live in
/// `fixes.diff_json` and are not changed here.
pub(crate) fn redacted_fix_file_items(
    rules: &RuleEngine,
    items: Vec<duyarga_contract::commands::FixFileItem>,
) -> Vec<duyarga_contract::commands::FixFileItem> {
    items
        .into_iter()
        .map(|mut item| {
            item.diff = redact_ai_context(rules, &item.diff);
            item
        })
        .collect()
}

/// Configuration of an `Engine` instance. `Default` uses the production HTTP
/// fetcher, the embedded rule-signing trust list, the rule-pack channel base
/// URL and the current time as "started at"; tests inject a `MemoryFetcher`,
/// deterministic test keys and a fixed start time.
pub struct EngineConfig {
    pub fetcher: Arc<dyn FeedFetcher>,
    pub rule_keys: Vec<TrustedRuleKey>,
    pub channel_base: String,
    pub started_at: DateTime<Utc>,
}

/// Fallback fetcher when the HTTP client cannot be initialised: every request
/// fails with `Offline` (the update path degrades gracefully; offline scanning
/// is unaffected).
struct UnavailableFetcher;

impl FeedFetcher for UnavailableFetcher {
    fn get(&self, _request: &FetchRequest) -> Result<FetchedBytes, FetchError> {
        Err(FetchError::new(
            FetchErrorKind::Offline,
            "HTTP client could not be initialised in this environment",
        ))
    }
}

impl Default for EngineConfig {
    fn default() -> Self {
        let fetcher: Arc<dyn FeedFetcher> = match HttpFeedFetcher::new() {
            Ok(f) => Arc::new(f),
            Err(_) => Arc::new(UnavailableFetcher),
        };
        Self {
            fetcher,
            rule_keys: default_trusted_keys(),
            channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
            started_at: Utc::now(),
        }
    }
}

/// Injectable AI runtime (OS secret store + HTTP transport + local `/models`
/// prober + CLI executor). Production uses the OS keychain, blocking reqwest
/// and the allowlisted process executor; tests inject in-memory fakes.
pub struct AiRuntime {
    pub secrets: Arc<dyn SecretStore>,
    pub transport: Arc<dyn AiTransport>,
    pub local_probe: Arc<dyn EndpointProbe>,
    pub cli: Arc<dyn CliExecutor>,
}

impl AiRuntime {
    pub fn production() -> Self {
        let transport: Arc<dyn AiTransport> = match HttpAiTransport::new() {
            Ok(t) => Arc::new(t),
            Err(_) => Arc::new(UnavailableAiTransport),
        };
        let local_probe: Arc<dyn EndpointProbe> = match ReqwestEndpointProbe::new() {
            Ok(p) => Arc::new(p),
            Err(_) => Arc::new(UnavailableEndpointProbe),
        };
        Self {
            secrets: Arc::new(KeyringSecretStore::new()),
            transport,
            local_probe,
            cli: Arc::new(ProcessCliExecutor),
        }
    }
}

impl Default for AiRuntime {
    fn default() -> Self {
        Self::production()
    }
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

pub(crate) fn to_value<T: serde::Serialize>(value: T) -> Result<Value, ApiError> {
    serde_json::to_value(value).map_err(|e| ApiError::internal(e.to_string()))
}

pub(crate) fn map_cursor_error(err: StoreError) -> ApiError {
    if err.kind == StoreErrorKind::InvalidData {
        ApiError::param("cursor", err.message)
    } else {
        map_store_error(err)
    }
}

pub(crate) fn session_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::SessionNotFound,
        format!("No session with id {id}"),
        json!({ "session_id": id }),
    )
}

pub(crate) fn finding_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::FindingNotFound,
        format!("No finding with id {id}"),
        json!({ "finding_id": id }),
    )
}

pub(crate) fn fix_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::FixNotFound,
        format!("No fix with id {id}"),
        json!({ "fix_id": id }),
    )
}

pub(crate) fn approval_not_found(id: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::ApprovalNotFound,
        format!("No approval with id {id}"),
        json!({ "approval_id": id }),
    )
}

/// The single local user label recorded on decisions and approvals (no accounts in v1.0).
pub(crate) const LOCAL_USER: &str = "yerel kullanıcı";

/// Trims and bounds an optional `client_request_id` idempotency key.
pub(crate) fn normalize_client_request_id(raw: Option<&str>) -> Result<Option<String>, ApiError> {
    match raw.map(|s| s.trim()) {
        None | Some("") => Ok(None),
        Some(s) if s.chars().count() > 120 => Err(ApiError::param(
            "client_request_id",
            "client_request_id must be at most 120 characters",
        )),
        Some(s) => Ok(Some(s.to_string())),
    }
}

fn seed_pack_sha256(pack_id: &str) -> String {
    RULE_PACKS
        .iter()
        .find(|p| p.name == pack_id)
        .map(|p| sha256_hex(p.json.as_bytes()))
        .unwrap_or_default()
}

pub struct Engine {
    pub(crate) db: Arc<Database>,
    /// Active knowledge-base reader (swapped after a successful update).
    pub(crate) kb: Mutex<Arc<Kb>>,
    /// Compiled rule engine for the active rule packs (swapped after a successful update).
    pub(crate) rules: Mutex<Arc<RuleEngine>>,
    /// Embedded seed packs parsed at open (base for effective rule packs).
    pub(crate) seed_packs: Vec<RulePack>,
    pub(crate) sink: Arc<dyn EventSink>,
    pub(crate) app_version: String,
    pub(crate) platform: String,
    /// Cancel flags of scans currently executing in this process.
    pub(crate) running: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub(crate) kb_db_path: Mutex<PathBuf>,
    pub(crate) data_dir: PathBuf,
    pub(crate) config: EngineConfig,
    pub(crate) started_at: DateTime<Utc>,
    /// Serialises `kb.checkNow` / `kb.updateNow` / automatic ticks.
    pub(crate) update_lock: Mutex<()>,
    /// Persisted update state (mirrored in `settings` under `internal.kb_runtime`).
    pub(crate) kb_runtime: Mutex<KbRuntime>,
    /// AI secrets + transports (#07/#08, #33: local probe + CLI executor).
    pub(crate) ai_runtime: AiRuntime,
    /// Active-testing transport/resolver/TLS/clock boundaries (#11/#12).
    pub(crate) active_runtime: Arc<ActiveRuntime>,
    /// Stop tokens of active runs executing in this process (shared with the run threads).
    pub(crate) active_running: Arc<Mutex<HashMap<String, Arc<CancellationToken>>>>,
    /// Existing-test execution dependencies (#13/#15; tests inject fakes).
    pub(crate) test_runtime: Arc<TestRuntime>,
    /// Cancel tokens of test runs executing in this process.
    pub(crate) test_running: Arc<Mutex<HashMap<String, Arc<TestCancelToken>>>>,
    /// Package inventory/update dependencies (#18/#19: registry, process runner, dotnet probe).
    pub(crate) package_runtime: Arc<PackageRuntime>,
    /// GitHub + git CLI dependencies (#21/#22/#23: transport, git runner, secret store, client id, clock).
    pub(crate) forge_runtime: Arc<ForgeRuntime>,
    /// Module D dependencies (service IPC control, platform ops, clock; S0).
    pub(crate) d_runtime: Arc<DRuntime>,
    /// Long-lived D service IPC push subscription (`evt.d.events`/`evt.d.status`).
    pub(crate) d_push: DPushController,
    /// Application update dependencies (#32 P0: transport, clock, in-memory token).
    pub(crate) update_runtime: Arc<UpdateRuntime>,
    /// In-memory GitHub device-flow state between start and poll.
    pub(crate) device_flow: Mutex<Option<DeviceFlowSession>>,
    /// `app_ipc` listener + startup spool ingest (S3-04); kept alive for the
    /// lifetime of the engine (dropping the handle stops the accept loop).
    pub(crate) app_ipc: Option<duyarga_d_client::nm_listener::ListenerHandle>,
}

impl Engine {
    /// Opens the data directory with the production configuration. Performs no
    /// network access: it loads the bundled seed (materialising it on first
    /// run), or the active downloaded snapshot / installed rule packs when a
    /// valid `kb/active.json` points at them.
    pub fn open(data_dir: &Path, sink: Arc<dyn EventSink>) -> Result<Engine, ApiError> {
        Self::open_with_config(data_dir, sink, EngineConfig::default())
    }

    pub fn open_with_config(
        data_dir: &Path,
        sink: Arc<dyn EventSink>,
        config: EngineConfig,
    ) -> Result<Engine, ApiError> {
        Self::open_with_ai_config(data_dir, sink, config, AiRuntime::production())
    }

    /// Opens the engine with an explicit AI runtime (tests inject fake secret
    /// store + transport; production `open` uses `AiRuntime::production()`).
    pub fn open_with_ai_config(
        data_dir: &Path,
        sink: Arc<dyn EventSink>,
        config: EngineConfig,
        ai_runtime: AiRuntime,
    ) -> Result<Engine, ApiError> {
        Self::open_with_runtimes(data_dir, sink, config, ai_runtime, Arc::new(ActiveRuntime::production()))
    }

    /// Opens the engine with explicit AI and active-testing runtimes (tests
    /// inject fakes for both; production uses `AiRuntime::production()` and
    /// `ActiveRuntime::production()`). Test execution uses the production
    /// runtimes (real `dotnet` / Node sidecar).
    pub fn open_with_runtimes(
        data_dir: &Path,
        sink: Arc<dyn EventSink>,
        config: EngineConfig,
        ai_runtime: AiRuntime,
        active_runtime: Arc<ActiveRuntime>,
    ) -> Result<Engine, ApiError> {
        Self::open_with_test_runtimes(
            data_dir,
            sink,
            config,
            ai_runtime,
            active_runtime,
            Arc::new(TestRuntime::production()),
        )
    }

    /// Opens the engine with explicit AI, active-testing and test-execution
    /// runtimes (tests inject fakes so no real `dotnet`/`node` process runs).
    pub fn open_with_test_runtimes(
        data_dir: &Path,
        sink: Arc<dyn EventSink>,
        config: EngineConfig,
        ai_runtime: AiRuntime,
        active_runtime: Arc<ActiveRuntime>,
        test_runtime: Arc<TestRuntime>,
    ) -> Result<Engine, ApiError> {
        Self::open_with_all_runtimes(
            data_dir,
            sink,
            config,
            ai_runtime,
            active_runtime,
            test_runtime,
            Arc::new(PackageRuntime::production()),
        )
    }

    /// Opens the engine with every injectable runtime (AI, active testing,
    /// test execution and packages: registry fetcher, process runner, dotnet probe).
    /// GitHub/git use the production forge runtime.
    #[allow(clippy::too_many_arguments)]
    pub fn open_with_all_runtimes(
        data_dir: &Path,
        sink: Arc<dyn EventSink>,
        config: EngineConfig,
        ai_runtime: AiRuntime,
        active_runtime: Arc<ActiveRuntime>,
        test_runtime: Arc<TestRuntime>,
        package_runtime: Arc<PackageRuntime>,
    ) -> Result<Engine, ApiError> {
        Self::open_with_forge_runtime(
            data_dir,
            sink,
            config,
            ai_runtime,
            active_runtime,
            test_runtime,
            package_runtime,
            Arc::new(ForgeRuntime::production()),
        )
    }

    /// Opens the engine with every injectable runtime including GitHub/git
    /// (`ForgeRuntime`: transport, git runner, secret store, client id, clock).
    /// Module D uses the production runtime (`IpcServiceClient` + platform ops).
    #[allow(clippy::too_many_arguments)]
    pub fn open_with_forge_runtime(
        data_dir: &Path,
        sink: Arc<dyn EventSink>,
        config: EngineConfig,
        ai_runtime: AiRuntime,
        active_runtime: Arc<ActiveRuntime>,
        test_runtime: Arc<TestRuntime>,
        package_runtime: Arc<PackageRuntime>,
        forge_runtime: Arc<ForgeRuntime>,
    ) -> Result<Engine, ApiError> {
        let d_runtime = Arc::new(DRuntime::production(data_dir));
        Self::open_with_d_runtime(
            data_dir,
            sink,
            config,
            ai_runtime,
            active_runtime,
            test_runtime,
            package_runtime,
            forge_runtime,
            d_runtime,
        )
    }

    /// Opens the engine with every injectable runtime including module D
    /// (`DRuntime`: fake `DControl`, `DPlatformOps`, clock in tests). The
    /// application update runtime uses the production default (no network
    /// transport until `crates/app` injects the updater bridge).
    #[allow(clippy::too_many_arguments)]
    pub fn open_with_d_runtime(
        data_dir: &Path,
        sink: Arc<dyn EventSink>,
        config: EngineConfig,
        ai_runtime: AiRuntime,
        active_runtime: Arc<ActiveRuntime>,
        test_runtime: Arc<TestRuntime>,
        package_runtime: Arc<PackageRuntime>,
        forge_runtime: Arc<ForgeRuntime>,
        d_runtime: Arc<DRuntime>,
    ) -> Result<Engine, ApiError> {
        Self::open_with_update_runtime(
            data_dir,
            sink,
            config,
            ai_runtime,
            active_runtime,
            test_runtime,
            package_runtime,
            forge_runtime,
            d_runtime,
            Arc::new(UpdateRuntime::production()),
        )
    }

    /// Opens the engine with every injectable runtime including module D and
    /// the application update runtime (#32 P0: transport + clock; tests inject
    /// a scripted fake, `crates/app` injects the Tauri updater bridge).
    #[allow(clippy::too_many_arguments)]
    pub fn open_with_update_runtime(
        data_dir: &Path,
        sink: Arc<dyn EventSink>,
        config: EngineConfig,
        ai_runtime: AiRuntime,
        active_runtime: Arc<ActiveRuntime>,
        test_runtime: Arc<TestRuntime>,
        package_runtime: Arc<PackageRuntime>,
        forge_runtime: Arc<ForgeRuntime>,
        d_runtime: Arc<DRuntime>,
        update_runtime: Arc<UpdateRuntime>,
    ) -> Result<Engine, ApiError> {
        std::fs::create_dir_all(data_dir).map_err(|e| {
            ApiError::new(
                ErrorCode::DbError,
                format!("cannot create data directory {}: {e}", data_dir.display()),
            )
        })?;
        // S3-13: on Unix the data directory is owner-only (0700); Windows
        // relies on the per-user profile ACL.
        restrict_data_dir_permissions(data_dir);

        let seed_packs = parse_seed_rulepacks().map_err(map_knowledge_error)?;
        let kb_dir = data_dir.join("kb");

        // Materialise the bundled seed KB under <data>/kb/seed/<version>/kb.db.
        let seed_kb_path = kb_dir.join("seed").join(KB_SEED_VERSION).join("kb.db");
        let needs_write = match std::fs::read(&seed_kb_path) {
            Ok(existing) => existing != KB_SEED_BYTES,
            Err(_) => true,
        };
        if needs_write {
            if let Some(parent) = seed_kb_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    ApiError::new(ErrorCode::KbUnavailable, format!("cannot create kb directory: {e}"))
                })?;
            }
            std::fs::write(&seed_kb_path, KB_SEED_BYTES).map_err(|e| {
                ApiError::new(ErrorCode::KbUnavailable, format!("cannot write seed kb.db: {e}"))
            })?;
        }
        let seed_kb = Kb::open_readonly(&seed_kb_path).map_err(map_knowledge_error)?;
        if seed_kb.version() != KB_SEED_VERSION {
            return Err(ApiError::new(
                ErrorCode::KbUnavailable,
                format!(
                    "seed kb.db version {} does not match the embedded version {KB_SEED_VERSION}",
                    seed_kb.version()
                ),
            ));
        }

        // Active pointer: a downloaded snapshot wins when it exists and opens.
        let pointer = read_active_pointer(&kb_dir).unwrap_or_default();
        let mut kb = seed_kb;
        let mut kb_path = seed_kb_path;
        let mut kb_origin = "bundled_seed";
        let mut kb_snapshot_dir: Option<String> = None;
        if pointer.origin.as_deref() == Some("downloaded") {
            if let Some(dir_name) = pointer.snapshot_dir() {
                let candidate = kb_dir.join("snapshots").join(dir_name).join("kb.db");
                if candidate.exists() {
                    match Kb::open_readonly(&candidate) {
                        Ok(downloaded) => {
                            kb = downloaded;
                            kb_path = candidate;
                            kb_origin = "downloaded";
                            kb_snapshot_dir = Some(dir_name.to_string());
                        }
                        Err(_) => {
                            // Corrupt/unreadable downloaded snapshot: fall back to seed.
                        }
                    }
                }
            }
        }

        // Effective rule packs: verified installed packs override seed packs.
        let (effective_packs, rule_load_errors) =
            load_effective_rule_packs(&seed_packs, &kb_dir, &pointer, &config.rule_keys);
        let rules = RuleEngine::compile(&effective_packs);

        let now = now_utc();
        let db_path = data_dir.join("duyarga.db");
        let db = Arc::new(Database::open(&db_path, &now).map_err(map_store_error)?);
        restrict_database_file_permissions(&db_path);

        // Module D startup recovery (§13.3): the D service IPC is asked only
        // when the stored state is `enabled`; a fresh database triggers no IPC.
        let d_ipc_answers = {
            let conn = db.conn();
            match d_repo::get_state(&conn).map_err(map_store_error)? {
                Some(row) if row.state == duyarga_contract::d_event::DServiceState::Enabled => {
                    d_runtime.control.service_status().is_ok()
                }
                _ => true,
            }
        };

        {
            let conn = db.conn();
            // --- KB snapshot row for whatever is active now -----------------
            let meta = kb.meta();
            let existing = kb_repo::get_snapshot(&conn, kb.version()).map_err(map_store_error)?;
            let snapshot_id = existing.as_ref().map(|r| r.id.clone()).unwrap_or_else(new_id);
            let activated_at = existing
                .as_ref()
                .and_then(|r| r.activated_at.clone())
                .unwrap_or_else(|| now.clone());
            let manifest_sha256 = if kb_origin == "downloaded" {
                kb_snapshot_dir
                    .as_ref()
                    .and_then(|dir_name| std::fs::read(kb_dir.join("snapshots").join(dir_name).join("manifest.json")).ok())
                    .map(|bytes| sha256_hex(&bytes))
                    .unwrap_or_default()
            } else {
                sha256_hex(KB_SEED_BYTES)
            };
            let snapshot = KbSnapshotRow {
                id: snapshot_id,
                version: kb.version().to_string(),
                built_at: meta.built_at.clone(),
                activated_at: Some(activated_at),
                state: "active".into(),
                origin: kb_origin.into(),
                source_manifest_json: meta.sources_json.clone(),
                ecosystems_json: serde_json::to_string(&meta.ecosystems)
                    .unwrap_or_else(|_| "[]".to_string()),
                counts_json: meta.counts_json.clone(),
                manifest_sha256,
                signature_status: if kb_origin == "downloaded" { "unsigned_https".into() } else { "bundled_seed".into() },
                db_path: if kb_origin == "downloaded" {
                    format!(
                        "kb/snapshots/{}/kb.db",
                        kb_snapshot_dir.as_deref().unwrap_or(kb.version())
                    )
                } else {
                    format!("kb/seed/{}/kb.db", kb.version())
                },
            };
            kb_repo::upsert_snapshot(&conn, &snapshot).map_err(map_write_error)?;
            kb_repo::mark_snapshots_superseded_except(&conn, kb.version()).map_err(map_write_error)?;

            // --- rule_packs rows for the effective packs --------------------
            for pack in &effective_packs {
                let installed_ref = pointer
                    .rule_packs
                    .get(&pack.pack_id)
                    .filter(|r| r.version == pack.version);
                let sha256 = installed_ref
                    .map(|r| r.sha256.clone())
                    .unwrap_or_else(|| seed_pack_sha256(&pack.pack_id));
                let row = RulePackRow {
                    id: new_id(),
                    pack_id: pack.pack_id.clone(),
                    version: pack.version.clone(),
                    language: pack.language.clone(),
                    engine_min_version: pack.engine_min_version.clone(),
                    rule_count: pack.rules.len() as u32,
                    sha256,
                    signature_status: if installed_ref.is_some() { "verified".into() } else { "bundled_seed".into() },
                    signer_key_id: installed_ref.map(|r| r.key_id.clone()),
                    installed_at: now.clone(),
                    activated_at: Some(now.clone()),
                    state: "active".into(),
                };
                kb_repo::upsert_rule_pack(&conn, &row).map_err(map_write_error)?;
                kb_repo::mark_rule_packs_superseded_except(&conn, &pack.pack_id, &pack.version)
                    .map_err(map_write_error)?;
            }

            scans::recover_interrupted(&conn, &now).map_err(map_store_error)?;
            kb_repo::recover_running_update_runs(&conn, &now).map_err(map_store_error)?;
            ai_repo::cancel_pending_on_restart(&conn, &now).map_err(map_store_error)?;
            approvals::invalidate_approved_on_restart(&conn, &now).map_err(map_store_error)?;
            // Active runs left `running` by a crash never resume sending requests;
            // they become `failed`/`interrupted` (requests sent and scope record stay).
            active_repo::recover_running(&conn, &now).map_err(map_store_error)?;
            // Test runs left `running` by a crash become `crashed` (no auto-restart;
            // completed results stay).
            tests_repo::recover_running(&conn, &now).map_err(map_store_error)?;
            // Package updates left approved/running by a crash become `failed`
            // with `APP_RESTARTED` (no auto-retry; the snapshot stays).
            duyarga_store::repos::packages::recover_running(&conn, &now)
                .map_err(map_store_error)?;
            // Auto-plan steps left approved/running by a crash become
            // `failed` (`APP_RESTARTED`) without re-running; later steps stop
            // and the plan becomes `stopped_failed` (#23).
            duyarga_store::repos::auto_plan::recover_running(&conn, &now)
                .map_err(map_store_error)?;
            // Module D startup recovery (enabling/stopping/enabled-without-IPC
            // and stale open periods; §13.3).
            d_repo::recover_on_open(&conn, &now, d_ipc_answers).map_err(map_store_error)?;
        }

        // Application update startup recovery (0014, §13.6 P0): `installing` ->
        // `idle` with the running version; `downloading` -> `failed`; D is
        // resumed with a new period when it was enabled before the update stop.
        update_cmd::apply_open_recovery(&db, &d_runtime, &now, env!("CARGO_PKG_VERSION"))?;

        // Update runtime state: an "updating" state left by a crash resets; any
        // rule-pack load error is surfaced as the last error code.
        let mut runtime: KbRuntime = {
            let conn = db.conn();
            settings_repo::get(&conn, KB_RUNTIME_KEY)
                .map_err(map_store_error)?
                .and_then(|v| serde_json::from_value::<KbRuntime>(v).ok())
                .unwrap_or_default()
        };
        if runtime.state == "updating" {
            runtime.state = "up_to_date".into();
        }
        if let Some(err) = rule_load_errors.first() {
            let api = map_update_error_for_open(err);
            runtime.state = "error".into();
            runtime.last_error_code = Some(api.code_str().to_string());
            runtime.last_error_message = Some(api.message.clone());
        }

        let started_at = config.started_at;
        let d_push = DPushController::new(db.clone(), sink.clone(), d_runtime.push.clone());
        // S3-08: rotate the shared D IPC token on every application start (fresh
        // 64 hex chars, create_new temp + atomic rename). The service, the
        // app_ipc listener and nm-host read the file on every connection, so
        // the new value takes effect immediately. Best effort: a read-only data
        // directory must not block opening the application.
        let _ = duyarga_d_agent::token::rotate_token_file(data_dir);
        // S3-04: ingest the startup extension spool and start the core-side
        // app_ipc listener (the handle lives as long as the engine).
        let app_ipc = start_app_ipc_listener(db.clone(), data_dir);
        let engine = Engine {
            db,
            kb: Mutex::new(Arc::new(kb)),
            rules: Mutex::new(Arc::new(rules)),
            seed_packs,
            sink,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            platform: std::env::consts::OS.to_string(),
            running: Mutex::new(HashMap::new()),
            kb_db_path: Mutex::new(kb_path),
            data_dir: data_dir.to_path_buf(),
            config,
            started_at,
            update_lock: Mutex::new(()),
            kb_runtime: Mutex::new(runtime),
            ai_runtime,
            active_runtime,
            active_running: Arc::new(Mutex::new(HashMap::new())),
            test_runtime,
            test_running: Arc::new(Mutex::new(HashMap::new())),
            package_runtime,
            forge_runtime,
            d_runtime,
            d_push,
            update_runtime,
            device_flow: Mutex::new(None),
            app_ipc,
        };
        // D startup recovery may have left D enabled (or resumed it after an
        // update): start the push subscription loop; disabled/error never connects.
        if crate::d_push::d_state_is_enabled(&engine.db) {
            engine.d_push.start();
        }
        Ok(engine)
    }

    /// True while the D service IPC push subscription thread is alive.
    pub fn is_d_push_active(&self) -> bool {
        self.d_push.is_active()
    }

    /// Endpoint label of the core-side `app_ipc` listener while it is bound
    /// (`None` when binding failed at open). Used by tests/diagnostics.
    pub fn app_ipc_endpoint_label(&self) -> Option<String> {
        self.app_ipc.as_ref().map(|handle| handle.endpoint_label())
    }

    pub fn schema_version(&self) -> u32 {
        self.db.schema_version()
    }

    /// Path of the active `kb.db` (seed or downloaded snapshot).
    pub fn kb_db_path(&self) -> PathBuf {
        self.kb_db_path
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn rule_engine(&self) -> Arc<RuleEngine> {
        self.rules_snapshot()
    }

    pub fn kb(&self) -> Arc<Kb> {
        self.kb_snapshot()
    }

    pub fn started_at(&self) -> DateTime<Utc> {
        self.started_at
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
            "kb.status" => to_value(self.build_kb_status()?),
            "kb.checkNow" => self.cmd_kb_check_now(),
            "kb.updateNow" => self.cmd_kb_update_now(),
            "kb.history" => self.cmd_kb_history(params),
            "scan.start" => self.cmd_scan_start(params),
            "scan.cancel" => self.cmd_scan_cancel(params),
            "scan.get" => self.cmd_scan_get(params),
            "scan.summary" => self.cmd_scan_get(params),
            "scan.list" => self.cmd_scan_list(params),
            "findings.list" => to_value(self.cmd_findings_list(params)?),
            "findings.get" => to_value(self.cmd_findings_get(params)?),
            "findings.counts" => to_value(self.cmd_findings_counts(params)?),
            "findings.decide" => self.cmd_findings_decide(params),
            "findings.clearDecision" => self.cmd_findings_clear_decision(params),
            "ai.providers.list" => self.cmd_ai_providers_list(),
            "ai.discover" => to_value(self.cmd_ai_discover()),
            "ai.keyStatus" => self.cmd_ai_key_status(),
            "ai.keySet" => self.cmd_ai_key_set(params),
            "ai.keyRemove" => self.cmd_ai_key_remove(),
            "ai.connectCli" => self.cmd_ai_connect_cli(params),
            "ai.connectLocal" => self.cmd_ai_connect_local(params),
            "ai.decide" => self.cmd_ai_decide(params),
            "fix.prepareAi" => self.cmd_fix_prepare_ai(params),
            "fix.getUserEditBase" => self.cmd_fix_get_user_edit_base(params),
            "fix.composeUserEdit" => self.cmd_fix_compose_user_edit(params),
            "fix.prepareUserDiff" => self.cmd_fix_prepare_user_diff(params),
            "fix.get" => self.cmd_fix_get(params),
            "fix.reject" => self.cmd_fix_reject(params),
            "fix.prepareApply" => self.cmd_fix_prepare_apply(params),
            "fix.revert" => self.cmd_fix_revert(params),
            "reports.preview" => self.cmd_reports_preview(params),
            "reports.export" => self.cmd_reports_export(params),
            "authorization.save" => self.cmd_authorization_save(params),
            "authorization.get" => self.cmd_authorization_get(params),
            "run.prepare" => self.cmd_run_prepare(params),
            "run.get" => self.cmd_run_get(params),
            "run.list" => self.cmd_run_list(params),
            "run.stop" => self.cmd_run_stop(params),
            "approvals.list" => self.cmd_approvals_list(params),
            "approvals.get" => self.cmd_approvals_get(params),
            "approvals.decide" => self.cmd_approvals_decide(params),
            "approvals.cancel" => self.cmd_approvals_cancel(params),
            "tests.discover" => self.cmd_tests_discover(params),
            "tests.run" => self.cmd_tests_run(params),
            "tests.cancel" => self.cmd_tests_cancel(params),
            "tests.get" => self.cmd_tests_get(params),
            "tests.results" => self.cmd_tests_results(params),
            "tests.history" => self.cmd_tests_history(params),
            "tests.screenshot" => self.cmd_tests_screenshot(params),
            "tests.generate.prepare" => self.cmd_tests_generate_prepare(params),
            "tests.generate.prepareWrite" => self.cmd_tests_generate_prepare_write(params),
            "tests.generate.get" => self.cmd_tests_generate_get(params),
            "tests.fix.prepareAi" => self.cmd_tests_fix_prepare_ai(params),
            "packages.inventory.refresh" => self.cmd_packages_inventory_refresh(params),
            "packages.inventory.latest" => self.cmd_packages_inventory_latest(params),
            "packages.inventory.get" => self.cmd_packages_inventory_get(params),
            "packages.prepareUpdate" => self.cmd_packages_prepare_update(params),
            "packages.update.get" => self.cmd_packages_update_get(params),
            "packages.update.revert" => self.cmd_packages_update_revert(params),
            "packages.fix.prepareAi" => self.cmd_packages_fix_prepare_ai(params),
            "git.status" => self.cmd_git_status(params),
            "git.auth.status" => self.cmd_git_auth_status(params),
            "git.auth.startDeviceFlow" => self.cmd_git_auth_start_device_flow(params),
            "git.auth.pollDeviceFlow" => self.cmd_git_auth_poll_device_flow(params),
            "git.auth.setPat" => self.cmd_git_auth_set_pat(params),
            "git.auth.signOut" => self.cmd_git_auth_sign_out(params),
            "git.prepareBranch" => self.cmd_git_prepare_branch(params),
            "git.prepareCommit" => self.cmd_git_prepare_commit(params),
            "git.preparePush" => self.cmd_git_prepare_push(params),
            "git.preparePr" => self.cmd_git_prepare_pr(params),
            "git.prs.list" => self.cmd_git_prs_list(params),
            "git.pr.refreshCi" => self.cmd_git_pr_refresh_ci(params),
            "autoPlan.generate" => self.cmd_auto_plan_generate(params),
            "autoPlan.get" => self.cmd_auto_plan_get(params),
            "autoPlan.editStep" => self.cmd_auto_plan_edit_step(params),
            "autoPlan.prepareStep" => self.cmd_auto_plan_prepare_step(params),
            "autoPlan.retryStep" => self.cmd_auto_plan_retry_step(params),
            "autoPlan.rejectAll" => self.cmd_auto_plan_reject_all(params),
            "autoPlan.close" => self.cmd_auto_plan_close(params),
            "d.status" => self.cmd_d_status(params),
            "d.prepareActivate" => self.cmd_d_prepare_activate(params),
            "d.stop" => self.cmd_d_stop(params),
            "d.resolveStopChoice" => self.cmd_d_resolve_stop_choice(params),
            "d.events.list" => self.cmd_d_events_list(params),
            "d.events.get" => self.cmd_d_events_get(params),
            "d.events.delete" => self.cmd_d_events_delete(params),
            "d.events.deleteAll" => self.cmd_d_events_delete_all(params),
            "d.extension.status" => self.cmd_d_extension_status(params),
            "d.extension.setEnabled" => self.cmd_d_extension_set_enabled(params),
            "appUpdate.check" => update_cmd::run_check(self, params),
            "appUpdate.prepareInstall" => update_cmd::run_prepare_install(self, params),
            "appUpdate.install" => update_cmd::run_install(self, params),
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
        let (consent, active, ai_connection, d_state) = {
            let conn = self.db.conn();
            let consent = consents::latest_granted(&conn, ConsentKind::PrivacyOnboarding)
                .map_err(map_store_error)?
                .map(|r| r.to_contract());
            // Bootstrap D summary follows the persisted D state (after `Engine::open`
            // startup recovery normalized it): no row -> "disabled".
            let d_state = d_repo::get_state(&conn)
                .map_err(map_store_error)?
                .map(|row| row.state.as_str().to_string())
                .unwrap_or_else(|| "disabled".to_string());
            let active = match settings_repo::get(&conn, settings::ACTIVE_WORKSPACE_KEY)
                .map_err(map_store_error)?
            {
                Some(Value::String(id)) => {
                    workspaces::get(&conn, &id).map_err(map_store_error)?.map(|w| w.to_contract())
                }
                _ => None,
            };
            let ai_connection = ai_repo::get_connection(&conn).map_err(map_store_error)?;
            (consent, active, ai_connection, d_state)
        };
        let ai = match &ai_connection {
            Some(row) => AiSummary {
                connected: true,
                provider: Some(row.provider.clone()),
            },
            None => AiSummary {
                connected: false,
                provider: None,
            },
        };
        Ok(AppBootstrap {
            app: self.cmd_app_info(),
            consent_required: consent.is_none(),
            privacy_consent: consent,
            active_workspace: active,
            kb: self.build_kb_status()?,
            ai,
            d: DSummary {
                state: d_state,
                // The D service module ships for all three supported desktop
                // platforms (Windows ETW, macOS NE, Linux eBPF). Kernel/permission
                // limitations (e.g. Linux kernel < 5.8, no elevation) are reported
                // by `d.status.supported` / `d.prepareActivate` at activation time;
                // the cheap bootstrap check does not probe the OS.
                available: cfg!(any(
                    windows,
                    target_os = "macos",
                    target_os = "linux"
                )),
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
        {
            let conn = self.db.conn();
            settings_repo::set(&conn, &p.key, &p.value, &now).map_err(map_write_error)?;
        }
        if p.key == "d_retention_days" || p.key == "d_retention_max_events" {
            self.sync_d_retention_config();
        }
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
        let mut keys: Vec<String> = p.values.keys().cloned().collect();
        keys.sort();
        {
            let conn = self.db.conn();
            for (key, value) in &p.values {
                settings_repo::set(&conn, key, value, &now).map_err(map_write_error)?;
            }
        }
        if keys.iter().any(|k| k == "d_retention_days" || k == "d_retention_max_events") {
            self.sync_d_retention_config();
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
        let ids: Vec<String> = page.rows.iter().map(|r| r.id.clone()).collect();
        let histories = decisions::for_findings(&conn, &ids).map_err(map_store_error)?;
        let items = page
            .rows
            .iter()
            .map(|row| {
                let history = histories
                    .get(&row.id)
                    .map(|rows| rows.iter().map(decision_row_to_record).collect())
                    .unwrap_or_default();
                finding_row_to_item(row, history)
            })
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
        let history: Vec<_> = decisions::for_finding(&conn, &row.id)
            .map_err(map_store_error)?
            .iter()
            .map(decision_row_to_record)
            .collect();
        let mut detail = finding_row_to_detail(&row, history)?;
        // Evidence of an active-test finding (#11/#12); absent for other origins.
        detail.active_evidence = active_repo::evidence_for_finding(&conn, &row.id)
            .map_err(map_store_error)?
            .map(|view| crate::active_cmd::evidence_dto(&view))
            .transpose()?;
        Ok(detail)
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

fn map_update_error_for_open(err: &duyarga_knowledge::update::UpdateError) -> ApiError {
    let is_rule = err.source == "rule_channel" || err.source == "installed_rule_pack";
    let details = json!({ "source": err.source, "retryable": err.retryable() });
    match err.kind {
        duyarga_knowledge::update::UpdateErrorKind::RulePackBadSignature => {
            ApiError::with_details(ErrorCode::RulePackBadSignature, err.message.clone(), details)
        }
        duyarga_knowledge::update::UpdateErrorKind::RulePackBadFormat => {
            ApiError::with_details(ErrorCode::RulePackBadFormat, err.message.clone(), details)
        }
        duyarga_knowledge::update::UpdateErrorKind::Io
        | duyarga_knowledge::update::UpdateErrorKind::BadFormat => {
            ApiError::with_details(ErrorCode::KbUnavailable, err.message.clone(), details)
        }
        _ => ApiError::with_details(
            if is_rule { ErrorCode::RulePackNetwork } else { ErrorCode::KbNetwork },
            err.message.clone(),
            details,
        ),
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
