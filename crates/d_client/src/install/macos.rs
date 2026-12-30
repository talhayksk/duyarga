//! macOS D service install/OS-state operations (architecture §6.6, §13.5).
//!
//! Privileged steps run through `osascript ... with administrator privileges`
//! (the macOS elevation dialog); the Network Extension system extension
//! (`app.duyarga.desktop.ne`) must be installed and approved by the user in
//! System Settings and is verified through `systemextensionsctl list`; the
//! launchd daemon (`app.duyarga.d-service`) is verified through `launchctl`.
//! `std::process::Command` is allowed only here, in `windows.rs`/`linux.rs`
//! and in `d_service/src/platform_*.rs` inside module D.
//!
//! Every command interaction goes through `CommandRunner` so the complete
//! decision logic (steps, error-kind mapping to `D_PERMISSION_REQUIRED` /
//! `D_INSTALL_FAILED` / `D_ELEVATION_DENIED`) is unit-tested on Windows with
//! a fake runner. Real macOS command execution is ⚠ not verified in this
//! environment.

use super::{DPlatformOps, PlatformError, PlatformErrorKind, ServiceOsState, StepCallback};
use duyarga_contract::d_event::{DInstallStep, DInstallStepStatus};
use std::path::{Path, PathBuf};

/// Network Extension system extension bundle identifier.
pub const NE_EXTENSION_BUNDLE_ID: &str = "app.duyarga.desktop.ne";
/// launchd daemon label and plist path for `duyarga-d-service`.
pub const LAUNCHD_LABEL: &str = "app.duyarga.d-service";
pub const LAUNCHD_PLIST_PATH: &str = "/Library/LaunchDaemons/app.duyarga.d-service.plist";
/// Optional override for the `duyarga-d-service` binary path.
pub const SERVICE_BINARY_ENV: &str = "DUYARGA_D_SERVICE_BIN";

const OSASCRIPT: &str = "/usr/bin/osascript";
const SYSTEMEXTENSIONSCTL: &str = "/usr/bin/systemextensionsctl";
const LAUNCHCTL: &str = "/bin/launchctl";

/// Captured output of one OS command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Abstraction over spawning the macOS helper tools (fakeable in tests).
pub trait CommandRunner: Send + Sync {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, String>;
}

/// Production runner backed by `std::process::Command`.
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, String> {
        let output = std::process::Command::new(program)
            .args(args)
            .output()
            .map_err(|err| format!("failed to run {program}: {err}"))?;
        Ok(CommandOutput {
            success: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        })
    }
}

/// Activation state of the Network Extension system extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionActivation {
    /// Listed with `[activated enabled]`.
    Active,
    /// Listed but not enabled/activated (waiting for user, terminated, ...).
    InstalledInactive,
    /// Not listed by `systemextensionsctl`.
    NotInstalled,
}

/// Parses `systemextensionsctl list` output for the Duyarga extension.
pub fn parse_systemextension_state(output: &str, bundle_id: &str) -> ExtensionActivation {
    for line in output.lines() {
        if !line.contains(bundle_id) {
            continue;
        }
        let state = line
            .rfind('[')
            .and_then(|start| line[start..].find(']').map(|end| &line[start + 1..start + end]))
            .unwrap_or("");
        let normalized = state.to_ascii_lowercase();
        if normalized.contains("activated") && normalized.contains("enabled") {
            return ExtensionActivation::Active;
        }
        return ExtensionActivation::InstalledInactive;
    }
    ExtensionActivation::NotInstalled
}

/// Resolves the `duyarga-d-service` binary: explicit env override (absolute)
/// wins, otherwise `<exe_dir>/duyarga-d-service`.
pub fn resolve_service_binary(
    exe_dir: Option<&Path>,
    env_override: Option<&str>,
) -> Result<PathBuf, PlatformError> {
    if let Some(raw) = env_override.map(str::trim).filter(|value| !value.is_empty()) {
        if !raw.starts_with('/') {
            return Err(PlatformError::new(
                PlatformErrorKind::InstallFailed,
                format!("{SERVICE_BINARY_ENV} must be an absolute path: {raw}"),
            ));
        }
        return Ok(PathBuf::from(raw));
    }
    let dir = exe_dir.ok_or_else(|| {
        PlatformError::new(
            PlatformErrorKind::InstallFailed,
            "cannot resolve the Duyarga executable directory for duyarga-d-service",
        )
    })?;
    // Build the POSIX path explicitly so the result is identical regardless of
    // the host OS that runs the tests.
    let dir = dir.to_string_lossy();
    let trimmed = dir.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(PlatformError::new(
            PlatformErrorKind::InstallFailed,
            "cannot resolve the Duyarga executable directory for duyarga-d-service",
        ));
    }
    Ok(PathBuf::from(format!("{trimmed}/duyarga-d-service")))
}

