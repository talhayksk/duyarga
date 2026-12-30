//! Linux D service install/OS-state operations (architecture §13.5, §6.6).
//!
//! Installs the `duyarga-d-service.service` systemd unit (`User=root`, because
//! eBPF capture needs root or `CAP_BPF + CAP_PERFMON`), probes kernel >= 5.8 +
//! BTF + privilege/elevation availability, and reports the systemd unit state.
//! Every OS interaction goes through [`SystemRunner`] so the flow is unit
//! tested with a fake runner; [`RealSystem`] is the only place that spawns
//! `std::process::Command` (allowed in this file by architecture §13.8).
//!
//! The same runner helpers are reused by `crates/d_service/src/platform_linux.rs`
//! for the root-side `duyarga-d-service install|uninstall` verbs.

use super::{DPlatformOps, PlatformError, PlatformErrorKind, ServiceOsState, StepCallback};
use duyarga_contract::d_event::{DInstallStep, DInstallStepStatus};
use std::path::{Path, PathBuf};

pub const SERVICE_UNIT: &str = "duyarga-d-service.service";
pub const UNIT_PATH: &str = "/etc/systemd/system/duyarga-d-service.service";
pub const KERNEL_RELEASE_PATH: &str = "/proc/sys/kernel/osrelease";
pub const PROC_STATUS_PATH: &str = "/proc/self/status";
pub const BTF_PATH: &str = "/sys/kernel/btf/vmlinux";
pub const SERVICE_BIN_NAME: &str = "duyarga-d-service";
pub const SERVICE_BIN_ENV: &str = "DUYARGA_D_SERVICE_BIN";

/// Minimum Linux kernel for ring-buffer eBPF capture (architecture §6.6).
pub const MIN_KERNEL: (u32, u32) = (5, 8);

/// Linux capability numbers (uapi/linux/capability.h).
const CAP_SYS_ADMIN: u32 = 21;
const CAP_PERFMON: u32 = 38;
const CAP_BPF: u32 = 39;

/// Captured output of one OS command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// OS boundary used by the install/uninstall/status flow. The real
/// implementation spawns processes and touches the filesystem; tests inject a
/// deterministic fake.
pub trait SystemRunner: Send + Sync {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, PlatformError>;
    fn read_file(&self, path: &Path) -> Option<String>;
    fn write_file(&self, path: &Path, contents: &str) -> Result<(), PlatformError>;
    fn remove_file(&self, path: &Path) -> Result<(), PlatformError>;
    fn path_exists(&self, path: &Path) -> bool;
    fn env(&self, key: &str) -> Option<String>;
    fn current_exe(&self) -> Option<PathBuf>;
}

/// Real OS implementation (`std::process::Command` + `std::fs`).
pub struct RealSystem;

impl SystemRunner for RealSystem {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, PlatformError> {
        let output = std::process::Command::new(program)
            .args(args)
            .output()
            .map_err(|e| {
                PlatformError::new(
                    PlatformErrorKind::InstallFailed,
                    format!("failed to run '{program}': {e}"),
                )
            })?;
        Ok(CommandOutput {
            success: output.status.success(),
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).trim().to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        })
    }

    fn read_file(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn write_file(&self, path: &Path, contents: &str) -> Result<(), PlatformError> {
        std::fs::write(path, contents).map_err(|e| {
            PlatformError::new(
                PlatformErrorKind::InstallFailed,
                format!("failed to write {}: {e}", path.display()),
            )
        })
    }

    fn remove_file(&self, path: &Path) -> Result<(), PlatformError> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(PlatformError::new(
                PlatformErrorKind::InstallFailed,
                format!("failed to remove {}: {e}", path.display()),
            )),
        }
    }

    fn path_exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }

    fn current_exe(&self) -> Option<PathBuf> {
        std::env::current_exe().ok()
    }
}

/// `DPlatformOps` implementation for Linux (frozen `install::ops()` expects the
/// unit struct expression `linux::LinuxOps`).
pub struct LinuxOps;

impl DPlatformOps for LinuxOps {
    fn probe_support(&self) -> Result<(), PlatformError> {
        probe_support_with(&RealSystem)
    }

    fn install(&self, data_dir: &Path, on_step: StepCallback<'_>) -> Result<(), PlatformError> {
        install_with(&RealSystem, data_dir, on_step)
    }

    fn uninstall(&self) -> Result<(), PlatformError> {
        uninstall_with(&RealSystem)
    }

    fn os_state(&self) -> ServiceOsState {
        os_state_with(&RealSystem)
    }
}

/// Parses a `uname -r` release string (`5.15.0-91-generic` -> `(5, 15, 0)`).
pub fn parse_kernel_release(release: &str) -> Option<(u32, u32, u32)> {
    let trimmed = release.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split(|c| c == '.' || c == '-');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = match parts.next() {
        Some(p) => {
            let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.is_empty() {
                0
            } else {
                digits.parse::<u32>().ok()?
            }
        }
        None => 0,
    };
    Some((major, minor, patch))
}

/// Effective UID from `/proc/self/status` (`Uid: real eff saved fs`).
pub fn parse_effective_uid(status: &str) -> Option<u32> {
    let line = status.lines().find(|l| l.trim_start().starts_with("Uid:"))?;
    let rest = line.trim_start().strip_prefix("Uid:")?;
    let mut fields = rest.split_whitespace();
    let _real = fields.next()?;
    fields.next()?.parse::<u32>().ok()
}

/// `CapEff:` hexadecimal mask from `/proc/self/status`.
pub fn parse_cap_eff(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.trim_start().starts_with("CapEff:"))?;
    let rest = line.trim_start().strip_prefix("CapEff:")?.trim();
    u64::from_str_radix(rest, 16).ok()
}

