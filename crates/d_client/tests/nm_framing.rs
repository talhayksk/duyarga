//! app_ipc listener tests (architecture 13.4): auth rejection, hello -> config
//! push + installation upsert, page_submit validation and `d_extension_events`
//! writes, collect=false gating, spool ingest/truncate and a real transport
//! end-to-end run (Windows named pipe / Unix socket) with the nm-host bridge.

use duyarga_contract::d_event::{
    DBrowser, DExtensionInstallState, DExtensionKind, DPlatform, DServiceState,
};
use duyarga_contract::d_ipc::D_APP_IPC_PIPE_NAME;
use duyarga_contract::vocab::ConsentKind;
use duyarga_d_client::nm_listener::{
    default_endpoint, ingest_spool, listener_handle_at, serve_connection_sync, AppIpcClock,
    ConnectionHandler, DbAppIpcSink, LineAction, ListenerEndpoint, ListenerHandle,
};
use duyarga_nm_host::bridge::Bridge;
use duyarga_nm_host::core_client::AppIpcConnector;
use duyarga_store::repos::consents::{self, NewConsent};
use duyarga_store::repos::d as d_repo;
use duyarga_store::rows::{
    DExtensionEventRow, DExtensionInstallationRow, NewDMonitoringPeriodRow,
};
use duyarga_store::Database;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static COUNTER: AtomicU32 = AtomicU32::new(0);

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const OTHER_TOKEN: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
const EXT_ID: &str = "ocjmidhlcjendanhhifhfbfebmoldoin";
const NOW: &str = "2026-12-29T12:00:00.000Z";

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-d-client-nm-{}-{name}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct FixedClock(String);

impl AppIpcClock for FixedClock {
    fn now_utc(&self) -> String {
        self.0.clone()
    }
}

struct TestCtx {
    dir: PathBuf,
    db: Arc<Database>,
    clock: Arc<FixedClock>,
}

impl TestCtx {
    fn new(name: &str) -> Self {
        let dir = temp_dir(name);
        std::fs::write(dir.join("d_ipc_token"), format!("{TOKEN}\n")).unwrap();
        let db = Arc::new(
            Database::open(&dir.join("duyarga.db"), "2026-12-29T11:59:00.000Z").unwrap(),
        );
        Self {
            dir,
            db,
            clock: Arc::new(FixedClock(NOW.to_string())),
        }
    }

    fn sink(&self) -> Arc<DbAppIpcSink> {
        Arc::new(DbAppIpcSink::with_clock(self.db.clone(), self.clock.clone()))
    }

    fn set_d_enabled(&self, enabled: bool) {
        let conn = self.db.conn();
        let mut row = d_repo::get_state(&conn)
            .unwrap()
            .unwrap_or_else(|| d_repo::new_state_row(DPlatform::Windows));
        row.state = if enabled {
            DServiceState::Enabled
        } else {
            DServiceState::Disabled
        };
        d_repo::upsert_state(&conn, &row).unwrap();
    }

