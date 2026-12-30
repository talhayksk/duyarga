//! QA round 14 (Tur 14) — independent extension spool / privacy checks (#28, S3-04):
//! - `Engine::open` ingests `extension-spool.ndjson` only through the shared
//!   validation (unknown fields / raw values / file content are rejected);
//! - the accepted page_submit carries only site host + field TYPES + file
//!   name/mime, and the sentinel raw value is absent from the response, the
//!   database files and WAL/shm;
//! - `d.events.deleteAll` removes `extension-spool.ndjson` and the cached
//!   `extension-config.json`.
//!
//! Single test in its own binary because it uses the global in-process
//! `set_app_ipc_endpoint_for_tests` hook (no environment variable).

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

/// Raw-value sentinel built at runtime so the literal does not appear in the fixture source.
fn sentinel() -> String {
    format!("{}{}{}", "QA-RAW-", "VALUE", "-TOPSECRET-9f3a")
}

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

fn valid_line() -> String {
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

fn raw_value_line() -> String {
    // Unknown top-level field carrying a raw field value -> must be rejected.
    json!({
        "v": 1,
        "type": "page_submit",
        "observed_at": "2026-12-30T08:59:10.000Z",
        "browser": "chrome",
        "extension_version": "0.1.0",
        "site_host": "crm.example.com",
        "kind": "form_submit",
        "field_types": ["email"],
        "files": [],
        "values": [sentinel()]
    })
    .to_string()
}

fn file_content_line() -> String {
    // A file entry carrying its content -> must be rejected (only name/mime allowed).
    json!({
        "v": 1,
        "type": "page_submit",
        "observed_at": "2026-12-30T08:59:20.000Z",
        "browser": "chrome",
        "extension_version": "0.1.0",
        "site_host": "crm.example.com",
        "kind": "file_upload",
        "field_types": ["files"],
        "files": [{ "name": "cv.pdf", "mime": "application/pdf", "content": sentinel() }]
    })
    .to_string()
}

fn contains_bytes(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[test]
fn spool_ingest_rejects_raw_values_and_delete_all_removes_extension_files() {
    let data_dir: PathBuf = std::env::temp_dir().join(format!(
        "duyarga-qa-r13-d-spool-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&data_dir);
    std::fs::create_dir_all(&data_dir).unwrap();
    let pipe_name = format!(r"\\.\pipe\duyarga-app-ipc-qa-r13-{}", std::process::id());
    duyarga_core::set_app_ipc_endpoint_for_tests(Some(
        duyarga_d_client::nm_listener::ListenerEndpoint::Pipe(pipe_name.clone()),
    ));
    struct ResetEndpoint;
    impl Drop for ResetEndpoint {
        fn drop(&mut self) {
            duyarga_core::set_app_ipc_endpoint_for_tests(None);
        }
    }
    let _reset = ResetEndpoint;

    // First open creates the schema-14 database and records the privacy consent.
    let engine = open_engine(&data_dir);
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

    // D enabled + chrome extension enabled (collect gate open).
    {
        let db = Database::open(&data_dir.join("duyarga.db"), NOW).unwrap();
        let conn = db.conn();
        let mut state: DServiceStateRow = d_repo::get_state(&conn)
            .unwrap()
            .unwrap_or_else(|| d_repo::new_state_row(DPlatform::Windows));
        state.state = DServiceState::Enabled;
        state.started_at = Some(NOW.to_string());
        state.service_version = Some("0.1.0".to_string());
        d_repo::upsert_state(&conn, &state).unwrap();
        d_repo::insert_period(
            &conn,
            &duyarga_store::rows::NewDMonitoringPeriodRow { id: "qa-p1", started_at: NOW },
        )
        .unwrap();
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

    // Spool: one valid page_submit plus two invalid lines carrying the raw sentinel.
    let spool_path = data_dir.join("extension-spool.ndjson");
    let config_path = data_dir.join("extension-config.json");
    std::fs::write(
        &spool_path,
        format!(
            "{}\n{}\n{}\n",
            valid_line(),
            raw_value_line(),
            file_content_line()
        ),
    )
    .unwrap();
    std::fs::write(&config_path, r#"{"v":1,"type":"config","d_enabled":true,"collect":true}"#)
        .unwrap();

    // Second open: spool ingested through the shared validation.
    let engine = open_engine(&data_dir);
    let listed = ok(engine.call(
        "d.events.list",
        json!({
            "filter": {
                "from_utc": "2026-12-30T08:00:00.000Z",
                "to_utc": "2026-12-30T09:30:00.000Z"
            }
        }),
    ));
    let extension_items = listed["extension_items"].as_array().expect("extension_items");
    assert_eq!(
        extension_items.len(),
        1,
        "only the valid page_submit is ingested; raw-value and file-content lines are rejected: {listed}"
    );
    let item = &extension_items[0];
    assert_eq!(item["site_host"], "crm.example.com");
    assert_eq!(item["browser"], "chrome");
    assert_eq!(item["kind"], "form_submit");
    assert_eq!(item["field_types"], json!(["email", "password", "text"]));
    assert_eq!(item["files"], json!([{ "name": "teklif-2026.pdf", "mime": "application/pdf" }]));
    // The response never contains the raw sentinel or a raw-value field.
    let response_text = listed.to_string();
    assert!(!response_text.contains(&sentinel()), "raw values must never appear in the response");
    assert!(!response_text.contains("values"));
    assert!(!response_text.contains("content"));

    // The spool is truncated after ingest (including the rejected lines).
    assert_eq!(
        std::fs::read_to_string(&spool_path).unwrap(),
        "",
        "the spool is truncated after ingest"
    );

    // No raw sentinel in the SQLite database, WAL or shared-memory files.
    for entry in std::fs::read_dir(&data_dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if name == "duyarga.db" || name.starts_with("duyarga.db-") {
            let bytes = std::fs::read(&path).unwrap_or_default();
            assert!(
                !contains_bytes(&bytes, &sentinel()),
                "{name} must not contain the raw field value / file content"
            );
        }
    }

    // deleteAll removes DB rows, the spool file and the cached extension config.
    let deleted = ok(engine.call("d.events.deleteAll", json!({})));
    assert_eq!(deleted["deleted_extension_events"], 1);
    assert!(!spool_path.exists(), "deleteAll removes extension-spool.ndjson");
    assert!(!config_path.exists(), "deleteAll removes extension-config.json");
    let listed = ok(engine.call(
        "d.events.list",
        json!({
            "filter": {
                "from_utc": "2026-12-30T08:00:00.000Z",
                "to_utc": "2026-12-30T09:30:00.000Z"
            }
        }),
    ));
    assert!(listed["extension_items"].as_array().unwrap().is_empty());

    // Every D event item still reports content_visibility = not_visible.
    // (There are no net events in this fixture; the invariant also holds on the
    // valid ingest response: extension-only rows have no content field at all.)
    drop(engine);
    duyarga_core::set_app_ipc_endpoint_for_tests(None);
    let _ = std::fs::remove_dir_all(&data_dir);
}
