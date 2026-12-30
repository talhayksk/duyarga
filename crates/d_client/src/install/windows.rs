//! Windows D service install/OS-state operations (architecture §13.5, §6.6).
//!
//! Registers the privileged service through the elevated
//! `duyarga-d-service.exe install --data-dir <dir>` verb (one UAC prompt via
//! PowerShell `Start-Process -Verb RunAs`), removes it through an elevated
//! script (`sc stop` + `sc delete` + protected binary cleanup), and reports
//! the SCM state with an unprivileged `sc query`. `std::process::Command` is
//! allowed only in this file, `linux.rs` and `macos.rs` inside module D
//! (architecture §13.8).
//!
//! Security round 3 (S3-01):
//! - every system program is invoked by its absolute path under
//!   `%SystemRoot%\System32` (`sc.exe`, `powershell.exe`) and `RealSystem`
//!   pins `current_dir` to that directory, so a user-writable working
//!   directory / PATH entry can never hijack the elevated flow;
//! - the elevated `install` verb copies the binary into the Administrators-
//!   only `%ProgramFiles%\Duyarga\duyarga-d-service.exe` and registers `sc`
//!   against that protected copy (`d_service::platform_windows`);
//! - the uninstall script is passed as `-EncodedCommand` (no user-writable
//!   temporary `.ps1` file that could be swapped while UAC waits) and also
//!   removes the protected copy;
//! - `DUYARGA_D_SERVICE_BIN` still overrides the source binary for tests but
//!   must be an absolute path.
//!
//! Every OS interaction goes through [`SystemRunner`] so the command
//! construction, step reporting and error mapping are unit-tested with a
//! deterministic fake; the real SCM/UAC flow needs an administrator prompt
//! and is documented as unverified in the build report.

use super::{DPlatformOps, PlatformError, PlatformErrorKind, ServiceOsState, StepCallback};
use base64::Engine as _;
use duyarga_contract::d_event::{DInstallStep, DInstallStepStatus};
use std::path::{Path, PathBuf};

/// Windows service name (must match `d_service::platform_windows::SERVICE_NAME`).
pub const SERVICE_NAME: &str = "duyarga-d-service";
/// Service executable file name resolved next to the current executable.
pub const SERVICE_BIN_NAME: &str = "duyarga-d-service.exe";
/// Directory under Program Files that holds the protected service binary.
pub const PROTECTED_DIR_NAME: &str = "Duyarga";
/// Optional override for the service executable path (tests / packaged layout).
pub const SERVICE_BIN_ENV: &str = "DUYARGA_D_SERVICE_BIN";
/// Marker printed by the elevation wrapper when the UAC prompt is denied/cancelled.
pub const ELEVATION_DENIED_MARKER: &str = "DUYARGA_ELEVATION_DENIED";
/// Exit code used by the elevation wrapper for a denied/cancelled prompt.
pub const ELEVATION_DENIED_EXIT: i32 = 87;
/// `sc.exe` exit code: the service does not exist.
const SC_NOT_INSTALLED: i32 = 1060;

/// Captured output of one OS command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// OS boundary for the install/uninstall/state flow (real implementation
/// spawns processes; tests inject a fake).
pub trait SystemRunner: Send + Sync {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, PlatformError>;
    fn env(&self, key: &str) -> Option<String>;
    fn current_exe(&self) -> Option<PathBuf>;
}

/// Real OS implementation: the only place that spawns `std::process::Command`
/// in this file. Commands run with `current_dir` pinned to the system
/// directory so the working directory can never shadow a system binary.
pub struct RealSystem;