/// `CAP_BPF + CAP_PERFMON` or `CAP_SYS_ADMIN`.
pub fn has_capture_capability(cap_eff: u64) -> bool {
    let has = |bit: u32| cap_eff & (1u64 << bit) != 0;
    (has(CAP_BPF) && has(CAP_PERFMON)) || has(CAP_SYS_ADMIN)
}

/// True when kind 1 is supported (architecture §6.6).
fn is_privileged_status(status: &str) -> bool {
    match parse_effective_uid(status) {
        Some(0) => true,
        Some(_) => parse_cap_eff(status)
            .map(has_capture_capability)
            .unwrap_or(false),
        None => false,
    }
}

fn is_privileged(runner: &dyn SystemRunner) -> bool {
    runner
        .read_file(Path::new(PROC_STATUS_PATH))
        .map(|status| is_privileged_status(&status))
        .unwrap_or(false)
}

fn install_failed(message: impl Into<String>) -> PlatformError {
    PlatformError::new(PlatformErrorKind::InstallFailed, message)
}

fn unsupported_kernel(message: impl Into<String>) -> PlatformError {
    PlatformError::new(PlatformErrorKind::UnsupportedKernel, message)
}

fn permission_required(message: impl Into<String>) -> PlatformError {
    PlatformError::new(PlatformErrorKind::PermissionRequired, message)
}

/// Checks kernel >= 5.8, kernel BTF and privilege (root/caps or an available
/// `pkexec`/`sudo` elevation tool). No side effects.
pub fn probe_support_with(runner: &dyn SystemRunner) -> Result<(), PlatformError> {
    let release = runner
        .read_file(Path::new(KERNEL_RELEASE_PATH))
        .ok_or_else(|| {
            unsupported_kernel(format!(
                "cannot read {KERNEL_RELEASE_PATH}; Linux eBPF capture requires Linux kernel >= {}.{}",
                MIN_KERNEL.0, MIN_KERNEL.1
            ))
        })?;
    let version = parse_kernel_release(release.trim()).ok_or_else(|| {
        unsupported_kernel(format!(
            "cannot parse Linux kernel release '{}'",
            release.trim()
        ))
    })?;
    if (version.0, version.1) < MIN_KERNEL {
        return Err(unsupported_kernel(format!(
            "Linux kernel {}.{}.{} is older than the minimum {}.{}",
            version.0, version.1, version.2, MIN_KERNEL.0, MIN_KERNEL.1
        )));
    }
    if !runner.path_exists(Path::new(BTF_PATH)) {
        return Err(unsupported_kernel(format!(
            "kernel BTF ({BTF_PATH}) is not available; eBPF capture cannot run"
        )));
    }
    if is_privileged(runner) {
        return Ok(());
    }
    if elevation_tool(runner).is_some() {
        return Ok(());
    }
    Err(permission_required(
        "root or CAP_BPF + CAP_PERFMON is required (install pkexec or sudo to elevate)",
    ))
}

/// Quotes one systemd `ExecStart` argument. Control characters are rejected;
/// values with whitespace/quotes/backslashes/`%` are double-quoted with `%`
/// specifiers doubled.
pub fn systemd_quote(value: &str) -> Result<String, PlatformError> {
    if value.is_empty() {
        return Err(install_failed("empty path in systemd unit"));
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(install_failed(
            "control character is not allowed in a systemd unit path",
        ));
    }
    let needs_quote = value
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | '%' | ';'));
    if !needs_quote {
        return Ok(value.to_string());
    }
    let mut out = String::with_capacity(value.len() + 4);
    out.push('"');
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            other => out.push(other),
        }
    }
    out.push('"');
    Ok(out)
}

/// Renders the `duyarga-d-service.service` systemd unit (`User=root`).
/// Linux absolute path check (this module always interprets Linux paths, even
/// when it is compiled and unit tested on a Windows host).
fn is_linux_absolute(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.starts_with('/') && !text.chars().any(|c| c.is_control())
}

pub fn render_unit(exec_start: &Path, data_dir: &Path) -> Result<String, PlatformError> {
    if !is_linux_absolute(data_dir) {
        return Err(install_failed(format!(
            "data dir must be absolute: {}",
            data_dir.display()
        )));
    }
    let exec = exec_start
        .to_str()
        .ok_or_else(|| install_failed("service executable path is not valid UTF-8"))?;
    let data = data_dir
        .to_str()
        .ok_or_else(|| install_failed("data dir path is not valid UTF-8"))?;
    let exec_q = systemd_quote(exec)?;
    let data_q = systemd_quote(data)?;
    Ok(format!(
        "[Unit]\n\
         Description=Duyarga D data egress monitoring service\n\
         After=network.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         User=root\n\
         ExecStart={exec_q} run --data-dir {data_q}\n\
         Restart=on-failure\n\
         RestartSec=2\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n"
    ))
}

/// Shell script (constant text) used by the single elevated uninstall prompt.
pub fn uninstall_script() -> String {
    format!(
        "systemctl disable --now {SERVICE_UNIT} >/dev/null 2>&1; rm -f {UNIT_PATH}; systemctl daemon-reload"
    )
}

fn find_in_path(runner: &dyn SystemRunner, program: &str) -> Option<PathBuf> {
    let path_var = runner.env("PATH")?;
    for dir in path_var.split(':') {
        if dir.is_empty() {
            continue;
        }
        let candidate = Path::new(dir).join(program);
        if runner.path_exists(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn elevation_tool(runner: &dyn SystemRunner) -> Option<&'static str> {
    if find_in_path(runner, "pkexec").is_some() {
        Some("pkexec")
    } else if find_in_path(runner, "sudo").is_some() {
        Some("sudo")
    } else {
        None
    }
}

/// Resolves the `duyarga-d-service` binary for elevation: explicit env var,
/// sibling of the current executable, then `PATH`.
pub fn resolve_service_bin(runner: &dyn SystemRunner) -> Option<PathBuf> {
    if let Some(path) = runner.env(SERVICE_BIN_ENV).filter(|p| !p.is_empty()) {
        let candidate = PathBuf::from(path);
        if runner.path_exists(&candidate) {
            return Some(candidate);
        }
    }
    if let Some(exe) = runner.current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(SERVICE_BIN_NAME);
            if runner.path_exists(&candidate) {
                return Some(candidate);
            }
        }
    }
    find_in_path(runner, SERVICE_BIN_NAME)
}