/// POSIX shell single-quoting for one argument.
pub fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Escapes a value for use inside an AppleScript double-quoted string.
pub fn applescript_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Builds the AppleScript payload that runs `command` as administrator.
pub fn elevated_shell_script(command: &str) -> String {
    format!(
        "do shell script \"{}\" with administrator privileges",
        applescript_escape(command)
    )
}

fn data_dir_arg(data_dir: &Path) -> Result<String, PlatformError> {
    let raw = data_dir.to_string_lossy().to_string();
    if !raw.starts_with('/') {
        return Err(PlatformError::new(
            PlatformErrorKind::InstallFailed,
            format!("macOS D service data directory must be an absolute path: {raw}"),
        ));
    }
    Ok(raw)
}

fn is_user_canceled(output: &CommandOutput) -> bool {
    let combined = format!("{} {}", output.stderr, output.stdout).to_ascii_lowercase();
    combined.contains("user canceled")
        || combined.contains("user cancelled")
        || combined.contains("-128")
}

fn describe_failure(output: &CommandOutput) -> String {
    let stderr = output.stderr.trim();
    if !stderr.is_empty() {
        stderr.to_string()
    } else {
        output.stdout.trim().to_string()
    }
}

/// True when `launchctl print system/<label>` shows a running job with a pid.
pub fn is_launchctl_running(output: &str) -> bool {
    let mut running = false;
    let mut has_pid = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed == "state = running" {
            running = true;
        }
        if let Some(value) = trimmed.strip_prefix("pid = ") {
            if value.trim().parse::<u32>().is_ok() {
                has_pid = true;
            }
        }
    }
    running && has_pid
}

fn unsupported_platform(os: &str) -> PlatformError {
    PlatformError::new(
        PlatformErrorKind::UnsupportedKernel,
        format!("macOS D service operations are only available on macOS (host os: {os})"),
    )
}

fn extension_list(runner: &dyn CommandRunner) -> Result<ExtensionActivation, PlatformError> {
    let output = runner
        .run(SYSTEMEXTENSIONSCTL, &["list"])
        .map_err(|err| PlatformError::new(PlatformErrorKind::InstallFailed, err))?;
    if !output.success {
        return Err(PlatformError::new(
            PlatformErrorKind::InstallFailed,
            format!(
                "systemextensionsctl list failed: {}",
                describe_failure(&output)
            ),
        ));
    }
    Ok(parse_systemextension_state(&output.stdout, NE_EXTENSION_BUNDLE_ID))
}

fn extension_permission_error(state: ExtensionActivation) -> PlatformError {
    let message = match state {
        ExtensionActivation::Active => "Network Extension is active".to_string(),
        ExtensionActivation::InstalledInactive => format!(
            "Duyarga Network Extension {NE_EXTENSION_BUNDLE_ID} is installed but not activated; approve the system extension and enable the Duyarga network filter in System Settings > Privacy & Security"
        ),
        ExtensionActivation::NotInstalled => format!(
            "Duyarga Network Extension {NE_EXTENSION_BUNDLE_ID} is not installed; install the Duyarga app with its system extension and approve it in System Settings > Privacy & Security"
        ),
    };
    PlatformError::new(PlatformErrorKind::PermissionRequired, message)
}

/// Probe: checks (no side effects) that the host is macOS and the Network
/// Extension system extension is installed and activated.
pub fn probe_support_with(runner: &dyn CommandRunner, os: &str) -> Result<(), PlatformError> {
    if os != "macos" {
        return Err(unsupported_platform(os));
    }
    match extension_list(runner)? {
        ExtensionActivation::Active => Ok(()),
        other => Err(extension_permission_error(other)),
    }
}