impl SystemRunner for RealSystem {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, PlatformError> {
        let mut command = std::process::Command::new(program);
        command.args(args);
        let dir = system32_dir_from_runner_env(std::env::var("SystemRoot").ok().as_deref())
            .unwrap_or_else(system32_dir_from_env);
        if Path::new(&dir).is_dir() {
            command.current_dir(&dir);
        }
        let output = command.output().map_err(|e| {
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

    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }

    fn current_exe(&self) -> Option<PathBuf> {
        std::env::current_exe().ok()
    }
}

/// `DPlatformOps` implementation for Windows (frozen `install::ops()` expects
/// the unit struct expression `windows::WindowsOps`).
pub struct WindowsOps;

impl DPlatformOps for WindowsOps {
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

fn unsupported_kernel(message: impl Into<String>) -> PlatformError {
    PlatformError::new(PlatformErrorKind::UnsupportedKernel, message)
}

fn install_failed(message: impl Into<String>) -> PlatformError {
    PlatformError::new(PlatformErrorKind::InstallFailed, message)
}

fn elevation_denied(message: impl Into<String>) -> PlatformError {
    PlatformError::new(PlatformErrorKind::ElevationDenied, message)
}

/// Escapes a value for a PowerShell single-quoted string (doubles `'`).
pub fn ps_single_quote(value: &str) -> String {
    value.replace('\'', "''")
}

/// Absolute System32 directory from the runner's environment (`SystemRoot`);
/// falls back to `GetSystemDirectoryW` (via `d_agent::win_acl`) when
/// `SystemRoot` is missing, never to a hard-coded `C:\Windows`.
pub fn system32_dir(runner: &dyn SystemRunner) -> String {
    system32_dir_from_runner_env(runner.env("SystemRoot").as_deref())
        .unwrap_or_else(system32_dir_from_env)
}

fn system32_dir_from_runner_env(system_root: Option<&str>) -> Option<String> {
    let root = system_root.map(str::trim).filter(|r| !r.is_empty())?;
    Some(format!(
        "{}\\System32",
        root.trim_end_matches(['\\', '/']).replace('/', "\\")
    ))
}

fn system32_dir_from_env() -> String {
    match system32_dir_from_runner_env(std::env::var("SystemRoot").ok().as_deref()) {
        Some(dir) => dir,
        None => duyarga_agent_system32_dir(),
    }
}

#[cfg(windows)]
fn duyarga_agent_system32_dir() -> String {
    duyarga_d_agent::win_acl::system32_dir()
}

#[cfg(not(windows))]
fn duyarga_agent_system32_dir() -> String {
    r"C:\Windows\System32".to_string()
}

/// Absolute path of `sc.exe` under System32.
pub fn sc_exe(runner: &dyn SystemRunner) -> String {
    format!("{}\\sc.exe", system32_dir(runner))
}

/// Absolute path of Windows PowerShell under System32.
pub fn powershell_exe(runner: &dyn SystemRunner) -> String {
    format!(
        "{}\\WindowsPowerShell\\v1.0\\powershell.exe",
        system32_dir(runner)
    )
}

/// Protected service binary path from the Program Files directory: the
/// elevated install runs the service from this Administrators-only location.
pub fn protected_service_exe(runner: &dyn SystemRunner) -> Option<PathBuf> {
    let program_files = runner
        .env("ProgramFiles")
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            runner
                .env("SystemDrive")
                .filter(|v| !v.trim().is_empty())
                .map(|drive| format!("{}\\Program Files", drive.trim_end_matches(['\\', '/'])))
        })?;
    Some(
        PathBuf::from(program_files.trim())
            .join(PROTECTED_DIR_NAME)
            .join(SERVICE_BIN_NAME),
    )
}

/// Builds the PowerShell wrapper that runs `duyarga-d-service.exe install
/// --data-dir <dir>` elevated and forwards its exit code. A denied/cancelled
/// UAC prompt prints the marker and exits with 87.
pub fn elevated_install_script(service_exe: &Path, data_dir: &Path) -> String {
    let exe = ps_single_quote(&service_exe.to_string_lossy());
    let dir = ps_single_quote(&data_dir.to_string_lossy());
    format!(
        "$ErrorActionPreference='Stop'; try {{ $p = Start-Process -FilePath '{exe}' -ArgumentList 'install --data-dir \"{dir}\"' -Verb RunAs -Wait -PassThru; exit $p.ExitCode }} catch {{ Write-Output '{ELEVATION_DENIED_MARKER}'; exit {ELEVATION_DENIED_EXIT} }}"
    )
}

/// Constant elevated uninstall script (absolute system paths only): `sc stop`
/// + `sc delete` (1060 "not installed" is idempotent success) and a
/// best-effort removal of the protected service binary and its directory.
pub fn uninstall_script(runner: &dyn SystemRunner) -> String {
    let sc = ps_single_quote(&sc_exe(runner));
    let protected = protected_service_exe(runner)
        .map(|p| ps_single_quote(&p.to_string_lossy().to_string()))
        .unwrap_or_default();
    let protected_dir = protected
        .rsplit_once('\\')
        .map(|(dir, _)| dir.to_string())
        .unwrap_or_default();
    format!(
        "$ErrorActionPreference='SilentlyContinue'; & '{sc}' stop {SERVICE_NAME} | Out-Null; & '{sc}' delete {SERVICE_NAME} | Out-Null; $code = $LASTEXITCODE; if ('{protected}' -ne '' -and (Test-Path -LiteralPath '{protected}')) {{ Remove-Item -LiteralPath '{protected}' -Force -ErrorAction SilentlyContinue }}; if ('{protected_dir}' -ne '' -and (Test-Path -LiteralPath '{protected_dir}')) {{ Remove-Item -LiteralPath '{protected_dir}' -Force -ErrorAction SilentlyContinue }}; if ($code -eq 0 -or $code -eq {SC_NOT_INSTALLED}) {{ exit 0 }} else {{ exit $code }}"
    )
}

/// Encodes a PowerShell script as `-EncodedCommand` expects it (UTF-16LE,
/// base64). Inline arguments avoid a user-writable temporary script file.
pub fn encode_powershell_command(script: &str) -> String {
    let mut utf16 = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    base64::engine::general_purpose::STANDARD.encode(utf16)
}

/// Inverse of [`encode_powershell_command`] (used by tests to inspect the
/// script passed to the elevated child).
pub fn decode_powershell_command(encoded: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).ok()?;
    if bytes.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    String::from_utf16(&units).ok()
}

