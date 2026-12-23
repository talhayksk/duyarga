//! Shared harness for the #06/#07/#08 core integration tests: temp data dir,
//! copied fixture workspace, in-memory secret store and a scripted AI transport.

#![allow(dead_code)]

use chrono::Utc;
use duyarga_ai::cli::{CliExecutor, CliOutput, CliRequest};
use duyarga_ai::error::{AiError, AiErrorKind};
use duyarga_ai::local::EndpointProbe;
use duyarga_ai::secret::{MemorySecretStore, SecretStore};
use duyarga_ai::transport::{
    AiHttpRequest, AiHttpResponse, AiTransport, AiTransportError, AiTransportErrorKind,
};
use duyarga_contract::event::Event;
use duyarga_contract::vocab::CliAgentId;
use duyarga_contract::{ApiError, EventSink, Response};
use duyarga_core::{AiRuntime, Engine, EngineConfig};
use duyarga_knowledge::devtools::MemoryFetcher;
use duyarga_knowledge::feeds::RULE_PACK_CHANNEL_BASE_URL;
use duyarga_store::repos::{ai as ai_repo, approvals, fixes as fixes_repo, snapshots};
use duyarga_store::rows::{AiCallRow, ApprovalRow, FixRow, SnapshotRow};
use duyarga_store::Database;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

