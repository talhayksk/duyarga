//! Allowlisted CLI agent transport (#33, architecture §12.4-C).
//!
//! The agent table, binary names, arguments and prompt feeding are fixed in
//! code; callers cannot supply a binary or arbitrary arguments.
//! `std::process::Command` is used only here, in `crates/forge/src/gitcli.rs`
//! (git CLI), `crates/packages/src/runner.rs` (dotnet/npm) and `crates/testkit`
//! (dotnet test / Node sidecar) - enforced by the e2e boundary test.
//!
//! Security rules: direct spawn (no user-controlled shell), prompt via stdin
//! (never in argv), neutral empty working directory under the app data dir
//! (`ai_cli_cwd/<call_id>/`, deleted after the call), user environment
//! inherited as-is, 120 s timeout → kill → `AI_TIMEOUT`, stdout capped at
//! 2 MiB → kill → `AI_BAD_RESPONSE`, non-zero exit / empty / invalid UTF-8
//! stdout → `AI_CLI_FAILED`. stderr is never surfaced or stored (only its byte
//! count is counted). The binary is re-resolved from PATH at call time; a
//! stored `binary_path` is never executed.

use crate::error::{AiError, AiErrorKind};
use duyarga_contract::vocab::CliAgentId;
use serde_json::json;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const CLI_TIMEOUT_SECS: u64 = 120;
pub const MAX_STDOUT_BYTES: usize = 2 * 1024 * 1024;

/// One fixed CLI agent definition (closed allowlist).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CliAgentSpec {
    pub id: CliAgentId,
    /// PATH binary name (Windows resolves `<name>.exe` then `<name>.cmd`).
    pub binary_name: &'static str,
    pub display_name: &'static str,
    /// Fixed non-interactive invocation; the prompt is never part of `args`.
    pub args: &'static [&'static str],
}

/// The four allowlisted agents in discovery order.
pub const CLI_AGENTS: [CliAgentSpec; 4] = [
    CliAgentSpec {
        id: CliAgentId::Opencode,
        binary_name: "opencode",
        display_name: "opencode",
        // `opencode run --help` (verified 2026-12-22): `run [flags] [<message...>]`,
        // `--format default|json`; message is optional so the prompt is piped on stdin.
        args: &["run", "--format", "default"],
    },
    CliAgentSpec {
        id: CliAgentId::Claude,
        binary_name: "claude",
        display_name: "claude",
        // `claude --help` (verified 2026-12-22): `-p, --print` ("useful for pipes"),
        // `--output-format text`, `--no-session-persistence` (with --print).
        args: &["-p", "--output-format", "text", "--no-session-persistence"],
    },
    CliAgentSpec {
        id: CliAgentId::Codex,
        binary_name: "codex",
        display_name: "codex",
        // NOT verified on this machine (codex is not installed; build-time
        // assumption): `codex exec` is the non-interactive subcommand, `-`
        // reads the prompt from stdin and `--skip-git-repo-check` allows the
        // neutral (non-git) working directory.
        args: &["exec", "--skip-git-repo-check", "-"],
    },
    CliAgentSpec {
        id: CliAgentId::Gemini,
        binary_name: "gemini",
        display_name: "gemini",
        // NOT verified on this machine (gemini is not installed; build-time
        // assumption): headless mode with plain text output; the prompt is
        // piped on stdin.
        args: &["--output-format", "text"],
    },
];

pub fn agent_spec(agent: CliAgentId) -> &'static CliAgentSpec {
    CLI_AGENTS
        .iter()
        .find(|spec| spec.id == agent)
        .expect("every CliAgentId has a fixed spec")
}

/// One CLI invocation request handed to the injected `CliExecutor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliRequest {
    pub agent: CliAgentId,
    pub binary: PathBuf,
    pub args: Vec<String>,
    pub stdin: Option<Vec<u8>>,
    pub cwd: PathBuf,
    pub timeout_secs: u64,
    pub max_stdout_bytes: usize,
}

