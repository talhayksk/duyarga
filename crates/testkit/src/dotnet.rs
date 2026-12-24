//! .NET existing-test discovery and `dotnet test` execution (#13, architecture §6.4).
//!
//! - Discovery is file-based: `*.csproj` files that reference
//!   `Microsoft.NET.Test.Sdk` / `xunit` / `nunit` / `MSTest.TestFramework` or set
//!   `<IsTestProject>true</IsTestProject>`.
//! - Run: direct spawn (no shell) of
//!   `dotnet test <target> --logger "trx;LogFileName=<run_id>.trx" --results-directory <runs>/<run_id> --nologo -v minimal`
//!   with the workspace as working directory, a cleaned environment (inherited
//!   `DOTNET_*` variables removed, telemetry opt-out set), a timeout and
//!   cooperative cancellation. The process tree is terminated on cancel/timeout
//!   (Windows: `taskkill /PID <pid> /T /F`; Unix: direct child kill — documented
//!   limitation because a process group would need `unsafe`/`libc`).
//! - Output: every `*.trx` file under the results directory is parsed (a
//!   solution-level run writes one TRX per test project); build errors
//!   (`error CS####`) become `build_failed`.

use crate::error::{TestkitError, TestkitErrorKind};
use crate::model::{CancelToken, RunTotals, TestResultData};
use crate::trx::{format_build_errors, parse_build_errors, parse_trx, BuildError};
use duyarga_contract::vocab::TestRunner;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Maximum bytes captured per output stream (the rest is drained and dropped).
pub const MAX_CAPTURE_BYTES: usize = 2 * 1024 * 1024;
/// Directories never walked during discovery (build outputs, dependencies, VCS).
const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "bin",
    "obj",
    "dist",
    ".angular",
    "TestResults",
    "coverage",
];
/// Default timeout of a `dotnet test` run (10 minutes).
pub const DEFAULT_DOTNET_TIMEOUT_MS: u64 = 600_000;

/// One discovered .NET test project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DotnetTestProject {
    /// Project file stem (`Siparis.Tests`).
    pub name: String,
    /// Workspace-relative `.csproj` path with `/` separators.
    pub rel_path: String,
    pub runner: TestRunner,
}

/// File-based discovery result of one workspace.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DotnetDiscovery {
    /// Number of `*.csproj` files seen (test and non-test).
    pub csproj_count: usize,
    /// Test projects sorted by `rel_path`.
    pub test_projects: Vec<DotnetTestProject>,
    /// Workspace-relative `.sln` path (root or first found, sorted) when present.
    pub solution: Option<String>,
}

fn rel_path_string(path: &Path, workspace: &Path) -> String {
    let rel = path.strip_prefix(workspace).unwrap_or(path);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("/")
}

/// Walks `dir` for `*.csproj` / `*.sln` files, skipping build/VCS directories.
fn walk_projects(dir: &Path, workspace: &Path, out: &mut Vec<PathBuf>, solutions: &mut Vec<PathBuf>, depth: usize) {
    if depth > 12 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if path.is_dir() {
            if SKIP_DIRS.iter().any(|s| s.eq_ignore_ascii_case(&name)) || name.starts_with('.') {
                continue;
            }
            walk_projects(&path, workspace, out, solutions, depth + 1);
        } else if path.is_file() {
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".csproj") {
                let _ = workspace;
                out.push(path);
            } else if lower.ends_with(".sln") {
                solutions.push(path);
            }
        }
    }
}