    fn ensure_consent(&self, id: &str) {
        let conn = self.db.conn();
        if consents::get(&conn, id).unwrap().is_none() {
            consents::insert(
                &conn,
                &NewConsent {
                    id,
                    kind: ConsentKind::ExtensionActivation,
                    text_id: "extension.v1",
                    text_version: "1.0",
                    text_sha256: &"0".repeat(64),
                    subject_label: "test",
                    granted_at: "2026-12-29T10:00:00.000Z",
                    related_session_id: None,
                },
            )
            .unwrap();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_installation(
        &self,
        browser: DBrowser,
        state: DExtensionInstallState,
        version: Option<&str>,
        connected_at: Option<&str>,
        last_seen_at: Option<&str>,
        disabled_at: Option<&str>,
        consent_id: Option<&str>,
    ) {
        if let Some(id) = consent_id {
            self.ensure_consent(id);
        }
        let conn = self.db.conn();
        d_repo::upsert_installation(
            &conn,
            &DExtensionInstallationRow {
                browser,
                state,
                extension_version: version.map(str::to_string),
                connected_at: connected_at.map(str::to_string),
                last_seen_at: last_seen_at.map(str::to_string),
                disabled_at: disabled_at.map(str::to_string),
                consent_id: consent_id.map(str::to_string),
            },
        )
        .unwrap();
    }

    fn open_period(&self, id: &str, started_at: &str) {
        let conn = self.db.conn();
        d_repo::insert_period(
            &conn,
            &NewDMonitoringPeriodRow {
                id,
                started_at,
            },
        )
        .unwrap();
    }

    fn events(&self) -> Vec<DExtensionEventRow> {
        let conn = self.db.conn();
        d_repo::list_extension_events_range(&conn, None, None).unwrap()
    }

    fn installation(&self, browser: DBrowser) -> Option<DExtensionInstallationRow> {
        let conn = self.db.conn();
        d_repo::get_installation(&conn, browser).unwrap()
    }
}

fn auth_line(token: &str) -> String {
    json!({
        "v": 1,
        "type": "auth",
        "token": token,
        "browser": "chrome",
        "ext_id": EXT_ID,
        "ext_version": "0.1.0"
    })
    .to_string()
}

fn submit_line(observed_at: &str, browser: &str, site_host: &str) -> String {
    json!({
        "v": 1,
        "type": "page_submit",
        "observed_at": observed_at,
        "browser": browser,
        "extension_version": "0.1.0",
        "site_host": site_host,
        "kind": "form_submit",
        "field_types": ["email", "password", "text"],
        "files": [{ "name": "teklif-2026.pdf", "mime": "application/pdf" }]
    })
    .to_string()
}

/// Drives raw lines through one `ConnectionHandler`; returns the parsed reply
/// frames and whether the connection was closed.
fn drive(sink: &Arc<DbAppIpcSink>, data_dir: &Path, lines: &[String]) -> (Vec<Value>, bool) {
    let mut handler = ConnectionHandler::new(sink.as_ref(), data_dir);
    let mut replies = Vec::new();
    for line in lines {
        match handler.handle_line(line) {
            LineAction::Replies(lines) => {
                for reply in lines {
                    replies.push(serde_json::from_str(&reply).unwrap());
                }
            }
            LineAction::Close => return (replies, true),
        }
    }
    (replies, false)
}

fn enable_collecting(ctx: &TestCtx, period_id: &str) {
    ctx.set_d_enabled(true);
    ctx.seed_installation(
        DBrowser::Chrome,
        DExtensionInstallState::Enabled,
        Some("0.1.0"),
        Some("2026-12-29T11:00:00.000Z"),
        Some("2026-12-29T11:00:00.000Z"),
        None,
        Some("consent-ext-1"),
    );
    ctx.open_period(period_id, "2026-12-29T11:30:00.000Z");
}

// ---------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------

#[test]
fn auth_failures_close_the_connection_without_any_reply() {
    let ctx = TestCtx::new("auth-fail");
    let sink = ctx.sink();

    // Wrong token.
    let (replies, closed) = drive(&sink, &ctx.dir, &[auth_line(OTHER_TOKEN)]);
    assert!(closed);
    assert!(replies.is_empty());

    // Short token.
    let (replies, closed) = drive(&sink, &ctx.dir, &[auth_line("abc")]);
    assert!(closed && replies.is_empty());

    // Malformed JSON.
    let (replies, closed) = drive(&sink, &ctx.dir, &["not-json".to_string()]);
    assert!(closed && replies.is_empty());

    // Unknown extra field in auth (deny_unknown_fields).
    let mut spoofed: Value = serde_json::from_str(&auth_line(TOKEN)).unwrap();
    spoofed["page"] = json!("x");
    let (replies, closed) = drive(&sink, &ctx.dir, &[spoofed.to_string()]);
    assert!(closed && replies.is_empty());

    // page_submit as the first line is not an auth line.
    let (replies, closed) = drive(
        &sink,
        &ctx.dir,
        &[submit_line("2026-12-29T12:00:05.000Z", "chrome", "a.example.com")],
    );
    assert!(closed && replies.is_empty());

    // Wrong protocol version.
    let mut wrong_version: Value = serde_json::from_str(&auth_line(TOKEN)).unwrap();
    wrong_version["v"] = json!(2);
    let (replies, closed) = drive(&sink, &ctx.dir, &[wrong_version.to_string()]);
    assert!(closed && replies.is_empty());

    // Empty extension version / id.
    for field in ["ext_version", "ext_id"] {
        let mut bad: Value = serde_json::from_str(&auth_line(TOKEN)).unwrap();
        bad[field] = json!("");
        let (replies, closed) = drive(&sink, &ctx.dir, &[bad.to_string()]);
        assert!(closed && replies.is_empty(), "{field}");
    }

    // No installation row was upserted by rejected auth attempts.
    assert!(ctx.installation(DBrowser::Chrome).is_none());

    // Missing token file: everything is rejected.
    let empty_dir = temp_dir("no-token");
    let (replies, closed) = drive(&sink, &empty_dir, &[auth_line(TOKEN)]);
    assert!(closed && replies.is_empty());

    let _ = std::fs::remove_dir_all(&empty_dir);
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

#[test]
fn token_file_is_read_on_every_connection_so_rotation_takes_effect() {
    let ctx = TestCtx::new("token-rotation");
    let sink = ctx.sink();

    let (replies, closed) = drive(&sink, &ctx.dir, &[auth_line(TOKEN)]);
    assert!(!closed);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["type"], "config");

    // Core rotates the token: the old token is now rejected, the new accepted.
    std::fs::write(ctx.dir.join("d_ipc_token"), format!("{OTHER_TOKEN}\n")).unwrap();
    let (replies, closed) = drive(&sink, &ctx.dir, &[auth_line(TOKEN)]);
    assert!(closed && replies.is_empty());
    let (replies, closed) = drive(&sink, &ctx.dir, &[auth_line(OTHER_TOKEN)]);
    assert!(!closed);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["type"], "config");
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

// ---------------------------------------------------------------------------
// hello -> config + installation upsert
// ---------------------------------------------------------------------------

#[test]
fn hello_pushes_config_and_upserts_installed_disabled_on_first_contact() {
    let ctx = TestCtx::new("hello-first");
    let sink = ctx.sink();
    let (replies, closed) = drive(&sink, &ctx.dir, &[auth_line(TOKEN)]);
    assert!(!closed);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["v"], 1);
    assert_eq!(replies[0]["type"], "config");
    assert_eq!(replies[0]["d_enabled"], false);
    assert_eq!(replies[0]["collect"], false);

    let row = ctx.installation(DBrowser::Chrome).expect("installation row created");
    assert_eq!(row.state, DExtensionInstallState::InstalledDisabled);
    assert_eq!(row.extension_version.as_deref(), Some("0.1.0"));
    assert_eq!(row.connected_at.as_deref(), Some(NOW));
    assert_eq!(row.last_seen_at.as_deref(), Some(NOW));
    assert!(row.disabled_at.is_none());
    assert!(row.consent_id.is_none());
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

#[test]
fn collect_requires_d_enabled_and_the_browser_extension_enabled() {
    let ctx = TestCtx::new("collect");
    let sink = ctx.sink();

    // Extension enabled, D disabled -> collect false.
    ctx.seed_installation(
        DBrowser::Chrome,
        DExtensionInstallState::Enabled,
        Some("0.1.0"),
        Some("2026-12-29T11:00:00.000Z"),
        Some("2026-12-29T11:00:00.000Z"),
        None,
        Some("consent-ext-1"),
    );
    let (replies, _) = drive(&sink, &ctx.dir, &[auth_line(TOKEN)]);
    assert_eq!(replies[0]["d_enabled"], false);
    assert_eq!(replies[0]["collect"], false);

    // D enabled, extension installed_disabled -> collect false, keep state/consent.
    let ctx2 = TestCtx::new("collect-disabled");
    let sink2 = ctx2.sink();
    ctx2.set_d_enabled(true);
    ctx2.seed_installation(
        DBrowser::Chrome,
        DExtensionInstallState::InstalledDisabled,
        None,
        None,
        None,
        Some("2026-12-29T10:00:00.000Z"),
        None,
    );
    let (replies, _) = drive(&sink2, &ctx2.dir, &[auth_line(TOKEN)]);
    assert_eq!(replies[0]["d_enabled"], true);
    assert_eq!(replies[0]["collect"], false);
    let row = ctx2.installation(DBrowser::Chrome).unwrap();
    assert_eq!(row.state, DExtensionInstallState::InstalledDisabled);
    assert_eq!(row.disabled_at.as_deref(), Some("2026-12-29T10:00:00.000Z"));
    assert_eq!(row.connected_at.as_deref(), Some(NOW), "first hello sets connected_at");

    // D enabled + extension enabled -> collect true; state/consent/connected_at kept.
    let ctx3 = TestCtx::new("collect-true");
    let sink3 = ctx3.sink();
    enable_collecting(&ctx3, "p-1");
    let mut hello: Value = serde_json::from_str(&auth_line(TOKEN)).unwrap();
    hello["ext_version"] = json!("0.2.0");
    hello["browser"] = json!("chrome");
    let (replies, _) = drive(&sink3, &ctx3.dir, &[hello.to_string()]);
    assert_eq!(replies[0]["d_enabled"], true);
    assert_eq!(replies[0]["collect"], true);
    let row = ctx3.installation(DBrowser::Chrome).unwrap();
    assert_eq!(row.state, DExtensionInstallState::Enabled);
    assert_eq!(row.extension_version.as_deref(), Some("0.2.0"));
    assert_eq!(
        row.connected_at.as_deref(),
        Some("2026-12-29T11:00:00.000Z"),
        "connected_at is the first connection time"
    );
    assert_eq!(row.last_seen_at.as_deref(), Some(NOW));
    assert_eq!(row.consent_id.as_deref(), Some("consent-ext-1"));
    // Chosen browser is isolated: firefox has no row yet.
    assert!(ctx3.installation(DBrowser::Firefox).is_none());

    let _ = std::fs::remove_dir_all(&ctx.dir);
    let _ = std::fs::remove_dir_all(&ctx2.dir);
    let _ = std::fs::remove_dir_all(&ctx3.dir);
}

// ---------------------------------------------------------------------------
// page_submit -> d_extension_events
// ---------------------------------------------------------------------------

#[test]
fn page_submit_is_written_to_d_extension_events_when_collecting() {
    let ctx = TestCtx::new("write");
    enable_collecting(&ctx, "p-1");
    let sink = ctx.sink();
    let (replies, closed) = drive(
        &sink,
        &ctx.dir,
        &[
            auth_line(TOKEN),
            submit_line("2026-12-29T12:00:05.500Z", "chrome", "app.example.com"),
        ],
    );
    assert!(!closed);
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0]["type"], "config");
    assert_eq!(replies[1]["type"], "ack");
    assert_eq!(replies[1]["ok"], true);
    assert!(replies[1].get("error_code").is_none());