/// Raw result of one CLI process (mapped to typed errors by `interpret_output`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOutput {
    pub exit_code: Option<i32>,
    pub stdout: Vec<u8>,
    /// Byte count of stderr only — stderr content is never kept, logged or surfaced.
    pub stderr_bytes: usize,
    pub timed_out: bool,
}

/// Injectable CLI runner (tests inject a fake; no real CLI runs in tests).
pub trait CliExecutor: Send + Sync {
    /// Resolves the allowlisted agent binary from PATH at call time.
    fn locate(&self, agent: CliAgentId) -> Option<PathBuf>;
    fn run(&self, request: &CliRequest) -> Result<CliOutput, AiError>;
}

fn cli_not_found(agent: CliAgentId) -> AiError {
    AiError::new(
        AiErrorKind::CliNotFound,
        "The selected CLI agent was not found on PATH.",
    )
    .with_detail("agent_id", json!(agent.as_str()))
}

fn cli_failed(agent: CliAgentId, message: &str) -> AiError {
    AiError::new(AiErrorKind::CliFailed, message).with_detail("agent_id", json!(agent.as_str()))
}

/// Maps a raw CLI output to the agent's stdout text or a canonical typed error
/// (architecture §12.5): timeout → `AI_TIMEOUT`, stdout over the cap →
/// `AI_BAD_RESPONSE`, non-zero exit / empty / invalid UTF-8 → `AI_CLI_FAILED`.
/// stderr content never appears in any message or detail.
pub fn interpret_output(
    agent: CliAgentId,
    output: &CliOutput,
    max_stdout_bytes: usize,
) -> Result<String, AiError> {
    if output.timed_out {
        return Err(
            AiError::new(AiErrorKind::Timeout, "The CLI agent did not answer in time.")
                .with_detail("agent_id", json!(agent.as_str())),
        );
    }
    if output.stdout.len() > max_stdout_bytes {
        return Err(AiError::new(
            AiErrorKind::BadResponse,
            format!("The CLI agent output exceeded the {max_stdout_bytes} byte limit."),
        ));
    }
    if output.exit_code != Some(0) {
        let mut err = cli_failed(agent, "The CLI agent did not complete the request.");
        if let Some(code) = output.exit_code {
            err = err.with_detail("exit_code", json!(code));
        }
        return Err(err);
    }
    let text = String::from_utf8(output.stdout.clone())
        .map_err(|_| cli_failed(agent, "The CLI agent returned output that is not valid UTF-8."))?;
    if text.trim().is_empty() {
        return Err(cli_failed(agent, "The CLI agent returned no output."));
    }
    Ok(text)
}

fn stdout_error(message: &str) -> AiError {
    AiError::new(AiErrorKind::CliFailed, message)
}

fn cwd_dir_name(call_id: &str) -> String {
    let safe: String = call_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if safe.is_empty() {
        "call".to_string()
    } else {
        safe
    }
}

/// Runs one approved CLI call with an already located binary: creates the
/// neutral empty working directory, spawns the fixed invocation with the
/// prompt on stdin, deletes the working directory and interprets the output.
/// `prompt` is the approved manifest rendering (`<system>\n\n<user>`).
pub fn run_with(
    executor: &dyn CliExecutor,
    agent: CliAgentId,
    binary: PathBuf,
    prompt: &str,
    call_id: &str,
    data_dir: &Path,
) -> Result<String, AiError> {
    let spec = agent_spec(agent);
    let cwd = data_dir.join("ai_cli_cwd").join(cwd_dir_name(call_id));
    let _ = std::fs::remove_dir_all(&cwd);
    if std::fs::create_dir_all(&cwd).is_err() {
        return Err(stdout_error("The CLI working directory could not be created."));
    }
    let request = CliRequest {
        agent,
        binary,
        args: spec.args.iter().map(|s| s.to_string()).collect(),
        stdin: Some(prompt.as_bytes().to_vec()),
        cwd: cwd.clone(),
        timeout_secs: CLI_TIMEOUT_SECS,
        max_stdout_bytes: MAX_STDOUT_BYTES,
    };
    let result = executor.run(&request);
    let _ = std::fs::remove_dir_all(&cwd);
    match result {
        Err(err) => Err(err),
        Ok(output) => interpret_output(agent, &output, request.max_stdout_bytes),
    }
}