/// Infers the test framework from the project file text (test SDK or a
/// test-framework package reference). Returns `None` when this is not a test project.
pub fn infer_dotnet_runner(csproj_text: &str) -> Option<TestRunner> {
    let lower = csproj_text.to_ascii_lowercase();
    let is_test_flag = lower.contains("<istestproject>true</istestproject>");
    let has_sdk = lower.contains("microsoft.net.test.sdk");
    let has_xunit = lower.contains("xunit");
    let has_nunit = lower.contains("nunit");
    let has_mstest = lower.contains("mstest.testframework")
        || lower.contains("mstest.testadapter")
        || lower.contains("microsoft.visualstudio.testtools.unittesting")
        || lower.contains("<enablemstestrunner>true</enablemstestrunner>");
    if !(is_test_flag || has_sdk || has_xunit || has_nunit || has_mstest) {
        return None;
    }
    if has_xunit {
        Some(TestRunner::Xunit)
    } else if has_nunit {
        Some(TestRunner::Nunit)
    } else if has_mstest {
        Some(TestRunner::Mstest)
    } else {
        Some(TestRunner::Other)
    }
}

/// File-based discovery of .NET test projects under `workspace`. Never spawns
/// `dotnet`.
pub fn discover_dotnet(workspace: &Path) -> DotnetDiscovery {
    let mut csprojs: Vec<PathBuf> = Vec::new();
    let mut solutions: Vec<PathBuf> = Vec::new();
    walk_projects(workspace, workspace, &mut csprojs, &mut solutions, 0);
    csprojs.sort();
    solutions.sort();
    let mut test_projects: Vec<DotnetTestProject> = Vec::new();
    for csproj in &csprojs {
        let Ok(bytes) = std::fs::read(csproj) else { continue };
        if bytes.len() > 1024 * 1024 {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        if let Some(runner) = infer_dotnet_runner(&text) {
            let name = csproj
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            test_projects.push(DotnetTestProject {
                name,
                rel_path: rel_path_string(csproj, workspace),
                runner,
            });
        }
    }
    test_projects.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    DotnetDiscovery {
        csproj_count: csprojs.len(),
        test_projects,
        solution: solutions.first().map(|p| rel_path_string(p, workspace)),
    }
}

/// Resolved target of a `dotnet test` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DotnetTarget {
    /// Workspace-relative `.csproj` or `.sln` path.
    pub rel_path: String,
    pub is_solution: bool,
    pub runner: Option<TestRunner>,
}

/// Validates a workspace-relative target path: relative, no `..`, inside the
/// workspace, existing file with a `.csproj`/`.sln` extension.
pub fn validate_target_path(workspace: &Path, explicit: &str) -> Result<String, TestkitError> {
    let trimmed = explicit.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return Err(TestkitError::new(TestkitErrorKind::TargetRequired, "target must not be empty"));
    }
    let path = Path::new(&trimmed);
    if path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return Err(TestkitError::new(
            TestkitErrorKind::TargetRequired,
            "target must be a workspace-relative path without '..'",
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.ends_with(".csproj") || lower.ends_with(".sln")) {
        return Err(TestkitError::new(
            TestkitErrorKind::TargetRequired,
            "target must be a .csproj or .sln file",
        ));
    }
    let full = workspace.join(trimmed.replace('/', std::path::MAIN_SEPARATOR_STR));
    if !full.is_file() {
        return Err(TestkitError::new(
            TestkitErrorKind::TargetRequired,
            format!("target '{trimmed}' does not exist in the workspace"),
        ));
    }
    Ok(trimmed)
}