fn command_error_text(output: &CommandOutput) -> String {
    if !output.stderr.is_empty() {
        output.stderr.clone()
    } else if !output.stdout.is_empty() {
        output.stdout.clone()
    } else {
        match output.code {
            Some(code) => format!("exit code {code}"),
            None => "terminated by signal".to_string(),
        }
    }
}

fn elevation_failure(tool: &str, output: &CommandOutput) -> PlatformError {
    let stderr = output.stderr.to_ascii_lowercase();
    let denied = matches!(output.code, Some(126) | Some(127))
        || stderr.contains("dismissed")
        || stderr.contains("not authorized")
        || stderr.contains("not allowed")
        || stderr.contains("a terminal is required")
        || stderr.contains("a password is required")
        || stderr.contains("incorrect password")
        || stderr.contains("sorry, try again");
    if denied {
        PlatformError::new(
            PlatformErrorKind::ElevationDenied,
            format!(
                "{tool} elevation was denied or cancelled: {}",
                command_error_text(output)
            ),
        )
    } else {
        install_failed(format!(
            "{tool} failed to install the D service: {}",
            command_error_text(output)
        ))
    }
}

fn register_unit(
    runner: &dyn SystemRunner,
    exec_start: &Path,
    data_dir: &Path,
) -> Result<(), PlatformError> {
    let unit = render_unit(exec_start, data_dir)?;
    runner.write_file(Path::new(UNIT_PATH), &unit)?;
    let reload = runner.run("systemctl", &["daemon-reload"])?;
    if !reload.success {
        return Err(install_failed(format!(
            "systemctl daemon-reload failed: {}",
            command_error_text(&reload)
        )));
    }
    Ok(())
}

fn start_unit(runner: &dyn SystemRunner) -> Result<(), PlatformError> {
    let enable = runner.run("systemctl", &["enable", SERVICE_UNIT])?;
    if !enable.success {
        return Err(install_failed(format!(
            "systemctl enable {SERVICE_UNIT} failed: {}",
            command_error_text(&enable)
        )));
    }
    let start = runner.run("systemctl", &["start", SERVICE_UNIT])?;
    if !start.success {
        return Err(install_failed(format!(
            "systemctl start {SERVICE_UNIT} failed: {}",
            command_error_text(&start)
        )));
    }
    Ok(())
}

fn verify_active(runner: &dyn SystemRunner) -> bool {
    matches!(
        runner.run("systemctl", &["is-active", SERVICE_UNIT]),
        Ok(output) if output.stdout.trim() == "active"
    )
}

fn finish_verify(runner: &dyn SystemRunner, on_step: StepCallback<'_>) -> Result<(), PlatformError> {
    if verify_active(runner) {
        on_step(DInstallStep::Verify, DInstallStepStatus::Ok, None);
        Ok(())
    } else {
        let err = install_failed(format!("{SERVICE_UNIT} is not active after installation"));
        on_step(DInstallStep::Verify, DInstallStepStatus::Failed, Some(err.code()));
        Err(err)
    }
}

/// Root-side installation shared with `d_service::platform_linux::install`:
/// probe, write the unit, `daemon-reload`, `enable`, `start`, verify active.
pub fn install_service(
    runner: &dyn SystemRunner,
    exec_start: &Path,
    data_dir: &Path,
) -> Result<(), PlatformError> {
    probe_support_with(runner)?;
    if !is_privileged(runner) {
        return Err(permission_required(
            "root is required to install duyarga-d-service.service",
        ));
    }
    register_unit(runner, exec_start, data_dir)?;
    start_unit(runner)?;
    if !verify_active(runner) {
        return Err(install_failed(format!(
            "{SERVICE_UNIT} is not active after installation"
        )));
    }
    Ok(())
}

/// Root-side uninstall shared with `d_service::platform_linux::uninstall`.
pub fn uninstall_service(runner: &dyn SystemRunner) -> Result<(), PlatformError> {
    if !is_privileged(runner) {
        return Err(permission_required(
            "root is required to uninstall duyarga-d-service.service",
        ));
    }
    let _ = runner.run("systemctl", &["disable", "--now", SERVICE_UNIT]);
    runner.remove_file(Path::new(UNIT_PATH))?;
    let reload = runner.run("systemctl", &["daemon-reload"])?;
    if !reload.success {
        return Err(install_failed(format!(
            "systemctl daemon-reload failed: {}",
            command_error_text(&reload)
        )));
    }
    Ok(())
}

