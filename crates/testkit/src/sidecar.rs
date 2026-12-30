//! Node sidecar client (protocol §5.7: JSON-RPC 2.0 over NDJSON stdio).
//!
//! The core spawns `node <runner.js> --workspace <abs> --run-dir <runs>/<run_id> --protocol 1`
//! for one run, sends `runner.hello` and `runner.runUnit`, forwards
//! `runner.progress` notifications and closes with `runner.shutdown`.
//! `runner.cancel` is written by another thread while `runUnit` is pending.
//! No port is opened: stdio only, the child runs with the user's rights.
//!
//! `RunnerClient` is the injectable seam (core tests inject a fake; no real
//! `node` runs in unit tests — the real sidecar is tested with `node --test`
//! in `packages/runner/test/`).

use crate::error::{TestkitError, TestkitErrorKind};
use crate::model::{truncate_chars, CancelToken, RunTotals, TestResultData};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Protocol version of the NDJSON JSON-RPC sidecar (architecture §5.7).
pub const SIDECAR_PROTOCOL: u32 = 1;
/// Grace period added on top of the run timeout before the client kills the sidecar.
pub const CLIENT_TIMEOUT_GRACE_MS: u64 = 15_000;
/// Seconds to wait for a cancelled run to answer before the sidecar is killed.
pub const CANCEL_GRACE_MS: u64 = 2_000;
/// Default Angular unit-test run timeout (10 minutes).
pub const DEFAULT_ANGULAR_TIMEOUT_MS: u64 = 600_000;

/// Result of `runner.hello`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarHello {
    pub protocol: u32,
    pub runner_version: String,
    /// Version of the resolved Playwright package (`null` when Playwright is not resolvable).
    pub playwright_version: Option<String>,
    pub node_version: String,
    /// `["chromium"]` when Playwright is resolvable, otherwise empty.
    pub browsers: Vec<String>,
}

/// Result of `runner.discoverE2e` (#17).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct E2eDiscovery {
    pub supported: bool,
    /// Workspace-relative Playwright config path (`playwright.config.ts`, ...) when supported.
    pub config_path: Option<String>,
    /// `NO_PLAYWRIGHT` | `NO_E2E_CONFIG` | `NO_E2E_TESTS` when unsupported.
    pub reason: Option<String>,
}

/// Parameters of `runner.runE2e` (#17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunE2eRequest {
    pub run_id: String,
    pub workspace: PathBuf,
    /// Workspace-relative Playwright config path (`playwright.config.ts`).
    pub config_path: String,
    /// Optional Playwright `--grep` pattern (1..=200 chars, validated by the core).
    pub filter: Option<String>,
    /// Optional base URL (accepted by the protocol; the config `use.baseURL` is authoritative).
    pub base_url: Option<String>,
    pub timeout_ms: u64,
    /// `<appdata>/runs/<run_id>` (report JSON, log, `shots/` and `test-results/` live here).
    pub run_dir: PathBuf,
}

/// `runner.runE2e` returns the same outcome shape as `runner.runUnit`.
pub type RunE2eOutcome = RunUnitOutcome;

/// Result of `runner.discoverUnit`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UnitDiscovery {
    pub supported: bool,
    pub projects: Vec<SidecarUnitProject>,
    pub runner: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarUnitProject {
    pub name: String,
    pub root: String,
}

/// Parameters of `runner.runUnit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunUnitRequest {
    pub run_id: String,
    pub workspace: PathBuf,
    pub project: String,
    pub filter: Option<String>,
    pub timeout_ms: u64,
    /// `<appdata>/runs/<run_id>` (sidecar logs go here).
    pub run_dir: PathBuf,
}

/// Notification forwarded from the sidecar while a run executes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerEvent {
    Progress {
        run_id: String,
        passed: u32,
        failed: u32,
        skipped: u32,
        completed: u32,
        total: u32,
    },
}

/// Terminal status of one Angular unit run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidecarStatus {
    Completed,
    BuildFailed,
    Cancelled,
    Failed,
    Crashed,
    RunnerMissing,
    Unsupported,
}