/// Picks the target of a run: an explicit (validated) target, the single test
/// project, or the solution when several test projects exist. Returns
/// `TargetRequired` (with candidate targets) when the choice is ambiguous.
pub fn resolve_dotnet_target(
    workspace: &Path,
    discovery: &DotnetDiscovery,
    explicit: Option<&str>,
) -> Result<DotnetTarget, TestkitError> {
    if let Some(raw) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        let rel = validate_target_path(workspace, raw)?;
        let is_solution = rel.to_ascii_lowercase().ends_with(".sln");
        let runner = discovery
            .test_projects
            .iter()
            .find(|p| p.rel_path == rel)
            .map(|p| p.runner);
        return Ok(DotnetTarget {
            rel_path: rel,
            is_solution,
            runner,
        });
    }
    if discovery.test_projects.len() == 1 {
        let project = &discovery.test_projects[0];
        return Ok(DotnetTarget {
            rel_path: project.rel_path.clone(),
            is_solution: false,
            runner: Some(project.runner),
        });
    }
    if discovery.test_projects.len() > 1 {
        if let Some(solution) = &discovery.solution {
            return Ok(DotnetTarget {
                rel_path: solution.clone(),
                is_solution: true,
                runner: None,
            });
        }
        let candidates: Vec<String> = discovery.test_projects.iter().map(|p| p.rel_path.clone()).collect();
        return Err(TestkitError::new(
            TestkitErrorKind::TargetRequired,
            "Several .NET test projects exist and no solution file was found; choose a target.",
        )
        .with_targets(candidates));
    }
    Err(TestkitError::new(
        TestkitErrorKind::NoTestProjects,
        "No .NET test project was found in this workspace.",
    ))
}

/// Escapes a `--filter` value for the VSTest filter language (`\` and `"`).
pub fn escape_dotnet_filter(filter: &str) -> String {
    filter.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Fixed `dotnet` argument list for one test run. `filter` defaults to a
/// substring match (`FullyQualifiedName~<escaped>`); `build_dotnet_args_exact`
/// is the single-test rerun form (`FullyQualifiedName=<escaped>`, #16).
pub fn build_dotnet_args(
    run_id: &str,
    target: &str,
    results_dir: &Path,
    filter: Option<&str>,
) -> Vec<String> {
    build_dotnet_args_exact(run_id, target, results_dir, filter, false)
}

/// Fixed `dotnet` argument list; `exact_filter = true` emits the exact
/// `FullyQualifiedName=<escaped>` filter used by the single-test rerun (#16).
pub fn build_dotnet_args_exact(
    run_id: &str,
    target: &str,
    results_dir: &Path,
    filter: Option<&str>,
    exact_filter: bool,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "test".to_string(),
        target.to_string(),
        "--logger".to_string(),
        format!("trx;LogFileName={run_id}.trx"),
        "--results-directory".to_string(),
        results_dir.to_string_lossy().to_string(),
        "--nologo".to_string(),
        "-v".to_string(),
        "minimal".to_string(),
    ];
    if let Some(filter) = filter.map(str::trim).filter(|f| !f.is_empty()) {
        args.push("--filter".to_string());
        let operator = if exact_filter { "=" } else { "~" };
        args.push(format!("FullyQualifiedName{operator}{}", escape_dotnet_filter(filter)));
    }
    args
}

/// One low-level process invocation handled by a `ProcessLauncher`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Extra environment variables set after cleaning.
    pub env_set: Vec<(String, String)>,
    /// Inherited variables whose name starts with one of these prefixes are removed.
    pub env_remove_prefixes: Vec<String>,
    pub timeout_ms: u64,
}

/// Raw result of one spawned process.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpawnOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub cancelled: bool,
    pub duration_ms: u64,
}

/// Injectable low-level launcher (tests inject a fake; production spawns a process).
pub trait ProcessLauncher: Send + Sync {
    fn launch(&self, spec: &SpawnSpec, cancel: &CancelToken) -> Result<SpawnOutput, TestkitError>;
}

/// Runs one `dotnet test` request through a launcher (production: `SystemLauncher`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DotnetRunStatus {
    Completed,
    BuildFailed,
    Failed,
    Cancelled,
    Crashed,
}

