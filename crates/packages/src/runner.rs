//! Process / machine-probe boundary for the packages module (#18/#19).
//!
//! `dotnet restore/build`, `npm install/ci`, `ng build` and
//! `dotnet --list-sdks` / `--list-runtimes` are spawned ONLY through the
//! injectable traits below; production implementations live in this file
//! (`SystemPackageRunner`, `SystemDotnetProbe`) and are the only place in
//! `crates/packages` that touches `std::process::Command`. Tests inject fake
//! runners that record commands and never spawn a real tool.

use crate::inventory::DotnetProbe;
use crate::inventory::parse_sdk_lines;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const MAX_CAPTURE_BYTES: usize = 256 * 1024;
pub const DEFAULT_RESTORE_TIMEOUT_SECS: u64 = 300;
pub const DEFAULT_BUILD_TIMEOUT_SECS: u64 = 600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOutput {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessErrorKind {
    NotFound,
    Timeout,
    Io,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessError {
    pub kind: ProcessErrorKind,
    pub message: String,
}

impl ProcessError {
    pub fn new(kind: ProcessErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// Injectable process runner for the approved update run (`dotnet` / `npm` / `ng`).
pub trait PackageProcessRunner: Send + Sync {
    fn run(
        &self,
        program: &str,
        args: &[String],
        cwd: &Path,
        timeout_secs: u64,
    ) -> Result<ProcessOutput, ProcessError>;
}

/// Resolves a tool name on PATH without a shell. On Windows `npm`/`ng`/`npx`
/// are `.cmd` shims, so `.exe`, `.cmd` and `.bat` variants are tried.
fn resolve_program(program: &str) -> Option<PathBuf> {
    let direct = Path::new(program);
    if direct.components().count() > 1 {
        return Some(direct.to_path_buf());
    }
    let path = std::env::var_os("PATH")?;
    let sep = if cfg!(windows) { ';' } else { ':' };
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    for dir in std::env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for ext in exts {
            let candidate = dir.join(format!("{program}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        // Exact name (the extension list already covers Windows shims).
        let _ = sep;
    }
    None
}

fn read_bounded<R: Read + Send + 'static>(mut reader: R) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut out: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out.len() < MAX_CAPTURE_BYTES {
                        let room = MAX_CAPTURE_BYTES - out.len();
                        out.extend_from_slice(&buf[..n.min(room)]);
                    }
                }
            }
        }
        String::from_utf8_lossy(&out).to_string()
    })
}

fn capture(program: &str, args: &[String], cwd: Option<&Path>, timeout_secs: u64) -> Result<ProcessOutput, ProcessError> {
    let resolved = resolve_program(program);
    let executable = resolved.clone().unwrap_or_else(|| PathBuf::from(program));
    let mut cmd = Command::new(&executable);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = cwd {
        cmd.current_dir(cwd);
    }
    let mut child = cmd.spawn().map_err(|e| {
        let kind = if e.kind() == std::io::ErrorKind::NotFound {
            ProcessErrorKind::NotFound
        } else {
            ProcessErrorKind::Io
        };
        ProcessError::new(kind, format!("{program} could not be started: {e}"))
    })?;
    let stdout = child.stdout.take().map(read_bounded);
    let stderr = child.stderr.take().map(read_bounded);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs.max(1));
    let mut timed_out = false;
    let exit = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(ProcessError::new(ProcessErrorKind::Io, format!("{program} wait failed: {e}")));
            }
        }
    };
    let stdout_text = stdout.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr_text = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
    if timed_out {
        return Err(ProcessError::new(
            ProcessErrorKind::Timeout,
            format!("{program} timed out after {timeout_secs} seconds"),
        ));
    }
    let status = exit.expect("exit status unless timed out");
    Ok(ProcessOutput {
        success: status.success(),
        exit_code: status.code(),
        stdout: stdout_text,
        stderr: stderr_text,
    })
}

/// Production `PackageProcessRunner` (bounded capture 256 KiB, timeout kills
/// only the direct child).
pub struct SystemPackageRunner;

impl PackageProcessRunner for SystemPackageRunner {
    fn run(
        &self,
        program: &str,
        args: &[String],
        cwd: &Path,
        timeout_secs: u64,
    ) -> Result<ProcessOutput, ProcessError> {
        capture(program, args, Some(cwd), timeout_secs)
    }
}

/// Production `DotnetProbe`: runs `dotnet --list-sdks` / `dotnet --list-runtimes`
/// (read-only machine query; never installs or updates an SDK).
pub struct SystemDotnetProbe;

const PROBE_TIMEOUT_SECS: u64 = 15;

fn probe_lines(args: &[&str]) -> Result<Vec<String>, String> {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let out = capture("dotnet", &args, None, PROBE_TIMEOUT_SECS).map_err(|e| e.message)?;
    if !out.success {
        return Err(format!(
            "dotnet {} exited with {:?}",
            args.join(" "),
            out.exit_code
        ));
    }
    Ok(out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .collect())
}

impl DotnetProbe for SystemDotnetProbe {
    fn list_sdks(&self) -> Result<Vec<String>, String> {
        probe_lines(&["--list-sdks"])
    }

    fn list_runtimes(&self) -> Result<Vec<String>, String> {
        probe_lines(&["--list-runtimes"])
    }
}

/// Convenience for the core: parses the first token of `dotnet --list-sdks`
/// lines (used by tests and diagnostics).
pub fn sdk_versions(lines: &[String]) -> Vec<String> {
    parse_sdk_lines(lines)
}