/// Outcome of one `runner.runUnit` call.
#[derive(Debug, Clone, PartialEq)]
pub struct RunUnitOutcome {
    pub status: SidecarStatus,
    pub build_ok: bool,
    pub totals: RunTotals,
    pub results: Vec<TestResultData>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

impl RunUnitOutcome {
    fn failed(status: SidecarStatus, error_code: &str, error_message: impl Into<String>) -> Self {
        Self {
            status,
            build_ok: false,
            totals: RunTotals::default(),
            results: Vec::new(),
            error_code: Some(error_code.to_string()),
            error_message: Some(truncate_chars(error_message.into().trim(), crate::model::MAX_MESSAGE_CHARS)),
        }
    }
}

/// Injectable sidecar client (core tests inject `FakeSidecar`).
pub trait RunnerClient: Send + Sync {
    fn hello(&self) -> Result<SidecarHello, TestkitError>;
    fn discover_unit(&self, workspace: &Path) -> Result<UnitDiscovery, TestkitError>;
    fn run_unit(
        &self,
        request: &RunUnitRequest,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(RunnerEvent),
    ) -> Result<RunUnitOutcome, TestkitError>;
    /// Asks a running sidecar to stop (`runner.cancel`); idempotent.
    fn cancel(&self, run_id: &str) -> Result<(), TestkitError>;
    fn shutdown(&self);
    /// File-based Playwright e2e discovery (`runner.discoverE2e`, #17). Never spawns Playwright.
    fn discover_e2e(&self, workspace: &Path) -> Result<E2eDiscovery, TestkitError>;
    /// Runs the workspace's Playwright e2e tests (`runner.runE2e`, #17).
    fn run_e2e(
        &self,
        request: &RunE2eRequest,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(RunnerEvent),
    ) -> Result<RunE2eOutcome, TestkitError>;
}

// ---------------------------------------------------------------------------
// NDJSON JSON-RPC framing (pure helpers, unit-tested with canned lines)
// ---------------------------------------------------------------------------

/// One NDJSON request line (`{"jsonrpc":"2.0","id":…,"method":…,"params":…}\n`).
pub fn request_line(id: u64, method: &str, params: &Value) -> String {
    let mut line = serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params,
    }))
    .unwrap_or_else(|_| "{}".to_string());
    line.push('\n');
    line
}

/// One NDJSON notification line (no `id`).
pub fn notification_line(method: &str, params: &Value) -> String {
    let mut line = serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": params,
    }))
    .unwrap_or_else(|_| "{}".to_string());
    line.push('\n');
    line
}

#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Response { id: u64, result: Result<Value, RpcError> },
    Notification { method: String, params: Value },
}