/// Outcome of one `dotnet test` run (parsed TRX + build errors).
#[derive(Debug, Clone, PartialEq)]
pub struct DotnetRunResult {
    pub status: DotnetRunStatus,
    pub results: Vec<TestResultData>,
    pub totals: RunTotals,
    pub duration_ms: u64,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

/// Request handed to a `DotnetTestRunner`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DotnetRunRequest {
    pub run_id: String,
    pub workspace: PathBuf,
    /// Resolved workspace-relative `.csproj`/`.sln` path.
    pub target: String,
    pub filter: Option<String>,
    /// When true `filter` is an exact `FullyQualifiedName` (single-test rerun, #16).
    pub filter_exact: bool,
    /// `<appdata>/runs/<run_id>` — TRX output goes here.
    pub results_dir: PathBuf,
    pub timeout_ms: u64,
}

/// Injectable .NET test runner (core tests inject a fake; no real `dotnet`
/// runs in tests).
pub trait DotnetTestRunner: Send + Sync {
    fn run(&self, request: &DotnetRunRequest, cancel: &CancelToken) -> Result<DotnetRunResult, TestkitError>;
}

/// Locates the `dotnet` executable on PATH (`dotnet.exe` / `dotnet` on Windows,
/// `dotnet` elsewhere). Returns `None` when no SDK is installed.
pub fn locate_dotnet() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = if cfg!(windows) {
            dir.join("dotnet.exe")
        } else {
            dir.join("dotnet")
        };
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Last lines of combined output for `error_message` (bounded).
pub fn output_excerpt(stdout: &str, stderr: &str) -> String {
    let mut combined = String::new();
    if !stdout.trim().is_empty() {
        combined.push_str(stdout.trim());
    }
    if !stderr.trim().is_empty() {
        if !combined.is_empty() {
            combined.push('\n');
        }
        combined.push_str(stderr.trim());
    }
    let lines: Vec<&str> = combined.lines().collect();
    let tail: Vec<&str> = if lines.len() > 20 {
        lines[lines.len() - 20..].to_vec()
    } else {
        lines
    };
    crate::model::truncate_chars(&tail.join("\n"), crate::model::MAX_OUTPUT_CHARS)
}

/// Reads every `*.trx` file under `results_dir` (recursively, sorted) and
/// merges the parsed results.
pub fn parse_results_dir(results_dir: &Path, workspace: &Path) -> (Vec<TestResultData>, bool, usize) {
    fn collect(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
        if depth > 6 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                collect(&path, out, depth + 1);
            } else if path
                .extension()
                .map(|e| e.eq_ignore_ascii_case("trx"))
                .unwrap_or(false)
            {
                out.push(path);
            }
        }
    }
    let mut files: Vec<PathBuf> = Vec::new();
    collect(results_dir, &mut files, 0);
    let mut results: Vec<TestResultData> = Vec::new();
    let mut malformed = false;
    for file in &files {
        let Ok(bytes) = std::fs::read(file) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        let parsed = parse_trx(&text, Some(workspace));
        malformed |= parsed.had_malformed;
        results.extend(parsed.results);
    }
    (results, malformed, files.len())
}