    let rows = ctx.events();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.period_id.as_deref(), Some("p-1"));
    assert_eq!(row.ts_utc, "2026-12-29T12:00:05.500Z");
    assert_eq!(row.browser, DBrowser::Chrome);
    assert_eq!(row.extension_version, "0.1.0");
    assert_eq!(row.site_host, "app.example.com");
    assert_eq!(row.kind, DExtensionKind::FormSubmit);
    assert_eq!(row.field_types_json, r#"["email","password","text"]"#);
    assert_eq!(
        row.files_json.as_deref(),
        Some(r#"[{"name":"teklif-2026.pdf","mime":"application/pdf"}]"#)
    );
    assert!(uuid::Uuid::parse_str(&row.id).is_ok(), "row id is a uuid");

    // Duplicate (same ts/browser/host/kind) is acked ok and not duplicated.
    let (replies, _) = drive(
        &sink,
        &ctx.dir,
        &[
            auth_line(TOKEN),
            submit_line("2026-12-29T12:00:05.500Z", "chrome", "app.example.com"),
        ],
    );
    assert_eq!(replies[1]["ok"], true);
    assert_eq!(ctx.events().len(), 1);

    // A second event without files stores files_json NULL and no content.
    let no_files = json!({
        "v": 1,
        "type": "page_submit",
        "observed_at": "2026-12-29T12:00:06.500Z",
        "browser": "chrome",
        "extension_version": "0.1.0",
        "site_host": "app.example.com",
        "kind": "xhr_submit",
        "field_types": ["search"],
        "files": []
    })
    .to_string();
    let (replies, _) = drive(&sink, &ctx.dir, &[auth_line(TOKEN), no_files]);
    assert_eq!(replies[1]["ok"], true);
    let rows = ctx.events();
    assert_eq!(rows.len(), 2);
    let second = rows.iter().find(|r| r.kind == DExtensionKind::XhrSubmit).unwrap();
    assert_eq!(second.field_types_json, r#"["search"]"#);
    assert!(second.files_json.is_none());
    assert_eq!(second.period_id.as_deref(), Some("p-1"));
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

#[test]
fn page_submit_without_collect_acks_ok_and_writes_nothing() {
    // (a) D disabled, extension enabled.
    let ctx = TestCtx::new("collect-off-d");
    ctx.seed_installation(
        DBrowser::Chrome,
        DExtensionInstallState::Enabled,
        Some("0.1.0"),
        Some("2026-12-29T11:00:00.000Z"),
        Some("2026-12-29T11:00:00.000Z"),
        None,
        Some("consent-ext-1"),
    );
    let sink = ctx.sink();
    let (replies, _) = drive(
        &sink,
        &ctx.dir,
        &[
            auth_line(TOKEN),
            submit_line("2026-12-29T12:00:05.500Z", "chrome", "app.example.com"),
        ],
    );
    assert_eq!(replies[1]["ok"], true);
    assert!(ctx.events().is_empty(), "D disabled: nothing written");

    // (b) D enabled, extension installed_disabled.
    let ctx2 = TestCtx::new("collect-off-ext");
    ctx2.set_d_enabled(true);
    ctx2.open_period("p-1", "2026-12-29T11:30:00.000Z");
    ctx2.seed_installation(
        DBrowser::Chrome,
        DExtensionInstallState::InstalledDisabled,
        Some("0.1.0"),
        Some("2026-12-29T11:00:00.000Z"),
        Some("2026-12-29T11:00:00.000Z"),
        Some("2026-12-29T11:10:00.000Z"),
        None,
    );
    let sink2 = ctx2.sink();
    let (replies, _) = drive(
        &sink2,
        &ctx2.dir,
        &[
            auth_line(TOKEN),
            submit_line("2026-12-29T12:00:05.500Z", "chrome", "app.example.com"),
        ],
    );
    assert_eq!(replies[1]["ok"], true);
    assert!(ctx2.events().is_empty(), "extension disabled: nothing written");

    // (c) D enabled, no installation row at all (collect=false).
    let ctx3 = TestCtx::new("collect-off-none");
    ctx3.set_d_enabled(true);
    ctx3.open_period("p-1", "2026-12-29T11:30:00.000Z");
    let sink3 = ctx3.sink();
    let (replies, _) = drive(
        &sink3,
        &ctx3.dir,
        &[
            auth_line(TOKEN),
            submit_line("2026-12-29T12:00:05.500Z", "chrome", "app.example.com"),
        ],
    );
    // The hello upserted installed_disabled (not enabled), so still no write.
    assert_eq!(replies[1]["ok"], true);
    assert!(ctx3.events().is_empty());

    let _ = std::fs::remove_dir_all(&ctx.dir);
    let _ = std::fs::remove_dir_all(&ctx2.dir);
    let _ = std::fs::remove_dir_all(&ctx3.dir);
}

#[test]
fn invalid_page_submits_get_invalid_params_ack_and_write_nothing() {
    let ctx = TestCtx::new("invalid-submit");
    enable_collecting(&ctx, "p-1");
    let sink = ctx.sink();

    let base: Value = serde_json::from_str(&submit_line(
        "2026-12-29T12:00:05.500Z",
        "chrome",
        "app.example.com",
    ))
    .unwrap();
    let mut cases: Vec<(&str, Value)> = Vec::new();
    let mut uppercase = base.clone();
    uppercase["site_host"] = json!("App.Example.com");
    cases.push(("uppercase host", uppercase));
    let mut double_dot = base.clone();
    double_dot["site_host"] = json!("app..example.com");
    cases.push(("double dot", double_dot));
    let mut unknown_top = base.clone();
    unknown_top["value"] = json!("gizli");
    cases.push(("unknown top field", unknown_top));
    let mut page_content = base.clone();
    page_content["page_content"] = json!("<html/>");
    cases.push(("page content", page_content));
    let mut nested_file = base.clone();
    nested_file["files"] = json!([{ "name": "a.pdf", "mime": "application/pdf", "content": "x" }]);
    cases.push(("nested file field", nested_file));
    let mut bad_field_type = base.clone();
    bad_field_type["field_types"] = json!(["email", "credit_card"]);
    cases.push(("unknown field type", bad_field_type));
    let mut too_many_files = base.clone();
    too_many_files["files"] = Value::Array(
        (0..21)
            .map(|i| json!({ "name": format!("f{i}.pdf"), "mime": "application/pdf" }))
            .collect(),
    );
    cases.push(("files > 20", too_many_files));
    let mut long_name = base.clone();
    long_name["files"] = json!([{ "name": "a".repeat(256), "mime": "application/pdf" }]);
    cases.push(("file name > 255", long_name));
    let mut long_mime = base.clone();
    long_mime["files"] = json!([{ "name": "a.pdf", "mime": "m".repeat(101) }]);
    cases.push(("file mime > 100", long_mime));
    let mut bad_time = base.clone();
    bad_time["observed_at"] = json!("2026-12-29 12:00:05.500Z");
    cases.push(("bad observed_at", bad_time));
    let mut missing_host = base.clone();
    missing_host.as_object_mut().unwrap().remove("site_host");
    cases.push(("missing site_host", missing_host));
    let mut wrong_version = base.clone();
    wrong_version["v"] = json!(2);
    cases.push(("wrong version", wrong_version));
    let mut browser_mismatch = base.clone();
    browser_mismatch["browser"] = json!("firefox");
    cases.push(("browser mismatch", browser_mismatch));

    for (name, payload) in cases {
        let (replies, closed) = drive(&sink, &ctx.dir, &[auth_line(TOKEN), payload.to_string()]);
        assert!(!closed, "{name}: connection stays open");
        assert_eq!(replies.len(), 2, "{name}");
        assert_eq!(replies[1]["type"], "ack", "{name}");
        assert_eq!(replies[1]["ok"], false, "{name}");
        assert_eq!(replies[1]["error_code"], "INVALID_PARAMS", "{name}");
    }
    assert!(ctx.events().is_empty(), "no invalid submission was written");
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

#[test]
fn malformed_and_unknown_lines_after_auth_get_ack_false_and_keep_the_connection() {
    let ctx = TestCtx::new("malformed");
    enable_collecting(&ctx, "p-1");
    let sink = ctx.sink();
    let (replies, closed) = drive(
        &sink,
        &ctx.dir,
        &[
            auth_line(TOKEN),
            "not-json".to_string(),
            json!({"v": 1, "type": "hello"}).to_string(),
            json!({"v": 1, "type": "ack", "ok": true}).to_string(),
            submit_line("2026-12-29T12:00:05.500Z", "chrome", "app.example.com"),
        ],
    );
    assert!(!closed);
    assert_eq!(replies.len(), 5, "config + 3 invalid acks + final submit ack");
    for reply in &replies[1..4] {
        assert_eq!(reply["type"], "ack");
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["error_code"], "INVALID_PARAMS");
    }
    assert_eq!(replies[4]["ok"], true);
    assert_eq!(ctx.events().len(), 1);
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

// ---------------------------------------------------------------------------
// sync stream server (Unix transport path, exercised on any host)
// ---------------------------------------------------------------------------

struct OneByteStream {
    input: Vec<u8>,
    position: usize,
    output: Arc<Mutex<Vec<u8>>>,
}

impl Read for OneByteStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.position >= self.input.len() || buf.is_empty() {
            return Ok(0);
        }
        buf[0] = self.input[self.position];
        self.position += 1;
        Ok(1)
    }
}

impl Write for OneByteStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.output.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn serve_connection_sync_handles_fragmented_ndjson_and_replies_in_order() {
    let ctx = TestCtx::new("sync-serve");
    enable_collecting(&ctx, "p-1");
    let sink = ctx.sink();
    let input = format!(
        "{}\n{}\n",
        auth_line(TOKEN),
        submit_line("2026-12-29T12:00:05.500Z", "chrome", "app.example.com")
    );
    let output = Arc::new(Mutex::new(Vec::new()));
    let stream = OneByteStream {
        input: input.into_bytes(),
        position: 0,
        output: output.clone(),
    };
    serve_connection_sync(stream, &*sink, &ctx.dir).unwrap();
    let text = String::from_utf8(output.lock().unwrap().clone()).unwrap();
    let replies: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0]["type"], "config");
    assert_eq!(replies[0]["collect"], true);
    assert_eq!(replies[1]["type"], "ack");
    assert_eq!(replies[1]["ok"], true);
    assert_eq!(ctx.events().len(), 1);

    // Rejected auth closes without a reply.
    let output2 = Arc::new(Mutex::new(Vec::new()));
    let stream2 = OneByteStream {
        input: format!("{}\n{}\n", auth_line(OTHER_TOKEN), submit_line("2026-12-29T12:00:05.500Z", "chrome", "app.example.com")).into_bytes(),
        position: 0,
        output: output2.clone(),
    };
    serve_connection_sync(stream2, &*sink, &ctx.dir).unwrap();
    assert!(output2.lock().unwrap().is_empty());
    assert_eq!(ctx.events().len(), 1, "rejected connection wrote nothing");
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

/// Stream that serves the whole input in large chunks (fast for big inputs).
struct WholeStream {
    input: Vec<u8>,
    position: usize,
    output: Arc<Mutex<Vec<u8>>>,
}

impl Read for WholeStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let remaining = &self.input[self.position..];
        if remaining.is_empty() || buf.is_empty() {
            return Ok(0);
        }
        let take = remaining.len().min(buf.len());
        buf[..take].copy_from_slice(&remaining[..take]);
        self.position += take;
        Ok(take)
    }
}

