//! Bridge tests with a scripted fake core (`CoreConnector`/`CoreSession`):
//! hello -> auth -> config, page_submit -> forward -> ack, spool fallback when
//! the core is unavailable, cached config, invalid payload rejections and the
//! oversize frame path through the stdio loop.

use duyarga_contract::d_event::{DBrowser, DFieldType};
use duyarga_contract::d_ipc::{
    AppIpcAck, AppIpcConfig, AppIpcPageSubmit, DMsgAck, DMsgConfig, D_IPC_PROTOCOL_VERSION,
};
use duyarga_nm_host::bridge::{Bridge, CONFIG_CACHE_FILE, ERROR_INVALID_PARAMS};
use duyarga_nm_host::core_client::{CoreConnector, CoreEvent, CoreSession};
use duyarga_nm_host::framing::{encode_frame, read_frame_allowing_oversize, FrameRead};
use duyarga_nm_host::host::run_host;
use duyarga_nm_host::spool::{read_spool_lines, spool_path};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static COUNTER: AtomicU32 = AtomicU32::new(0);

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const EXT_ID: &str = "ocjmidhlcjendanhhifhfbfebmoldoin";

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-nm-bridge-{}-{name}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("d_ipc_token"), format!("{TOKEN}\n")).unwrap();
    dir
}

fn config(d_enabled: bool, collect: bool) -> AppIpcConfig {
    AppIpcConfig {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgConfig::Tag,
        d_enabled,
        collect,
    }
}

fn ack(ok: bool, error_code: Option<&str>) -> AppIpcAck {
    AppIpcAck {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgAck::Tag,
        ok,
        error_code: error_code.map(str::to_string),
    }
}

struct FakeCore {
    connect_ok: AtomicBool,
    connects: AtomicUsize,
    auth_config: Mutex<AppIpcConfig>,
    page_submit_events: Mutex<VecDeque<CoreEvent>>,
    sent: Mutex<Vec<String>>,
    events: Mutex<VecDeque<CoreEvent>>,
}

impl FakeCore {
    fn new(auth_config: AppIpcConfig) -> Arc<Self> {
        Arc::new(Self {
            connect_ok: AtomicBool::new(true),
            connects: AtomicUsize::new(0),
            auth_config: Mutex::new(auth_config),
            page_submit_events: Mutex::new(VecDeque::new()),
            sent: Mutex::new(Vec::new()),
            events: Mutex::new(VecDeque::new()),
        })
    }

    fn set_connect_ok(&self, ok: bool) {
        self.connect_ok.store(ok, Ordering::SeqCst);
    }

    fn push_page_submit_event(&self, event: CoreEvent) {
        self.page_submit_events.lock().unwrap().push_back(event);
    }

    fn sent(&self) -> Vec<String> {
        self.sent.lock().unwrap().clone()
    }
}

struct FakeConnector {
    core: Arc<FakeCore>,
}

impl CoreConnector for FakeConnector {
    fn connect(&self, _data_dir: &Path) -> Result<Box<dyn CoreSession>, String> {
        if !self.core.connect_ok.load(Ordering::SeqCst) {
            return Err("core app_ipc pipe is not available (fake)".to_string());
        }
        self.core.connects.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeSession {
            core: self.core.clone(),
        }))
    }
}

struct FakeSession {
    core: Arc<FakeCore>,
}

impl CoreSession for FakeSession {
    fn send_line(&mut self, line: &str) -> Result<(), String> {
        self.core.sent.lock().unwrap().push(line.to_string());
        let value: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        match value.get("type").and_then(|v| v.as_str()).unwrap_or("") {
            "auth" => {
                let config = self.core.auth_config.lock().unwrap().clone();
                self.core
                    .events
                    .lock()
                    .unwrap()
                    .push_back(CoreEvent::Config(config));
            }
            "page_submit" => {
                let queued = self.core.page_submit_events.lock().unwrap().pop_front();
                self.core
                    .events
                    .lock()
                    .unwrap()
                    .push_back(queued.unwrap_or(CoreEvent::Ack(ack(true, None))));
            }
            _ => {}
        }
        Ok(())
    }

    fn next_event(&mut self, timeout: Duration) -> Option<CoreEvent> {
        let next = self.core.events.lock().unwrap().pop_front();
        match next {
            Some(event) => Some(event),
            None if timeout.is_zero() => None,
            None => Some(CoreEvent::Closed),
        }
    }
}

fn bridge_for(dir: &Path, core: Arc<FakeCore>) -> Bridge {
    Bridge::new(dir, Box::new(FakeConnector { core }))
        .with_timeouts(Duration::from_millis(200), Duration::from_millis(200))
}

fn hello_value() -> Value {
    json!({
        "v": 1,
        "type": "hello",
        "browser": "chrome",
        "ext_version": "0.1.0",
        "ext_id": EXT_ID
    })
}