/// Parses one NDJSON line. Returns `None` for blank lines and `Some(Invalid)`
/// style `None` for lines that are not JSON-RPC objects (ignored as log noise).
pub fn parse_line(line: &str) -> Option<Incoming> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let value: Value = serde_json::from_str(trimmed).ok()?;
    let object = value.as_object()?;
    if object.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0") {
        return None;
    }
    if let Some(method) = object.get("method").and_then(|v| v.as_str()) {
        return Some(Incoming::Notification {
            method: method.to_string(),
            params: object.get("params").cloned().unwrap_or(Value::Null),
        });
    }
    let id = object.get("id").and_then(|v| v.as_u64())?;
    if let Some(error) = object.get("error") {
        let code = error.get("code").and_then(|v| v.as_i64()).unwrap_or(-32000);
        let message = error
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("sidecar error")
            .to_string();
        let reason = error
            .get("data")
            .and_then(|d| d.get("reason"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        return Some(Incoming::Response {
            id,
            result: Err(RpcError { code, message, reason }),
        });
    }
    Some(Incoming::Response {
        id,
        result: Ok(object.get("result").cloned().unwrap_or(Value::Null)),
    })
}

/// Maps a sidecar error `data.reason` to the run status and `error_code`
/// (architecture §5.7 lists `NOT_ANGULAR`, `UNSUPPORTED_RUNNER`,
/// `NPM_DEPS_MISSING`, `BROWSER_CRASH`, `TIMEOUT`; #17 adds the Playwright
/// reasons `NO_PLAYWRIGHT`, `NO_E2E_CONFIG`, `NO_E2E_TESTS`, `BROWSER_MISSING`,
/// `E2E_RUN_FAILED`).
pub fn map_error_reason(reason: Option<&str>, message: &str) -> (SidecarStatus, String, String) {
    let message = if message.trim().is_empty() {
        "The test runner reported an error.".to_string()
    } else {
        message.trim().to_string()
    };
    match reason.unwrap_or("") {
        "NOT_ANGULAR" => (SidecarStatus::Unsupported, "NOT_ANGULAR".to_string(), message),
        "UNSUPPORTED_RUNNER" => (SidecarStatus::Unsupported, "UNSUPPORTED_RUNNER".to_string(), message),
        "KARMA_UNSUPPORTED" => (SidecarStatus::Unsupported, "KARMA_UNSUPPORTED".to_string(), message),
        "NPM_DEPS_MISSING" => (SidecarStatus::RunnerMissing, "NPM_DEPS_MISSING".to_string(), message),
        "BROWSER_CRASH" => (SidecarStatus::Crashed, "BROWSER_CRASH".to_string(), message),
        "NO_PLAYWRIGHT" => (SidecarStatus::RunnerMissing, "PLAYWRIGHT_UNAVAILABLE".to_string(), message),
        "BROWSER_MISSING" => (SidecarStatus::RunnerMissing, "BROWSER_MISSING".to_string(), message),
        "NO_E2E_CONFIG" => (SidecarStatus::Unsupported, "NO_E2E_CONFIG".to_string(), message),
        "NO_E2E_TESTS" => (SidecarStatus::Failed, "NO_E2E_TESTS".to_string(), message),
        "E2E_RUN_FAILED" => (SidecarStatus::Failed, "E2E_RUN_FAILED".to_string(), message),
        "TIMEOUT" => (SidecarStatus::Failed, "TIMEOUT".to_string(), message),
        other if other.is_empty() => (SidecarStatus::Failed, "RUNNER_ERROR".to_string(), message),
        other => (SidecarStatus::Failed, other.to_string(), message),
    }
}

/// Maps the `runner.runUnit` result object to the terminal outcome.
pub fn map_run_result(result: &Value) -> RunUnitOutcome {
    map_run_result_for(result, duyarga_contract::vocab::TestFramework::Angular)
}

/// Maps the `runner.runE2e` result object to the terminal outcome (#17). The
/// protocol result shape is shared with `runner.runUnit`; only the framework
/// carried by each result differs (`angular_e2e`).
pub fn map_e2e_result(result: &Value) -> RunUnitOutcome {
    map_run_result_for(result, duyarga_contract::vocab::TestFramework::AngularE2e)
}

fn map_run_result_for(result: &Value, framework: duyarga_contract::vocab::TestFramework) -> RunUnitOutcome {
    let status = result.get("status").and_then(|v| v.as_str()).unwrap_or("");
    let build_ok = result.get("build_ok").and_then(|v| v.as_bool()).unwrap_or(true);
    let results = crate::vitest::map_protocol_results_for(result.get("results").unwrap_or(&Value::Null), framework);
    let totals = RunTotals::from_results(&results);
    let error_message = result
        .get("error_message")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| truncate_chars(s, crate::model::MAX_MESSAGE_CHARS));
    match status {
        "cancelled" => RunUnitOutcome {
            status: SidecarStatus::Cancelled,
            build_ok,
            totals,
            results,
            error_code: None,
            error_message: None,
        },
        _ if !build_ok => RunUnitOutcome {
            status: SidecarStatus::BuildFailed,
            build_ok: false,
            totals: RunTotals::default(),
            results: Vec::new(),
            error_code: Some("BUILD_FAILED".to_string()),
            error_message: Some(error_message.unwrap_or_else(|| "The Angular test build failed.".to_string())),
        },
        "completed" => RunUnitOutcome {
            status: SidecarStatus::Completed,
            build_ok: true,
            totals,
            results,
            error_code: None,
            error_message: None,
        },
        _ => RunUnitOutcome::failed(
            SidecarStatus::Failed,
            "RUNNER_ERROR",
            error_message.unwrap_or_else(|| format!("Unexpected sidecar run status '{status}'.")),
        ),
    }
}

