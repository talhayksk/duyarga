//! Security round 3 backend tests (S3-04 / S3-08 / S3-13, module D):
//! - `Engine::open` binds the core-side `app_ipc` listener (test endpoint via
//!   `duyarga_core::set_app_ipc_endpoint_for_tests`, no environment variable,
//!   debug builds only) and keeps the handle;
//! - a `page_submit` line queued in `extension-spool.ndjson` is ingested into
//!   `d_extension_events` when the engine opens;
//! - `d.events.deleteAll` removes the spool and the cached extension config;
//! - every `Engine::open` rotates the D IPC token (S3-08).

use chrono::{DateTime, Utc};
use duyarga_contract::d_event::*;
use duyarga_contract::d_ipc::*;
use duyarga_contract::{Event, EventSink};
use duyarga_core::d_cmd::{DClock, DControl, DControlError};
use duyarga_core::{
    ActiveRuntime, AiRuntime, AppUpdateLatest, DRuntime, DisabledPushSource, DownloadedUpdate,
    Engine, EngineConfig, ForgeRuntime, PackageRuntime, TestRuntime, UpdateClock, UpdateRuntime,
    UpdateTransport, UpdateTransportError, UpdateTransportErrorKind,
};
use duyarga_d_agent::token;
use duyarga_d_client::install::{DPlatformOps, PlatformError, ServiceOsState};
use duyarga_knowledge::devtools::MemoryFetcher;
use duyarga_knowledge::feeds::RULE_PACK_CHANNEL_BASE_URL;
use duyarga_store::repos::d as d_repo;
use duyarga_store::rows::{DExtensionInstallationRow, DServiceStateRow};
use duyarga_store::Database;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const NOW: &str = "2026-12-30T09:00:00.000Z";

fn parse_ts(value: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(value).unwrap().with_timezone(&Utc)
}

struct NoopSink;
impl EventSink for NoopSink {
    fn emit(&self, _event: &Event) {}
}

struct FakeDClock;
impl DClock for FakeDClock {
    fn now_utc(&self) -> String {
        NOW.to_string()
    }
}

struct FakeControl;
impl DControl for FakeControl {
    fn service_status(&self) -> Result<DIpcStatusResult, DControlError> {
        Ok(DIpcStatusResult {
            state: DServiceState::Enabled,
            running: true,
            service_version: "0.1.0".into(),
            active_period: None,
            lost_events: 0,
            last_event_at: None,
        })
    }
    fn start_period(&self, id: &str, _v: &str) -> Result<DIpcStartPeriodResult, DControlError> {
        Ok(DIpcStartPeriodResult { period_id: id.to_string() })
    }
    fn stop(&self) -> Result<DIpcStopResult, DControlError> {
        Ok(DIpcStopResult { period_id: None, ended_at: None, event_count: 0 })
    }
    fn set_config(&self, _days: u32, _max: u32) -> Result<(), DControlError> {
        Ok(())
    }
}

struct FakeOps;
impl DPlatformOps for FakeOps {
    fn probe_support(&self) -> Result<(), PlatformError> {
        Ok(())
    }
    fn install(
        &self,
        _data_dir: &Path,
        _on_step: &dyn Fn(DInstallStep, DInstallStepStatus, Option<&str>),
    ) -> Result<(), PlatformError> {
        Ok(())
    }
    fn uninstall(&self) -> Result<(), PlatformError> {
        Ok(())
    }
    fn os_state(&self) -> ServiceOsState {
        ServiceOsState::NotInstalled
    }
}

struct NoopTransport;
impl UpdateTransport for NoopTransport {
    fn fetch_latest(&self) -> Result<AppUpdateLatest, UpdateTransportError> {
        Err(UpdateTransportError::new(UpdateTransportErrorKind::Network, "offline"))
    }
    fn download_and_verify(&self, _version: &str) -> Result<DownloadedUpdate, UpdateTransportError> {
        Err(UpdateTransportError::new(UpdateTransportErrorKind::Network, "offline"))
    }
    fn install(&self, _update: &DownloadedUpdate) -> Result<(), UpdateTransportError> {
        Err(UpdateTransportError::new(UpdateTransportErrorKind::Failed, "offline"))
    }
}

