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
use duyarga_active::rate::{Clock, Sleeper};
use duyarga_active::tls::{TlsError, TlsErrorKind, TlsInfo, TlsProber};
use duyarga_active::transport::{
    Resolver, ScopedTransport, TransportError, TransportRequest,
    TransportResponse,
};
use duyarga_active::{CancellationToken, Connectivity};
use duyarga_contract::event::Event;
use duyarga_contract::vocab::CliAgentId;
use duyarga_contract::{ApiError, EventSink, Response};
use duyarga_core::{ActiveRuntime, AiRuntime, Engine, EngineConfig, ForgeRuntime, PackageRuntime, TestRuntime};
use duyarga_forge::github::{
    ForgeClock, GitHubHttpRequest, GitHubHttpResponse, GitHubTransport, GitHubTransportError,
    GitHubTransportErrorKind,
};
use duyarga_forge::gitcli::{GitRunError, GitRunErrorKind, GitRunRequest, GitRunResult, GitRunner};
use duyarga_packages::inventory::DotnetProbe;
use duyarga_packages::registry::{RegistryError, RegistryErrorKind, RegistryFetcher};
use duyarga_packages::runner::{PackageProcessRunner, ProcessError, ProcessErrorKind, ProcessOutput};
use duyarga_knowledge::devtools::MemoryFetcher;
use duyarga_knowledge::feeds::RULE_PACK_CHANNEL_BASE_URL;
use duyarga_store::repos::{ai as ai_repo, approvals, fixes as fixes_repo, snapshots};
use duyarga_store::rows::{AiCallRow, ApprovalRow, FixRow, SnapshotRow};
use duyarga_store::Database;
use duyarga_testkit::dotnet::{
    DotnetRunRequest, DotnetRunResult, DotnetRunStatus, DotnetTestRunner,
};
use duyarga_testkit::model::{CancelToken, RunTotals, TestResultData};
use duyarga_testkit::sidecar::{
    E2eDiscovery, RunE2eRequest, RunnerClient, RunnerEvent, RunUnitOutcome, RunUnitRequest, SidecarHello,
    SidecarStatus, UnitDiscovery,
};
use duyarga_testkit::{TestkitError, TestkitErrorKind};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    stop_active: Mutex<Option<(Arc<Engine>, u32, bool)>>,
}

impl TestSink {
    /// When armed, the next `evt.scan.updated running` triggers `scan.cancel`
    /// for that scan (simulates the user cancelling the verification rescan).
    pub fn arm_cancel_rescan(&self, engine: Arc<Engine>) {
        *self.cancel_rescan.lock().unwrap() = Some(engine);
    }

    /// When armed, the first `evt.active.progress` with `requests_sent >= after`
    /// triggers `run.stop` for that run (simulates the user pressing Durdur).
    pub fn arm_stop_active(&self, engine: Arc<Engine>, after_requests: u32) {
        *self.stop_active.lock().unwrap() = Some((engine, after_requests, false));
    }