/// Strips a Windows verbatim (`\\?\`) path prefix so the path can be handed to
/// `node` (BUG-R9-01: Node 22 cannot load `\\?\D:\...\runner.js` as a script
/// and fails with `EISDIR: lstat 'D:'`). `\\?\D:\a` becomes `D:\a` and
/// `\\?\UNC\srv\share\a` becomes `\\srv\share\a`; every other string is
/// returned unchanged. Pure string helper; callers apply it on Windows only
/// (see `node_usable_path`).
pub fn strip_verbatim_path(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        if !rest.is_empty() {
            return format!(r"\\{rest}");
        }
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        if !rest.is_empty() {
            return rest.to_string();
        }
    }
    raw.to_string()
}

/// Windows `canonicalize()` returns a verbatim path (`\\?\D:\...`); strip the
/// prefix before the path is passed to `node` as an argument. No-op elsewhere.
fn node_usable_path(path: PathBuf) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(strip_verbatim_path(&path.to_string_lossy()))
    } else {
        path
    }
}

/// Linux FHS resource directory where Tauri's `bundle.resources`
/// (`./bundle/runner/` -> `runner/`) places the sidecar: `/usr/lib/Duyarga/runner/runner.js`.
pub const LINUX_RUNNER_LIB_ROOT: &str = "/usr/lib";
/// Product directory under the Linux library root.
pub const LINUX_RUNNER_PRODUCT_DIR: &str = "Duyarga";

/// Resolves `runner.js` in this order:
/// 1. `DUYARGA_RUNNER_PATH` (a set-but-missing override is an explicit error);
/// 2. development layout `<exe_dir>/../../packages/runner/runner.js`;
/// 3. packaged layout next to the executable `<exe_dir>/runner/runner.js`
///    (Windows installer `$INSTDIR\runner\`, Linux `/usr/bin/runner/`);
/// 4. macOS app bundle `<exe_dir>/../Resources/runner/runner.js`
///    (`Contents/MacOS/duyarga` -> `Contents/Resources/runner/runner.js`);
/// 5. Linux FHS resource layout `/usr/lib/Duyarga/runner/runner.js`;
/// 6. relative sibling `<exe_dir>/../lib/Duyarga/runner/runner.js`
///    (`/usr/bin/duyarga` -> `/usr/lib/Duyarga/runner/runner.js`).
/// Every returned path is node-loadable: on Windows the verbatim prefix that
/// `canonicalize()` produces is stripped (BUG-R9-01).
pub fn resolve_runner_path(exe_dir: &Path, env_override: Option<&Path>) -> Result<PathBuf, TestkitError> {
    resolve_runner_path_in(exe_dir, env_override, Path::new(LINUX_RUNNER_LIB_ROOT))
}

/// Testable core of [`resolve_runner_path`]: `linux_lib_root` is `/usr/lib` in
/// production and a temporary directory in tests, so every candidate -
/// including the absolute Linux resource path - can be exercised with a fake
/// directory tree without a real executable.
pub fn resolve_runner_path_in(
    exe_dir: &Path,
    env_override: Option<&Path>,
    linux_lib_root: &Path,
) -> Result<PathBuf, TestkitError> {
    if let Some(path) = env_override {
        if path.is_file() {
            return Ok(node_usable_path(path.to_path_buf()));
        }
        return Err(TestkitError::new(
            TestkitErrorKind::RunnerMissing,
            format!("DUYARGA_RUNNER_PATH points to a missing file: {}", path.display()),
        ));
    }
    let candidates: Vec<PathBuf> = vec![
        // Development layout: <exe_dir>/../../packages/runner/runner.js.
        exe_dir.join("..").join("..").join("packages").join("runner").join("runner.js"),
        // Packaged layout next to the executable: <exe_dir>/runner/runner.js.
        exe_dir.join("runner").join("runner.js"),
        // macOS .app bundle: Contents/MacOS -> Contents/Resources/runner/runner.js.
        exe_dir.join("..").join("Resources").join("runner").join("runner.js"),
        // Linux FHS resource layout: /usr/lib/Duyarga/runner/runner.js.
        linux_lib_root
            .join(LINUX_RUNNER_PRODUCT_DIR)
            .join("runner")
            .join("runner.js"),
        // Sibling of a /usr/bin executable: ../lib/Duyarga/runner/runner.js.
        exe_dir
            .join("..")
            .join("lib")
            .join(LINUX_RUNNER_PRODUCT_DIR)
            .join("runner")
            .join("runner.js"),
    ];
    for candidate in candidates {
        if candidate.is_file() {
            return Ok(node_usable_path(candidate.canonicalize().unwrap_or(candidate)));
        }
    }
    Err(TestkitError::new(
        TestkitErrorKind::RunnerMissing,
        "The test runner sidecar entry (packages/runner/runner.js) was not found next to the executable.",
    ))
}