/// Install: `elevation` (osascript admin runs `duyarga-d-service install`),
/// `register` (Network Extension approval check), `start` (launchd job
/// loaded) and `verify` (launchd job running).
pub fn install_with(
    runner: &dyn CommandRunner,
    os: &str,
    data_dir: &Path,
    exe_dir: Option<&Path>,
    env_override: Option<&str>,
    on_step: StepCallback<'_>,
) -> Result<(), PlatformError> {
    if os != "macos" {
        let err = unsupported_platform(os);
        on_step(DInstallStep::Elevation, DInstallStepStatus::Failed, Some(err.code()));
        return Err(err);
    }
    let data_dir_arg = match data_dir_arg(data_dir) {
        Ok(value) => value,
        Err(err) => {
            on_step(DInstallStep::Elevation, DInstallStepStatus::Failed, Some(err.code()));
            return Err(err);
        }
    };
    let binary = match resolve_service_binary(exe_dir, env_override) {
        Ok(path) => path,
        Err(err) => {
            on_step(DInstallStep::Elevation, DInstallStepStatus::Failed, Some(err.code()));
            return Err(err);
        }
    };

    // Step 1: elevation - run the privileged helper install as administrator.
    let install_cmd = format!(
        "{} install --data-dir {}",
        shell_single_quote(&binary.to_string_lossy()),
        shell_single_quote(&data_dir_arg)
    );
    let script = elevated_shell_script(&install_cmd);
    let elevation = match runner.run(OSASCRIPT, &["-e", &script]) {
        Ok(output) if output.success => Ok(()),
        Ok(output) if is_user_canceled(&output) => {
            let err = PlatformError::new(
                PlatformErrorKind::ElevationDenied,
                "administrator authorization was canceled; the Duyarga D service was not installed",
            );
            on_step(DInstallStep::Elevation, DInstallStepStatus::Denied, Some(err.code()));
            return Err(err);
        }
        Ok(output) => {
            let err = PlatformError::new(
                PlatformErrorKind::InstallFailed,
                format!(
                    "duyarga-d-service install failed: {}",
                    describe_failure(&output)
                ),
            );
            on_step(DInstallStep::Elevation, DInstallStepStatus::Failed, Some(err.code()));
            return Err(err);
        }
        Err(err) => {
            let err = PlatformError::new(PlatformErrorKind::InstallFailed, err);
            on_step(DInstallStep::Elevation, DInstallStepStatus::Failed, Some(err.code()));
            return Err(err);
        }
    };
    elevation?;
    on_step(DInstallStep::Elevation, DInstallStepStatus::Ok, None);

    // Step 2: register - the Network Extension must be installed + approved.
    let activation = match extension_list(runner) {
        Ok(state) => state,
        Err(err) => {
            on_step(DInstallStep::Register, DInstallStepStatus::Failed, Some(err.code()));
            return Err(err);
        }
    };
    if activation != ExtensionActivation::Active {
        let err = extension_permission_error(activation);
        on_step(DInstallStep::Register, DInstallStepStatus::Failed, Some(err.code()));
        return Err(err);
    }
    on_step(DInstallStep::Register, DInstallStepStatus::Ok, None);

    // Step 3: start - launchd job must be loaded.
    let label = format!("system/{LAUNCHD_LABEL}");
    let start = match runner.run(LAUNCHCTL, &["print", &label]) {
        Ok(output) if output.success => Ok(output),
        Ok(output) => Err(PlatformError::new(
            PlatformErrorKind::InstallFailed,
            format!(
                "launchd job {LAUNCHD_LABEL} is not loaded after install: {}",
                describe_failure(&output)
            ),
        )),
        Err(err) => Err(PlatformError::new(PlatformErrorKind::InstallFailed, err)),
    };
    let loaded = match start {
        Ok(output) => output,
        Err(err) => {
            on_step(DInstallStep::Start, DInstallStepStatus::Failed, Some(err.code()));
            return Err(err);
        }
    };
    on_step(DInstallStep::Start, DInstallStepStatus::Ok, None);

    // Step 4: verify - launchd job must be running with a pid.
    if is_launchctl_running(&loaded.stdout) {
        on_step(DInstallStep::Verify, DInstallStepStatus::Ok, None);
        return Ok(());
    }
    let err = PlatformError::new(
        PlatformErrorKind::InstallFailed,
        format!("Duyarga D service ({LAUNCHD_LABEL}) did not reach the running state after install"),
    );
    on_step(DInstallStep::Verify, DInstallStepStatus::Failed, Some(err.code()));
    Err(err)
}