struct FixedClock(Mutex<u64>);
impl UpdateClock for FixedClock {
    fn now_ms(&self) -> u64 {
        *self.0.lock().unwrap()
    }
}

fn open_engine(data_dir: &Path) -> Engine {
    let d_runtime = Arc::new(DRuntime {
        control: Arc::new(FakeControl),
        ops: Box::new(FakeOps),
        clock: Arc::new(FakeDClock),
        push: Arc::new(DisabledPushSource),
    });
    let update_runtime = Arc::new(UpdateRuntime::new(
        Arc::new(NoopTransport),
        Arc::new(FixedClock(Mutex::new(1_800_000_000_000))),
    ));
    let config = EngineConfig {
        fetcher: Arc::new(MemoryFetcher::new()),
        rule_keys: vec![],
        channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
        started_at: parse_ts(NOW),
    };
    Engine::open_with_update_runtime(
        data_dir,
        Arc::new(NoopSink),
        config,
        AiRuntime::production(),
        Arc::new(ActiveRuntime::production()),
        Arc::new(TestRuntime::production()),
        Arc::new(PackageRuntime::production()),
        Arc::new(ForgeRuntime::production()),
        d_runtime,
        update_runtime,
    )
    .expect("engine opens")
}

fn ok(resp: duyarga_contract::Response) -> Value {
    match resp {
        duyarga_contract::Response::Success { result, .. } => result,
        duyarga_contract::Response::Failure { error, .. } => panic!("expected success: {error:?}"),
    }
}

fn submit_line() -> String {
    json!({
        "v": 1,
        "type": "page_submit",
        "observed_at": "2026-12-30T08:59:00.000Z",
        "browser": "chrome",
        "extension_version": "0.1.0",
        "site_host": "crm.example.com",
        "kind": "form_submit",
        "field_types": ["email", "password", "text"],
        "files": [{ "name": "teklif-2026.pdf", "mime": "application/pdf" }]
    })
    .to_string()
}

fn enable_d_and_extension(data_dir: &Path) {
    let db = Database::open(&data_dir.join("duyarga.db"), NOW).unwrap();
    let conn = db.conn();
    let mut state: DServiceStateRow = d_repo::get_state(&conn)
        .unwrap()
        .unwrap_or_else(|| d_repo::new_state_row(DPlatform::Windows));
    state.state = DServiceState::Enabled;
    state.started_at = Some(NOW.to_string());
    state.service_version = Some("0.1.0".to_string());
    d_repo::upsert_state(&conn, &state).unwrap();
    d_repo::upsert_installation(
        &conn,
        &DExtensionInstallationRow {
            browser: DBrowser::Chrome,
            state: DExtensionInstallState::Enabled,
            extension_version: Some("0.1.0".to_string()),
            connected_at: Some(NOW.to_string()),
            last_seen_at: Some(NOW.to_string()),
            disabled_at: None,
            consent_id: None,
        },
    )
    .unwrap();
}