pub const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
pub const OPENAI_KEY: &str = "sk-test-SECRET-key-7kQ2";

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let target = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir_all(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[derive(Debug, Clone)]
pub enum Reply {
    /// Wraps `text` in the provider-shaped JSON response matching the request URL.
    Text(String),
    Raw(String),
    Status(u16),
    Fail(AiTransportErrorKind, String),
}

pub struct FakeTransport {
    replies: Mutex<VecDeque<Reply>>,
    requests: Mutex<Vec<AiHttpRequest>>,
}

impl FakeTransport {
    pub fn new() -> Self {
        Self {
            replies: Mutex::new(VecDeque::new()),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub fn push(&self, reply: Reply) {
        self.replies.lock().unwrap().push_back(reply);
    }

    pub fn push_text(&self, text: impl Into<String>) {
        self.push(Reply::Text(text.into()));
    }

    pub fn push_fix(&self, summary: &str, edits: Value) {
        self.push_text(
            json!({ "summary": summary, "edits": edits }).to_string(),
        );
    }

    pub fn requests(&self) -> Vec<AiHttpRequest> {
        self.requests.lock().unwrap().clone()
    }

    pub fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    pub fn last_request(&self) -> AiHttpRequest {
        self.requests
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("at least one request was sent")
    }

    pub fn clear_requests(&self) {
        self.requests.lock().unwrap().clear();
    }
}

impl Default for FakeTransport {
    fn default() -> Self {
        Self::new()
    }
}

fn provider_envelope(url: &str, text: &str) -> Vec<u8> {
    let body = if url.contains("anthropic.com") {
        json!({ "content": [{ "type": "text", "text": text }], "stop_reason": "end_turn" })
    } else if url.contains("generativelanguage.googleapis.com") {
        json!({ "candidates": [{ "content": { "parts": [{ "text": text }] }, "finishReason": "STOP" }] })
    } else {
        json!({ "choices": [{ "message": { "role": "assistant", "content": text }, "finish_reason": "stop" }] })
    };
    serde_json::to_vec(&body).unwrap()
}

impl AiTransport for FakeTransport {
    fn send(&self, request: &AiHttpRequest) -> Result<AiHttpResponse, AiTransportError> {
        self.requests.lock().unwrap().push(request.clone());
        let reply = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Reply::Text("OK".to_string()));
        match reply {
            Reply::Text(text) => Ok(AiHttpResponse {
                status: 200,
                body: provider_envelope(&request.url, &text),
            }),
            Reply::Raw(text) => Ok(AiHttpResponse {
                status: 200,
                body: text.into_bytes(),
            }),
            Reply::Status(status) => Ok(AiHttpResponse {
                status,
                body: b"{}".to_vec(),
            }),
            Reply::Fail(kind, message) => Err(AiTransportError::new(kind, message)),
        }
    }
}

#[derive(Default)]
pub struct TestSink {
    events: Mutex<Vec<Event>>,
    cancel_rescan: Mutex<Option<Arc<Engine>>>,
}

impl TestSink {
    /// When armed, the next `evt.scan.updated running` triggers `scan.cancel`
    /// for that scan (simulates the user cancelling the verification rescan).
    pub fn arm_cancel_rescan(&self, engine: Arc<Engine>) {
        *self.cancel_rescan.lock().unwrap() = Some(engine);
    }

    pub fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }

    pub fn clear(&self) {
        self.events.lock().unwrap().clear();
    }

    pub fn names(&self) -> Vec<String> {
        self.events().iter().map(|e| e.name().to_string()).collect()
    }

    pub fn payloads(&self, name: &str) -> Vec<Value> {
        self.events()
            .iter()
            .filter(|e| e.name() == name)
            .map(|e| e.payload())
            .collect()
    }
}

impl EventSink for TestSink {
    fn emit(&self, event: &Event) {
        self.events.lock().unwrap().push(event.clone());
        if let Event::ScanUpdated(updated) = event {
            if updated.status == duyarga_contract::vocab::ScanStatus::Running {
                let engine = self.cancel_rescan.lock().unwrap().take();
                if let Some(engine) = engine {
                    let _ = engine.call("scan.cancel", json!({ "scan_id": updated.scan_id }));
                }
            }
        }
    }
}

/// In-memory `/models` prober for #33 local discovery/connection tests.
#[derive(Default)]
pub struct FakeEndpointProbe {
    models: Mutex<HashMap<String, Vec<String>>>,
    probed: Mutex<Vec<String>>,
}

impl FakeEndpointProbe {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_models(&self, base_url: &str, models: &[&str]) {
        self.models
            .lock()
            .unwrap()
            .insert(base_url.to_string(), models.iter().map(|m| m.to_string()).collect());
    }

    pub fn clear(&self) {
        self.models.lock().unwrap().clear();
    }

    pub fn probed(&self) -> Vec<String> {
        self.probed.lock().unwrap().clone()
    }

    pub fn probe_count(&self) -> usize {
        self.probed.lock().unwrap().len()
    }
}

impl EndpointProbe for FakeEndpointProbe {
    fn probe(&self, base_url: &str) -> Result<Vec<String>, AiError> {
        self.probed.lock().unwrap().push(base_url.to_string());
        match self.models.lock().unwrap().get(base_url) {
            Some(models) => Ok(models.clone()),
            None => Err(AiError::new(AiErrorKind::LocalUnavailable, "fake endpoint unreachable")),
        }
    }
}

/// Scripted CLI runner + PATH resolver for #33 tests (never starts a process).
#[derive(Default)]
pub struct FakeCliExecutor {
    available: Mutex<Vec<CliAgentId>>,
    outputs: Mutex<VecDeque<CliOutput>>,
    requests: Mutex<Vec<CliRequest>>,
}

impl FakeCliExecutor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_available(&self, agent: CliAgentId, available: bool) {
        let mut list = self.available.lock().unwrap();
        list.retain(|a| *a != agent);
        if available {
            list.push(agent);
        }
    }

    pub fn is_available(&self, agent: CliAgentId) -> bool {
        self.available.lock().unwrap().contains(&agent)
    }

    pub fn push_output(&self, output: CliOutput) {
        self.outputs.lock().unwrap().push_back(output);
    }

    pub fn push_stdout(&self, text: &str) {
        self.push_output(CliOutput {
            exit_code: Some(0),
            stdout: text.as_bytes().to_vec(),
            stderr_bytes: 0,
            timed_out: false,
        });
    }

    pub fn requests(&self) -> Vec<CliRequest> {
        self.requests.lock().unwrap().clone()
    }

    pub fn run_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    pub fn clear_requests(&self) {
        self.requests.lock().unwrap().clear();
    }
}