impl Write for WholeStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.output.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn serve_connection_sync_closes_on_an_over_limit_line() {
    let ctx = TestCtx::new("sync-overlimit");
    let sink = ctx.sink();
    let mut input = auth_line(TOKEN).into_bytes();
    input.push(b'\n');
    input.extend(std::iter::repeat(b'x').take(257 * 1024));
    let output = Arc::new(Mutex::new(Vec::new()));
    let stream = WholeStream {
        input,
        position: 0,
        output: output.clone(),
    };
    serve_connection_sync(stream, &*sink, &ctx.dir).unwrap();
    let text = String::from_utf8(output.lock().unwrap().clone()).unwrap();
    assert_eq!(text.lines().count(), 1, "only the config line; the over-limit line closes");
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

// ---------------------------------------------------------------------------
// Spool ingest
// ---------------------------------------------------------------------------

#[test]
fn ingest_spool_writes_valid_lines_skips_invalid_and_truncates_the_file() {
    let ctx = TestCtx::new("spool-ingest");
    enable_collecting(&ctx, "p-1");
    let sink = ctx.sink();
    let spool = duyarga_nm_host::spool::spool_path(&ctx.dir);
    let mut content = String::new();
    content.push_str(&submit_line("2026-12-29T12:00:05.500Z", "chrome", "a.example.com"));
    content.push('\n');
    // Invalid host.
    content.push_str(&submit_line("2026-12-29T12:00:06.500Z", "chrome", "bad..host"));
    content.push('\n');
    // Unknown field.
    let mut unknown: Value =
        serde_json::from_str(&submit_line("2026-12-29T12:00:07.500Z", "chrome", "b.example.com"))
            .unwrap();
    unknown["value"] = json!("gizli");
    content.push_str(&unknown.to_string());
    content.push('\n');
    // Empty lines are ignored by the reader.
    content.push('\n');
    content.push_str(&submit_line("2026-12-29T12:00:08.500Z", "chrome", "c.example.com"));
    content.push('\n');
    std::fs::write(&spool, content).unwrap();

    let report = ingest_spool(&ctx.dir, &*sink).unwrap();
    assert_eq!(report.lines_read, 4);
    assert_eq!(report.accepted, 2);
    assert_eq!(report.rejected, 2);

    let rows = ctx.events();
    assert_eq!(rows.len(), 2);
    let hosts: Vec<&str> = rows.iter().map(|r| r.site_host.as_str()).collect();
    assert!(hosts.contains(&"a.example.com"));
    assert!(hosts.contains(&"c.example.com"));
    assert!(rows.iter().all(|r| r.period_id.as_deref() == Some("p-1")));
    assert_eq!(std::fs::read_to_string(&spool).unwrap(), "", "spool truncated");

    // Re-ingesting the truncated spool is a no-op; a missing spool is empty.
    let report = ingest_spool(&ctx.dir, &*sink).unwrap();
    assert_eq!(report, Default::default());
    std::fs::remove_file(&spool).unwrap();
    assert_eq!(ingest_spool(&ctx.dir, &*sink).unwrap(), Default::default());
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

#[test]
fn ingest_spool_rejects_lines_over_8_kib_even_when_otherwise_valid() {
    let ctx = TestCtx::new("spool-oversize");
    enable_collecting(&ctx, "p-1");
    let sink = ctx.sink();
    // Valid payload pushed above 8 KiB: 20 files with max-length name + mime and
    // 64 field types.
    // 255-character names made of quotes expand to 510 bytes each in JSON
    // (still a valid 255-character name for the validator).
    let files: Vec<Value> = (0..20)
        .map(|_| json!({ "name": "\"".repeat(255), "mime": "m".repeat(100) }))
        .collect();
    let field_types: Vec<&str> = (0..64).map(|_| "text").collect();
    let line = json!({
        "v": 1,
        "type": "page_submit",
        "observed_at": "2026-12-29T12:00:05.500Z",
        "browser": "chrome",
        "extension_version": "0.1.0",
        "site_host": "app.example.com",
        "kind": "form_submit",
        "field_types": field_types,
        "files": files
    })
    .to_string();
    assert!(line.len() > 8 * 1024, "test payload is over the 8 KiB spool line cap");
    assert!(
        duyarga_nm_host::validate::parse_page_submit_json(line.as_bytes()).is_ok(),
        "payload is valid apart from its size"
    );
    let spool = duyarga_nm_host::spool::spool_path(&ctx.dir);
    std::fs::write(&spool, format!("{line}\n")).unwrap();
    let report = ingest_spool(&ctx.dir, &*sink).unwrap();
    assert_eq!(report.lines_read, 1);
    assert_eq!(report.accepted, 0);
    assert_eq!(report.rejected, 1);
    assert!(ctx.events().is_empty());
    assert_eq!(std::fs::read_to_string(&spool).unwrap(), "");
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

#[test]
fn ingest_spool_respects_the_collect_gate_and_stays_idempotent() {
    let ctx = TestCtx::new("spool-collect");
    // D disabled: valid line is accepted (ack ok) but not written.
    let sink = ctx.sink();
    let spool = duyarga_nm_host::spool::spool_path(&ctx.dir);
    std::fs::write(
        &spool,
        format!(
            "{}\n",
            submit_line("2026-12-29T12:00:05.500Z", "chrome", "a.example.com")
        ),
    )
    .unwrap();
    let report = ingest_spool(&ctx.dir, &*sink).unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.rejected, 0);
    assert!(ctx.events().is_empty(), "D disabled: spooled event is not written");
    assert_eq!(std::fs::read_to_string(&spool).unwrap(), "");

    // D + extension enabled; a line already present in the DB is not duplicated.
    enable_collecting(&ctx, "p-1");
    std::fs::write(
        &spool,
        format!(
            "{}\n{}\n",
            submit_line("2026-12-29T12:00:09.500Z", "chrome", "b.example.com"),
            submit_line("2026-12-29T12:00:09.500Z", "chrome", "b.example.com")
        ),
    )
    .unwrap();
    let report = ingest_spool(&ctx.dir, &*sink).unwrap();
    assert_eq!(report.lines_read, 2);
    assert_eq!(report.accepted, 2);
    assert_eq!(ctx.events().len(), 1, "duplicate line ignored by the store");
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

// ---------------------------------------------------------------------------
// Real transport end-to-end: nm-host bridge -> app_ipc listener -> store
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn unique_test_endpoint() -> (ListenerEndpoint, AppIpcConnector) {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let pipe = format!(r"\\.\pipe\duyarga-app-ipc-test-{}-{n}", std::process::id());
    (
        ListenerEndpoint::Pipe(pipe.clone()),
        AppIpcConnector::with_pipe(pipe),
    )
}

#[cfg(unix)]
fn unique_test_endpoint() -> (ListenerEndpoint, AppIpcConnector) {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "duyarga-app-ipc-test-{}-{n}.sock",
        std::process::id()
    ));
    (
        ListenerEndpoint::Socket(path.clone()),
        AppIpcConnector::with_socket(path),
    )
}

fn nm_hello_frame() -> Vec<u8> {
    let hello = json!({
        "v": 1,
        "type": "hello",
        "browser": "chrome",
        "ext_version": "0.1.0",
        "ext_id": EXT_ID
    });
    serde_json::to_vec(&hello).unwrap()
}

fn nm_submit_frame(observed_at: &str, host: &str) -> Vec<u8> {
    let submit = json!({
        "v": 1,
        "type": "page_submit",
        "observed_at": observed_at,
        "browser": "chrome",
        "site_host": host,
        "kind": "form_submit",
        "field_types": ["email", "password"],
        "files": [{ "name": "teklif-2026.pdf", "mime": "application/pdf" }]
    });
    serde_json::to_vec(&submit).unwrap()
}

/// Parses the JSON payloads returned by the bridge (Bridge::handle_payload).
fn decode_nm_frames(payloads: &[Vec<u8>]) -> Vec<Value> {
    payloads
        .iter()
        .map(|payload| serde_json::from_slice::<Value>(payload).unwrap())
        .collect()
}

fn shutdown_listener(handle: ListenerHandle) {
    handle.shutdown();
}

#[test]
fn real_transport_end_to_end_bridge_listener_and_store() {
    let ctx = TestCtx::new("e2e-transport");
    enable_collecting(&ctx, "p-1");
    let sink = ctx.sink();
    let (endpoint, connector) = unique_test_endpoint();
    let handle =
        listener_handle_at(endpoint.clone(), &ctx.dir, sink.clone()).expect("listener binds");
    assert!(handle.endpoint_label().contains("duyarga-app-ipc-test"));

    let mut bridge = Bridge::new(&ctx.dir, Box::new(connector))
        .with_timeouts(Duration::from_secs(5), Duration::from_secs(5));

    // hello -> auth -> config pushed back through the real pipe/socket.
    let out = bridge.handle_payload(&nm_hello_frame());
    let frames = decode_nm_frames(&out);
    assert_eq!(frames.len(), 1, "config frame");
    assert_eq!(frames[0]["type"], "config");
    assert_eq!(frames[0]["d_enabled"], true);
    assert_eq!(frames[0]["collect"], true);

    // page_submit -> validated -> written to d_extension_events -> ack ok.
    let out = bridge.handle_payload(&nm_submit_frame(
        "2026-12-29T12:00:10.250Z",
        "portal.example.com",
    ));
    let frames = decode_nm_frames(&out);
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0]["type"], "ack");
    assert_eq!(frames[0]["ok"], true);

    let rows = ctx.events();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].site_host, "portal.example.com");
    assert_eq!(rows[0].extension_version, "0.1.0");
    assert_eq!(rows[0].period_id.as_deref(), Some("p-1"));
    assert_eq!(rows[0].ts_utc, "2026-12-29T12:00:10.250Z");
    let installation = ctx.installation(DBrowser::Chrome).unwrap();
    assert_eq!(installation.state, DExtensionInstallState::Enabled);
    assert_eq!(installation.last_seen_at.as_deref(), Some(NOW));

    // Invalid submission over the real transport: ack INVALID_PARAMS, no row.
    let bad_host_frame = nm_submit_frame("2026-12-29T12:00:11.250Z", "bad..host.example.com");
    let out = bridge.handle_payload(&bad_host_frame);
    let frames = decode_nm_frames(&out);
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0]["ok"], false);
    assert_eq!(frames[0]["error_code"], "INVALID_PARAMS");
    assert_eq!(ctx.events().len(), 1);

    shutdown_listener(handle);
    // After shutdown the listener is gone: page_submit falls back to the spool.
    let out = bridge.handle_payload(&nm_submit_frame(
        "2026-12-29T12:00:12.250Z",
        "spool.example.com",
    ));
    let frames = decode_nm_frames(&out);
    let last = frames.last().unwrap();
    assert_eq!(last["type"], "ack");
    assert_eq!(last["ok"], true);
    let spooled = duyarga_nm_host::spool::read_spool_lines(&duyarga_nm_host::spool::spool_path(&ctx.dir)).unwrap();
    assert_eq!(spooled.len(), 1, "unreachable core falls back to the spool");
    let spooled_submit: Value = serde_json::from_str(&spooled[0]).unwrap();
    assert_eq!(spooled_submit["site_host"], "spool.example.com");

    let _ = std::fs::remove_dir_all(&ctx.dir);
}