/// Locates the agent from PATH and runs one approved call (`AI_CLI_NOT_FOUND`
/// when the binary is missing at call time).
pub fn run_agent(
    executor: &dyn CliExecutor,
    agent: CliAgentId,
    prompt: &str,
    call_id: &str,
    data_dir: &Path,
) -> Result<String, AiError> {
    let Some(binary) = executor.locate(agent) else {
        return Err(cli_not_found(agent));
    };
    run_with(executor, agent, binary, prompt, call_id, data_dir)
}

/// Production executor: resolves the binary from PATH and spawns the fixed
/// invocation directly (no shell). This is the only `std::process::Command`
/// in the workspace.
pub struct ProcessCliExecutor;

impl CliExecutor for ProcessCliExecutor {
    fn locate(&self, agent: CliAgentId) -> Option<PathBuf> {
        crate::discover::locate_agent(agent)
    }

    fn run(&self, request: &CliRequest) -> Result<CliOutput, AiError> {
        let agent = request.agent;
        // S2-07: the timeout covers the whole exchange (spawn, stdin write,
        // stdout/stderr drain), not just the wait loop.
        let started = Instant::now();
        // Direct spawn of the located binary; the user environment is inherited
        // unchanged; the working directory is the neutral empty temp dir.
        let mut child = Command::new(&request.binary)
            .args(&request.args)
            .current_dir(&request.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| cli_failed(agent, "The CLI agent could not be started."))?;
        // S2-07: write stdin from its own thread BEFORE any reader wait, so a
        // prompt larger than the pipe buffer can never deadlock against a child
        // that writes stdout while still reading stdin. Dropping stdin closes
        // the pipe so the agent sees EOF.
        let stdin_pipe = child.stdin.take();
        let stdin_bytes = request.stdin.clone();
        let stdin_handle = std::thread::spawn(move || {
            if let (Some(mut stdin), Some(bytes)) = (stdin_pipe, stdin_bytes) {
                let _ = stdin.write_all(&bytes);
            }
        });
        let max = request.max_stdout_bytes;
        let overflow = Arc::new(AtomicBool::new(false));
        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let overflow_reader = overflow.clone();
        let stdout_handle = std::thread::spawn(move || -> Vec<u8> {
            let mut collected: Vec<u8> = Vec::new();
            if let Some(mut pipe) = stdout_pipe {
                let mut buf = [0u8; 8192];
                loop {
                    match pipe.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if collected.len() <= max {
                                let room = max + 1 - collected.len();
                                let take = n.min(room);
                                collected.extend_from_slice(&buf[..take]);
                            }
                            if collected.len() > max {
                                overflow_reader.store(true, Ordering::SeqCst);
                            }
                            // keep draining so the child never blocks on a full pipe
                        }
                    }
                }
            }
            collected
        });
        let stderr_handle = std::thread::spawn(move || -> usize {
            let mut bytes = 0usize;
            if let Some(mut pipe) = stderr_pipe {
                let mut buf = [0u8; 8192];
                loop {
                    match pipe.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => bytes += n,
                    }
                }
            }
            bytes
        });
        let deadline = started + Duration::from_secs(request.timeout_secs);
        let mut timed_out = false;
        let mut status: Option<std::process::ExitStatus> = None;
        loop {
            if overflow.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            match child.try_wait() {
                Ok(Some(exit)) => {
                    status = Some(exit);
                    break;
                }
                Ok(None) => {}
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            }
            if Instant::now() >= deadline {
                timed_out = true;
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // The child is gone (exit, kill or timeout), so the pipe ends close and
        // all helper threads finish; join them before returning the result.
        let _ = stdin_handle.join();
        let stdout = stdout_handle.join().unwrap_or_default();
        let stderr_bytes = stderr_handle.join().unwrap_or(0);
        Ok(CliOutput {
            exit_code: status.and_then(|s| s.code()),
            stdout,
            stderr_bytes,
            timed_out,
        })
    }
}