/// Uninstall: asks for administrator authorization once and removes the
/// launchd job + daemon plist (the service binary's own `uninstall` verb does
/// the same; this path works without a data directory).
pub fn uninstall_with(
    runner: &dyn CommandRunner,
    os: &str,
    _exe_dir: Option<&Path>,
    _env_override: Option<&str>,
) -> Result<(), PlatformError> {
    if os != "macos" {
        return Err(unsupported_platform(os));
    }
    let label = format!("system/{LAUNCHD_LABEL}");
    let command = format!(
        "{} bootout {} >/dev/null 2>&1 || true; {} disable {} >/dev/null 2>&1 || true; /bin/rm -f {}",
        shell_single_quote(LAUNCHCTL),
        shell_single_quote(&label),
        shell_single_quote(LAUNCHCTL),
        shell_single_quote(&label),
        shell_single_quote(LAUNCHD_PLIST_PATH)
    );
    let script = elevated_shell_script(&command);
    match runner.run(OSASCRIPT, &["-e", &script]) {
        Ok(output) if output.success => Ok(()),
        Ok(output) if is_user_canceled(&output) => Err(PlatformError::new(
            PlatformErrorKind::ElevationDenied,
            "administrator authorization was canceled; the Duyarga D service was not removed",
        )),
        Ok(output) => Err(PlatformError::new(
            PlatformErrorKind::InstallFailed,
            format!(
                "uninstalling the Duyarga D service failed: {}",
                describe_failure(&output)
            ),
        )),
        Err(err) => Err(PlatformError::new(PlatformErrorKind::InstallFailed, err)),
    }
}

/// OS service state from launchd. `plist_exists` is injected so the decision
/// table is testable without touching the filesystem.
pub fn os_state_with(
    runner: &dyn CommandRunner,
    os: &str,
    plist_exists: bool,
) -> ServiceOsState {
    if os != "macos" {
        return ServiceOsState::Unknown;
    }
    let label = format!("system/{LAUNCHD_LABEL}");
    match runner.run(LAUNCHCTL, &["print", &label]) {
        Ok(output) if output.success => {
            if is_launchctl_running(&output.stdout) {
                ServiceOsState::Running
            } else {
                ServiceOsState::Stopped
            }
        }
        Ok(_) => {
            if plist_exists {
                ServiceOsState::Stopped
            } else {
                ServiceOsState::NotInstalled
            }
        }
        Err(_) => ServiceOsState::Unknown,
    }
}

fn current_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

/// macOS `DPlatformOps` implementation (production: `SystemRunner`).
pub struct MacosOps;

impl DPlatformOps for MacosOps {
    fn probe_support(&self) -> Result<(), PlatformError> {
        probe_support_with(&SystemRunner, std::env::consts::OS)
    }

    fn install(&self, data_dir: &Path, on_step: StepCallback<'_>) -> Result<(), PlatformError> {
        let exe_dir = current_exe_dir();
        let env_override = std::env::var(SERVICE_BINARY_ENV).ok();
        install_with(
            &SystemRunner,
            std::env::consts::OS,
            data_dir,
            exe_dir.as_deref(),
            env_override.as_deref(),
            on_step,
        )
    }

    fn uninstall(&self) -> Result<(), PlatformError> {
        let exe_dir = current_exe_dir();
        let env_override = std::env::var(SERVICE_BINARY_ENV).ok();
        uninstall_with(
            &SystemRunner,
            std::env::consts::OS,
            exe_dir.as_deref(),
            env_override.as_deref(),
        )
    }