/// Parses a `runner.hello` result object (protocol §5.7).
pub fn parse_hello(value: &Value) -> SidecarHello {
    let browsers = value
        .get("browsers")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|b| b.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    SidecarHello {
        protocol: value.get("protocol").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        runner_version: value
            .get("runner_version")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        playwright_version: value
            .get("playwright_version")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        node_version: value.get("node_version").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        browsers,
    }
}

/// Parses a `runner.discoverE2e` result object (#17).
pub fn parse_e2e_discovery(value: &Value) -> E2eDiscovery {
    E2eDiscovery {
        supported: value.get("supported").and_then(|v| v.as_bool()).unwrap_or(false),
        config_path: value.get("config_path").and_then(|v| v.as_str()).map(|s| s.to_string()),
        reason: value.get("reason").and_then(|v| v.as_str()).map(|s| s.to_string()),
    }
}

/// Locates the `node` executable on PATH.
pub fn locate_node() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidates: Vec<PathBuf> = if cfg!(windows) {
            vec![dir.join("node.exe"), dir.join("node.cmd")]
        } else {
            vec![dir.join("node")]
        };
        for candidate in candidates {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Production client: spawns the real Node sidecar
// ---------------------------------------------------------------------------

struct ActiveSidecar {
    run_id: String,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
}

/// Production `RunnerClient`: one Node process per call, NDJSON over stdio.
pub struct NodeRunnerClient {
    active: Mutex<Option<ActiveSidecar>>,
    runner_path: Mutex<Option<PathBuf>>,
}

impl Default for NodeRunnerClient {
    fn default() -> Self {
        Self::new()
    }
}

impl NodeRunnerClient {
    pub fn new() -> Self {
        Self {
            active: Mutex::new(None),
            runner_path: Mutex::new(None),
        }
    }

    fn resolve(&self) -> Result<(PathBuf, PathBuf), TestkitError> {
        let Some(node) = locate_node() else {
            return Err(TestkitError::new(
                TestkitErrorKind::NodeNotFound,
                "The node executable was not found on PATH.",
            ));
        };
        let cached = self.runner_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(path) = cached {
            if path.is_file() {
                return Ok((node, path));
            }
        }
        let exe_dir = std::env::current_exe()
            .map_err(|e| TestkitError::new(TestkitErrorKind::RunnerMissing, format!("cannot locate the executable: {e}")))?
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let env_override = std::env::var_os("DUYARGA_RUNNER_PATH").map(PathBuf::from);
        let path = resolve_runner_path(&exe_dir, env_override.as_deref())?;
        *self.runner_path.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.clone());
        Ok((node, path))
    }

    /// One request/response exchange on a fresh sidecar process.
    fn exchange(
        &self,
        workspace: &Path,
        run_dir: Option<&Path>,
        method: &str,
        params: Value,
        cancel: Option<(&CancelToken, &str)>,
        mut on_event: impl FnMut(RunnerEvent),
        timeout_ceiling_ms: u64,
    ) -> Result<Value, SidecarCallError> {
        let (node, runner_js) = self.resolve().map_err(SidecarCallError::Start)?;
        let _ = std::fs::create_dir_all(run_dir.unwrap_or(workspace));
        let mut command = Command::new(&node);
        command
            .arg(&runner_js)
            .arg("--workspace")
            .arg(workspace)
            .arg("--run-dir")
            .arg(run_dir.unwrap_or(workspace))
            .arg("--protocol")
            .arg(SIDECAR_PROTOCOL.to_string())
            .current_dir(workspace)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // Clean environment: the sidecar never needs NODE_OPTIONS from the parent.
        for key in ["NODE_OPTIONS"] {
            command.env_remove(key);
        }
        let mut child = command.spawn().map_err(|e| {
            SidecarCallError::Start(TestkitError::new(
                TestkitErrorKind::SpawnFailed,
                format!("could not start the node sidecar: {e}"),
            ))
        })?;
        let stdin = Arc::new(Mutex::new(child.stdin.take()));
        let stdout = child.stdout.take();
        let (tx, rx) = mpsc::channel::<String>();
        let reader = std::thread::spawn(move || {
            if let Some(pipe) = stdout {
                let reader = BufReader::new(pipe);
                for line in reader.lines() {
                    match line {
                        Ok(line) => {
                            if tx.send(line).is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
        });
        let write_line = |line: &str| -> bool {
            let mut guard = stdin.lock().unwrap_or_else(|e| e.into_inner());
            match guard.as_mut() {
                Some(pipe) => pipe.write_all(line.as_bytes()).is_ok() && pipe.flush().is_ok(),
                None => false,
            }
        };
        // hello handshake
        if !write_line(&request_line(1, "runner.hello", &json!({ "protocol": SIDECAR_PROTOCOL }))) {
            terminate_child(&mut child);
            return Err(SidecarCallError::Crashed("the sidecar closed its input".to_string()));
        }
        let hello_deadline = Instant::now() + Duration::from_secs(15);
        let mut hello_done = false;
        while !hello_done {
            let remaining = hello_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                terminate_child(&mut child);
                return Err(SidecarCallError::Crashed("the sidecar did not answer runner.hello".to_string()));
            }
            match rx.recv_timeout(remaining.min(Duration::from_millis(50))) {
                Ok(line) => match parse_line(&line) {
                    Some(Incoming::Response { id: 1, result: Ok(value) }) => {
                        let protocol = value.get("protocol").and_then(|v| v.as_u64()).unwrap_or(0);
                        if protocol != SIDECAR_PROTOCOL as u64 {
                            terminate_child(&mut child);
                            return Err(SidecarCallError::Crashed(format!(
                                "sidecar protocol mismatch: expected {SIDECAR_PROTOCOL}, got {protocol}"
                            )));
                        }
                        hello_done = true;
                    }
                    Some(Incoming::Response { id: 1, result: Err(err) }) => {
                        terminate_child(&mut child);
                        return Err(SidecarCallError::Rpc(err));
                    }
                    _ => {}
                },
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    terminate_child(&mut child);
                    return Err(SidecarCallError::Crashed("the sidecar exited during the handshake".to_string()));
                }
            }
        }
        if let Some((_, run_id)) = cancel {
            *self.active.lock().unwrap_or_else(|e| e.into_inner()) = Some(ActiveSidecar {
                run_id: run_id.to_string(),
                stdin: stdin.clone(),
            });
        }
        // The actual request
        if !write_line(&request_line(2, method, &params)) {
            self.clear_active();
            terminate_child(&mut child);
            return Err(SidecarCallError::Crashed("the sidecar closed its input".to_string()));
        }
        let started = Instant::now();
        let ceiling = Duration::from_millis(timeout_ceiling_ms);
        let mut cancel_sent_at: Option<Instant> = None;
        let outcome: Result<Value, SidecarCallError> = loop {
            if let Some((token, run_id)) = cancel {
                if token.is_cancelled() && cancel_sent_at.is_none() {
                    let _ = write_line(&notification_line("runner.cancel", &json!({ "run_id": run_id })));
                    cancel_sent_at = Some(Instant::now());
                }
            }
            if let Some(sent) = cancel_sent_at {
                if sent.elapsed() >= Duration::from_millis(CANCEL_GRACE_MS) {
                    break Err(SidecarCallError::Cancelled);
                }
            }
            if started.elapsed() >= ceiling {
                break Err(SidecarCallError::TimedOut);
            }
            match rx.recv_timeout(Duration::from_millis(25)) {
                Ok(line) => match parse_line(&line) {
                    Some(Incoming::Response { id: 2, result }) => match result {
                        Ok(value) => break Ok(value),
                        Err(err) => break Err(SidecarCallError::Rpc(err)),
                    },
                    Some(Incoming::Notification { method, params }) => {
                        if method == "runner.progress" {
                            let get = |key: &str| params.get(key).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                            on_event(RunnerEvent::Progress {
                                run_id: params
                                    .get("run_id")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                passed: get("passed"),
                                failed: get("failed"),
                                skipped: get("skipped"),
                                completed: get("completed"),
                                total: get("total"),
                            });
                        }
                    }
                    _ => {}
                },
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    break Err(SidecarCallError::Crashed("the sidecar exited before answering".to_string()));
                }
            }
        };
        self.clear_active();
        let _ = write_line(&request_line(3, "runner.shutdown", &json!({})));
        {
            let mut guard = stdin.lock().unwrap_or_else(|e| e.into_inner());
            *guard = None;
        }
        let _ = reader.join();
        terminate_child(&mut child);
        outcome
    }

    fn clear_active(&self) {
        *self.active.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

enum SidecarCallError {
    Start(TestkitError),
    Rpc(RpcError),
    Crashed(String),
    Cancelled,
    TimedOut,
}

fn terminate_child(child: &mut Child) {
    crate::dotnet::terminate_process_tree(child);
}

impl RunnerClient for NodeRunnerClient {
    fn hello(&self) -> Result<SidecarHello, TestkitError> {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let value = self
            .exchange(&cwd, None, "runner.hello", json!({ "protocol": SIDECAR_PROTOCOL }), None, |_| {}, 15_000)
            .map_err(|e| map_exchange_error(e, "sidecar hello timed out"))?;
        Ok(parse_hello(&value))
    }

    fn discover_unit(&self, workspace: &Path) -> Result<UnitDiscovery, TestkitError> {
        let value = self
            .exchange(
                workspace,
                None,
                "runner.discoverUnit",
                json!({ "workspace": workspace.to_string_lossy() }),
                None,
                |_| {},
                30_000,
            )
            .map_err(|e| map_exchange_error(e, "sidecar discovery timed out"))?;
        let mut discovery = UnitDiscovery {
            supported: value.get("supported").and_then(|v| v.as_bool()).unwrap_or(false),
            runner: value.get("runner").and_then(|v| v.as_str()).map(|s| s.to_string()),
            reason: value.get("reason").and_then(|v| v.as_str()).map(|s| s.to_string()),
            projects: Vec::new(),
        };
        if let Some(projects) = value.get("projects").and_then(|v| v.as_array()) {
            for project in projects {
                let name = project.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if name.is_empty() {
                    continue;
                }
                discovery.projects.push(SidecarUnitProject {
                    name,
                    root: project.get("root").and_then(|v| v.as_str()).unwrap_or(".").to_string(),
                });
            }
        }
        Ok(discovery)
    }

    fn discover_e2e(&self, workspace: &Path) -> Result<E2eDiscovery, TestkitError> {
        let value = self
            .exchange(
                workspace,
                None,
                "runner.discoverE2e",
                json!({ "workspace": workspace.to_string_lossy() }),
                None,
                |_| {},
                30_000,
            )
            .map_err(|e| map_exchange_error(e, "sidecar e2e discovery timed out"))?;
        Ok(parse_e2e_discovery(&value))
    }

    fn run_unit(
        &self,
        request: &RunUnitRequest,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(RunnerEvent),
    ) -> Result<RunUnitOutcome, TestkitError> {
        let params = json!({
            "run_id": request.run_id,
            "workspace": request.workspace.to_string_lossy(),
            "project": request.project,
            "filter": request.filter.as_ref().map(|f| json!({ "test_key": f })),
            "timeout_ms": request.timeout_ms,
        });
        let ceiling = request.timeout_ms.saturating_add(CLIENT_TIMEOUT_GRACE_MS);
        let outcome = self.exchange(
            &request.workspace,
            Some(&request.run_dir),
            "runner.runUnit",
            params,
            Some((cancel, &request.run_id)),
            |event| on_event(event),
            ceiling,
        );
        finish_sidecar_call(
            outcome,
            format!("The Angular test run exceeded its {} ms time limit.", request.timeout_ms),
            map_run_result,
        )
    }

    fn run_e2e(
        &self,
        request: &RunE2eRequest,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(RunnerEvent),
    ) -> Result<RunE2eOutcome, TestkitError> {
        let params = json!({
            "run_id": request.run_id,
            "workspace": request.workspace.to_string_lossy(),
            "config_path": request.config_path,
            "filter": request.filter.as_ref().map(|grep| json!({ "grep": grep })),
            "base_url": request.base_url,
            "timeout_ms": request.timeout_ms,
        });
        let ceiling = request.timeout_ms.saturating_add(CLIENT_TIMEOUT_GRACE_MS);
        let outcome = self.exchange(
            &request.workspace,
            Some(&request.run_dir),
            "runner.runE2e",
            params,
            Some((cancel, &request.run_id)),
            |event| on_event(event),
            ceiling,
        );
        finish_sidecar_call(
            outcome,
            format!("The Playwright e2e run exceeded its {} ms time limit.", request.timeout_ms),
            map_e2e_result,
        )
    }

    fn cancel(&self, run_id: &str) -> Result<(), TestkitError> {
        let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(active) = guard.as_ref() {
            if active.run_id == run_id {
                let line = notification_line("runner.cancel", &json!({ "run_id": run_id }));
                let mut stdin = active.stdin.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(pipe) = stdin.as_mut() {
                    let _ = pipe.write_all(line.as_bytes());
                    let _ = pipe.flush();
                }
            }
        }
        Ok(())
    }

    fn shutdown(&self) {
        self.clear_active();
    }
}

fn map_exchange_error(error: SidecarCallError, timeout_message: &str) -> TestkitError {
    match error {
        SidecarCallError::Start(err) => err,
        SidecarCallError::Rpc(err) => TestkitError::new(TestkitErrorKind::SidecarError, err.message),
        SidecarCallError::Crashed(msg) => TestkitError::new(TestkitErrorKind::SidecarCrashed, msg),
        SidecarCallError::Cancelled => TestkitError::new(TestkitErrorKind::SidecarCrashed, "cancelled"),
        SidecarCallError::TimedOut => TestkitError::new(TestkitErrorKind::Timeout, timeout_message),
    }
}

fn finish_sidecar_call(
    outcome: Result<Value, SidecarCallError>,
    timeout_message: String,
    map_ok: impl FnOnce(&Value) -> RunUnitOutcome,
) -> Result<RunUnitOutcome, TestkitError> {
    match outcome {
        Ok(value) => Ok(map_ok(&value)),
        Err(SidecarCallError::Start(err)) => Err(err),
        Err(SidecarCallError::Rpc(err)) => {
            let (status, code, message) = map_error_reason(err.reason.as_deref(), &err.message);
            Ok(RunUnitOutcome::failed(status, &code, message))
        }
        Err(SidecarCallError::Cancelled) => Ok(RunUnitOutcome {
            status: SidecarStatus::Cancelled,
            build_ok: true,
            totals: RunTotals::default(),
            results: Vec::new(),
            error_code: None,
            error_message: None,
        }),
        Err(SidecarCallError::TimedOut) => {
            Ok(RunUnitOutcome::failed(SidecarStatus::Failed, "TIMEOUT", timeout_message))
        }
        Err(SidecarCallError::Crashed(message)) => {
            Ok(RunUnitOutcome::failed(SidecarStatus::Crashed, "RUNNER_CRASHED", message))
        }
    }
}