    /// Like `arm_stop_active` but triggers the global `runtime.stopAll`
    /// (top-bar Durdur / Ctrl+Shift+X).
    pub fn arm_stop_all_active(&self, engine: Arc<Engine>, after_requests: u32) {
        *self.stop_active.lock().unwrap() = Some((engine, after_requests, true));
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
        if let Event::ActiveProgress(progress) = event {
            let armed = self.stop_active.lock().unwrap().clone();
            if let Some((engine, after, all)) = armed {
                if progress.requests_sent >= after {
                    *self.stop_active.lock().unwrap() = None;
                    if all {
                        let _ = engine.call("runtime.stopAll", json!({}));
                    } else {
                        let _ = engine.call("run.stop", json!({ "run_id": progress.run_id }));
                    }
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

/// Fake active-test transport: records every scope-checked request and answers
/// through a per-test responder closure (no socket is ever opened).
pub struct FakeActiveTransport {
    responder: Mutex<Box<dyn Fn(&TransportRequest) -> Result<TransportResponse, TransportError> + Send + Sync>>,
    requests: Mutex<Vec<TransportRequest>>,
}

impl FakeActiveTransport {
    pub fn new() -> Self {
        Self {
            responder: Mutex::new(Box::new(|_| {
                Ok(TransportResponse {
                    status: 200,
                    headers: vec![("content-type".into(), "text/html".into())],
                    body: b"<html>ok</html>".to_vec(),
                    truncated: false,
                    duration_ms: 5,
                })
            })),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub fn set_responder(
        &self,
        responder: impl Fn(&TransportRequest) -> Result<TransportResponse, TransportError> + Send + Sync + 'static,
    ) {
        *self.responder.lock().unwrap() = Box::new(responder);
    }

    pub fn requests(&self) -> Vec<TransportRequest> {
        self.requests.lock().unwrap().clone()
    }

    pub fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    pub fn clear_requests(&self) {
        self.requests.lock().unwrap().clear();
    }
}

impl Default for FakeActiveTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl ScopedTransport for FakeActiveTransport {
    fn send(&self, request: &TransportRequest) -> Result<TransportResponse, TransportError> {
        self.requests.lock().unwrap().push(request.clone());
        let responder = self.responder.lock().unwrap();
        responder.as_ref()(request)
    }
}

pub struct FakeActiveResolver {
    map: Mutex<HashMap<String, Vec<IpAddr>>>,
    calls: Mutex<Vec<(String, u16)>>,
}

impl FakeActiveResolver {
    pub fn new() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn set(&self, host: &str, ip: &str) {
        self.map
            .lock()
            .unwrap()
            .insert(host.to_string(), vec![ip.parse().unwrap()]);
    }

    pub fn calls(&self) -> Vec<(String, u16)> {
        self.calls.lock().unwrap().clone()
    }
}

impl Default for FakeActiveResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl Resolver for FakeActiveResolver {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, duyarga_active::ActiveError> {
        self.calls.lock().unwrap().push((host.to_string(), port));
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(vec![ip]);
        }
        Ok(self
            .map
            .lock()
            .unwrap()
            .get(host)
            .cloned()
            .unwrap_or_else(|| vec!["203.0.113.30".parse().unwrap()]))
    }
}

#[derive(Clone)]
pub enum FakeTlsScript {
    Info(TlsInfo),
    Fail(TlsErrorKind, &'static str),
}

pub struct FakeTlsProber {
    script: Mutex<HashMap<String, FakeTlsScript>>,
    calls: Mutex<Vec<(String, u16, IpAddr)>>,
}

impl FakeTlsProber {
    pub fn new() -> Self {
        Self {
            script: Mutex::new(HashMap::new()),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn set(&self, host: &str, script: FakeTlsScript) {
        self.script.lock().unwrap().insert(host.to_string(), script);
    }

    pub fn calls(&self) -> Vec<(String, u16, IpAddr)> {
        self.calls.lock().unwrap().clone()
    }
}

impl Default for FakeTlsProber {
    fn default() -> Self {
        Self::new()
    }
}

impl TlsProber for FakeTlsProber {
    fn probe(&self, host: &str, port: u16, ip: IpAddr, _timeout_ms: u64) -> Result<TlsInfo, TlsError> {
        self.calls.lock().unwrap().push((host.to_string(), port, ip));
        match self.script.lock().unwrap().get(host).cloned() {
            Some(FakeTlsScript::Info(info)) => Ok(info),
            Some(FakeTlsScript::Fail(kind, msg)) => Err(TlsError::new(kind, msg)),
            None => Ok(TlsInfo {
                protocol_version: "TLSv1.3".into(),
                certificate_valid: true,
                certificate_not_after_unix: Some(1_900_000_000),
                handshake_ms: 5,
            }),
        }
    }
}

pub struct FakeActiveClock(AtomicU64);

impl FakeActiveClock {
    pub fn new(ms: u64) -> Self {
        Self(AtomicU64::new(ms))
    }
    pub fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

impl Clock for FakeActiveClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

pub struct FakeActiveSleeper {
    clock: Arc<FakeActiveClock>,
    slept: Mutex<Vec<u64>>,
}

impl FakeActiveSleeper {
    pub fn new(clock: Arc<FakeActiveClock>) -> Self {
        Self {
            clock,
            slept: Mutex::new(Vec::new()),
        }
    }
    pub fn slept(&self) -> Vec<u64> {
        self.slept.lock().unwrap().clone()
    }
}

impl Sleeper for FakeActiveSleeper {
    fn sleep_ms(&self, ms: u64, _cancel: &CancellationToken) {
        self.slept.lock().unwrap().push(ms);
        self.clock.0.fetch_add(ms, Ordering::SeqCst);
    }
}

pub struct FakeConnectivity(AtomicBool);

impl FakeConnectivity {
    pub fn new(online: bool) -> Self {
        Self(AtomicBool::new(online))
    }
    pub fn set(&self, online: bool) {
        self.0.store(online, Ordering::SeqCst);
    }
}

impl Connectivity for FakeConnectivity {
    fn is_online(&self) -> bool {
        self.0.load(Ordering::SeqCst)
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
    pub active_transport: Arc<FakeActiveTransport>,
    pub active_resolver: Arc<FakeActiveResolver>,
    pub active_tls: Arc<FakeTlsProber>,
    pub active_clock: Arc<FakeActiveClock>,
    pub active_sleeper: Arc<FakeActiveSleeper>,
    pub active_online: Arc<FakeConnectivity>,
    pub dotnet: Arc<FakeDotnetRunner>,
    pub sidecar: Arc<FakeSidecar>,
    pub registry: Arc<FakeRegistryFetcher>,
    pub process: Arc<FakePackageProcessRunner>,
    pub dotnet_probe: Arc<FakeDotnetProbe>,
    pub forge_transport: Arc<FakeGitHubTransport>,
    pub git: Arc<FakeGitRunner>,
    pub hybrid_git: Arc<HybridGitRunner>,
    pub forge_clock: Arc<FakeForgeClock>,
    pub forge_client_id: Mutex<Option<String>>,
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
        let probe_ai = Arc::new(FakeEndpointProbe::new());
        let cli = Arc::new(FakeCliExecutor::new());
        let active_transport = Arc::new(FakeActiveTransport::new());
        let active_resolver = Arc::new(FakeActiveResolver::new());
        let active_tls = Arc::new(FakeTlsProber::new());
        let active_clock = Arc::new(FakeActiveClock::new(1_800_000_000_000));
        let active_sleeper = Arc::new(FakeActiveSleeper::new(active_clock.clone()));
        let active_online = Arc::new(FakeConnectivity::new(true));
        let active_runtime = Arc::new(ActiveRuntime {
            resolver: active_resolver.clone(),
            transport: active_transport.clone(),
            tls: active_tls.clone(),
            clock: active_clock.clone(),
            sleeper: active_sleeper.clone(),
            connectivity: active_online.clone(),
        });
        let dotnet = Arc::new(FakeDotnetRunner::new());
        let sidecar = Arc::new(FakeSidecar::new());
        let test_runtime = Arc::new(TestRuntime {
            dotnet: dotnet.clone(),
            sidecar: sidecar.clone(),
        });
        let registry = Arc::new(FakeRegistryFetcher::new());
        let process = Arc::new(FakePackageProcessRunner::new());
        let probe = Arc::new(FakeDotnetProbe::new());
        let package_runtime = Arc::new(PackageRuntime {
            registry: registry.clone(),
            runner: process.clone(),
            probe: probe.clone(),
        });
        let forge_transport = Arc::new(FakeGitHubTransport::new());
        let git = Arc::new(FakeGitRunner::new());
        let hybrid_git = Arc::new(HybridGitRunner::new());
        let forge_clock = Arc::new(FakeForgeClock::new(1_800_000_000_000));
        let forge_runtime = Arc::new(ForgeRuntime {
            transport: forge_transport.clone(),
            git: git.clone(),
            secrets: secrets.clone() as Arc<dyn SecretStore>,
            client_id: None,
            clock: forge_clock.clone(),
        });
        let engine = Arc::new(Self::open_engine_with(
            &data_dir,
            &sink,
            &transport,
            &secrets,
            &probe_ai,
            &cli,
            active_runtime,
            test_runtime,
            package_runtime,
            forge_runtime,
        ));
        Self {
            data_dir,
            workspace,
            root,
            engine,
            sink,
            transport,
            secrets,
            probe: probe_ai,
            cli,
            active_transport,
            active_resolver,
            active_tls,
            active_clock,
            active_sleeper,
            active_online,
            dotnet,
            sidecar,
            registry,
            process,
            dotnet_probe: probe,
            forge_transport,
            git,
            hybrid_git,
            forge_clock,
            forge_client_id: Mutex::new(None),
        }
    }

    /// Client id used by the injected forge runtime after the next reopen.
    pub fn set_forge_client_id(&self, client_id: Option<&str>) {
        *self.forge_client_id.lock().unwrap() = client_id.map(|s| s.to_string());
    }

    /// Fresh ForgeRuntime sharing the same fakes (device flow client id from set_forge_client_id).
    pub fn forge_runtime(&self) -> Arc<ForgeRuntime> {
        Arc::new(ForgeRuntime {
            transport: self.forge_transport.clone(),
            git: self.git.clone(),
            secrets: self.secrets.clone() as Arc<dyn SecretStore>,
            client_id: self.forge_client_id.lock().unwrap().clone(),
            clock: self.forge_clock.clone(),
        })
    }

    /// Fresh `PackageRuntime` sharing the same fakes (for `reopen`).
    pub fn package_runtime(&self) -> Arc<PackageRuntime> {
        Arc::new(PackageRuntime {
            registry: self.registry.clone(),
            runner: self.process.clone(),
            probe: self.dotnet_probe.clone(),
        })
    }

    /// Re-opens the engine on the same data dir with the same fakes (simulates
    /// an application restart; startup recovery runs again).
    pub fn reopen(&self) -> Arc<Engine> {
        let active_runtime = Arc::new(ActiveRuntime {
            resolver: self.active_resolver.clone(),
            transport: self.active_transport.clone(),
            tls: self.active_tls.clone(),
            clock: self.active_clock.clone(),
            sleeper: self.active_sleeper.clone(),
            connectivity: self.active_online.clone(),
        });
        Arc::new(Self::open_engine_with(
            &self.data_dir,
            &self.sink,
            &self.transport,
            &self.secrets,
            &self.probe,
            &self.cli,
            active_runtime,
            self.test_runtime(),
            self.package_runtime(),
            self.forge_runtime(),
        ))
    }

    /// Re-opens the engine on the same data dir with an explicit forge runtime.
    pub fn reopen_with_runtime(&self, forge_runtime: Arc<ForgeRuntime>) -> Arc<Engine> {
        let active_runtime = Arc::new(ActiveRuntime {
            resolver: self.active_resolver.clone(),
            transport: self.active_transport.clone(),
            tls: self.active_tls.clone(),
            clock: self.active_clock.clone(),
            sleeper: self.active_sleeper.clone(),
            connectivity: self.active_online.clone(),
        });
        Arc::new(Self::open_engine_with(
            &self.data_dir,
            &self.sink,
            &self.transport,
            &self.secrets,
            &self.probe,
            &self.cli,
            active_runtime,
            self.test_runtime(),
            self.package_runtime(),
            forge_runtime,
        ))
    }

    /// Forge runtime that uses the REAL system git (temp local repos only;
    /// never push/network) with the scripted GitHub transport.
    pub fn real_git_runtime(&self) -> Arc<ForgeRuntime> {
        Arc::new(ForgeRuntime {
            transport: self.forge_transport.clone(),
            git: Arc::new(duyarga_forge::gitcli::SystemGitRunner),
            secrets: self.secrets.clone() as Arc<dyn SecretStore>,
            client_id: self.forge_client_id.lock().unwrap().clone(),
            clock: self.forge_clock.clone(),
        })
    }

    /// Re-opens the engine with the real system git runner (mechanics tests).
    pub fn reopen_with_real_git(&self) -> Arc<Engine> {
        self.reopen_with_runtime(self.real_git_runtime())
    }

    /// Forge runtime whose git runner delegates to the real `git` on the temp
    /// repo except `push`, which is intercepted and never sent anywhere.
    pub fn hybrid_git_runtime(&self) -> Arc<ForgeRuntime> {
        Arc::new(ForgeRuntime {
            transport: self.forge_transport.clone(),
            git: self.hybrid_git.clone(),
            secrets: self.secrets.clone() as Arc<dyn SecretStore>,
            client_id: self.forge_client_id.lock().unwrap().clone(),
            clock: self.forge_clock.clone(),
        })
    }

    /// Re-opens the engine with the hybrid git runner (real local git, intercepted push).
    pub fn reopen_with_hybrid_git(&self) -> Arc<Engine> {
        self.reopen_with_runtime(self.hybrid_git_runtime())
    }

    pub fn test_runtime(&self) -> Arc<TestRuntime> {
        Arc::new(TestRuntime {
            dotnet: self.dotnet.clone(),
            sidecar: self.sidecar.clone(),
        })
    }

    pub fn active_runtime(&self) -> Arc<ActiveRuntime> {
        Arc::new(ActiveRuntime {
            resolver: self.active_resolver.clone(),
            transport: self.active_transport.clone(),
            tls: self.active_tls.clone(),
            clock: self.active_clock.clone(),
            sleeper: self.active_sleeper.clone(),
            connectivity: self.active_online.clone(),
        })
    }

    pub fn open_engine(
        data_dir: &Path,
        sink: &Arc<TestSink>,
        transport: &Arc<FakeTransport>,
        secrets: &Arc<MemorySecretStore>,
    ) -> Engine {
        let probe = Arc::new(FakeEndpointProbe::new());
        let cli = Arc::new(FakeCliExecutor::new());
        let active_clock = Arc::new(FakeActiveClock::new(1_800_000_000_000));
        let active_runtime = Arc::new(ActiveRuntime {
            resolver: Arc::new(FakeActiveResolver::new()),
            transport: Arc::new(FakeActiveTransport::new()),
            tls: Arc::new(FakeTlsProber::new()),
            clock: active_clock.clone(),
            sleeper: Arc::new(FakeActiveSleeper::new(active_clock)),
            connectivity: Arc::new(FakeConnectivity::new(true)),
        });
        let test_runtime = Arc::new(TestRuntime {
            dotnet: Arc::new(FakeDotnetRunner::new()),
            sidecar: Arc::new(FakeSidecar::new()),
        });
        let package_runtime = Arc::new(PackageRuntime {
            registry: Arc::new(FakeRegistryFetcher::new()),
            runner: Arc::new(FakePackageProcessRunner::new()),
            probe: Arc::new(FakeDotnetProbe::new()),
        });
        let forge_runtime = Arc::new(ForgeRuntime {
            transport: Arc::new(FakeGitHubTransport::new()),
            git: Arc::new(FakeGitRunner::new()),
            secrets: secrets.clone() as Arc<dyn SecretStore>,
            client_id: None,
            clock: Arc::new(FakeForgeClock::new(1_800_000_000_000)),
        });
        Self::open_engine_with(
            data_dir,
            sink,
            transport,
            secrets,
            &probe,
            &cli,
            active_runtime,
            test_runtime,
            package_runtime,
            forge_runtime,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_engine_with(
        data_dir: &Path,
        sink: &Arc<TestSink>,
        transport: &Arc<FakeTransport>,
        secrets: &Arc<MemorySecretStore>,
        probe: &Arc<FakeEndpointProbe>,
        cli: &Arc<FakeCliExecutor>,
        active_runtime: Arc<ActiveRuntime>,
        test_runtime: Arc<TestRuntime>,
        package_runtime: Arc<PackageRuntime>,
        forge_runtime: Arc<ForgeRuntime>,
    ) -> Engine {
        let fetcher = Arc::new(MemoryFetcher::new());
        let config = EngineConfig {
            fetcher,
            rule_keys: vec![],
            channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
            started_at: Utc::now(),
        };
        Engine::open_with_forge_runtime(
            data_dir,
            sink.clone(),
            config,
            AiRuntime {
                secrets: secrets.clone() as Arc<dyn SecretStore>,
                transport: transport.clone() as Arc<dyn AiTransport>,
                local_probe: probe.clone() as Arc<dyn EndpointProbe>,
                cli: cli.clone() as Arc<dyn CliExecutor>,
            },
            active_runtime,
            test_runtime,
            package_runtime,
            forge_runtime,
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

    /// All fixes linked to a package update (`origin='ai_update_fix'`), oldest first.
    pub fn fix_list_for_update(&self, update_id: &str) -> Vec<FixRow> {
        let db = self.db();
        let guard = db.conn();
        fixes_repo::list_for_update(&guard, update_id).unwrap()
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

// ---------------------------------------------------------------------------
// #13/#15 test-execution fakes (no real dotnet / node / ng process runs)
// ---------------------------------------------------------------------------

/// Ergonomic constructor for one test result in core tests.
pub fn test_result(
    framework: duyarga_contract::vocab::TestFramework,
    test_key: &str,
    outcome: duyarga_contract::vocab::TestOutcome,
) -> TestResultData {
    TestResultData {
        test_key: test_key.to_string(),
        name: test_key.to_string(),
        framework,
        outcome,
        duration_ms: Some(5),
        failure_message: None,
        location_file: None,
        location_line: None,
        stack_trace: None,
        remaining_steps: None,
        screenshot_path: None,
        output_excerpt: None,
    }
}

pub fn completed_dotnet(results: Vec<TestResultData>) -> DotnetRunResult {
    let totals = RunTotals::from_results(&results);
    DotnetRunResult {
        status: DotnetRunStatus::Completed,
        results,
        totals,
        duration_ms: 25,
        error_code: None,
        error_message: None,
    }
}

pub fn completed_sidecar(results: Vec<TestResultData>) -> RunUnitOutcome {
    let totals = RunTotals::from_results(&results);
    RunUnitOutcome {
        status: SidecarStatus::Completed,
        build_ok: true,
        totals,
        results,
        error_code: None,
        error_message: None,
    }
}

/// Scripted reply of the fake .NET runner.
pub enum FakeDotnetReply {
    Result(DotnetRunResult),
    Error(TestkitError),
    /// Waits until the cancel token is set (or 10 s), then returns a cancelled
    /// outcome carrying the given completed results.
    BlockUntilCancelled(Vec<TestResultData>),
}

/// Fake `DotnetTestRunner`: records requests, answers from a script queue.
#[derive(Default)]
pub struct FakeDotnetRunner {
    replies: Mutex<VecDeque<FakeDotnetReply>>,
    requests: Mutex<Vec<DotnetRunRequest>>,
    available: AtomicBool,
}

impl FakeDotnetRunner {
    pub fn new() -> Self {
        Self {
            replies: Mutex::new(VecDeque::new()),
            requests: Mutex::new(Vec::new()),
            available: AtomicBool::new(true),
        }
    }
    pub fn push(&self, reply: FakeDotnetReply) {
        self.replies.lock().unwrap().push_back(reply);
    }
    pub fn set_available(&self, available: bool) {
        self.available.store(available, Ordering::SeqCst);
    }
    pub fn requests(&self) -> Vec<DotnetRunRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl DotnetTestRunner for FakeDotnetRunner {
    fn run(&self, request: &DotnetRunRequest, cancel: &CancelToken) -> Result<DotnetRunResult, TestkitError> {
        self.requests.lock().unwrap().push(request.clone());
        if !self.available.load(Ordering::SeqCst) {
            return Err(TestkitError::new(
                TestkitErrorKind::DotnetSdkNotFound,
                "The dotnet executable was not found on PATH (no .NET SDK available).",
            ));
        }
        let reply = self.replies.lock().unwrap().pop_front();
        match reply {
            None => Ok(completed_dotnet(Vec::new())),
            Some(FakeDotnetReply::Result(result)) => Ok(result),
            Some(FakeDotnetReply::Error(err)) => Err(err),
            Some(FakeDotnetReply::BlockUntilCancelled(completed)) => {
                let deadline = Instant::now() + Duration::from_secs(10);
                while !cancel.is_cancelled() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                }
                let totals = RunTotals::from_results(&completed);
                Ok(DotnetRunResult {
                    status: DotnetRunStatus::Cancelled,
                    results: completed,
                    totals,
                    duration_ms: 3,
                    error_code: None,
                    error_message: None,
                })
            }
        }
    }
}

/// Scripted reply of the fake Node sidecar.
pub enum FakeSidecarReply {
    Outcome(RunUnitOutcome),
    Error(TestkitError),
    /// Emits the progress counters first, then returns the outcome.
    ProgressThenOutcome { progress: Vec<(u32, u32, u32, u32, u32)>, outcome: RunUnitOutcome },
    /// Emits the initial zero progress, then blocks until the cancel token is
    /// set (or 10 s) and returns a cancelled outcome.
    BlockUntilCancelled,
}

/// Fake `RunnerClient`: records requests/cancels, answers from a script queue.
#[derive(Default)]
pub struct FakeSidecar {
    replies: Mutex<VecDeque<FakeSidecarReply>>,
    requests: Mutex<Vec<RunUnitRequest>>,
    cancelled: Mutex<Vec<String>>,
    hello: Mutex<Option<SidecarHello>>,
    discovery: Mutex<Option<UnitDiscovery>>,
    e2e_replies: Mutex<VecDeque<FakeSidecarReply>>,
    e2e_requests: Mutex<Vec<RunE2eRequest>>,
    e2e_discovery: Mutex<Option<E2eDiscovery>>,
    e2e_discoveries: AtomicU32,
}

impl FakeSidecar {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(&self, reply: FakeSidecarReply) {
        self.replies.lock().unwrap().push_back(reply);
    }
    pub fn requests(&self) -> Vec<RunUnitRequest> {
        self.requests.lock().unwrap().clone()
    }
    pub fn cancelled(&self) -> Vec<String> {
        self.cancelled.lock().unwrap().clone()
    }
    pub fn set_hello(&self, hello: SidecarHello) {
        *self.hello.lock().unwrap() = Some(hello);
    }
    pub fn set_discovery(&self, discovery: UnitDiscovery) {
        *self.discovery.lock().unwrap() = Some(discovery);
    }
    /// Queues one `runner.runE2e` reply (#17).
    pub fn push_e2e(&self, reply: FakeSidecarReply) {
        self.e2e_replies.lock().unwrap().push_back(reply);
    }
    pub fn e2e_requests(&self) -> Vec<RunE2eRequest> {
        self.e2e_requests.lock().unwrap().clone()
    }
    /// Scripts `runner.discoverE2e` (#17). The default is NO_PLAYWRIGHT.
    pub fn set_e2e_discovery(&self, discovery: E2eDiscovery) {
        *self.e2e_discovery.lock().unwrap() = Some(discovery);
    }
    pub fn e2e_discovery_calls(&self) -> u32 {
        self.e2e_discoveries.load(Ordering::SeqCst)
    }
}

impl RunnerClient for FakeSidecar {
    fn hello(&self) -> Result<SidecarHello, TestkitError> {
        Ok(self.hello.lock().unwrap().clone().unwrap_or(SidecarHello {
            protocol: 1,
            runner_version: "0.1.0".into(),
            playwright_version: None,
            node_version: "v22.0.0".into(),
            browsers: vec![],
        }))
    }

    fn discover_unit(&self, _workspace: &Path) -> Result<UnitDiscovery, TestkitError> {
        Ok(self.discovery.lock().unwrap().clone().unwrap_or(UnitDiscovery {
            supported: true,
            projects: vec![],
            runner: Some("vitest".into()),
            reason: None,
        }))
    }

    fn run_unit(
        &self,
        request: &RunUnitRequest,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(RunnerEvent),
    ) -> Result<RunUnitOutcome, TestkitError> {
        self.requests.lock().unwrap().push(request.clone());
        let reply = self.replies.lock().unwrap().pop_front();
        let run_id = request.run_id.clone();
        match reply {
            None => Ok(completed_sidecar(Vec::new())),
            Some(FakeSidecarReply::Outcome(outcome)) => Ok(outcome),
            Some(FakeSidecarReply::Error(err)) => Err(err),
            Some(FakeSidecarReply::ProgressThenOutcome { progress, outcome }) => {
                for (passed, failed, skipped, completed, total) in progress {
                    on_event(RunnerEvent::Progress {
                        run_id: run_id.clone(),
                        passed,
                        failed,
                        skipped,
                        completed,
                        total,
                    });
                }
                Ok(outcome)
            }
            Some(FakeSidecarReply::BlockUntilCancelled) => {
                on_event(RunnerEvent::Progress {
                    run_id: run_id.clone(),
                    passed: 0,
                    failed: 0,
                    skipped: 0,
                    completed: 0,
                    total: 0,
                });
                let deadline = Instant::now() + Duration::from_secs(10);
                while !cancel.is_cancelled() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Ok(RunUnitOutcome {
                    status: SidecarStatus::Cancelled,
                    build_ok: true,
                    totals: RunTotals::default(),
                    results: Vec::new(),
                    error_code: None,
                    error_message: None,
                })
            }
        }
    }

    fn cancel(&self, run_id: &str) -> Result<(), TestkitError> {
        self.cancelled.lock().unwrap().push(run_id.to_string());
        Ok(())
    }

    fn shutdown(&self) {}

    fn discover_e2e(&self, _workspace: &Path) -> Result<E2eDiscovery, TestkitError> {
        self.e2e_discoveries.fetch_add(1, Ordering::SeqCst);
        Ok(self.e2e_discovery.lock().unwrap().clone().unwrap_or(E2eDiscovery {
            supported: false,
            config_path: None,
            reason: Some("NO_PLAYWRIGHT".into()),
        }))
    }

    fn run_e2e(
        &self,
        request: &RunE2eRequest,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(RunnerEvent),
    ) -> Result<RunUnitOutcome, TestkitError> {
        self.e2e_requests.lock().unwrap().push(request.clone());
        let reply = self.e2e_replies.lock().unwrap().pop_front();
        let run_id = request.run_id.clone();
        match reply {
            None => Ok(completed_sidecar(Vec::new())),
            Some(FakeSidecarReply::Outcome(outcome)) => Ok(outcome),
            Some(FakeSidecarReply::Error(err)) => Err(err),
            Some(FakeSidecarReply::ProgressThenOutcome { progress, outcome }) => {
                for (passed, failed, skipped, completed, total) in progress {
                    on_event(RunnerEvent::Progress {
                        run_id: run_id.clone(),
                        passed,
                        failed,
                        skipped,
                        completed,
                        total,
                    });
                }
                Ok(outcome)
            }
            Some(FakeSidecarReply::BlockUntilCancelled) => {
                on_event(RunnerEvent::Progress {
                    run_id: run_id.clone(),
                    passed: 0,
                    failed: 0,
                    skipped: 0,
                    completed: 0,
                    total: 0,
                });
                let deadline = Instant::now() + Duration::from_secs(10);
                while !cancel.is_cancelled() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Ok(RunUnitOutcome {
                    status: SidecarStatus::Cancelled,
                    build_ok: true,
                    totals: RunTotals::default(),
                    results: Vec::new(),
                    error_code: None,
                    error_message: None,
                })
            }
        }
    }
}

// ---------------------------------------------------------------------------
// #18/#19 package fakes (registry, process runner)
// ---------------------------------------------------------------------------

/// Scripted registry lookup: `(ecosystem, name) -> latest version`.
#[derive(Default)]
pub struct FakeRegistryFetcher {
    latest: Mutex<HashMap<(String, String), Result<String, RegistryError>>>,
    calls: Mutex<Vec<(String, String)>>,
}

impl FakeRegistryFetcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_latest(&self, ecosystem: &str, name: &str, version: &str) {
        self.latest
            .lock()
            .unwrap()
            .insert((ecosystem.to_string(), name.to_string()), Ok(version.to_string()));
    }

    pub fn set_offline(&self, ecosystem: &str, name: &str) {
        self.latest.lock().unwrap().insert(
            (ecosystem.to_string(), name.to_string()),
            Err(RegistryError::new(RegistryErrorKind::Network, "offline (fake)")),
        );
    }

    pub fn calls(&self) -> Vec<(String, String)> {
        self.calls.lock().unwrap().clone()
    }
}

impl RegistryFetcher for FakeRegistryFetcher {
    fn latest_version(&self, ecosystem: &str, name: &str) -> Result<String, RegistryError> {
        self.calls.lock().unwrap().push((ecosystem.to_string(), name.to_string()));
        self.latest
            .lock()
            .unwrap()
            .get(&(ecosystem.to_string(), name.to_string()))
            .cloned()
            .unwrap_or_else(|| {
                Err(RegistryError::new(
                    RegistryErrorKind::Network,
                    "registry unreachable (fake default)",
                ))
            })
    }
}

/// One recorded `(program, args, cwd)` invocation of the package process runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessCall {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

/// Scripted `PackageProcessRunner`: matches on `(program, args)`, defaults to a
/// successful empty run; never spawns a real process.
#[derive(Default)]
pub struct FakePackageProcessRunner {
    replies: Mutex<HashMap<String, Result<ProcessOutput, ProcessError>>>,
    calls: Mutex<Vec<ProcessCall>>,
}

fn process_key(program: &str, args: &[String]) -> String {
    format!("{} {}", program, args.join(" "))
}

impl FakePackageProcessRunner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_reply(&self, program: &str, args: &[&str], reply: Result<ProcessOutput, ProcessError>) {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        self.replies
            .lock()
            .unwrap()
            .insert(process_key(program, &args), reply);
    }

    pub fn set_success(&self, program: &str, args: &[&str]) {
        self.set_reply(program, args, Ok(ok_output()));
    }

    pub fn clear_reply(&self, program: &str, args: &[&str]) {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        self.replies.lock().unwrap().remove(&process_key(program, &args));
    }

    pub fn set_failure(&self, program: &str, args: &[&str], stderr: &str) {
        self.set_reply(
            program,
            args,
            Ok(ProcessOutput {
                success: false,
                exit_code: Some(1),
                stdout: String::new(),
                stderr: stderr.to_string(),
            }),
        );
    }

    pub fn set_missing(&self, program: &str, args: &[&str]) {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        self.set_reply(
            program,
            &args.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
            Err(ProcessError::new(ProcessErrorKind::NotFound, format!("{program} not found"))),
        );
    }

    pub fn set_timeout(&self, program: &str, args: &[&str]) {
        self.set_reply(
            program,
            args,
            Err(ProcessError::new(ProcessErrorKind::Timeout, format!("{program} timed out"))),
        );
    }

    pub fn calls(&self) -> Vec<ProcessCall> {
        self.calls.lock().unwrap().clone()
    }

    pub fn call_keys(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| format!("{} {}", c.program, c.args.join(" ")))
            .collect()
    }

    pub fn clear(&self) {
        self.calls.lock().unwrap().clear();
    }
}

pub fn ok_output() -> ProcessOutput {
    ProcessOutput {
        success: true,
        exit_code: Some(0),
        stdout: String::new(),
        stderr: String::new(),
    }
}

impl PackageProcessRunner for FakePackageProcessRunner {
    fn run(
        &self,
        program: &str,
        args: &[String],
        cwd: &Path,
        _timeout_secs: u64,
    ) -> Result<ProcessOutput, ProcessError> {
        self.calls.lock().unwrap().push(ProcessCall {
            program: program.to_string(),
            args: args.to_vec(),
            cwd: cwd.to_path_buf(),
        });
        let key = process_key(program, args);
        match self.replies.lock().unwrap().get(&key) {
            Some(reply) => reply.clone(),
            None => Ok(ok_output()),
        }
    }
}
/// Mutable fake for the machine-level .NET probe (`dotnet --list-sdks` /
/// `--list-runtimes`); tests set the lines before refreshing an inventory.
#[derive(Default)]
pub struct FakeDotnetProbe {
    sdks: Mutex<Vec<String>>,
    runtimes: Mutex<Vec<String>>,
    error: Mutex<Option<String>>,
}

impl FakeDotnetProbe {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, sdks: &[&str], runtimes: &[&str]) {
        *self.sdks.lock().unwrap() = sdks.iter().map(|s| s.to_string()).collect();
        *self.runtimes.lock().unwrap() = runtimes.iter().map(|s| s.to_string()).collect();
        *self.error.lock().unwrap() = None;
    }

    pub fn set_error(&self, err: Option<&str>) {
        *self.error.lock().unwrap() = err.map(|s| s.to_string());
    }
}

impl DotnetProbe for FakeDotnetProbe {
    fn list_sdks(&self) -> Result<Vec<String>, String> {
        match self.error.lock().unwrap().clone() {
            Some(err) => Err(err),
            None => Ok(self.sdks.lock().unwrap().clone()),
        }
    }

    fn list_runtimes(&self) -> Result<Vec<String>, String> {
        match self.error.lock().unwrap().clone() {
            Some(err) => Err(err),
            None => Ok(self.runtimes.lock().unwrap().clone()),
        }
    }
}
// ---------------------------------------------------------------------------
// #21/#22/#23 forge fakes (GitHub transport, git runner, clock) + real-git helpers
// ---------------------------------------------------------------------------

/// Scripted GitHub transport: records every request and answers from a queue
/// (default: HTTP 200 `{}`). No socket is ever opened.
#[derive(Default)]
pub struct FakeGitHubTransport {
    replies: Mutex<VecDeque<Result<GitHubHttpResponse, GitHubTransportError>>>,
    requests: Mutex<Vec<GitHubHttpRequest>>,
}

impl FakeGitHubTransport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_json(&self, status: u16, body: Value) {
        self.replies.lock().unwrap().push_back(Ok(GitHubHttpResponse {
            status,
            body: serde_json::to_vec(&body).unwrap(),
        }));
    }

    pub fn push_raw(&self, status: u16, body: &str) {
        self.replies.lock().unwrap().push_back(Ok(GitHubHttpResponse {
            status,
            body: body.as_bytes().to_vec(),
        }));
    }

    pub fn push_error(&self, kind: GitHubTransportErrorKind, message: &str) {
        self.replies
            .lock()
            .unwrap()
            .push_back(Err(GitHubTransportError::new(kind, message)));
    }

    pub fn requests(&self) -> Vec<GitHubHttpRequest> {
        self.requests.lock().unwrap().clone()
    }

    pub fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    pub fn clear(&self) {
        self.requests.lock().unwrap().clear();
        self.replies.lock().unwrap().clear();
    }
}

impl GitHubTransport for FakeGitHubTransport {
    fn send(&self, request: &GitHubHttpRequest) -> Result<GitHubHttpResponse, GitHubTransportError> {
        self.requests.lock().unwrap().push(request.clone());
        match self.replies.lock().unwrap().pop_front() {
            Some(reply) => reply,
            None => Ok(GitHubHttpResponse {
                status: 200,
                body: b"{}".to_vec(),
            }),
        }
    }
}

/// Scripted git runner: records the exact argv/env/auth request and answers
/// from a queue (default: success with empty output). No process is spawned.
#[derive(Default)]
pub struct FakeGitRunner {
    replies: Mutex<VecDeque<Result<GitRunResult, GitRunError>>>,
    requests: Mutex<Vec<GitRunRequest>>,
}

impl FakeGitRunner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_ok(&self, stdout: &str) {
        self.push_result(GitRunResult {
            success: true,
            exit_code: Some(0),
            stdout: stdout.to_string(),
            stderr: String::new(),
            timed_out: false,
        });
    }

    pub fn push_result(&self, result: GitRunResult) {
        self.replies.lock().unwrap().push_back(Ok(result));
    }

    pub fn push_fail(&self, stdout: &str, stderr: &str, exit_code: i32) {
        self.push_result(GitRunResult {
            success: false,
            exit_code: Some(exit_code),
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            timed_out: false,
        });
    }

    pub fn push_error(&self, kind: GitRunErrorKind, message: &str) {
        self.replies
            .lock()
            .unwrap()
            .push_back(Err(GitRunError::new(kind, message)));
    }

    pub fn requests(&self) -> Vec<GitRunRequest> {
        self.requests.lock().unwrap().clone()
    }

    pub fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    pub fn clear(&self) {
        self.requests.lock().unwrap().clear();
        self.replies.lock().unwrap().clear();
    }
}

impl GitRunner for FakeGitRunner {
    fn run(&self, request: &GitRunRequest) -> Result<GitRunResult, GitRunError> {
        self.requests.lock().unwrap().push(request.clone());
        match self.replies.lock().unwrap().pop_front() {
            Some(reply) => reply,
            None => Ok(GitRunResult {
                success: true,
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
                timed_out: false,
            }),
        }
    }
}

/// Deterministic millisecond clock for device-flow interval/expiry tests.
pub struct FakeForgeClock(AtomicU64);

impl FakeForgeClock {
    pub fn new(ms: u64) -> Self {
        Self(AtomicU64::new(ms))
    }

    pub fn set(&self, ms: u64) {
        self.0.store(ms, Ordering::SeqCst);
    }

    pub fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }

    pub fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

impl ForgeClock for FakeForgeClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Runs a real `git` command on a temp directory with the fixed flags and
/// environment (no shell, never the project repository).
pub fn run_real_git(dir: &Path, args: &[&str]) -> String {
    let sub: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let request = GitRunRequest {
        workspace: dir.to_path_buf(),
        args: duyarga_forge::gitcli::build_git_args(dir, &sub),
        env: duyarga_forge::gitcli::git_env(),
        stdin: None,
        auth_token: None,
        timeout_secs: 30,
    };
    let result = duyarga_forge::gitcli::SystemGitRunner
        .run(&request)
        .expect("real git runs");
    assert!(
        result.success,
        "git {args:?} failed: stdout={} stderr={}",
        result.stdout, result.stderr
    );
    result.stdout.trim().to_string()
}

/// Initializes a fresh temp git repository with an initial commit on `main`.
pub fn init_git_repo(dir: &Path) {
    run_real_git(dir, &["init", "-q", "-b", "main"]);
    run_real_git(dir, &["config", "user.email", "test@duyarga.invalid"]);
    run_real_git(dir, &["config", "user.name", "Duyarga Test"]);
    run_real_git(dir, &["config", "commit.gpgsign", "false"]);
    run_real_git(dir, &["config", "core.autocrlf", "false"]);
}

/// Commits every file currently in the temp repo with a message (explicit
/// file list - git add -A / . are forbidden by the runner guard).
pub fn real_git_commit_all(dir: &Path, message: &str) {
    fn walk(base: &Path, cur: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(cur) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == ".git" {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else if let Ok(rel) = path.strip_prefix(base) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut files: Vec<String> = Vec::new();
    walk(dir, dir, &mut files);
    files.sort();
    let mut args: Vec<&str> = vec!["add", "--"];
    args.extend(files.iter().map(|s| s.as_str()));
    run_real_git(dir, &args);
    run_real_git(dir, &["commit", "-q", "-m", message]);
}


/// Test git runner: delegates every command to the REAL system `git` on the
/// temp repo EXCEPT `push`, which is recorded and answered from a script
/// (never sent to any remote).
pub struct HybridGitRunner {
    push_requests: Mutex<Vec<GitRunRequest>>,
    push_reply: Mutex<Option<Result<GitRunResult, GitRunError>>>,
}

impl Default for HybridGitRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl HybridGitRunner {
    pub fn new() -> Self {
        Self {
            push_requests: Mutex::new(Vec::new()),
            push_reply: Mutex::new(None),
        }
    }

    /// Scripts the next push answer (default: success with empty output).
    pub fn set_push_result(&self, result: Result<GitRunResult, GitRunError>) {
        *self.push_reply.lock().unwrap() = Some(result);
    }

    pub fn set_push_fail(&self, stdout: &str, stderr: &str, exit_code: i32) {
        self.set_push_result(Ok(GitRunResult {
            success: false,
            exit_code: Some(exit_code),
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            timed_out: false,
        }));
    }

    pub fn push_requests(&self) -> Vec<GitRunRequest> {
        self.push_requests.lock().unwrap().clone()
    }

    pub fn clear_push_requests(&self) {
        self.push_requests.lock().unwrap().clear();
    }
}

impl GitRunner for HybridGitRunner {
    fn run(&self, request: &GitRunRequest) -> Result<GitRunResult, GitRunError> {
        // S2-02: an approved push adds `-c core.hooksPath=<empty dir>` before
        // the subcommand; skip that extra config pair when locating the verb.
        let mut sub_index = 2 + duyarga_forge::gitcli::GIT_CONFIG_FLAGS.len();
        if request.args.get(sub_index).map(|s| s.as_str()) == Some("-c")
            && request
                .args
                .get(sub_index + 1)
                .map(|s| s.starts_with("core.hooksPath="))
                .unwrap_or(false)
        {
            sub_index += 2;
        }
        let sub = request
            .args
            .get(sub_index)
            .map(|s| s.as_str())
            .unwrap_or("");
        if sub == "push" {
            self.push_requests.lock().unwrap().push(request.clone());
            if let Some(reply) = self.push_reply.lock().unwrap().take() {
                return reply;
            }
            return Ok(GitRunResult {
                success: true,
                exit_code: Some(0),
                stdout: "Everything up-to-date\n".to_string(),
                stderr: String::new(),
                timed_out: false,
            });
        }
        duyarga_forge::gitcli::SystemGitRunner.run(request)
    }
}