fn submit_value() -> Value {
    json!({
        "v": 1,
        "type": "page_submit",
        "observed_at": "2026-12-21T14:32:10.123Z",
        "browser": "chrome",
        "site_host": "app.example.com",
        "kind": "form_submit",
        "field_types": ["email", "password", "text"],
        "files": [{ "name": "teklif-2026.pdf", "mime": "application/pdf" }]
    })
}

fn frame(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

fn frames(out: &[Vec<u8>]) -> Vec<Value> {
    out.iter()
        .map(|payload| serde_json::from_slice::<Value>(payload).unwrap())
        .collect()
}

fn decode_output(bytes: &[u8]) -> Vec<Value> {
    let mut reader = std::io::Cursor::new(bytes.to_vec());
    let mut values = Vec::new();
    while let Ok(FrameRead::Frame(payload)) = read_frame_allowing_oversize(&mut reader) {
        values.push(serde_json::from_slice::<Value>(&payload).unwrap());
    }
    values
}

#[test]
fn hello_connects_to_core_forwards_config_and_caches_it() {
    let dir = temp_dir("hello");
    let core = FakeCore::new(config(true, true));
    let mut bridge = bridge_for(&dir, core.clone());
    let out = frames(&bridge.handle_payload(&frame(&hello_value())));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["v"], 1);
    assert_eq!(out[0]["type"], "config");
    assert_eq!(out[0]["d_enabled"], true);
    assert_eq!(out[0]["collect"], true);

    let sent = core.sent();
    assert_eq!(sent.len(), 1, "auth line sent");
    let auth: Value = serde_json::from_str(&sent[0]).unwrap();
    assert_eq!(auth["v"], 1);
    assert_eq!(auth["type"], "auth");
    assert_eq!(auth["token"], TOKEN);
    assert_eq!(auth["browser"], "chrome");
    assert_eq!(auth["ext_id"], EXT_ID);
    assert_eq!(auth["ext_version"], "0.1.0");
    assert_eq!(core.connects.load(Ordering::SeqCst), 1);

    let cache: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join(CONFIG_CACHE_FILE)).unwrap())
            .unwrap();
    assert_eq!(cache["browsers"]["chrome"]["d_enabled"], true);
    assert_eq!(cache["browsers"]["chrome"]["collect"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn page_submit_is_forwarded_and_the_core_ack_is_relayed() {
    let dir = temp_dir("forward");
    let core = FakeCore::new(config(true, true));
    let mut bridge = bridge_for(&dir, core.clone());
    bridge.handle_payload(&frame(&hello_value()));
    let out = frames(&bridge.handle_payload(&frame(&submit_value())));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["type"], "ack");
    assert_eq!(out[0]["ok"], true);
    assert!(out[0].get("error_code").is_none());

    let sent = core.sent();
    assert_eq!(sent.len(), 2, "auth + page_submit");
    let forwarded: AppIpcPageSubmit = serde_json::from_str(&sent[1]).unwrap();
    assert_eq!(forwarded.v, D_IPC_PROTOCOL_VERSION);
    assert_eq!(forwarded.browser, DBrowser::Chrome);
    assert_eq!(forwarded.extension_version, "0.1.0", "host adds hello ext_version");
    assert_eq!(forwarded.observed_at, "2026-12-21T14:32:10.123Z");
    assert_eq!(forwarded.site_host, "app.example.com");
    assert_eq!(forwarded.field_types, vec![DFieldType::Email, DFieldType::Password, DFieldType::Text]);
    assert_eq!(forwarded.files.len(), 1);
    assert_eq!(forwarded.files[0].name, "teklif-2026.pdf");
    assert!(!spool_path(&dir).exists(), "nothing spooled while the core answers");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn core_rejection_ack_is_relayed_and_nothing_is_spooled() {
    let dir = temp_dir("reject");
    let core = FakeCore::new(config(true, true));
    core.push_page_submit_event(CoreEvent::Ack(ack(false, Some("INVALID_PARAMS"))));
    let mut bridge = bridge_for(&dir, core.clone());
    bridge.handle_payload(&frame(&hello_value()));
    let out = frames(&bridge.handle_payload(&frame(&submit_value())));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["ok"], false);
    assert_eq!(out[0]["error_code"], "INVALID_PARAMS");
    assert!(!spool_path(&dir).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invalid_page_submits_are_rejected_without_forwarding_or_spooling() {
    let mut cases: Vec<(&str, Value)> = Vec::new();
    let mut uppercase_host = submit_value();
    uppercase_host["site_host"] = json!("App.Example.com");
    cases.push(("uppercase host", uppercase_host));
    let mut double_dot = submit_value();
    double_dot["site_host"] = json!("app..example.com");
    cases.push(("double dot host", double_dot));
    let mut page_content = submit_value();
    page_content["page_content"] = json!("<html>secret</html>");
    cases.push(("unknown top-level field", page_content));
    let mut field_value = submit_value();
    field_value["value"] = json!("gizli");
    cases.push(("field value field", field_value));
    let mut nested_file_field = submit_value();
    nested_file_field["files"] = json!([{ "name": "a.pdf", "mime": "application/pdf", "content": "x" }]);
    cases.push(("unknown nested file field", nested_file_field));
    let mut unknown_field_type = submit_value();
    unknown_field_type["field_types"] = json!(["email", "credit_card"]);
    cases.push(("unknown field type", unknown_field_type));
    let mut too_many_files = submit_value();
    too_many_files["files"] = Value::Array(
        (0..21)
            .map(|i| json!({ "name": format!("f{i}.pdf"), "mime": "application/pdf" }))
            .collect(),
    );
    cases.push(("too many files", too_many_files));
    let mut long_file_name = submit_value();
    long_file_name["files"] = json!([{ "name": "a".repeat(300), "mime": "application/pdf" }]);
    cases.push(("file name too long", long_file_name));
    let mut bad_time = submit_value();
    bad_time["observed_at"] = json!("2026-12-21 14:32:10.123Z");
    cases.push(("bad observed_at", bad_time));
    let mut bad_browser = submit_value();
    bad_browser["browser"] = json!("safari");
    cases.push(("unknown browser", bad_browser));
    let mut wrong_version = submit_value();
    wrong_version["v"] = json!(2);
    cases.push(("wrong version", wrong_version));

    for (name, payload) in cases {
        let dir = temp_dir("invalid");
        let core = FakeCore::new(config(true, true));
        let mut bridge = bridge_for(&dir, core.clone());
        bridge.handle_payload(&frame(&hello_value()));
        let sent_before = core.sent().len();
        let out = frames(&bridge.handle_payload(&frame(&payload)));
        assert_eq!(out.len(), 1, "{name}: one ack");
        assert_eq!(out[0]["type"], "ack", "{name}");
        assert_eq!(out[0]["ok"], false, "{name}");
        assert_eq!(out[0]["error_code"], ERROR_INVALID_PARAMS, "{name}");
        assert_eq!(core.sent().len(), sent_before, "{name}: not forwarded");
        assert!(!spool_path(&dir).exists(), "{name}: not spooled");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn page_submit_without_hello_is_rejected() {
    let dir = temp_dir("no-hello");
    let core = FakeCore::new(config(true, true));
    let mut bridge = bridge_for(&dir, core.clone());
    let out = frames(&bridge.handle_payload(&frame(&submit_value())));
    assert_eq!(out[0]["ok"], false);
    assert_eq!(out[0]["error_code"], ERROR_INVALID_PARAMS);
    assert!(core.sent().is_empty(), "no auth/submit without hello");
    assert!(!spool_path(&dir).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn page_submit_browser_mismatch_is_rejected() {
    let dir = temp_dir("mismatch");
    let core = FakeCore::new(config(true, true));
    let mut bridge = bridge_for(&dir, core.clone());
    bridge.handle_payload(&frame(&hello_value()));
    let mut submit = submit_value();
    submit["browser"] = json!("firefox");
    let out = frames(&bridge.handle_payload(&frame(&submit)));
    assert_eq!(out[0]["ok"], false);
    assert_eq!(out[0]["error_code"], ERROR_INVALID_PARAMS);
    assert_eq!(core.sent().len(), 1, "only the auth line was sent");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn core_unavailable_spools_the_submission_and_acks_ok() {
    let dir = temp_dir("spool");
    let core = FakeCore::new(config(true, true));
    core.set_connect_ok(false);
    let mut bridge = bridge_for(&dir, core.clone());
    let hello_out = frames(&bridge.handle_payload(&frame(&hello_value())));
    assert_eq!(hello_out.len(), 1);
    assert_eq!(hello_out[0]["type"], "config");
    assert_eq!(hello_out[0]["d_enabled"], false, "fail closed without a cached config");
    assert_eq!(hello_out[0]["collect"], false);

    let out = frames(&bridge.handle_payload(&frame(&submit_value())));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["type"], "ack");
    assert_eq!(out[0]["ok"], true);

    let lines = read_spool_lines(&spool_path(&dir)).unwrap();
    assert_eq!(lines.len(), 1);
    let spooled: AppIpcPageSubmit = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(spooled.extension_version, "0.1.0");
    assert_eq!(spooled.site_host, "app.example.com");
    assert_eq!(spooled.files[0].mime, "application/pdf");
    assert!(core.sent().is_empty(), "no connection was possible");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cached_config_is_returned_when_the_core_is_unavailable_later() {
    let dir = temp_dir("cache");
    let core = FakeCore::new(config(true, true));
    let mut bridge = bridge_for(&dir, core.clone());
    bridge.handle_payload(&frame(&hello_value()));

    let offline_core = FakeCore::new(config(false, false));
    offline_core.set_connect_ok(false);
    let mut offline_bridge = bridge_for(&dir, offline_core);
    let out = frames(&offline_bridge.handle_payload(&frame(&hello_value())));
    assert_eq!(out[0]["d_enabled"], true);
    assert_eq!(out[0]["collect"], true, "last known config keeps collection on while D was enabled");
    let mut submit = submit_value();
    submit["browser"] = json!("chrome");
    let out = frames(&offline_bridge.handle_payload(&frame(&submit)));
    assert_eq!(out[0]["ok"], true);
    assert_eq!(read_spool_lines(&spool_path(&dir)).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn core_dying_mid_request_falls_back_to_the_spool_with_ack_ok() {
    let dir = temp_dir("dies");
    let core = FakeCore::new(config(true, true));
    core.push_page_submit_event(CoreEvent::Closed);
    let mut bridge = bridge_for(&dir, core.clone());
    bridge.handle_payload(&frame(&hello_value()));
    let out = frames(&bridge.handle_payload(&frame(&submit_value())));
    assert_eq!(out[0]["ok"], true, "event is kept in the spool");
    assert_eq!(read_spool_lines(&spool_path(&dir)).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn malformed_unknown_and_extra_hello_messages_are_handled() {
    let dir = temp_dir("malformed");
    let core = FakeCore::new(config(true, true));
    let mut bridge = bridge_for(&dir, core.clone());

    let out = frames(&bridge.handle_payload(b"not-json"));
    assert_eq!(out[0]["ok"], false);
    assert_eq!(out[0]["error_code"], ERROR_INVALID_PARAMS);

    let out = frames(&bridge.handle_payload(b"{\"v\":1,\"type\":\"submission\"}"));
    assert_eq!(out[0]["ok"], false);
    assert_eq!(out[0]["error_code"], ERROR_INVALID_PARAMS);

    // Invalid hello: ignored (no frame, no ack, no connection).
    let mut bad_hello = hello_value();
    bad_hello["ext_version"] = json!("");
    assert!(bridge.handle_payload(&frame(&bad_hello)).is_empty());
    let mut unknown_hello_field = hello_value();
    unknown_hello_field["page"] = json!("x");
    assert!(bridge.handle_payload(&frame(&unknown_hello_field)).is_empty());
    assert!(core.sent().is_empty());

    // A valid hello afterwards still connects.
    let out = frames(&bridge.handle_payload(&frame(&hello_value())));
    assert_eq!(out[0]["type"], "config");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stdio_loop_rejects_an_oversize_frame_and_keeps_the_protocol_aligned() {
    let dir = temp_dir("stdio");
    let core = FakeCore::new(config(true, true));
    let mut bridge = bridge_for(&dir, core.clone());

    let oversize_len = 8 * 1024 + 10;
    let mut input: Vec<u8> = Vec::new();
    input.extend_from_slice(&(oversize_len as u32).to_le_bytes());
    input.extend(std::iter::repeat(b'x').take(oversize_len));
    input.extend_from_slice(&encode_frame(&frame(&hello_value())).unwrap());
    input.extend_from_slice(&encode_frame(&frame(&submit_value())).unwrap());

    let mut output: Vec<u8> = Vec::new();
    let mut log: Vec<u8> = Vec::new();
    run_host(
        std::io::Cursor::new(input),
        &mut output,
        &mut bridge,
        &mut log,
    )
    .unwrap();

    let values = decode_output(&output);
    assert_eq!(values.len(), 3, "oversize ack + config + submit ack");
    assert_eq!(values[0]["type"], "ack");
    assert_eq!(values[0]["ok"], false);
    assert_eq!(values[0]["error_code"], ERROR_INVALID_PARAMS);
    assert_eq!(values[1]["type"], "config");
    assert_eq!(values[1]["collect"], true);
    assert_eq!(values[2]["type"], "ack");
    assert_eq!(values[2]["ok"], true);
    assert!(!log.is_empty(), "diagnostics go to the log writer, not stdout");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hello_does_not_emit_an_ack_frame() {
    let dir = temp_dir("no-ack-hello");
    let core = FakeCore::new(config(false, false));
    let mut bridge = bridge_for(&dir, core.clone());
    let out = frames(&bridge.handle_payload(&frame(&hello_value())));
    assert_eq!(out.len(), 1);
    assert_ne!(out[0]["type"], "ack", "the extension ack queue is reserved for page_submit");
    let _ = std::fs::remove_dir_all(&dir);
}