#[test]
fn engine_open_binds_app_ipc_ingests_the_spool_rotates_the_token_and_delete_all_cleans_extension_data() {
    let data_dir: PathBuf = std::env::temp_dir().join(format!(
        "duyarga-core-sec3-d-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&data_dir);
    std::fs::create_dir_all(&data_dir).unwrap();
    let pipe_name = format!(r"\\.\pipe\duyarga-app-ipc-sec3-{}", std::process::id());
    // No environment variable: the test hook is the in-process setter (S3-04).
    duyarga_core::set_app_ipc_endpoint_for_tests(Some(
        duyarga_d_client::nm_listener::ListenerEndpoint::Pipe(pipe_name.clone()),
    ));
    // Always clear the static override when the test ends (even on panic).
    struct ResetEndpoint;
    impl Drop for ResetEndpoint {
        fn drop(&mut self) {
            duyarga_core::set_app_ipc_endpoint_for_tests(None);
        }
    }
    let _reset = ResetEndpoint;

    // --- First open: listener bound, token created, privacy consent granted. --
    let engine = open_engine(&data_dir);
    assert_eq!(
        engine.app_ipc_endpoint_label().as_deref(),
        Some(pipe_name.as_str()),
        "Engine::open binds the app_ipc listener and keeps the handle"
    );
    let first_token = token::read_token_file(&data_dir).expect("token file created on open");
    assert_eq!(first_token.len(), 64);
    // No d_service_state row yet: bootstrap reports D disabled but available on
    // this build/platform, with the stable reason code.
    let boot = ok(engine.call("app.bootstrap", json!({})));
    assert_eq!(boot["d"]["state"], "disabled");
    assert_eq!(boot["d"]["available"], cfg!(any(windows, target_os = "macos", target_os = "linux")));
    assert_eq!(boot["d"]["reason_code"], "device_level_disabled_by_default");
    ok(engine.call(
        "consents.grant",
        json!({
            "kind": "privacy_onboarding",
            "text_id": "privacy.v1",
            "text_version": "1.0",
            "text_sha256": "a".repeat(64),
            "subject_label": "local user"
        }),
    ));
    drop(engine);

    // --- D enabled + extension enabled, with a queued spool line and config. --
    enable_d_and_extension(&data_dir);
    let spool_path = data_dir.join("extension-spool.ndjson");
    std::fs::write(&spool_path, format!("{}\n", submit_line())).unwrap();
    let config_path = data_dir.join("extension-config.json");
    std::fs::write(&config_path, r#"{"v":1,"type":"config","d_enabled":true,"collect":true}"#)
        .unwrap();

    // --- Second open: spool ingested, token rotated. --------------------------
    let engine = open_engine(&data_dir);
    let second_token = token::read_token_file(&data_dir).expect("token file after second open");
    assert_eq!(second_token.len(), 64);
    assert_ne!(
        first_token, second_token,
        "S3-08: every Engine::open rotates the D IPC token"
    );

    // Bootstrap follows the persisted D state: the enabled row reads back as
    // `enabled` (no longer a hard-coded "disabled").
    let boot = ok(engine.call("app.bootstrap", json!({})));
    assert_eq!(boot["d"]["state"], "enabled");
    assert_eq!(boot["d"]["available"], cfg!(any(windows, target_os = "macos", target_os = "linux")));
    assert_eq!(boot["d"]["reason_code"], "device_level_disabled_by_default");

    let window = json!({
        "from_utc": "2026-12-30T08:00:00.000Z",
        "to_utc": "2026-12-30T09:30:00.000Z"
    });
    let listed = ok(engine.call("d.events.list", json!({ "filter": window })));
    let extension_items = listed["extension_items"].as_array().expect("extension_items");
    assert_eq!(extension_items.len(), 1, "the spooled page_submit is ingested: {listed}");
    assert_eq!(extension_items[0]["site_host"], "crm.example.com");
    assert_eq!(extension_items[0]["browser"], "chrome");
    assert_eq!(
        std::fs::read_to_string(&spool_path).unwrap(),
        "",
        "the spool is truncated after ingest"
    );
    let _ = Database::open(&data_dir.join("duyarga.db"), NOW).unwrap();

    // --- deleteAll removes DB rows AND the spool + extension config cache. ----
    let deleted = ok(engine.call("d.events.deleteAll", json!({})));
    assert_eq!(deleted["deleted_extension_events"], 1);
    assert!(!spool_path.exists(), "deleteAll removes extension-spool.ndjson");
    assert!(
        !config_path.exists(),
        "deleteAll removes the cached extension-config.json"
    );
    let listed = ok(engine.call("d.events.list", json!({ "filter": window })));
    assert!(listed["extension_items"].as_array().unwrap().is_empty());

    // A spool line written after deleteAll is not re-ingested by a later open
    // because the file was removed (nothing left to ingest).
    drop(engine);
    duyarga_core::set_app_ipc_endpoint_for_tests(None);
    let _ = std::fs::remove_dir_all(&data_dir);
}