impl CliExecutor for FakeCliExecutor {
    fn locate(&self, agent: CliAgentId) -> Option<PathBuf> {
        if self.is_available(agent) {
            Some(
                std::env::temp_dir()
                    .join("duyarga-fake-cli-bin")
                    .join(format!("{}.exe", agent.as_str())),
            )
        } else {
            None
        }
    }

    fn run(&self, request: &CliRequest) -> Result<CliOutput, AiError> {
        self.requests.lock().unwrap().push(request.clone());
        Ok(self
            .outputs
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(CliOutput {
                exit_code: Some(0),
                stdout: b"{}".to_vec(),
                stderr_bytes: 0,
                timed_out: false,
            }))
    }
}

pub struct TestEnv {
    pub data_dir: PathBuf,
    pub workspace: PathBuf,
    pub root: PathBuf,
    pub engine: Arc<Engine>,
    pub sink: Arc<TestSink>,
    pub transport: Arc<FakeTransport>,
    pub secrets: Arc<MemorySecretStore>,
    pub probe: Arc<FakeEndpointProbe>,
    pub cli: Arc<FakeCliExecutor>,
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl TestEnv {
    pub fn new(name: &str, fixture: Option<&str>) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "duyarga-r3-{}-{}-{}",
            std::process::id(),
            name.replace(' ', "-"),
            n
        ));
        let _ = fs::remove_dir_all(&root);
        let data_dir = root.join("data");
        let workspace = root.join("ws");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&workspace).unwrap();
        if let Some(fixture) = fixture {
            copy_dir_all(&fixture_path(fixture), &workspace);
        }
        let sink = Arc::new(TestSink::default());
        let transport = Arc::new(FakeTransport::new());
        let secrets = Arc::new(MemorySecretStore::new());
        let probe = Arc::new(FakeEndpointProbe::new());
        let cli = Arc::new(FakeCliExecutor::new());
        let engine = Arc::new(Self::open_engine_with(
            &data_dir, &sink, &transport, &secrets, &probe, &cli,
        ));
        Self {
            data_dir,
            workspace,
            root,
            engine,
            sink,
            transport,
            secrets,
            probe,
            cli,
        }
    }

    pub fn open_engine(
        data_dir: &Path,
        sink: &Arc<TestSink>,
        transport: &Arc<FakeTransport>,
        secrets: &Arc<MemorySecretStore>,
    ) -> Engine {
        let probe = Arc::new(FakeEndpointProbe::new());
        let cli = Arc::new(FakeCliExecutor::new());
        Self::open_engine_with(data_dir, sink, transport, secrets, &probe, &cli)
    }

    pub fn open_engine_with(
        data_dir: &Path,
        sink: &Arc<TestSink>,
        transport: &Arc<FakeTransport>,
        secrets: &Arc<MemorySecretStore>,
        probe: &Arc<FakeEndpointProbe>,
        cli: &Arc<FakeCliExecutor>,
    ) -> Engine {
        let fetcher = Arc::new(MemoryFetcher::new());
        let config = EngineConfig {
            fetcher,
            rule_keys: vec![],
            channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
            started_at: Utc::now(),
        };
        Engine::open_with_ai_config(
            data_dir,
            sink.clone(),
            config,
            AiRuntime {
                secrets: secrets.clone() as Arc<dyn SecretStore>,
                transport: transport.clone() as Arc<dyn AiTransport>,
                local_probe: probe.clone() as Arc<dyn EndpointProbe>,
                cli: cli.clone() as Arc<dyn CliExecutor>,
            },
        )
        .expect("engine opens")
    }

    /// Opens the same SQLite database through a separate read handle.
    pub fn db(&self) -> Database {
        Database::open(&self.data_dir.join("duyarga.db"), "2026-12-22T00:00:00.000Z").unwrap()
    }

    pub fn ai_call(&self, id: &str) -> AiCallRow {
        let db = self.db();
        let guard = db.conn();
        let row = ai_repo::get_call(&guard, id).unwrap().expect("ai_call row exists");
        row
    }

    pub fn approval(&self, id: &str) -> ApprovalRow {
        let db = self.db();
        let guard = db.conn();
        let row = approvals::get(&guard, id).unwrap().expect("approval row exists");
        row
    }

    pub fn fix(&self, id: &str) -> FixRow {
        let db = self.db();
        let guard = db.conn();
        let row = fixes_repo::get(&guard, id).unwrap().expect("fix row exists");
        row
    }

    pub fn snapshot(&self, id: &str) -> SnapshotRow {
        let db = self.db();
        let guard = db.conn();
        let row = snapshots::get(&guard, id).unwrap().expect("snapshot row exists");
        row
    }
}