    fn os_state(&self) -> ServiceOsState {
        os_state_with(
            &SystemRunner,
            std::env::consts::OS,
            Path::new(LAUNCHD_PLIST_PATH).exists(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeRunner {
        responses: Mutex<VecDeque<Result<CommandOutput, String>>>,
        calls: Mutex<Vec<(String, Vec<String>)>>,
    }

    impl FakeRunner {
        fn with(responses: Vec<Result<CommandOutput, String>>) -> Self {
            Self {
                responses: Mutex::new(responses.into_iter().collect()),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<(String, Vec<String>)> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, String> {
            self.calls
                .lock()
                .unwrap()
                .push((program.to_string(), args.iter().map(|a| a.to_string()).collect()));
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(format!("unexpected command: {program}")))
        }
    }

    fn ok(stdout: &str) -> Result<CommandOutput, String> {
        Ok(CommandOutput {
            success: true,
            stdout: stdout.to_string(),
            stderr: String::new(),
        })
    }

    fn fail(stderr: &str) -> Result<CommandOutput, String> {
        Ok(CommandOutput {
            success: false,
            stdout: String::new(),
            stderr: stderr.to_string(),
        })
    }

    const EXT_ACTIVE: &str = "1 extension(s)\n--- com.apple.system_extension.network_extension\nenabled\tactive\tteamID\tbundleID (version)\tname\t[state]\n*\t*\tABCDE12345\tapp.duyarga.desktop.ne (1.0/1)\tDuyarga NE\t[activated enabled]\n";
    const EXT_INACTIVE: &str = "1 extension(s)\n--- com.apple.system_extension.network_extension\nenabled\tactive\tteamID\tbundleID (version)\tname\t[state]\n*\t*\tABCDE12345\tapp.duyarga.desktop.ne (1.0/1)\tDuyarga NE\t[activated waiting for user]\n";
    const LAUNCHD_RUNNING: &str = "system/app.duyarga.d-service = {\n\tstate = running\n\tpid = 4242\n}\n";
    const LAUNCHD_WAITING: &str = "system/app.duyarga.d-service = {\n\tstate = waiting\n}\n";

    #[derive(Default)]
    struct Steps {
        log: Mutex<Vec<(DInstallStep, DInstallStepStatus, Option<String>)>>,
    }

    impl Steps {
        fn callback(&self) -> impl Fn(DInstallStep, DInstallStepStatus, Option<&str>) + '_ {
            move |step, status, code| {
                self.log
                    .lock()
                    .unwrap()
                    .push((step, status, code.map(str::to_string)));
            }
        }

        fn take(&self) -> Vec<(DInstallStep, DInstallStepStatus, Option<String>)> {
            std::mem::take(&mut *self.log.lock().unwrap())
        }
    }

    // -- pure parsers / quoting ---------------------------------------------

    #[test]
    fn systemextension_parser_distinguishes_active_inactive_and_missing() {
        assert_eq!(
            parse_systemextension_state(EXT_ACTIVE, NE_EXTENSION_BUNDLE_ID),
            ExtensionActivation::Active
        );
        assert_eq!(
            parse_systemextension_state(EXT_INACTIVE, NE_EXTENSION_BUNDLE_ID),
            ExtensionActivation::InstalledInactive
        );
        assert_eq!(
            parse_systemextension_state("no extensions\n", NE_EXTENSION_BUNDLE_ID),
            ExtensionActivation::NotInstalled
        );
        assert_eq!(
            parse_systemextension_state("", NE_EXTENSION_BUNDLE_ID),
            ExtensionActivation::NotInstalled
        );
        let other = "1 extension(s)\n*\t*\tTEAM\tcom.example.other (1.0/1)\tOther\t[activated enabled]\n";
        assert_eq!(
            parse_systemextension_state(other, NE_EXTENSION_BUNDLE_ID),
            ExtensionActivation::NotInstalled
        );
    }

    #[test]
    fn launchctl_running_parser_requires_state_running_and_numeric_pid() {
        assert!(is_launchctl_running(LAUNCHD_RUNNING));
        assert!(!is_launchctl_running(LAUNCHD_WAITING));
        assert!(!is_launchctl_running("system/app.duyarga.d-service = {\n\tstate = running\n}\n"));
        assert!(!is_launchctl_running("system/app.duyarga.d-service = {\n\tpid = 42\n}\n"));
        assert!(!is_launchctl_running(""));
    }

    #[test]
    fn shell_and_applescript_quoting_escape_embedded_quotes() {
        assert_eq!(shell_single_quote("/simple/path"), "'/simple/path'");
        assert_eq!(
            shell_single_quote("/Users/o'brien/Duyarga data"),
            "'/Users/o'\\''brien/Duyarga data'"
        );
        assert_eq!(applescript_escape("a\"b\\c"), "a\\\"b\\\\c");
        let script = elevated_shell_script("'/bin/launchctl' print \"x\"");
        assert!(script.starts_with("do shell script \""));
        assert!(script.ends_with("\" with administrator privileges"));
        assert!(script.contains("\\\"x\\\""));
    }

    #[test]
    fn service_binary_resolution_prefers_absolute_override_then_exe_dir() {
        assert_eq!(
            resolve_service_binary(Some(Path::new("/Applications/Duyarga.app/Contents/MacOS")), None).unwrap(),
            PathBuf::from("/Applications/Duyarga.app/Contents/MacOS/duyarga-d-service")
        );
        assert_eq!(
            resolve_service_binary(None, Some("/usr/local/libexec/duyarga-d-service")).unwrap(),
            PathBuf::from("/usr/local/libexec/duyarga-d-service")
        );
        assert_eq!(
            resolve_service_binary(Some(Path::new("/app")), Some("relative/bin")).unwrap_err().kind,
            PlatformErrorKind::InstallFailed
        );
        assert_eq!(
            resolve_service_binary(None, None).unwrap_err().kind,
            PlatformErrorKind::InstallFailed
        );
    }

    // -- probe ---------------------------------------------------------------

    #[test]
    fn probe_off_macos_is_unsupported_kernel() {
        let runner = FakeRunner::default();
        let err = probe_support_with(&runner, "windows").unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::UnsupportedKernel);
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn probe_active_extension_succeeds_with_one_systemextensionsctl_call() {
        let runner = FakeRunner::with(vec![ok(EXT_ACTIVE)]);
        probe_support_with(&runner, "macos").unwrap();
        let calls = runner.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, SYSTEMEXTENSIONSCTL);
        assert_eq!(calls[0].1, vec!["list".to_string()]);
    }

    #[test]
    fn probe_inactive_or_missing_extension_maps_to_permission_required() {
        for response in [ok(EXT_INACTIVE), ok("0 extension(s)\n")] {
            let runner = FakeRunner::with(vec![response]);
            let err = probe_support_with(&runner, "macos").unwrap_err();
            assert_eq!(err.kind, PlatformErrorKind::PermissionRequired);
            assert_eq!(err.code(), "D_PERMISSION_REQUIRED");
            assert!(err.message.contains(NE_EXTENSION_BUNDLE_ID), "msg: {}", err.message);
        }
    }

    #[test]
    fn probe_tool_failure_maps_to_install_failed() {
        let runner = FakeRunner::with(vec![fail("systemextensionsctl: not permitted")]);
        let err = probe_support_with(&runner, "macos").unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
        assert_eq!(err.code(), "D_INSTALL_FAILED");
        let runner = FakeRunner::with(vec![Err("cannot spawn".to_string())]);
        let err = probe_support_with(&runner, "macos").unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
    }

    // -- install -------------------------------------------------------------

    #[test]
    fn install_success_emits_all_four_ok_steps_and_uses_elevated_osascript() {
        let runner = FakeRunner::with(vec![ok(""), ok(EXT_ACTIVE), ok(LAUNCHD_RUNNING)]);
        let steps = Steps::default();
        install_with(
            &runner,
            "macos",
            Path::new("/Library/Application Support/Duyarga/data"),
            Some(Path::new("/Applications/Duyarga.app/Contents/MacOS")),
            None,
            &steps.callback(),
        )
        .unwrap();
        assert_eq!(
            steps.take(),
            vec![
                (DInstallStep::Elevation, DInstallStepStatus::Ok, None),
                (DInstallStep::Register, DInstallStepStatus::Ok, None),
                (DInstallStep::Start, DInstallStepStatus::Ok, None),
                (DInstallStep::Verify, DInstallStepStatus::Ok, None),
            ]
        );
        let calls = runner.calls();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0].0, OSASCRIPT);
        assert_eq!(calls[0].1[0], "-e");
        let script = &calls[0].1[1];
        assert!(script.contains("with administrator privileges"));
        assert!(script.contains("'/Applications/Duyarga.app/Contents/MacOS/duyarga-d-service' install --data-dir '/Library/Application Support/Duyarga/data'"));
        assert_eq!(calls[1].0, SYSTEMEXTENSIONSCTL);
        assert_eq!(calls[2].0, LAUNCHCTL);
        assert_eq!(
            calls[2].1,
            vec!["print".to_string(), "system/app.duyarga.d-service".to_string()]
        );
    }