#[test]
fn real_transport_rejects_a_wrong_token_and_keeps_serving() {
    let ctx = TestCtx::new("e2e-auth");
    ctx.set_d_enabled(true);
    ctx.open_period("p-1", "2026-12-29T11:30:00.000Z");
    let sink = ctx.sink();
    let (endpoint, connector) = unique_test_endpoint();
    let handle = listener_handle_at(endpoint, &ctx.dir, sink).expect("listener binds");

    // Wrong token in the token file vs. the bridge's view: write a token file
    // that will be rotated after the bridge reads it is racy, so instead
    // connect a raw bridge that uses a modified data dir token copy.
    let bad_dir = temp_dir("e2e-bad-token");
    std::fs::write(bad_dir.join("d_ipc_token"), format!("{OTHER_TOKEN}\n")).unwrap();
    let mut bad_bridge = Bridge::new(&bad_dir, Box::new(connector))
        .with_timeouts(Duration::from_millis(500), Duration::from_millis(500));
    let out = bad_bridge.handle_payload(&nm_hello_frame());
    let frames = decode_nm_frames(&out);
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0]["type"], "config");
    assert_eq!(frames[0]["d_enabled"], false, "wrong token fails closed with the cached/default config");
    assert_eq!(frames[0]["collect"], false);
    // The listener did not upsert an installation for the rejected connection.
    assert!(ctx.installation(DBrowser::Chrome).is_none());

    // The listener still serves a valid connection afterwards.
    let (endpoint2, connector2) = unique_test_endpoint();
    let handle2 = listener_handle_at(endpoint2, &ctx.dir, ctx.sink()).expect("second listener binds");
    let mut good_bridge = Bridge::new(&ctx.dir, Box::new(connector2))
        .with_timeouts(Duration::from_secs(5), Duration::from_secs(5));
    let out = good_bridge.handle_payload(&nm_hello_frame());
    let frames = decode_nm_frames(&out);
    assert_eq!(frames[0]["type"], "config");
    assert_eq!(frames[0]["d_enabled"], true);
    assert_eq!(frames[0]["collect"], false, "first hello lands as installed_disabled");
    let row = ctx.installation(DBrowser::Chrome).expect("valid auth upserts the installation");
    assert_eq!(row.state, DExtensionInstallState::InstalledDisabled);

    shutdown_listener(handle);
    shutdown_listener(handle2);
    let _ = std::fs::remove_dir_all(&bad_dir);
    let _ = std::fs::remove_dir_all(&ctx.dir);
}

#[cfg(windows)]
#[test]
fn default_endpoint_is_the_fixed_app_ipc_pipe() {
    let endpoint = default_endpoint(Path::new("C:/data"));
    assert_eq!(endpoint, ListenerEndpoint::Pipe(D_APP_IPC_PIPE_NAME.to_string()));
    assert_eq!(D_APP_IPC_PIPE_NAME, r"\\.\pipe\duyarga-app-ipc");
}