pub fn ok(resp: Response) -> Value {
    match resp {
        Response::Success { result, .. } => result,
        Response::Failure { error, .. } => panic!("expected success, got error: {error:?}"),
    }
}

pub fn err(resp: Response) -> ApiError {
    match resp {
        Response::Failure { error, .. } => error,
        other => panic!("expected error envelope, got: {other:?}"),
    }
}

pub fn grant_privacy(engine: &Engine) -> Value {
    ok(engine.call(
        "consents.grant",
        json!({
            "kind": "privacy_onboarding",
            "text_id": "privacy.v1",
            "text_version": "1.0",
            "text_sha256": SHA,
            "subject_label": "yerel kullanıcı"
        }),
    ))
}

/// Grants consent, selects the workspace and runs one passive scan.
pub fn setup_scanned(env: &TestEnv) -> (String, String) {
    grant_privacy(&env.engine);
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));
    let scan = ok(env.engine.call("scan.start", json!({ "kind": "passive" })));
    (
        scan["session_id"].as_str().unwrap().to_string(),
        scan["scan_id"].as_str().unwrap().to_string(),
    )
}

pub fn findings_list(engine: &Engine, session_id: &str) -> Vec<Value> {
    ok(engine.call(
        "findings.list",
        json!({ "session_id": session_id, "limit": 200 }),
    ))["items"]
        .as_array()
        .unwrap()
        .clone()
}

pub fn finding_by_rule(engine: &Engine, session_id: &str, rule_id: &str) -> Value {
    findings_list(engine, session_id)
        .into_iter()
        .find(|f| f["rule_id"] == rule_id)
        .unwrap_or_else(|| panic!("no finding with rule {rule_id}"))
}

pub fn connect_openai(env: &TestEnv) -> Value {
    // The default fake reply is "OK", which satisfies the tiny verification call.
    ok(env.engine.call(
        "ai.keySet",
        json!({ "provider": "openai", "api_key": OPENAI_KEY, "model": "gpt-4o-mini" }),
    ))
}

pub fn prepare_solve(engine: &Engine, finding_id: &str, client_request_id: Option<&str>) -> Value {
    let mut params = json!({ "finding_id": finding_id, "mode": "solve" });
    if let Some(cid) = client_request_id {
        params["client_request_id"] = json!(cid);
    }
    ok(engine.call("fix.prepareAi", params))
}

pub fn openai_fix(summary: &str, path: &str, find: &str, replace: &str) -> Value {
    json!({
        "summary": summary,
        "edits": [{ "path": path, "find": find, "replace": replace }]
    })
}

/// Recursively scans every byte of the data dir for a raw secret (must be absent).
pub fn data_dir_contains(data_dir: &Path, needle: &str) -> bool {
    fn walk(dir: &Path, needle: &str) -> bool {
        let Ok(entries) = fs::read_dir(dir) else { return false };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if walk(&path, needle) {
                    return true;
                }
            } else if let Ok(bytes) = fs::read(&path) {
                if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                    return true;
                }
            }
        }
        false
    }
    walk(data_dir, needle)
}