    #[test]
    fn install_elevation_cancel_is_denied_and_stops_immediately() {
        let runner = FakeRunner::with(vec![fail("execution error: User canceled. (-128)")]);
        let steps = Steps::default();
        let err = install_with(
            &runner,
            "macos",
            Path::new("/Library/Application Support/Duyarga/data"),
            Some(Path::new("/app")),
            None,
            &steps.callback(),
        )
        .unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::ElevationDenied);
        assert_eq!(err.code(), "D_ELEVATION_DENIED");
        assert_eq!(
            steps.take(),
            vec![(
                DInstallStep::Elevation,
                DInstallStepStatus::Denied,
                Some("D_ELEVATION_DENIED".to_string())
            )]
        );
        assert_eq!(runner.calls().len(), 1);
    }

    #[test]
    fn install_elevation_other_failure_maps_to_install_failed() {
        let runner = FakeRunner::with(vec![fail("install: plist write failed")]);
        let steps = Steps::default();
        let err = install_with(
            &runner,
            "macos",
            Path::new("/Library/Application Support/Duyarga/data"),
            Some(Path::new("/app")),
            None,
            &steps.callback(),
        )
        .unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
        assert_eq!(err.code(), "D_INSTALL_FAILED");
        assert_eq!(
            steps.take(),
            vec![(
                DInstallStep::Elevation,
                DInstallStepStatus::Failed,
                Some("D_INSTALL_FAILED".to_string())
            )]
        );
    }

    #[test]
    fn install_register_requires_active_extension_and_maps_to_permission_required() {
        let runner = FakeRunner::with(vec![ok(""), ok(EXT_INACTIVE)]);
        let steps = Steps::default();
        let err = install_with(
            &runner,
            "macos",
            Path::new("/Library/Application Support/Duyarga/data"),
            Some(Path::new("/app")),
            None,
            &steps.callback(),
        )
        .unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::PermissionRequired);
        assert_eq!(err.code(), "D_PERMISSION_REQUIRED");
        assert_eq!(
            steps.take(),
            vec![
                (DInstallStep::Elevation, DInstallStepStatus::Ok, None),
                (
                    DInstallStep::Register,
                    DInstallStepStatus::Failed,
                    Some("D_PERMISSION_REQUIRED".to_string())
                ),
            ]
        );
        // No launchctl call was made after the permission failure.
        assert_eq!(runner.calls().len(), 2);
    }

    #[test]
    fn install_start_fails_when_launchctl_print_fails() {
        let runner = FakeRunner::with(vec![ok(""), ok(EXT_ACTIVE), fail("Could not find service")]);
        let steps = Steps::default();
        let err = install_with(
            &runner,
            "macos",
            Path::new("/Library/Application Support/Duyarga/data"),
            Some(Path::new("/app")),
            None,
            &steps.callback(),
        )
        .unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
        assert_eq!(
            steps.take().last().unwrap().0,
            DInstallStep::Start
        );
        assert_eq!(steps.take(), Vec::new());
        assert!(runner.calls().len() == 3);
    }

    #[test]
    fn install_verify_fails_when_job_is_loaded_but_not_running() {
        let runner = FakeRunner::with(vec![ok(""), ok(EXT_ACTIVE), ok(LAUNCHD_WAITING)]);
        let steps = Steps::default();
        let err = install_with(
            &runner,
            "macos",
            Path::new("/Library/Application Support/Duyarga/data"),
            Some(Path::new("/app")),
            None,
            &steps.callback(),
        )
        .unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
        assert!(err.message.contains(LAUNCHD_LABEL), "msg: {}", err.message);
        let log = steps.take();
        assert_eq!(log.len(), 4);
        assert_eq!(
            log[3],
            (
                DInstallStep::Verify,
                DInstallStepStatus::Failed,
                Some("D_INSTALL_FAILED".to_string())
            )
        );
    }

    #[test]
    fn install_rejects_relative_data_dir_or_off_macos_without_spawning() {
        for (os, data_dir) in [("windows", "/abs/data"), ("macos", "relative/data")] {
            let runner = FakeRunner::default();
            let steps = Steps::default();
            let err = install_with(
                &runner,
                os,
                Path::new(data_dir),
                Some(Path::new("/app")),
                None,
                &steps.callback(),
            )
            .unwrap_err();
            assert!(matches!(
                err.kind,
                PlatformErrorKind::UnsupportedKernel | PlatformErrorKind::InstallFailed
            ));
            assert!(runner.calls().is_empty());
            assert_eq!(steps.take().len(), 1);
        }
    }

    #[test]
    fn install_uses_absolute_env_override_for_the_service_binary() {
        let runner = FakeRunner::with(vec![ok(""), ok(EXT_ACTIVE), ok(LAUNCHD_RUNNING)]);
        let steps = Steps::default();
        install_with(
            &runner,
            "macos",
            Path::new("/var/lib/duyarga"),
            None,
            Some("/usr/local/libexec/duyarga-d-service"),
            &steps.callback(),
        )
        .unwrap();
        let script = &runner.calls()[0].1[1];
        assert!(script.contains("'/usr/local/libexec/duyarga-d-service' install --data-dir '/var/lib/duyarga'"));
        assert_eq!(steps.take().len(), 4);
    }

    // -- uninstall -----------------------------------------------------------

    #[test]
    fn uninstall_runs_elevated_bootout_remove_script() {
        let runner = FakeRunner::with(vec![ok("")]);
        uninstall_with(&runner, "macos", None, None).unwrap();
        let calls = runner.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, OSASCRIPT);
        let script = &calls[0].1[1];
        assert!(script.contains("with administrator privileges"));
        assert!(script.contains("bootout 'system/app.duyarga.d-service'"));
        assert!(script.contains("'/Library/LaunchDaemons/app.duyarga.d-service.plist'"));
        assert!(script.contains("/bin/rm -f"));
    }

    #[test]
    fn uninstall_maps_cancel_to_elevation_denied_and_failure_to_install_failed() {
        let runner = FakeRunner::with(vec![fail("User canceled (-128)")]);
        let err = uninstall_with(&runner, "macos", None, None).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::ElevationDenied);
        assert_eq!(err.code(), "D_ELEVATION_DENIED");

        let runner = FakeRunner::with(vec![fail("rm: permission denied")]);
        let err = uninstall_with(&runner, "macos", None, None).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::InstallFailed);
        assert_eq!(err.code(), "D_INSTALL_FAILED");

        let runner = FakeRunner::default();
        let err = uninstall_with(&runner, "windows", None, None).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::UnsupportedKernel);
        assert!(runner.calls().is_empty());
    }

    // -- os_state ------------------------------------------------------------

    #[test]
    fn os_state_maps_launchd_and_plist_states() {
        let running = FakeRunner::with(vec![ok(LAUNCHD_RUNNING)]);
        assert_eq!(os_state_with(&running, "macos", true), ServiceOsState::Running);

        let loaded_not_running = FakeRunner::with(vec![ok(LAUNCHD_WAITING)]);
        assert_eq!(os_state_with(&loaded_not_running, "macos", true), ServiceOsState::Stopped);

        let not_loaded_installed = FakeRunner::with(vec![fail("Could not find service")]);
        assert_eq!(os_state_with(&not_loaded_installed, "macos", true), ServiceOsState::Stopped);

        let not_loaded_missing = FakeRunner::with(vec![fail("Could not find service")]);
        assert_eq!(os_state_with(&not_loaded_missing, "macos", false), ServiceOsState::NotInstalled);

        let tool_error = FakeRunner::with(vec![Err("cannot spawn launchctl".to_string())]);
        assert_eq!(os_state_with(&tool_error, "macos", true), ServiceOsState::Unknown);

        let off_macos = FakeRunner::default();
        assert_eq!(os_state_with(&off_macos, "windows", false), ServiceOsState::Unknown);
        assert!(off_macos.calls().is_empty());
    }

    #[test]
    fn ops_on_non_macos_host_report_unsupported_without_running_tools() {
        if std::env::consts::OS == "macos" {
            return;
        }
        let ops = MacosOps;
        assert_eq!(ops.probe_support().unwrap_err().kind, PlatformErrorKind::UnsupportedKernel);
        let steps = Steps::default();
        let err = ops.install(Path::new("/var/lib/duyarga"), &steps.callback()).unwrap_err();
        assert_eq!(err.kind, PlatformErrorKind::UnsupportedKernel);
        assert_eq!(ops.uninstall().unwrap_err().kind, PlatformErrorKind::UnsupportedKernel);
        assert_eq!(ops.os_state(), ServiceOsState::Unknown);
    }
}