/// Orchestrates one run with an injectable launcher and locator. Shared by
/// `ProcessDotnetRunner` (real launcher) and the unit tests (fake launcher).
pub fn run_dotnet_with(
    launcher: &dyn ProcessLauncher,
    locate: &dyn Fn() -> Option<PathBuf>,
    request: &DotnetRunRequest,
    cancel: &CancelToken,
) -> Result<DotnetRunResult, TestkitError> {
    let Some(program) = locate() else {
        return Err(TestkitError::new(
            TestkitErrorKind::DotnetSdkNotFound,
            "The dotnet executable was not found on PATH (no .NET SDK available).",
        ));
    };
    if let Err(err) = std::fs::create_dir_all(&request.results_dir) {
        return Err(TestkitError::new(
            TestkitErrorKind::Io,
            format!("cannot create results directory: {err}"),
        ));
    }
    let args = build_dotnet_args_exact(
        &request.run_id,
        &request.target,
        &request.results_dir,
        request.filter.as_deref(),
        request.filter_exact,
    );
    let spec = SpawnSpec {
        program,
        args,
        cwd: request.workspace.clone(),
        env_set: vec![
            ("DOTNET_CLI_TELEMETRY_OPTOUT".to_string(), "1".to_string()),
            ("DOTNET_NOLOGO".to_string(), "1".to_string()),
            ("DOTNET_SKIP_FIRST_TIME_EXPERIENCE".to_string(), "1".to_string()),
            ("DOTNET_CLI_UI_LANGUAGE".to_string(), "en".to_string()),
        ],
        env_remove_prefixes: vec!["DOTNET_".to_string()],
        timeout_ms: request.timeout_ms,
    };
    let output = launcher.launch(&spec, cancel)?;
    if output.cancelled {
        // Keep whatever completed TRX was written before the process stopped.
        let (results, _, _) = parse_results_dir(&request.results_dir, &request.workspace);
        let totals = RunTotals::from_results(&results);
        return Ok(DotnetRunResult {
            status: DotnetRunStatus::Cancelled,
            results,
            totals,
            duration_ms: output.duration_ms,
            error_code: None,
            error_message: None,
        });
    }
    if output.timed_out {
        return Ok(DotnetRunResult {
            status: DotnetRunStatus::Failed,
            results: Vec::new(),
            totals: RunTotals::default(),
            duration_ms: output.duration_ms,
            error_code: Some("TIMEOUT".to_string()),
            error_message: Some(format!(
                "The .NET test run exceeded its {} ms time limit.",
                request.timeout_ms
            )),
        });
    }
    let combined = format!("{}\n{}", output.stdout, output.stderr);
    let build_errors: Vec<BuildError> = parse_build_errors(&combined, Some(&request.workspace));
    let (results, malformed, trx_files) = parse_results_dir(&request.results_dir, &request.workspace);
    let totals = RunTotals::from_results(&results);
    if !build_errors.is_empty() && results.is_empty() {
        return Ok(DotnetRunResult {
            status: DotnetRunStatus::BuildFailed,
            results: Vec::new(),
            totals: RunTotals::default(),
            duration_ms: output.duration_ms,
            error_code: Some("BUILD_FAILED".to_string()),
            error_message: Some(format_build_errors(&build_errors)),
        });
    }
    if !results.is_empty() {
        return Ok(DotnetRunResult {
            status: DotnetRunStatus::Completed,
            results,
            totals,
            duration_ms: output.duration_ms,
            error_code: None,
            error_message: None,
        });
    }
    if trx_files > 0 && malformed {
        return Ok(DotnetRunResult {
            status: DotnetRunStatus::Failed,
            results: Vec::new(),
            totals: RunTotals::default(),
            duration_ms: output.duration_ms,
            error_code: Some("TRX_MALFORMED".to_string()),
            error_message: Some("The TRX result file could not be parsed.".to_string()),
        });
    }
    if output.exit_code == Some(0) {
        return Ok(DotnetRunResult {
            status: DotnetRunStatus::Completed,
            results: Vec::new(),
            totals: RunTotals::default(),
            duration_ms: output.duration_ms,
            error_code: None,
            error_message: None,
        });
    }
    Ok(DotnetRunResult {
        status: DotnetRunStatus::Crashed,
        results: Vec::new(),
        totals: RunTotals::default(),
        duration_ms: output.duration_ms,
        error_code: Some("RUNNER_CRASHED".to_string()),
        error_message: {
            let excerpt = output_excerpt(&output.stdout, &output.stderr);
            Some(if excerpt.is_empty() {
                "dotnet test exited without producing a TRX result file.".to_string()
            } else {
                excerpt
            })
        },
    })
}

/// Production .NET test runner: locates `dotnet` from PATH and spawns the fixed
/// argument list through `SystemLauncher`.
pub struct ProcessDotnetRunner;

impl DotnetTestRunner for ProcessDotnetRunner {
    fn run(&self, request: &DotnetRunRequest, cancel: &CancelToken) -> Result<DotnetRunResult, TestkitError> {
        run_dotnet_with(&SystemLauncher, &locate_dotnet, request, cancel)
    }
}