/// Installs and starts the unit, emitting `elevation -> register -> start ->
/// verify` progress steps. When unprivileged, elevation runs the
/// `duyarga-d-service install` verb through `pkexec` (preferred) or `sudo`.
pub fn install_with(
    runner: &dyn SystemRunner,
    data_dir: &Path,
    on_step: StepCallback<'_>,
) -> Result<(), PlatformError> {
    if let Err(err) = probe_support_with(runner) {
        on_step(
            DInstallStep::Elevation,
            DInstallStepStatus::Failed,
            Some(err.code()),
        );
        return Err(err);
    }
    if !is_linux_absolute(data_dir) {
        let err = install_failed(format!("data dir must be absolute: {}", data_dir.display()));
        on_step(
            DInstallStep::Elevation,
            DInstallStepStatus::Failed,
            Some(err.code()),
        );
        return Err(err);
    }

    if is_privileged(runner) {
        on_step(DInstallStep::Elevation, DInstallStepStatus::Ok, None);
        let exec = match runner.current_exe() {
            Some(exe) => exe,
            None => {
                let err = install_failed("cannot resolve the duyarga-d-service executable path");
                on_step(
                    DInstallStep::Register,
                    DInstallStepStatus::Failed,
                    Some(err.code()),
                );
                return Err(err);
            }
        };
        if let Err(err) = register_unit(runner, &exec, data_dir) {
            on_step(
                DInstallStep::Register,
                DInstallStepStatus::Failed,
                Some(err.code()),
            );
            return Err(err);
        }
        on_step(DInstallStep::Register, DInstallStepStatus::Ok, None);
        if let Err(err) = start_unit(runner) {
            on_step(
                DInstallStep::Start,
                DInstallStepStatus::Failed,
                Some(err.code()),
            );
            return Err(err);
        }
        on_step(DInstallStep::Start, DInstallStepStatus::Ok, None);
        return finish_verify(runner, on_step);
    }

    let Some(tool) = elevation_tool(runner) else {
        let err = permission_required(
            "root privileges are required (pkexec or sudo was not found in PATH)",
        );
        on_step(
            DInstallStep::Elevation,
            DInstallStepStatus::Failed,
            Some(err.code()),
        );
        return Err(err);
    };
    let Some(service_bin) = resolve_service_bin(runner) else {
        let err = install_failed(format!(
            "{SERVICE_BIN_NAME} executable was not found; set {SERVICE_BIN_ENV}"
        ));
        on_step(
            DInstallStep::Elevation,
            DInstallStepStatus::Failed,
            Some(err.code()),
        );
        return Err(err);
    };
    let bin_arg = service_bin.to_string_lossy().to_string();
    let data_arg = data_dir.to_string_lossy().to_string();
    let args = [bin_arg.as_str(), "install", "--data-dir", data_arg.as_str()];
    let elevated = runner
        .run(tool, &args)
        .and_then(|output| {
            if output.success {
                Ok(())
            } else {
                Err(elevation_failure(tool, &output))
            }
        });
    match elevated {
        Ok(()) => on_step(DInstallStep::Elevation, DInstallStepStatus::Ok, None),
        Err(err) => {
            let status = if err.kind == PlatformErrorKind::ElevationDenied {
                DInstallStepStatus::Denied
            } else {
                DInstallStepStatus::Failed
            };
            on_step(DInstallStep::Elevation, status, Some(err.code()));
            return Err(err);
        }
    }
    on_step(DInstallStep::Register, DInstallStepStatus::Ok, None);
    on_step(DInstallStep::Start, DInstallStepStatus::Ok, None);
    finish_verify(runner, on_step)
}

/// Stops/removes the unit. Unprivileged calls run one constant-text `sh -c`
/// script through `pkexec`/`sudo` so the user is prompted once.
pub fn uninstall_with(runner: &dyn SystemRunner) -> Result<(), PlatformError> {
    if is_privileged(runner) {
        return uninstall_service(runner);
    }
    let Some(tool) = elevation_tool(runner) else {
        return Err(permission_required(
            "root privileges are required (pkexec or sudo was not found in PATH)",
        ));
    };
    let script = uninstall_script();
    let output = runner.run(tool, &["sh", "-c", &script])?;
    if output.success {
        Ok(())
    } else {
        Err(elevation_failure(tool, &output))
    }
}

/// OS service-manager state from the systemd unit file and `is-active`.
pub fn os_state_with(runner: &dyn SystemRunner) -> ServiceOsState {
    let installed = runner.path_exists(Path::new(UNIT_PATH));
    match runner.run("systemctl", &["is-active", SERVICE_UNIT]) {
        Ok(output) => match output.stdout.trim() {
            "active" | "reloading" => ServiceOsState::Running,
            "inactive" | "failed" | "deactivating" | "activating" => {
                if installed {
                    ServiceOsState::Stopped
                } else {
                    ServiceOsState::NotInstalled
                }
            }
            _ => {
                if installed {
                    ServiceOsState::Stopped
                } else {
                    ServiceOsState::NotInstalled
                }
            }
        },
        Err(_) => ServiceOsState::Unknown,
    }
}

fn query_unit_state(runner: &dyn SystemRunner, verb: &str) -> String {
    match runner.run("systemctl", &[verb, SERVICE_UNIT]) {
        Ok(output) => {
            let text = output.stdout.trim();
            if text.is_empty() {
                "unknown".to_string()
            } else {
                text.to_string()
            }
        }
        Err(_) => "unknown".to_string(),
    }
}