/// Builds the PowerShell wrapper that starts an elevated Windows PowerShell
/// (`powershell_exe`, absolute path) running `encoded_script` via
/// `-EncodedCommand`.
pub fn elevated_encoded_wrapper(powershell_exe: &str, encoded_script: &str) -> String {
    let ps = ps_single_quote(powershell_exe);
    let encoded = ps_single_quote(encoded_script);
    format!(
        "$ErrorActionPreference='Stop'; try {{ $p = Start-Process -FilePath '{ps}' -ArgumentList '-NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {encoded}' -Verb RunAs -Wait -PassThru; exit $p.ExitCode }} catch {{ Write-Output '{ELEVATION_DENIED_MARKER}'; exit {ELEVATION_DENIED_EXIT} }}"
    )
}

fn powershell_args(script: &str) -> Vec<String> {
    vec![
        "-NoProfile".to_string(),
        "-NonInteractive".to_string(),
        "-ExecutionPolicy".to_string(),
        "Bypass".to_string(),
        "-Command".to_string(),
        script.to_string(),
    ]
}

fn run_powershell(runner: &dyn SystemRunner, script: &str) -> Result<CommandOutput, PlatformError> {
    let program = powershell_exe(runner);
    let args = powershell_args(script);
    let refs: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
    runner.run(&program, &refs)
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

fn is_elevation_denied(output: &CommandOutput) -> bool {
    output.code == Some(ELEVATION_DENIED_EXIT)
        || output.stdout.contains(ELEVATION_DENIED_MARKER)
        || output.stderr.contains(ELEVATION_DENIED_MARKER)
}

/// Parses `sc.exe query duyarga-d-service` output (locale-independent exit
/// codes: 1060 = not installed; STATE line carries RUNNING / STOPPED).
pub fn parse_sc_query(code: Option<i32>, stdout: &str) -> ServiceOsState {
    if code == Some(SC_NOT_INSTALLED) || stdout.contains("FAILED 1060") {
        return ServiceOsState::NotInstalled;
    }
    let upper = stdout.to_ascii_uppercase();
    if upper.contains("RUNNING") {
        return ServiceOsState::Running;
    }
    if upper.contains("STOPPED") {
        return ServiceOsState::Stopped;
    }
    ServiceOsState::Unknown
}

/// Resolves the `duyarga-d-service.exe` binary: env override, sibling of the
/// current executable, then `None`. The override must be an absolute path.
pub fn resolve_service_bin(runner: &dyn SystemRunner) -> Result<PathBuf, PlatformError> {
    if let Some(path) = runner.env(SERVICE_BIN_ENV).filter(|p| !p.is_empty()) {
        let candidate = PathBuf::from(&path);
        if !candidate.is_absolute() {
            return Err(install_failed(format!(
                "{SERVICE_BIN_ENV} must be an absolute path: {path}"
            )));
        }
        return Ok(candidate);
    }
    if let Some(exe) = runner.current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(SERVICE_BIN_NAME);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(install_failed(format!(
        "{SERVICE_BIN_NAME} was not found next to the application; set {SERVICE_BIN_ENV}"
    )))
}

/// Platform support probe (no side effects): a Windows environment with a
/// system root is enough; the minimum OS release is enforced by the installer
/// (Q11) and ETW needs elevation only at activation time.
pub fn probe_support_with(runner: &dyn SystemRunner) -> Result<(), PlatformError> {
    match runner.env("SystemRoot") {
        Some(root) if !root.trim().is_empty() => Ok(()),
        _ => Err(unsupported_kernel(
            "Windows is required for the D service (SystemRoot is not set)",
        )),
    }
}

fn query_state(runner: &dyn SystemRunner) -> ServiceOsState {
    match runner.run(&sc_exe(runner), &["query", SERVICE_NAME]) {
        Ok(output) => parse_sc_query(output.code, &output.stdout),
        Err(_) => ServiceOsState::Unknown,
    }
}

fn finish_verify(runner: &dyn SystemRunner, on_step: StepCallback<'_>) -> Result<(), PlatformError> {
    if query_state(runner) == ServiceOsState::Running {
        on_step(DInstallStep::Verify, DInstallStepStatus::Ok, None);
        Ok(())
    } else {
        let err = install_failed(format!(
            "{SERVICE_NAME} is not running after installation"
        ));
        on_step(DInstallStep::Verify, DInstallStepStatus::Failed, Some(err.code()));
        Err(err)
    }
}

/// Installs and starts the Windows service: one elevated
/// `duyarga-d-service.exe install --data-dir <dir>` prompt (the elevated child
/// copies itself into `%ProgramFiles%\Duyarga\duyarga-d-service.exe` and
/// registers that protected path), then an unprivileged `sc query`
/// verification. Steps reported: `elevation -> register -> start -> verify`.
pub fn install_with(
    runner: &dyn SystemRunner,
    data_dir: &Path,
    on_step: StepCallback<'_>,
) -> Result<(), PlatformError> {
    if let Err(err) = probe_support_with(runner) {
        on_step(DInstallStep::Elevation, DInstallStepStatus::Failed, Some(err.code()));
        return Err(err);
    }
    if !data_dir.is_absolute() {
        let err = install_failed(format!("data dir must be absolute: {}", data_dir.display()));
        on_step(DInstallStep::Elevation, DInstallStepStatus::Failed, Some(err.code()));
        return Err(err);
    }
    let service_exe = match resolve_service_bin(runner) {
        Ok(path) => path,
        Err(err) => {
            on_step(DInstallStep::Elevation, DInstallStepStatus::Failed, Some(err.code()));
            return Err(err);
        }
    };
    let script = elevated_install_script(&service_exe, data_dir);
    let output = match run_powershell(runner, &script) {
        Ok(output) => output,
        Err(err) => {
            on_step(DInstallStep::Elevation, DInstallStepStatus::Failed, Some(err.code()));
            return Err(err);
        }
    };
    if is_elevation_denied(&output) {
        let err = elevation_denied(
            "administrator approval was cancelled or denied; the D service was not installed",
        );
        on_step(DInstallStep::Elevation, DInstallStepStatus::Denied, Some(err.code()));
        return Err(err);
    }
    if output.code != Some(0) {
        // Elevation succeeded (the child ran) but registration/start failed.
        on_step(DInstallStep::Elevation, DInstallStepStatus::Ok, None);
        let err = install_failed(format!(
            "duyarga-d-service install failed: {}",
            command_error_text(&output)
        ));
        on_step(DInstallStep::Verify, DInstallStepStatus::Failed, Some(err.code()));
        return Err(err);
    }
    on_step(DInstallStep::Elevation, DInstallStepStatus::Ok, None);
    on_step(DInstallStep::Register, DInstallStepStatus::Ok, None);
    on_step(DInstallStep::Start, DInstallStepStatus::Ok, None);
    finish_verify(runner, on_step)
}

/// Stops and removes the service through one elevated PowerShell
/// `-EncodedCommand` script (absolute `sc.exe` paths, idempotent when not
/// installed, removes the protected service binary and directory).
pub fn uninstall_with(runner: &dyn SystemRunner) -> Result<(), PlatformError> {
    let script = uninstall_script(runner);
    let encoded = encode_powershell_command(&script);
    let wrapper = elevated_encoded_wrapper(&powershell_exe(runner), &encoded);
    let output = run_powershell(runner, &wrapper)?;
    if is_elevation_denied(&output) {
        return Err(elevation_denied(
            "administrator approval was cancelled or denied; the D service was not removed",
        ));
    }
    if output.code == Some(0) || output.code == Some(SC_NOT_INSTALLED) {
        return Ok(());
    }
    Err(install_failed(format!(
        "removing the {SERVICE_NAME} service failed: {}",
        command_error_text(&output)
    )))
}

/// OS service state from the unprivileged `sc query` (never touches the D IPC).
pub fn os_state_with(runner: &dyn SystemRunner) -> ServiceOsState {
    query_state(runner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeSystem {
        calls: Mutex<Vec<Vec<String>>>,
        responses: Mutex<Vec<Result<CommandOutput, PlatformError>>>,
        envs: Mutex<Vec<(String, String)>>,
        current_exe: Option<PathBuf>,
    }

    impl FakeSystem {
        fn new() -> Self {
            Self::default()
        }

        fn with_env(self, key: &str, value: &str) -> Self {
            self.envs.lock().unwrap().push((key.to_string(), value.to_string()));
            self
        }

        fn with_current_exe(mut self, path: PathBuf) -> Self {
            self.current_exe = Some(path);
            self
        }

        fn with_responses(self, responses: Vec<Result<CommandOutput, PlatformError>>) -> Self {
            *self.responses.lock().unwrap() = responses;
            self
        }

        fn calls(&self) -> Vec<Vec<String>> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl SystemRunner for FakeSystem {
        fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, PlatformError> {
            self.calls.lock().unwrap().push(
                std::iter::once(program.to_string())
                    .chain(args.iter().map(|a| a.to_string()))
                    .collect(),
            );
            let mut responses = self.responses.lock().unwrap();
            if responses.is_empty() {
                Ok(CommandOutput {
                    success: true,
                    code: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                })
            } else {
                responses.remove(0)
            }
        }

        fn env(&self, key: &str) -> Option<String> {
            self.envs
                .lock()
                .unwrap()
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        }

        fn current_exe(&self) -> Option<PathBuf> {
            self.current_exe.clone()
        }
    }

    fn out(code: i32, stdout: &str, stderr: &str) -> Result<CommandOutput, PlatformError> {
        Ok(CommandOutput {
            success: code == 0,
            code: Some(code),
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
        })
    }

    fn running_query() -> Result<CommandOutput, PlatformError> {
        out(0, "SERVICE_NAME: duyarga-d-service\n        STATE              : 4  RUNNING", "")
    }

    fn stopped_query() -> Result<CommandOutput, PlatformError> {
        out(0, "SERVICE_NAME: duyarga-d-service\n        STATE              : 1  STOPPED", "")
    }

    fn not_installed_query() -> Result<CommandOutput, PlatformError> {
        out(1060, "", "[SC] EnumQueryServicesStatus:OpenService FAILED 1060:")
    }

    const FAKE_POWERSHELL: &str =
        "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe";
    const FAKE_SC: &str = "C:\\Windows\\System32\\sc.exe";

    fn windows_system() -> FakeSystem {
        FakeSystem::new()
            .with_env("SystemRoot", "C:\\Windows")
            .with_env("ProgramFiles", "C:\\Program Files")
    }

    type StepLog = std::sync::Arc<Mutex<Vec<(DInstallStep, DInstallStepStatus, Option<String>)>>>;

    fn collect_steps() -> StepLog {
        std::sync::Arc::new(Mutex::new(Vec::new()))
    }

    fn absolute_data_dir() -> PathBuf {
        // Windows-style absolute path (valid for Path::is_absolute on Windows).
        std::env::temp_dir().join("duyarga-data")
    }

    fn wrapper_script(call: &[String]) -> &str {
        call.last().expect("powershell -Command script")
    }

    #[test]
    fn probe_support_requires_a_windows_environment() {
        assert!(probe_support_with(&windows_system()).is_ok());
        let err = probe_support_with(&FakeSystem::new()).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::UnsupportedKernel);
        assert_eq!(err.code(), "UNSUPPORTED_KERNEL");
    }

    #[test]
    fn installs_through_one_elevated_prompt_with_absolute_system_paths() {
        let system = windows_system()
            .with_env(SERVICE_BIN_ENV, "C:\\Program Files\\Duyarga\\duyarga-d-service.exe")
            .with_responses(vec![out(0, "", ""), running_query()]);
        let steps = collect_steps();
        let steps_ref = steps.clone();
        let result = install_with(&system, &absolute_data_dir(), &move |step, status, code| {
            steps_ref.lock().unwrap().push((step, status, code.map(|c| c.to_string())));
        });
        assert_eq!(result, Ok(()));
        let recorded = steps.lock().unwrap().clone();
        assert_eq!(
            recorded,
            vec![
                (DInstallStep::Elevation, DInstallStepStatus::Ok, None),
                (DInstallStep::Register, DInstallStepStatus::Ok, None),
                (DInstallStep::Start, DInstallStepStatus::Ok, None),
                (DInstallStep::Verify, DInstallStepStatus::Ok, None),
            ]
        );
        let calls = system.calls();
        assert_eq!(calls.len(), 2, "elevated install + sc query");
        assert_eq!(
            calls[0][0], FAKE_POWERSHELL,
            "PowerShell is invoked by its absolute System32 path (no PATH lookup)"
        );
        let script = wrapper_script(&calls[0]);
        assert!(script.contains("-Verb RunAs"), "{script}");
        assert!(script.contains("duyarga-d-service.exe"), "{script}");
        assert!(script.contains("install --data-dir"), "{script}");
        assert!(script.contains(&absolute_data_dir().to_string_lossy().to_string()), "{script}");
        assert_eq!(
            calls[1].join(" "),
            format!("{FAKE_SC} query duyarga-d-service"),
            "sc query uses the absolute System32 path"
        );
        assert!(
            !calls.iter().any(|c| c[0] == "sc.exe" || c[0] == "powershell.exe"),
            "no bare (PATH-resolved) system binary is ever spawned: {calls:?}"
        );
    }

    #[test]
    fn cancelled_uac_prompt_maps_to_elevation_denied() {
        let system = windows_system()
            .with_env(SERVICE_BIN_ENV, "C:\\bin\\duyarga-d-service.exe")
            .with_responses(vec![out(
                ELEVATION_DENIED_EXIT,
                ELEVATION_DENIED_MARKER,
                "",
            )]);
        let steps = collect_steps();
        let steps_ref = steps.clone();
        let err = install_with(&system, &absolute_data_dir(), &move |step, status, code| {
            steps_ref.lock().unwrap().push((step, status, code.map(|c| c.to_string())));
        })
        .unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::ElevationDenied);
        assert_eq!(err.code(), "D_ELEVATION_DENIED");
        let recorded = steps.lock().unwrap().clone();
        assert_eq!(
            recorded,
            vec![(DInstallStep::Elevation, DInstallStepStatus::Denied, Some("D_ELEVATION_DENIED".to_string()))]
        );
        assert_eq!(system.calls().len(), 1, "no verification query after a denied prompt");
    }

    #[test]
    fn child_failure_after_elevation_reports_install_failed_at_verify() {
        let system = windows_system()
            .with_env(SERVICE_BIN_ENV, "C:\\bin\\duyarga-d-service.exe")
            .with_responses(vec![out(1, "", "duyarga-d-service: D_ELEVATION_DENIED: access denied")]);
        let steps = collect_steps();
        let steps_ref = steps.clone();
        let err = install_with(&system, &absolute_data_dir(), &move |step, status, code| {
            steps_ref.lock().unwrap().push((step, status, code.map(|c| c.to_string())));
        })
        .unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
        assert_eq!(err.code(), "D_INSTALL_FAILED");
        let recorded = steps.lock().unwrap().clone();
        assert_eq!(
            recorded,
            vec![
                (DInstallStep::Elevation, DInstallStepStatus::Ok, None),
                (DInstallStep::Verify, DInstallStepStatus::Failed, Some("D_INSTALL_FAILED".to_string())),
            ]
        );
    }

    #[test]
    fn service_not_running_after_install_fails_verification() {
        let system = windows_system()
            .with_env(SERVICE_BIN_ENV, "C:\\bin\\duyarga-d-service.exe")
            .with_responses(vec![out(0, "", ""), stopped_query()]);
        let steps = collect_steps();
        let steps_ref = steps.clone();
        let err = install_with(&system, &absolute_data_dir(), &move |step, status, code| {
            steps_ref.lock().unwrap().push((step, status, code.map(|c| c.to_string())));
        })
        .unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
        let recorded = steps.lock().unwrap().clone();
        assert_eq!(
            recorded.last(),
            Some(&(DInstallStep::Verify, DInstallStepStatus::Failed, Some("D_INSTALL_FAILED".to_string())))
        );
    }

    #[test]
    fn install_rejects_relative_data_dir_missing_binary_and_relative_override() {
        let system = windows_system().with_env(SERVICE_BIN_ENV, "C:\\bin\\duyarga-d-service.exe");
        let steps = collect_steps();
        let err = install_with(&system, Path::new("relative/data"), &|step, status, code| {
            steps.lock().unwrap().push((step, status, code.map(|c| c.to_string())));
        })
        .unwrap_err();
        assert!(err.message.contains("absolute"), "{}", err.message);
        assert!(system.calls().is_empty());

        // A relative override is rejected: the elevated child must be an
        // absolute path (S3-01).
        let system = windows_system().with_env(SERVICE_BIN_ENV, "bin\\duyarga-d-service.exe");
        let err = install_with(&system, &absolute_data_dir(), &|_, _, _| {}).unwrap_err();
        assert!(err.message.contains("absolute path"), "{}", err.message);
        assert!(system.calls().is_empty(), "no elevated prompt for a relative override");

        // No env override, no sibling file -> missing binary error, no prompting.
        let system = windows_system().with_current_exe(PathBuf::from("C:\\nowhere\\duyarga.exe"));
        let err = install_with(&system, &absolute_data_dir(), &|_, _, _| {}).unwrap_err();
        assert!(err.message.contains("duyarga-d-service.exe"), "{}", err.message);
        assert!(system.calls().is_empty());
    }

    #[test]
    fn install_resolves_the_sibling_binary_next_to_the_application() {
        let exe_dir = std::env::temp_dir().join(format!("duyarga-winops-{}", std::process::id()));
        std::fs::create_dir_all(&exe_dir).unwrap();
        let service_exe = exe_dir.join(SERVICE_BIN_NAME);
        std::fs::write(&service_exe, b"").unwrap();
        let system = windows_system()
            .with_current_exe(exe_dir.join("duyarga.exe"))
            .with_responses(vec![out(0, "", ""), running_query()]);
        assert_eq!(install_with(&system, &absolute_data_dir(), &|_, _, _| {}), Ok(()));
        let calls = system.calls();
        let script = wrapper_script(&calls[0]);
        assert!(
            script.contains(&ps_single_quote(&service_exe.to_string_lossy())),
            "{script}"
        );
        let _ = std::fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn protected_service_path_is_under_program_files_and_never_the_user_profile() {
        let system = windows_system();
        let protected = protected_service_exe(&system).unwrap();
        assert_eq!(
            protected,
            PathBuf::from("C:\\Program Files\\Duyarga\\duyarga-d-service.exe")
        );
        assert!(!protected.to_string_lossy().to_lowercase().contains("appdata"));
        // SystemDrive fallback when ProgramFiles is missing.
        let system = FakeSystem::new().with_env("SystemDrive", "D:");
        assert_eq!(
            protected_service_exe(&system).unwrap(),
            PathBuf::from("D:\\Program Files\\Duyarga\\duyarga-d-service.exe")
        );
        assert!(protected_service_exe(&FakeSystem::new()).is_none());
    }

    #[test]
    fn uninstall_runs_one_elevated_encoded_command_and_is_idempotent() {
        let system = windows_system().with_responses(vec![out(0, "", "")]);
        assert_eq!(uninstall_with(&system), Ok(()));
        let calls = system.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0][0], FAKE_POWERSHELL, "absolute PowerShell path");
        let wrapper = wrapper_script(&calls[0]);
        assert!(wrapper.contains("-Verb RunAs"), "{wrapper}");
        assert!(wrapper.contains("-EncodedCommand"), "{wrapper}");
        assert!(!wrapper.contains(".ps1"), "no temporary script file: {wrapper}");
        // Decode the encoded script and verify the absolute paths.
        let encoded = wrapper
            .split("-EncodedCommand ")
            .nth(1)
            .and_then(|rest| rest.split('\'').next())
            .expect("encoded command present");
        let script = decode_powershell_command(encoded).expect("valid UTF-16LE base64");
        assert!(script.contains(&format!("& '{FAKE_SC}' stop duyarga-d-service")), "{script}");
        assert!(script.contains(&format!("& '{FAKE_SC}' delete duyarga-d-service")), "{script}");
        assert!(script.contains("1060"), "{script}");
        assert!(script.contains("'C:\\Program Files\\Duyarga\\duyarga-d-service.exe'"), "{script}");
        assert!(script.contains("Remove-Item"), "{script}");

        // Idempotent: a clean exit is Ok.
        let system = windows_system().with_responses(vec![out(0, "", "")]);
        assert_eq!(uninstall_with(&system), Ok(()));
    }

    #[test]
    fn uninstall_maps_denied_prompt_and_failure() {
        let system = windows_system().with_responses(vec![out(
            ELEVATION_DENIED_EXIT,
            ELEVATION_DENIED_MARKER,
            "",
        )]);
        let err = uninstall_with(&system).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::ElevationDenied);
        assert_eq!(err.code(), "D_ELEVATION_DENIED");

        let system = windows_system().with_responses(vec![out(5, "", "Access is denied.")]);
        let err = uninstall_with(&system).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
        assert!(err.message.contains("Access is denied"), "{}", err.message);
    }

    #[test]
    fn os_state_maps_sc_query_results_through_the_absolute_sc_path() {
        let system = windows_system().with_responses(vec![running_query()]);
        assert_eq!(os_state_with(&system), ServiceOsState::Running);
        assert_eq!(system.calls()[0][0], FAKE_SC);
        let system = windows_system().with_responses(vec![stopped_query()]);
        assert_eq!(os_state_with(&system), ServiceOsState::Stopped);
        let system = windows_system().with_responses(vec![not_installed_query()]);
        assert_eq!(os_state_with(&system), ServiceOsState::NotInstalled);
        let system = windows_system().with_responses(vec![out(0, "STATE : 2 START_PENDING", "")]);
        assert_eq!(os_state_with(&system), ServiceOsState::Unknown);
        // A runner failure never panics: Unknown.
        let system = windows_system().with_responses(vec![Err(install_failed("cannot run sc.exe"))]);
        assert_eq!(os_state_with(&system), ServiceOsState::Unknown);
    }

    #[test]
    fn system_paths_come_from_system_root_or_the_win32_system_directory() {
        let system = windows_system();
        assert_eq!(system32_dir(&system), "C:\\Windows\\System32");
        assert_eq!(sc_exe(&system), FAKE_SC);
        assert_eq!(powershell_exe(&system), FAKE_POWERSHELL);
        // Without SystemRoot the real GetSystemDirectoryW (or fallback) is
        // used, which is still an absolute path ending in System32.
        let bare = FakeSystem::new();
        let dir = system32_dir(&bare);
        assert!(dir.to_lowercase().ends_with("\\system32"), "{dir}");
        assert!(Path::new(&dir).is_absolute(), "{dir}");
    }

    #[test]
    fn powershell_scripts_escape_single_quotes_and_quote_the_data_dir() {
        let dir = Path::new("C:\\Users\\O'Brien\\App Data\\Duyarga");
        let exe = Path::new("C:\\Program Files\\O'Duyarga\\duyarga-d-service.exe");
        let script = elevated_install_script(exe, dir);
        assert!(script.contains("O''Duyarga"), "{script}");
        assert!(script.contains("O''Brien"), "{script}");
        assert!(script.contains("install --data-dir \"C:\\Users\\O''Brien\\App Data\\Duyarga\""), "{script}");
        let encoded = encode_powershell_command("Write-Output 'ok'");
        assert_eq!(decode_powershell_command(&encoded).as_deref(), Some("Write-Output 'ok'"));
        let wrapper = elevated_encoded_wrapper(FAKE_POWERSHELL, &encoded);
        assert!(wrapper.contains(&format!("-FilePath '{FAKE_POWERSHELL}'")), "{wrapper}");
        assert!(wrapper.contains(&format!("-EncodedCommand {encoded}")), "{wrapper}");
    }

    #[test]
    fn ops_returns_a_send_sync_windows_implementation() {
        let ops = super::super::ops();
        let state = ops.os_state();
        assert!(matches!(
            state,
            ServiceOsState::NotInstalled | ServiceOsState::Stopped | ServiceOsState::Running | ServiceOsState::Unknown
        ));
    }
}