/// Production process launcher: direct spawn (no shell), cleaned environment,
/// bounded output capture, timeout and cooperative cancellation with process
/// tree termination.
pub struct SystemLauncher;

fn capture_stream<R: Read + Send + 'static>(mut reader: R, max: usize, overflow: Arc<AtomicBool>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut collected: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if collected.len() <= max {
                        let room = max + 1 - collected.len();
                        let take = n.min(room);
                        collected.extend_from_slice(&buf[..take]);
                    }
                    if collected.len() > max {
                        overflow.store(true, Ordering::SeqCst);
                    }
                }
            }
        }
        collected
    })
}

/// Terminates a child process tree. Windows: `taskkill /PID <pid> /T /F` then
/// `kill` as a fallback. Unix: direct child kill only (a process group would
/// need `unsafe`/`libc`; documented limitation).
pub fn terminate_process_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        let pid = child.id().to_string();
        let _ = Command::new("taskkill")
            .args(["/PID", &pid, "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

impl ProcessLauncher for SystemLauncher {
    fn launch(&self, spec: &SpawnSpec, cancel: &CancelToken) -> Result<SpawnOutput, TestkitError> {
        let started = Instant::now();
        // Clean environment: drop inherited variables with a removed prefix.
        let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os()
            .filter(|(k, _)| {
                let name = k.to_string_lossy().to_string();
                !spec.env_remove_prefixes.iter().any(|p| name.starts_with(p))
            })
            .collect();
        for (k, v) in &spec.env_set {
            env.push((k.clone().into(), v.clone().into()));
        }
        let mut child = Command::new(&spec.program)
            .args(&spec.args)
            .current_dir(&spec.cwd)
            .env_clear()
            .envs(env)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                TestkitError::new(TestkitErrorKind::SpawnFailed, format!("could not start process: {e}"))
            })?;
        let overflow = Arc::new(AtomicBool::new(false));
        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let stdout_handle = stdout_pipe.map(|p| capture_stream(p, MAX_CAPTURE_BYTES, overflow.clone()));
        let stderr_handle = stderr_pipe.map(|p| capture_stream(p, MAX_CAPTURE_BYTES, overflow.clone()));
        let deadline = started + Duration::from_millis(spec.timeout_ms);
        let mut timed_out = false;
        let mut cancelled = false;
        let mut exit_code: Option<i32> = None;
        loop {
            if cancel.is_cancelled() {
                cancelled = true;
                terminate_process_tree(&mut child);
                break;
            }
            if overflow.load(Ordering::SeqCst) {
                // Output cap reached: stop the child (keeps memory bounded).
                terminate_process_tree(&mut child);
                break;
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    exit_code = status.code();
                    break;
                }
                Ok(None) => {}
                Err(_) => {
                    terminate_process_tree(&mut child);
                    break;
                }
            }
            if Instant::now() >= deadline {
                timed_out = true;
                terminate_process_tree(&mut child);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let stdout = stdout_handle
            .and_then(|h| h.join().ok())
            .map(|b| String::from_utf8_lossy(&b).to_string())
            .unwrap_or_default();
        let stderr = stderr_handle
            .and_then(|h| h.join().ok())
            .map(|b| String::from_utf8_lossy(&b).to_string())
            .unwrap_or_default();
        Ok(SpawnOutput {
            exit_code,
            stdout,
            stderr,
            timed_out,
            cancelled,
            duration_ms: started.elapsed().as_millis() as u64,
        })
    }
}

/// True when the workspace has a .NET project/solution at all (used to tell
/// "not a .NET project" apart from "no test projects").
pub fn has_dotnet_files(discovery: &DotnetDiscovery) -> bool {
    discovery.csproj_count > 0 || discovery.solution.is_some()
}