/// Human-readable status text for `duyarga-d-service status --data-dir ...`.
pub fn service_status_with(runner: &dyn SystemRunner) -> Result<String, PlatformError> {
    let installed = runner.path_exists(Path::new(UNIT_PATH));
    let kernel = runner
        .read_file(Path::new(KERNEL_RELEASE_PATH))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let btf = runner.path_exists(Path::new(BTF_PATH));
    let active = query_unit_state(runner, "is-active");
    let enabled = query_unit_state(runner, "is-enabled");
    Ok(format!(
        "unit: {SERVICE_UNIT}\ninstalled: {installed}\nenabled: {enabled}\nactive: {active}\nkernel: {kernel}\nbtf: {}\n",
        if btf { "present" } else { "missing" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;

    fn ok_out(stdout: &str) -> CommandOutput {
        CommandOutput {
            success: true,
            code: Some(0),
            stdout: stdout.to_string(),
            stderr: String::new(),
        }
    }

    fn fail_out(code: i32, stderr: &str) -> CommandOutput {
        CommandOutput {
            success: false,
            code: Some(code),
            stdout: String::new(),
            stderr: stderr.to_string(),
        }
    }

    fn command_key(program: &str, args: &[&str]) -> String {
        format!("{program}\u{1f}{}", args.join("\u{1f}"))
    }

    #[derive(Default)]
    struct FakeState {
        files: HashMap<PathBuf, String>,
        existing: HashSet<PathBuf>,
        commands: Vec<(String, Vec<String>)>,
        responses: HashMap<String, CommandOutput>,
        error_commands: HashSet<String>,
        env: HashMap<String, String>,
        current_exe: Option<PathBuf>,
    }

    struct FakeRunner {
        state: Mutex<FakeState>,
    }

    impl FakeRunner {
        fn new() -> Self {
            Self {
                state: Mutex::new(FakeState::default()),
            }
        }

        fn file(self, path: &str, contents: &str) -> Self {
            {
                let mut state = self.state.lock().unwrap();
                let path = PathBuf::from(path);
                state.existing.insert(path.clone());
                state.files.insert(path, contents.to_string());
            }
            self
        }

        fn path(self, path: &Path) -> Self {
            self.state.lock().unwrap().existing.insert(path.to_path_buf());
            self
        }

        fn command_response(self, program: &str, args: &[&str], output: CommandOutput) -> Self {
            self.state
                .lock()
                .unwrap()
                .responses
                .insert(command_key(program, args), output);
            self
        }

        fn command_error(self, program: &str, args: &[&str]) -> Self {
            self.state
                .lock()
                .unwrap()
                .error_commands
                .insert(command_key(program, args));
            self
        }

        fn env(self, key: &str, value: &str) -> Self {
            self.state
                .lock()
                .unwrap()
                .env
                .insert(key.to_string(), value.to_string());
            self
        }

        fn current_exe(self, path: &str) -> Self {
            self.state.lock().unwrap().current_exe = Some(PathBuf::from(path));
            self
        }

        fn commands(&self) -> Vec<(String, Vec<String>)> {
            self.state.lock().unwrap().commands.clone()
        }

        fn file_contents(&self, path: &str) -> Option<String> {
            self.state.lock().unwrap().files.get(Path::new(path)).cloned()
        }
    }

    impl SystemRunner for FakeRunner {
        fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, PlatformError> {
            let mut state = self.state.lock().unwrap();
            let key = command_key(program, args);
            state
                .commands
                .push((program.to_string(), args.iter().map(|s| s.to_string()).collect()));
            if state.error_commands.contains(&key) {
                return Err(install_failed(format!("fake spawn error for {program}")));
            }
            Ok(state.responses.get(&key).cloned().unwrap_or(CommandOutput {
                success: true,
                code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            }))
        }

        fn read_file(&self, path: &Path) -> Option<String> {
            self.state.lock().unwrap().files.get(path).cloned()
        }

        fn write_file(&self, path: &Path, contents: &str) -> Result<(), PlatformError> {
            let mut state = self.state.lock().unwrap();
            state.existing.insert(path.to_path_buf());
            state.files.insert(path.to_path_buf(), contents.to_string());
            Ok(())
        }

        fn remove_file(&self, path: &Path) -> Result<(), PlatformError> {
            let mut state = self.state.lock().unwrap();
            state.existing.remove(path);
            state.files.remove(path);
            Ok(())
        }

        fn path_exists(&self, path: &Path) -> bool {
            let state = self.state.lock().unwrap();
            state.existing.contains(path) || state.files.contains_key(path)
        }

        fn env(&self, key: &str) -> Option<String> {
            self.state.lock().unwrap().env.get(key).cloned()
        }

        fn current_exe(&self) -> Option<PathBuf> {
            self.state.lock().unwrap().current_exe.clone()
        }
    }

    fn root_runner() -> FakeRunner {
        FakeRunner::new()
            .file(KERNEL_RELEASE_PATH, "5.15.0-91-generic\n")
            .file(
                PROC_STATUS_PATH,
                "Uid:\t0\t0\t0\t0\nCapEff:\t0000000000000000\n",
            )
            .path(Path::new(BTF_PATH))
            .current_exe("/usr/bin/duyarga-d-service")
    }

    fn unprivileged_runner() -> FakeRunner {
        FakeRunner::new()
            .file(KERNEL_RELEASE_PATH, "6.8.0-45-generic\n")
            .file(
                PROC_STATUS_PATH,
                "Uid:\t1000\t1000\t1000\t1000\nCapEff:\t0000000000000000\n",
            )
            .path(Path::new(BTF_PATH))
            .env("PATH", "/usr/bin")
            .path(&Path::new("/usr/bin").join("pkexec"))
    }

    fn take_steps(
        steps: &std::sync::Arc<Mutex<Vec<(DInstallStep, DInstallStepStatus, Option<String>)>>>,
    ) -> Vec<(DInstallStep, DInstallStepStatus, Option<String>)> {
        steps.lock().unwrap().clone()
    }

    #[test]
    fn parses_kernel_release_and_enforces_minimum_5_8() {
        assert_eq!(parse_kernel_release("5.15.0-91-generic"), Some((5, 15, 0)));
        assert_eq!(parse_kernel_release("6.8.12"), Some((6, 8, 12)));
        assert_eq!(parse_kernel_release("5.8.0"), Some((5, 8, 0)));
        assert_eq!(parse_kernel_release("garbage"), None);
        assert_eq!(parse_kernel_release(""), None);

        let old = FakeRunner::new()
            .file(KERNEL_RELEASE_PATH, "5.4.0-150-generic\n")
            .file(PROC_STATUS_PATH, "Uid:\t0\t0\t0\t0\n")
            .path(Path::new(BTF_PATH));
        assert_eq!(
            probe_support_with(&old).unwrap_err().kind,
            PlatformErrorKind::UnsupportedKernel
        );
        assert!(probe_support_with(&root_runner()).is_ok());
    }

    #[test]
    fn probe_support_requires_btf_and_a_privilege_or_elevation_path() {
        let no_btf = FakeRunner::new()
            .file(KERNEL_RELEASE_PATH, "5.15.0-91-generic\n")
            .file(PROC_STATUS_PATH, "Uid:\t0\t0\t0\t0\n");
        let err = probe_support_with(&no_btf).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::UnsupportedKernel);
        assert!(err.message.contains("BTF"));

        assert!(probe_support_with(&unprivileged_runner()).is_ok());

        let no_tool = FakeRunner::new()
            .file(KERNEL_RELEASE_PATH, "5.15.0-91-generic\n")
            .file(
                PROC_STATUS_PATH,
                "Uid:\t1000\t1000\t1000\t1000\nCapEff:\t0000000000000000\n",
            )
            .path(Path::new(BTF_PATH))
            .env("PATH", "/nonexistent");
        assert_eq!(
            probe_support_with(&no_tool).unwrap_err().kind,
            PlatformErrorKind::PermissionRequired
        );

        let caps = format!(
            "Uid:\t1000\t1000\t1000\t1000\nCapEff:\t{:016x}\n",
            (1u64 << CAP_BPF) | (1u64 << CAP_PERFMON)
        );
        let capable = FakeRunner::new()
            .file(KERNEL_RELEASE_PATH, "5.15.0-91-generic\n")
            .file(PROC_STATUS_PATH, &caps)
            .path(Path::new(BTF_PATH));
        assert!(probe_support_with(&capable).is_ok());
    }

    #[test]
    fn parses_proc_status_capabilities_for_privilege() {
        assert!(is_privileged_status("Uid:\t0\t0\t0\t0\n"));
        assert!(!is_privileged_status(
            "Uid:\t1000\t1000\t1000\t1000\nCapEff:\t0000000000000000\n"
        ));
        let sys_admin = format!("Uid:\t1000\t1000\t1000\nCapEff:\t{:016x}\n", 1u64 << CAP_SYS_ADMIN);
        assert!(is_privileged_status(&sys_admin));
        let only_bpf = format!("Uid:\t1000\t1000\t1000\nCapEff:\t{:016x}\n", 1u64 << CAP_BPF);
        assert!(!is_privileged_status(&only_bpf));
        assert_eq!(parse_effective_uid("Uid:\t1000\t1001\t1000\t1000\n"), Some(1001));
        assert_eq!(parse_effective_uid("Name:\tx\n"), None);
    }

    #[test]
    fn renders_root_systemd_unit_and_escapes_paths() {
        let unit = render_unit(
            Path::new("/usr/bin/duyarga-d-service"),
            Path::new("/var/lib/duyarga"),
        )
        .unwrap();
        assert!(unit.contains("[Unit]"));
        assert!(unit.contains("User=root"));
        assert!(unit.contains("ExecStart=/usr/bin/duyarga-d-service run --data-dir /var/lib/duyarga"));
        assert!(unit.contains("Restart=on-failure"));
        assert!(unit.contains("WantedBy=multi-user.target"));

        let spaced = render_unit(
            Path::new("/opt/my app/duyarga-d-service"),
            Path::new("/var/lib/my data"),
        )
        .unwrap();
        assert!(spaced.contains(
            "ExecStart=\"/opt/my app/duyarga-d-service\" run --data-dir \"/var/lib/my data\""
        ));

        let pct = render_unit(
            Path::new("/usr/bin/duyarga-d-service"),
            Path::new("/var/lib/100%"),
        )
        .unwrap();
        assert!(pct.contains("\"/var/lib/100%%\""));

        assert!(render_unit(Path::new("/usr/bin/x"), Path::new("relative/dir")).is_err());
        assert!(render_unit(Path::new("/usr/bin/x"), Path::new("/var/lib/a\nb")).is_err());
    }

    #[test]
    fn root_install_writes_unit_reloads_enables_starts_and_verifies() {
        let runner = root_runner().command_response(
            "systemctl",
            &["is-active", SERVICE_UNIT],
            ok_out("active\n"),
        );
        let steps = std::sync::Arc::new(Mutex::new(Vec::new()));
        let recorder = std::sync::Arc::clone(&steps);
        let on_step = |step: DInstallStep, status: DInstallStepStatus, code: Option<&str>| {
            recorder
                .lock()
                .unwrap()
                .push((step, status, code.map(str::to_string)));
        };
        install_with(&runner, Path::new("/var/lib/duyarga"), &on_step).unwrap();

        let expected = render_unit(
            Path::new("/usr/bin/duyarga-d-service"),
            Path::new("/var/lib/duyarga"),
        )
        .unwrap();
        assert_eq!(runner.file_contents(UNIT_PATH).as_deref(), Some(expected.as_str()));
        assert_eq!(
            runner.commands(),
            vec![
                ("systemctl".to_string(), vec!["daemon-reload".to_string()]),
                (
                    "systemctl".to_string(),
                    vec!["enable".to_string(), SERVICE_UNIT.to_string()]
                ),
                (
                    "systemctl".to_string(),
                    vec!["start".to_string(), SERVICE_UNIT.to_string()]
                ),
                (
                    "systemctl".to_string(),
                    vec!["is-active".to_string(), SERVICE_UNIT.to_string()]
                ),
            ]
        );
        assert_eq!(
            take_steps(&steps),
            vec![
                (DInstallStep::Elevation, DInstallStepStatus::Ok, None),
                (DInstallStep::Register, DInstallStepStatus::Ok, None),
                (DInstallStep::Start, DInstallStepStatus::Ok, None),
                (DInstallStep::Verify, DInstallStepStatus::Ok, None),
            ]
        );
    }

    #[test]
    fn unprivileged_install_elevates_through_pkexec_service_install() {
        let runner = unprivileged_runner()
            .env(SERVICE_BIN_ENV, "/opt/duyarga/duyarga-d-service")
            .path(Path::new("/opt/duyarga/duyarga-d-service"))
            .command_response(
                "pkexec",
                &[
                    "/opt/duyarga/duyarga-d-service",
                    "install",
                    "--data-dir",
                    "/var/lib/duyarga",
                ],
                ok_out(""),
            )
            .command_response(
                "systemctl",
                &["is-active", SERVICE_UNIT],
                ok_out("active"),
            );
        let steps = std::sync::Arc::new(Mutex::new(Vec::new()));
        let recorder = std::sync::Arc::clone(&steps);
        let on_step = |step: DInstallStep, status: DInstallStepStatus, code: Option<&str>| {
            recorder
                .lock()
                .unwrap()
                .push((step, status, code.map(str::to_string)));
        };
        install_with(&runner, Path::new("/var/lib/duyarga"), &on_step).unwrap();
        let commands = runner.commands();
        assert_eq!(commands[0].0, "pkexec");
        assert_eq!(
            commands[0].1,
            vec![
                "/opt/duyarga/duyarga-d-service",
                "install",
                "--data-dir",
                "/var/lib/duyarga"
            ]
        );
        assert_eq!(
            take_steps(&steps),
            vec![
                (DInstallStep::Elevation, DInstallStepStatus::Ok, None),
                (DInstallStep::Register, DInstallStepStatus::Ok, None),
                (DInstallStep::Start, DInstallStepStatus::Ok, None),
                (DInstallStep::Verify, DInstallStepStatus::Ok, None),
            ]
        );
    }

    #[test]
    fn elevation_denied_maps_to_elevation_denied_step_and_kind() {
        let runner = unprivileged_runner()
            .env(SERVICE_BIN_ENV, "/opt/duyarga/duyarga-d-service")
            .path(Path::new("/opt/duyarga/duyarga-d-service"))
            .command_response(
                "pkexec",
                &[
                    "/opt/duyarga/duyarga-d-service",
                    "install",
                    "--data-dir",
                    "/var/lib/duyarga",
                ],
                fail_out(126, "Error executing command as another user: Request dismissed"),
            );
        let steps = std::sync::Arc::new(Mutex::new(Vec::new()));
        let recorder = std::sync::Arc::clone(&steps);
        let on_step = |step: DInstallStep, status: DInstallStepStatus, code: Option<&str>| {
            recorder
                .lock()
                .unwrap()
                .push((step, status, code.map(str::to_string)));
        };
        let err = install_with(&runner, Path::new("/var/lib/duyarga"), &on_step).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::ElevationDenied);
        assert_eq!(err.code(), "D_ELEVATION_DENIED");
        assert_eq!(
            take_steps(&steps),
            vec![(
                DInstallStep::Elevation,
                DInstallStepStatus::Denied,
                Some("D_ELEVATION_DENIED".to_string())
            )]
        );
    }

    #[test]
    fn install_probe_failure_reports_elevation_failed_with_unsupported_kernel() {
        let runner = FakeRunner::new().file(KERNEL_RELEASE_PATH, "5.4.0-150-generic\n");
        let steps = std::sync::Arc::new(Mutex::new(Vec::new()));
        let recorder = std::sync::Arc::clone(&steps);
        let on_step = |step: DInstallStep, status: DInstallStepStatus, code: Option<&str>| {
            recorder
                .lock()
                .unwrap()
                .push((step, status, code.map(str::to_string)));
        };
        let err = install_with(&runner, Path::new("/var/lib/duyarga"), &on_step).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::UnsupportedKernel);
        assert_eq!(
            take_steps(&steps),
            vec![(
                DInstallStep::Elevation,
                DInstallStepStatus::Failed,
                Some("UNSUPPORTED_KERNEL".to_string())
            )]
        );
        assert!(runner.commands().is_empty());
    }

    #[test]
    fn install_verify_failure_reports_install_failed() {
        let runner = root_runner().command_response(
            "systemctl",
            &["is-active", SERVICE_UNIT],
            ok_out("inactive"),
        );
        let steps = std::sync::Arc::new(Mutex::new(Vec::new()));
        let recorder = std::sync::Arc::clone(&steps);
        let on_step = |step: DInstallStep, status: DInstallStepStatus, code: Option<&str>| {
            recorder
                .lock()
                .unwrap()
                .push((step, status, code.map(str::to_string)));
        };
        let err = install_with(&runner, Path::new("/var/lib/duyarga"), &on_step).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
        assert_eq!(err.code(), "D_INSTALL_FAILED");
        let recorded = take_steps(&steps);
        assert_eq!(
            recorded.last().cloned(),
            Some((
                DInstallStep::Verify,
                DInstallStepStatus::Failed,
                Some("D_INSTALL_FAILED".to_string())
            ))
        );
        assert_eq!(recorded.len(), 4);
    }

    #[test]
    fn install_rejects_relative_data_dir_before_running_commands() {
        let runner = root_runner();
        let err = install_with(&runner, Path::new("relative/data"), &|_, _, _| {}).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
        assert!(runner.commands().is_empty());
    }

    #[test]
    fn unprivileged_install_requires_the_service_binary() {
        let runner = unprivileged_runner().env("PATH", "/usr/bin");
        let err = install_with(&runner, Path::new("/var/lib/duyarga"), &|_, _, _| {}).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
        assert!(err.message.contains(SERVICE_BIN_ENV));
    }

    #[test]
    fn resolve_service_bin_prefers_env_then_sibling_then_path() {
        let runner = FakeRunner::new()
            .env(SERVICE_BIN_ENV, "/opt/env/duyarga-d-service")
            .path(Path::new("/opt/env/duyarga-d-service"))
            .current_exe("/usr/bin/duyarga-d-service")
            .path(&Path::new("/usr/bin").join(SERVICE_BIN_NAME));
        assert_eq!(
            resolve_service_bin(&runner),
            Some(PathBuf::from("/opt/env/duyarga-d-service"))
        );

        let sibling = FakeRunner::new()
            .current_exe("/usr/bin/duyarga-d-service")
            .path(&Path::new("/usr/bin").join(SERVICE_BIN_NAME));
        assert_eq!(
            resolve_service_bin(&sibling),
            Some(Path::new("/usr/bin").join(SERVICE_BIN_NAME))
        );

        let from_path = FakeRunner::new()
            .current_exe("/tmp/unrelated")
            .env("PATH", "/usr/local/sbin:/usr/bin")
            .path(&Path::new("/usr/bin").join(SERVICE_BIN_NAME));
        assert_eq!(
            resolve_service_bin(&from_path),
            Some(Path::new("/usr/bin").join(SERVICE_BIN_NAME))
        );
        assert_eq!(resolve_service_bin(&FakeRunner::new()), None);
    }

    #[test]
    fn root_uninstall_disables_removes_unit_and_reloads() {
        let runner = root_runner().file(UNIT_PATH, "[Unit]\n");
        uninstall_with(&runner).unwrap();
        assert_eq!(runner.file_contents(UNIT_PATH), None);
        let commands = runner.commands();
        assert_eq!(
            commands[0],
            (
                "systemctl".to_string(),
                vec![
                    "disable".to_string(),
                    "--now".to_string(),
                    SERVICE_UNIT.to_string()
                ]
            )
        );
        assert_eq!(commands.last().unwrap().1, vec!["daemon-reload".to_string()]);
    }

    #[test]
    fn unprivileged_uninstall_uses_one_elevated_constant_script() {
        let runner = unprivileged_runner().command_response(
            "pkexec",
            &["sh", "-c", &uninstall_script()],
            ok_out(""),
        );
        uninstall_with(&runner).unwrap();
        let commands = runner.commands();
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].0, "pkexec");
        assert_eq!(commands[0].1[0], "sh");
        assert_eq!(commands[0].1[1], "-c");
        assert!(commands[0].1[2].contains(SERVICE_UNIT));
        assert!(commands[0].1[2].contains(UNIT_PATH));
        assert!(commands[0].1[2].contains("daemon-reload"));
    }

    #[test]
    fn os_state_maps_systemd_unit_states() {
        let active = root_runner().file(UNIT_PATH, "[Unit]\n").command_response(
            "systemctl",
            &["is-active", SERVICE_UNIT],
            ok_out("active"),
        );
        assert_eq!(os_state_with(&active), ServiceOsState::Running);

        // systemctl exits 3 and prints "inactive" on stdout for a stopped unit.
        let stopped = root_runner().file(UNIT_PATH, "[Unit]\n").command_response(
            "systemctl",
            &["is-active", SERVICE_UNIT],
            CommandOutput {
                success: false,
                code: Some(3),
                stdout: "inactive".to_string(),
                stderr: String::new(),
            },
        );
        assert_eq!(os_state_with(&stopped), ServiceOsState::Stopped);

        let not_installed = root_runner().command_response(
            "systemctl",
            &["is-active", SERVICE_UNIT],
            CommandOutput {
                success: false,
                code: Some(3),
                stdout: "inactive".to_string(),
                stderr: String::new(),
            },
        );
        assert_eq!(os_state_with(&not_installed), ServiceOsState::NotInstalled);

        let failed = root_runner().file(UNIT_PATH, "[Unit]\n").command_response(
            "systemctl",
            &["is-active", SERVICE_UNIT],
            CommandOutput {
                success: false,
                code: Some(3),
                stdout: "failed".to_string(),
                stderr: String::new(),
            },
        );
        assert_eq!(os_state_with(&failed), ServiceOsState::Stopped);

        let unknown = root_runner().command_error("systemctl", &["is-active", SERVICE_UNIT]);
        assert_eq!(os_state_with(&unknown), ServiceOsState::Unknown);
    }

    #[test]
    fn status_text_reports_unit_state_kernel_and_btf() {
        let runner = root_runner()
            .file(UNIT_PATH, "[Unit]\n")
            .command_response("systemctl", &["is-active", SERVICE_UNIT], ok_out("active"))
            .command_response("systemctl", &["is-enabled", SERVICE_UNIT], ok_out("enabled"));
        let text = service_status_with(&runner).unwrap();
        assert!(text.contains("unit: duyarga-d-service.service"));
        assert!(text.contains("installed: true"));
        assert!(text.contains("active: active"));
        assert!(text.contains("enabled: enabled"));
        assert!(text.contains("kernel: 5.15.0-91-generic"));
        assert!(text.contains("btf: present"));
    }

    #[test]
    fn install_service_requires_root_and_verifies_active() {
        let unprivileged = unprivileged_runner();
        let err = install_service(
            &unprivileged,
            Path::new("/usr/bin/duyarga-d-service"),
            Path::new("/var/lib/duyarga"),
        )
        .unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::PermissionRequired);

        let runner = root_runner().command_response(
            "systemctl",
            &["is-active", SERVICE_UNIT],
            ok_out("active"),
        );
        install_service(
            &runner,
            Path::new("/usr/bin/duyarga-d-service"),
            Path::new("/var/lib/duyarga"),
        )
        .unwrap();
        assert!(runner.file_contents(UNIT_PATH).is_some());
    }
}
