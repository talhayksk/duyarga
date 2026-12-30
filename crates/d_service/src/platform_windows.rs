//! Windows service integration (architecture §13.5, §6.6): `sc.exe` based
//! registration with restart recovery, start/stop/delete, OS state queries and
//! the `run` entry.
//!
//! `run --data-dir <abs> --foreground` runs the loop on the console; without
//! `--foreground` `run` hosts a real Windows service through the safe
//! `windows-service` crate (`ServiceEntryPoint` + `ServiceControlHandler`).
//! That keeps `#![forbid(unsafe_code)]` in `src/main.rs` intact (architecture
//! §13.8): no `unsafe` is written in this crate. The service is registered as
//! `<exe> run --data-dir <dir>`; the SCM starts it and delivers the same
//! arguments to the service entry point.
//!
//! `std::process::Command` is allowed only in this file and the
//! Linux/macOS siblings inside module D (architecture §13.8).
//!
//! Elevation: `sc create/delete/start` require an elevated token; `sc.exe`
//! exits with the Win32 error code (5 = access denied), which is mapped to a
//! `D_ELEVATION_DENIED` message.

#![allow(dead_code)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Windows service name (architecture §13.5 / P2: "servis adı duyarga-d-service").
pub const SERVICE_NAME: &str = "duyarga-d-service";
/// Display name shown by the service manager.
pub const SERVICE_DISPLAY_NAME: &str = "Duyarga D Monitoring Service";
/// Service description shown by the service manager.
pub const SERVICE_DESCRIPTION: &str =
    "Duyarga outbound data monitoring (metadata only, no content).";
/// Marker printed in error messages that map to `D_ELEVATION_DENIED`.
pub const ELEVATION_DENIED_MARKER: &str = "D_ELEVATION_DENIED";

/// Default verification window after `sc start` (IPC `ping` + state check).
pub const VERIFY_TIMEOUT: Duration = Duration::from_secs(10);
/// Poll interval while verifying.
pub const VERIFY_POLL: Duration = Duration::from_millis(250);

/// Captured output of one external command.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommandOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn combined(&self) -> String {
        let stdout = self.stdout.trim();
        let stderr = self.stderr.trim();
        match (stdout.is_empty(), stderr.is_empty()) {
            (false, false) => format!("{stdout} {stderr}"),
            (false, true) => stdout.to_string(),
            (true, false) => stderr.to_string(),
            (true, true) => String::new(),
        }
    }
}

/// Executes external programs (injectable so command construction and error
/// mapping are unit-testable without touching the SCM).
pub trait CommandRunner: Send + Sync {
    fn run(&self, program: &str, args: &[String]) -> Result<CommandOutput, String>;
}

/// Production runner using `std::process::Command`.
pub struct SystemCommandRunner;

impl CommandRunner for SystemCommandRunner {
    fn run(&self, program: &str, args: &[String]) -> Result<CommandOutput, String> {
        let mut command = Command::new(program);
        command.args(args);
        // S3-01: pin the working directory to System32 so a user-writable
        // directory can never shadow an executable or DLL lookup.
        let system_dir = system32_dir();
        if Path::new(&system_dir).is_dir() {
            command.current_dir(&system_dir);
        }
        let output = command
            .output()
            .map_err(|e| format!("cannot run {program}: {e}"))?;
        Ok(CommandOutput {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

/// Absolute System32 directory from `SystemRoot` (or `GetSystemDirectoryW`
/// when the variable is missing), never a hard-coded `C:\Windows`.
pub fn system32_dir() -> String {
    if let Some(root) = std::env::var("SystemRoot")
        .ok()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
    {
        return format!(
            "{}\\System32",
            root.trim_end_matches(['\\', '/']).replace('/', "\\")
        );
    }
    #[cfg(windows)]
    {
        duyarga_d_agent::win_acl::system32_dir()
    }
    #[cfg(not(windows))]
    {
        r"C:\Windows\System32".to_string()
    }
}

/// Absolute path of `sc.exe` under System32 (S3-01: no PATH lookup).
pub fn sc_exe_path() -> String {
    format!("{}\\sc.exe", system32_dir())
}

/// Directory under Program Files holding the protected service binary.
pub const PROTECTED_DIR_NAME: &str = "Duyarga";
/// File name of the protected service binary.
pub const SERVICE_BIN_NAME: &str = "duyarga-d-service.exe";
/// Default Program Files directory (`ProgramFiles`, else `<SystemDrive>\Program Files`).
pub fn default_program_files() -> Option<PathBuf> {
    if let Some(dir) = std::env::var("ProgramFiles")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        return Some(PathBuf::from(dir));
    }
    std::env::var("SystemDrive")
        .ok()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .map(|drive| PathBuf::from(format!("{}\\Program Files", drive.trim_end_matches(['\\', '/']))))
}

/// Pure install plan (S3-01): the protected binary path and the SCM `binPath`
/// that must point at it, never at the user-writable install directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlan {
    pub protected_exe: PathBuf,
    pub bin_path: String,
    pub copy_required: bool,
}

fn same_path_ignore_case(left: &Path, right: &Path) -> bool {
    left.to_string_lossy().replace('/', "\\").to_lowercase()
        == right.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Computes the protected location `%ProgramFiles%\Duyarga\duyarga-d-service.exe`
/// and the `binPath` for `data_dir`. `copy_required` is false when the running
/// executable already is the protected binary.
pub fn install_plan(program_files: &Path, current_exe: &Path, data_dir: &Path) -> InstallPlan {
    let protected_exe = program_files
        .join(PROTECTED_DIR_NAME)
        .join(SERVICE_BIN_NAME);
    InstallPlan {
        bin_path: service_bin_path(&protected_exe, data_dir),
        copy_required: !same_path_ignore_case(current_exe, &protected_exe),
        protected_exe,
    }
}

/// Copies the running service binary into the Administrators-only Program
/// Files directory and verifies the destination ACL (S3-01). `verify_acl`
/// returns `Ok(true)` when only SYSTEM/Administrators can write the file; a
/// writable binary is rejected (fail-closed) before any service registration.
pub fn prepare_protected_binary(
    current_exe: &Path,
    program_files: &Path,
    verify_acl: &dyn Fn(&Path) -> Result<bool, String>,
) -> Result<PathBuf, String> {
    let plan = install_plan(program_files, current_exe, Path::new(""));
    let dir = plan
        .protected_exe
        .parent()
        .ok_or_else(|| "protected service path has no parent directory".to_string())?
        .to_path_buf();
    duyarga_d_agent::fs_guard::reject_symlink_dir(program_files, "Program Files")?;
    duyarga_d_agent::fs_guard::reject_symlink_dir(&dir, "protected service directory")?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("cannot create the protected service directory {}: {e}", dir.display()))?;
    if plan.copy_required {
        duyarga_d_agent::fs_guard::reject_symlink(&plan.protected_exe, "protected service binary")?;
        std::fs::copy(current_exe, &plan.protected_exe).map_err(|e| {
            format!(
                "cannot copy the service binary {} to {}: {e}",
                current_exe.display(),
                plan.protected_exe.display()
            )
        })?;
    }
    duyarga_d_agent::fs_guard::reject_symlink(&plan.protected_exe, "protected service binary")?;
    if !verify_acl(&plan.protected_exe)? {
        return Err(format!(
            "the protected service binary {} is writable by a non-administrator; the service is not registered",
            plan.protected_exe.display()
        ));
    }
    Ok(plan.protected_exe)
}

/// Best-effort removal of the protected service binary and its directory
/// (S3-01 uninstall). Returns a note when the binary could not be removed
/// (for example because the elevated uninstall process is running from it).
pub fn remove_protected_binary(program_files: &Path) -> Option<String> {
    let dir = program_files.join(PROTECTED_DIR_NAME);
    let exe = dir.join(SERVICE_BIN_NAME);
    match std::fs::remove_file(&exe) {
        Ok(()) => {
            let _ = std::fs::remove_dir(&dir);
            None
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let _ = std::fs::remove_dir(&dir);
            None
        }
        Err(err) => Some(format!(
            "the protected service binary {} could not be removed (it may still be in use): {err}",
            exe.display()
        )),
    }
}

/// Parsed state of the Windows service registration (`sc query`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceOsKind {
    NotInstalled,
    Stopped,
    Running,
    Unknown,
}

/// Parses `sc.exe query duyarga-d-service` output. `sc.exe` exits with the
/// Win32 error code (1060 = service does not exist); the STATE line carries
/// the English state token (`RUNNING` / `STOPPED`) on this platform.
pub fn parse_sc_query(code: Option<i32>, stdout: &str) -> ServiceOsKind {
    if code == Some(1060) || stdout.contains("FAILED 1060") {
        return ServiceOsKind::NotInstalled;
    }
    let upper = stdout.to_ascii_uppercase();
    if upper.contains("RUNNING") {
        return ServiceOsKind::Running;
    }
    if upper.contains("STOPPED") {
        return ServiceOsKind::Stopped;
    }
    ServiceOsKind::Unknown
}

fn sc(runner: &dyn CommandRunner, args: &[&str]) -> Result<CommandOutput, String> {
    let owned: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    // S3-01: absolute System32 path so PATH / working directory cannot hijack sc.
    runner.run(&sc_exe_path(), &owned)
}

/// True when `sc.exe` reported access denied (Win32 error 5, locale-independent).
fn is_access_denied(output: &CommandOutput) -> bool {
    if output.code == Some(5) {
        return true;
    }
    let combined = output.combined().to_lowercase();
    combined.contains("access is denied")
        || combined.contains("erişim engellendi")
        || combined.contains("erişim reddedildi")
}

fn elevation_denied(action: &str, output: &CommandOutput) -> String {
    format!(
        "{ELEVATION_DENIED_MARKER}: administrator rights are required to {action} the {SERVICE_NAME} service (sc exit {:?}: {})",
        output.code,
        output.combined()
    )
}

/// The `binPath` value passed to `sc create`: the SCM starts the binary with
/// `run --data-dir <abs>` (no `--foreground`, so it enters service mode).
pub fn service_bin_path(exe: &Path, data_dir: &Path) -> String {
    format!(
        "\"{}\" run --data-dir \"{}\"",
        exe.display(),
        data_dir.display()
    )
}

/// Normalises the argument vector the SCM passes to `ServiceMain`
/// (`lpServiceArgVectors`). The SCM includes the service name as `argv[0]`
/// (`["duyarga-d-service", "run", "--data-dir", ...]`); console-style callers
/// pass `["run", "--data-dir", ...]`. Both forms are accepted: a leading
/// `SERVICE_NAME` element is stripped (case-insensitive), everything else is
/// returned unchanged.
pub fn scm_args(args: &[String]) -> Vec<String> {
    match args.first() {
        Some(first) if first.eq_ignore_ascii_case(SERVICE_NAME) => args[1..].to_vec(),
        _ => args.to_vec(),
    }
}

/// Parses the command line the SCM passes to the service entry point
/// (`[<service-name>,] run --data-dir <abs>`) and returns the absolute data
/// directory.
pub fn service_data_dir_from_args(args: &[String]) -> Result<PathBuf, String> {
    match crate::parse_args(scm_args(args)) {
        Ok(crate::Command::Run { data_dir, .. }) => Ok(data_dir),
        Ok(other) => Err(format!(
            "the SCM service must be launched with the `run` verb, got {other:?}"
        )),
        Err(err) => Err(format!("invalid SCM service arguments: {err}")),
    }
}

/// Decision taken for one service control event (pure, unit-tested).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlAction {
    /// Stop/shutdown/preshutdown: ask the run loop for the graceful stop.
    RequestStop,
    /// Interrogate: always acknowledge (no state change).
    Interrogate,
    /// Any other control event: not implemented.
    Ignore,
}

/// Maps a Windows service control event to the action taken by the control
/// handler (architecture §6.6 stop flow).
#[cfg(windows)]
pub fn control_action(control: windows_service::service::ServiceControl) -> ControlAction {
    use windows_service::service::ServiceControl;
    match control {
        ServiceControl::Stop | ServiceControl::Shutdown | ServiceControl::Preshutdown => {
            ControlAction::RequestStop
        }
        ServiceControl::Interrogate => ControlAction::Interrogate,
        _ => ControlAction::Ignore,
    }
}

/// Real Windows service hosting via `windows-service` (safe API; no `unsafe`
/// in this crate). `service_main` runs on a dispatcher thread; the run loop
/// runs on its own thread and stops on the shared SCM stop flag.
#[cfg(windows)]
mod service_host {
    use super::*;
    use std::sync::mpsc;
    use std::sync::OnceLock;
    use std::thread;
    use windows_service::service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::service_dispatcher;

    windows_service::define_windows_service!(ffi_service_main, service_main);

    /// Carries the loop result from the dispatcher thread back to `run_service`.
    static RESULT_TX: OnceLock<mpsc::Sender<Result<(), String>>> = OnceLock::new();

    fn service_status(
        state: ServiceState,
        controls: ServiceControlAccept,
        exit_code: u32,
        checkpoint: u32,
        wait_hint: Duration,
    ) -> ServiceStatus {
        ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: controls,
            exit_code: ServiceExitCode::Win32(exit_code),
            checkpoint,
            wait_hint,
            process_id: None,
        }
    }

    /// Status reported while the loop thread is starting.
    pub(super) fn start_pending_status() -> ServiceStatus {
        service_status(
            ServiceState::StartPending,
            ServiceControlAccept::empty(),
            0,
            1,
            Duration::from_secs(10),
        )
    }

    /// Status reported while the service is capturing (accepts stop/shutdown).
    pub(super) fn running_status() -> ServiceStatus {
        service_status(
            ServiceState::Running,
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
            0,
            0,
            Duration::from_secs(0),
        )
    }

    /// Terminal status reported after the loop stopped (exit code 0/1).
    pub(super) fn stopped_status(exit_code: u32) -> ServiceStatus {
        service_status(
            ServiceState::Stopped,
            ServiceControlAccept::empty(),
            exit_code,
            0,
            Duration::from_secs(0),
        )
    }

    /// Service entry point invoked by the SCM (on the dispatcher thread).
    fn service_main(arguments: Vec<OsString>) {
        let args: Vec<String> = arguments
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let result = run_service_main(&args);
        if let Some(tx) = RESULT_TX.get() {
            let _ = tx.send(result.clone());
        }
        if let Err(err) = result {
            // No stdout for a service; the message is also reflected in the
            // Stopped status exit code.
            eprintln!("duyarga-d-service: {err}");
        }
    }

    fn run_service_main(args: &[String]) -> Result<(), String> {
        // 1. Register the control handler and report StartPending FIRST. The
        //    SCM expects `RegisterServiceCtrlHandlerEx` and a status update
        //    quickly; any later failure (bad arguments, loop start, Running
        //    report) must still report Stopped instead of leaving the service
        //    in START_PENDING forever (security round 3 follow-up: live SCM
        //    finding where argv[0] = service name failed argument parsing
        //    before the handler was registered).
        let stop_flag = Arc::new(AtomicBool::new(false));
        let handler_stop = stop_flag.clone();
        let event_handler = move |control: ServiceControl| -> ServiceControlHandlerResult {
            match super::control_action(control) {
                ControlAction::RequestStop => {
                    // The loop thread performs the graceful stop (flush, close
                    // the period, exit) within one tick and this function then
                    // reports Stopped.
                    handler_stop.store(true, Ordering::SeqCst);
                    ServiceControlHandlerResult::NoError
                }
                ControlAction::Interrogate => ServiceControlHandlerResult::NoError,
                ControlAction::Ignore => ServiceControlHandlerResult::NotImplemented,
            }
        };
        let status_handle = service_control_handler::register(SERVICE_NAME, event_handler)
            .map_err(|e| format!("cannot register the service control handler: {e}"))?;
        status_handle
            .set_service_status(start_pending_status())
            .map_err(|e| format!("cannot report the StartPending status: {e}"))?;

        // 2. Resolve the data directory from the SCM argument vector (a leading
        //    service name is tolerated). A bad argument vector ends the service
        //    with Stopped(exit 1) so the SCM sees the failure immediately.
        let data_dir = match super::service_data_dir_from_args(args) {
            Ok(dir) => dir,
            Err(err) => {
                let _ = status_handle.set_service_status(stopped_status(1));
                return Err(err);
            }
        };

        // 3. Start the run loop thread; a spawn failure also reports Stopped(1).
        let loop_stop = stop_flag.clone();
        let loop_dir = data_dir.clone();
        let loop_thread = match thread::Builder::new()
            .name("duyarga-d-service-loop".to_string())
            .spawn(move || {
                let mut config = crate::run_loop::RunConfig::new(&loop_dir, false);
                config.external_stop = Some(loop_stop);
                crate::run_loop::run_with_config(config)
            }) {
            Ok(thread) => thread,
            Err(e) => {
                let _ = status_handle.set_service_status(stopped_status(1));
                return Err(format!("cannot start the service loop thread: {e}"));
            }
        };

        // 4. Report Running; if that fails, ask the loop to stop, report
        //    Stopped(1) and return the error.
        if let Err(e) = status_handle.set_service_status(running_status()) {
            stop_flag.store(true, Ordering::SeqCst);
            let _ = loop_thread.join();
            let _ = status_handle.set_service_status(stopped_status(1));
            return Err(format!("cannot report the Running status: {e}"));
        }

        let result = match loop_thread.join() {
            Ok(result) => result,
            Err(_) => Err("the service loop thread panicked".to_string()),
        };
        let exit_code = if result.is_ok() { 0 } else { 1 };
        let _ = status_handle.set_service_status(stopped_status(exit_code));
        result
    }

    /// Starts the SCM dispatcher and blocks until the service stops. Fails
    /// immediately when the process was not started by the SCM (a console run
    /// must use `--foreground`).
    pub(super) fn run_service() -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        let _ = RESULT_TX.set(tx);
        service_dispatcher::start(SERVICE_NAME, ffi_service_main).map_err(|err| match err {
            windows_service::Error::Winapi(io_err) => format!(
                "cannot start the Windows service dispatcher (the process must be started by the Service Control Manager; use `run --foreground` for a console run): {io_err}"
            ),
            other => format!("cannot start the Windows service dispatcher: {other}"),
        })?;
        match rx.recv() {
            Ok(result) => result,
            Err(_) => Err("the service entry point did not report a result".to_string()),
        }
    }

    // Keep the status helpers referenced from tests only on this platform.
    #[cfg(test)]
    pub(super) fn test_status_helpers() -> (ServiceStatus, ServiceStatus, ServiceStatus) {
        (start_pending_status(), running_status(), stopped_status(1))
    }
}

/// The `sc create` argument list (also used by tests).
pub fn create_args(exe: &Path, data_dir: &Path) -> Vec<String> {
    vec![
        "create".to_string(),
        SERVICE_NAME.to_string(),
        "binPath=".to_string(),
        service_bin_path(exe, data_dir),
        "start=".to_string(),
        "auto".to_string(),
        "DisplayName=".to_string(),
        SERVICE_DISPLAY_NAME.to_string(),
    ]
}

fn owner_exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("cannot resolve own executable path: {e}"))
}

/// `run`: `--foreground` runs the loop on the console; otherwise the process
/// hosts a real Windows service (`windows-service` dispatcher + control
/// handler). After a clean stop while running as a registered service, the
/// registration is disabled so the next boot does not restart monitoring
/// (architecture §6.6 stop flow).
pub fn run(data_dir: &Path, foreground: bool) -> Result<(), String> {
    let result = if foreground {
        crate::run_loop::run_foreground(data_dir, true)
    } else {
        #[cfg(windows)]
        {
            service_host::run_service()
        }
        #[cfg(not(windows))]
        {
            crate::run_loop::run_foreground(data_dir, false)
        }
    };
    if result.is_ok() && !foreground {
        let _ = sc(
            &SystemCommandRunner,
            &["config", SERVICE_NAME, "start=", "disabled"],
        );
    }
    result
}

/// `sc.exe` exit code: a service with this name is already registered.
const SC_ALREADY_EXISTS: i32 = 1073;
/// Delay between removing a stale registration and the single `sc create`
/// retry of an idempotent re-install.
pub const INSTALL_RETRY_DELAY: Duration = Duration::from_millis(500);

fn is_already_exists(output: &CommandOutput) -> bool {
    output.code == Some(SC_ALREADY_EXISTS)
        || output.combined().contains(&SC_ALREADY_EXISTS.to_string())
}

/// Installs and starts the service; `verify` is polled while waiting for the
/// service to answer (the caller passes an IPC `ping` check in production and
/// a deterministic closure in tests).
pub fn install_with(
    runner: &dyn CommandRunner,
    exe: &Path,
    data_dir: &Path,
    verify_timeout: Duration,
    poll: Duration,
    verify: &dyn Fn() -> bool,
) -> Result<(), String> {
    install_with_retry_delay(
        runner,
        exe,
        data_dir,
        verify_timeout,
        poll,
        INSTALL_RETRY_DELAY,
        verify,
    )
}

/// [`install_with`] with an injectable delay for the idempotent re-install
/// recovery (tests pass `Duration::ZERO`).
#[allow(clippy::too_many_arguments)]
pub fn install_with_retry_delay(
    runner: &dyn CommandRunner,
    exe: &Path,
    data_dir: &Path,
    verify_timeout: Duration,
    poll: Duration,
    retry_delay: Duration,
    verify: &dyn Fn() -> bool,
) -> Result<(), String> {
    let args_owned = create_args(exe, data_dir);
    let args: Vec<&str> = args_owned.iter().map(|s| s.as_str()).collect();
    let mut created = sc(runner, &args)?;
    if is_already_exists(&created) {
        // Idempotent re-install: a stale registration with the same service
        // name (for example left by a failed earlier attempt) is stopped and
        // deleted, then `sc create` is retried EXACTLY ONCE with the current
        // protected binPath.
        let _ = sc(runner, &["stop", SERVICE_NAME]);
        let _ = sc(runner, &["delete", SERVICE_NAME]);
        if !retry_delay.is_zero() {
            std::thread::sleep(retry_delay);
        }
        created = sc(runner, &args)?;
    }
    if created.code != Some(0) {
        if is_access_denied(&created) {
            return Err(elevation_denied("register", &created));
        }
        return Err(format!(
            "sc create failed (exit {:?}): {}",
            created.code,
            created.combined()
        ));
    }
    // Description and restart recovery are best effort (R11 auto-restart).
    let _ = sc(runner, &["description", SERVICE_NAME, SERVICE_DESCRIPTION]);
    let _ = sc(
        runner,
        &[
            "failure",
            SERVICE_NAME,
            "reset=",
            "86400",
            "actions=",
            "restart/5000/restart/10000/restart/30000",
        ],
    );
    let started = sc(runner, &["start", SERVICE_NAME])?;
    if started.code != Some(0) {
        // Remove the failed registration so no half-installed service remains.
        let _ = sc(runner, &["delete", SERVICE_NAME]);
        if is_access_denied(&started) {
            return Err(elevation_denied("start", &started));
        }
        return Err(format!(
            "sc start failed (exit {:?}): {}",
            started.code,
            started.combined()
        ));
    }
    let deadline = Instant::now() + verify_timeout;
    loop {
        let query = sc(runner, &["query", SERVICE_NAME])?;
        let running = parse_sc_query(query.code, &query.stdout) == ServiceOsKind::Running;
        if running && verify() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            // Roll back a service that never became usable.
            let _ = sc(runner, &["stop", SERVICE_NAME]);
            let _ = sc(runner, &["delete", SERVICE_NAME]);
            return Err(format!(
                "the {SERVICE_NAME} service did not become ready within {} ms",
                verify_timeout.as_millis()
            ));
        }
        std::thread::sleep(poll);
    }
}

/// Installs and starts the service on this machine (S3-01): the elevated
/// process copies its own binary into `%ProgramFiles%\Duyarga\duyarga-d-service.exe`,
/// verifies the destination ACL is Administrators-only and registers the SCM
/// against that protected copy. The user-writable install directory is never
/// part of `binPath`.
pub fn install(data_dir: &Path) -> Result<(), String> {
    let exe = owner_exe()?;
    let program_files = default_program_files()
        .ok_or_else(|| "cannot resolve the Program Files directory (ProgramFiles/SystemDrive is not set)".to_string())?;
    let verify_acl = |path: &Path| duyarga_d_agent::win_acl::acl_is_admin_only(path);
    let protected = prepare_protected_binary(&exe, &program_files, &verify_acl)?;
    let verify = || {
        use duyarga_d_client::DServiceClient;
        duyarga_d_client::IpcServiceClient::new(data_dir)
            .ping()
            .is_ok()
    };
    install_with(
        &SystemCommandRunner,
        &protected,
        data_dir,
        VERIFY_TIMEOUT,
        VERIFY_POLL,
        &verify,
    )
}

/// Stops and removes the service registration. Missing service = success.
pub fn uninstall_with(runner: &dyn CommandRunner) -> Result<(), String> {
    let stopped = sc(runner, &["stop", SERVICE_NAME])?;
    if stopped.code != Some(0) && is_access_denied(&stopped) {
        return Err(elevation_denied("stop", &stopped));
    }
    let deleted = sc(runner, &["delete", SERVICE_NAME])?;
    if deleted.code == Some(0) || deleted.code == Some(1060) {
        return Ok(());
    }
    if is_access_denied(&deleted) {
        return Err(elevation_denied("remove", &deleted));
    }
    Err(format!(
        "sc delete failed (exit {:?}): {}",
        deleted.code,
        deleted.combined()
    ))
}

/// Removes the registration and, best effort, the protected service binary
/// (S3-01). When the binary is in use the removal is skipped with a note.
pub fn uninstall(data_dir: &Path) -> Result<(), String> {
    let _ = data_dir;
    let result = uninstall_with(&SystemCommandRunner);
    if let Some(program_files) = default_program_files() {
        if let Some(note) = remove_protected_binary(&program_files) {
            eprintln!("duyarga-d-service: {note}");
        }
    }
    result
}

/// Returns a human-readable state line for the `status` verb.
pub fn status_with(runner: &dyn CommandRunner) -> Result<String, String> {
    let query = sc(runner, &["query", SERVICE_NAME])?;
    Ok(match parse_sc_query(query.code, &query.stdout) {
        ServiceOsKind::NotInstalled => format!("{SERVICE_NAME}: not installed"),
        ServiceOsKind::Stopped => format!("{SERVICE_NAME}: stopped"),
        ServiceOsKind::Running => format!("{SERVICE_NAME}: running"),
        ServiceOsKind::Unknown => format!(
            "{SERVICE_NAME}: unknown (sc query exit {:?})",
            query.code
        ),
    })
}

pub fn status(_data_dir: &Path) -> Result<String, String> {
    status_with(&SystemCommandRunner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeRunner {
        calls: Mutex<Vec<Vec<String>>>,
        responses: Mutex<Vec<Result<CommandOutput, String>>>,
    }

    impl FakeRunner {
        fn with_responses(responses: Vec<Result<CommandOutput, String>>) -> Self {
            let runner = Self::default();
            *runner.responses.lock().unwrap() = responses;
            runner
        }

        fn calls(&self) -> Vec<Vec<String>> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, program: &str, args: &[String]) -> Result<CommandOutput, String> {
            self.calls.lock().unwrap().push(
                std::iter::once(program.to_string())
                    .chain(args.iter().cloned())
                    .collect(),
            );
            let mut responses = self.responses.lock().unwrap();
            if responses.is_empty() {
                Ok(CommandOutput {
                    code: Some(0),
                    stdout: "STATE : 4 RUNNING".to_string(),
                    stderr: String::new(),
                })
            } else {
                responses.remove(0)
            }
        }
    }

    fn ok_running() -> Result<CommandOutput, String> {
        Ok(CommandOutput {
            code: Some(0),
            stdout: "SERVICE_NAME: duyarga-d-service\n STATE : 4 RUNNING".to_string(),
            stderr: String::new(),
        })
    }

    fn ok_stopped() -> Result<CommandOutput, String> {
        Ok(CommandOutput {
            code: Some(0),
            stdout: "SERVICE_NAME: duyarga-d-service\n STATE : 1 STOPPED".to_string(),
            stderr: String::new(),
        })
    }

    fn ok_exit() -> Result<CommandOutput, String> {
        Ok(CommandOutput {
            code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        })
    }

    #[test]
    fn parse_sc_query_maps_not_installed_running_and_stopped() {
        assert_eq!(parse_sc_query(Some(1060), ""), ServiceOsKind::NotInstalled);
        assert_eq!(parse_sc_query(Some(0), "STATE : 4 RUNNING"), ServiceOsKind::Running);
        assert_eq!(parse_sc_query(Some(0), "STATE : 1 STOPPED"), ServiceOsKind::Stopped);
        assert_eq!(parse_sc_query(Some(0), "STATE : 2 START_PENDING"), ServiceOsKind::Unknown);
        assert_eq!(parse_sc_query(Some(0), ""), ServiceOsKind::Unknown);
        assert_eq!(parse_sc_query(None, "FAILED 1060"), ServiceOsKind::NotInstalled);
    }

    #[test]
    fn create_args_register_the_service_command_with_auto_start() {
        let args = create_args(Path::new("C:\\Program Files\\Duyarga\\duyarga-d-service.exe"), Path::new("C:\\Users\\me\\AppData\\Roaming\\Duyarga"));
        assert_eq!(args[0], "create");
        assert_eq!(args[1], SERVICE_NAME);
        assert_eq!(args[2], "binPath=");
        let bin_path = &args[3];
        assert!(bin_path.contains("duyarga-d-service.exe"));
        assert!(bin_path.contains(" run --data-dir \"C:\\Users\\me\\AppData\\Roaming\\Duyarga\""));
        assert!(!bin_path.contains("--foreground"), "the SCM-launched image must enter service mode");
        assert_eq!(args[4], "start=");
        assert_eq!(args[5], "auto");
        assert_eq!(args[6], "DisplayName=");
        assert_eq!(args[7], SERVICE_DISPLAY_NAME);
    }

    #[test]
    fn service_arguments_parse_the_data_dir_from_the_run_verb() {
        let dir = std::env::temp_dir();
        let dir_text = dir.to_string_lossy().to_string();
        let args = vec!["run".to_string(), "--data-dir".to_string(), dir_text.clone()];
        assert_eq!(service_data_dir_from_args(&args).unwrap(), PathBuf::from(&dir_text));

        // Without `--foreground` or with it, both select the run verb.
        let with_fg = vec![
            "run".to_string(),
            "--foreground".to_string(),
            "--data-dir".to_string(),
            dir_text.clone(),
        ];
        assert_eq!(service_data_dir_from_args(&with_fg).unwrap(), PathBuf::from(&dir_text));

        // Other verbs and invalid command lines are rejected.
        let err = service_data_dir_from_args(&["version".to_string()]).unwrap_err();
        assert!(err.contains("`run` verb"), "{err}");
        let err = service_data_dir_from_args(&["run".to_string()]).unwrap_err();
        assert!(err.contains("invalid SCM service arguments"), "{err}");
        let err = service_data_dir_from_args(&[
            "run".to_string(),
            "--data-dir".to_string(),
            "relative/data".to_string(),
        ])
        .unwrap_err();
        assert!(err.contains("absolute"), "{err}");
    }

    #[cfg(windows)]
    #[test]
    fn control_actions_map_stop_shutdown_and_interrogate() {
        use windows_service::service::ServiceControl;
        for control in [ServiceControl::Stop, ServiceControl::Shutdown, ServiceControl::Preshutdown] {
            assert_eq!(control_action(control), ControlAction::RequestStop, "{control:?}");
        }
        assert_eq!(control_action(ServiceControl::Interrogate), ControlAction::Interrogate);
        for control in [
            ServiceControl::Continue,
            ServiceControl::Pause,
            ServiceControl::NetBindAdd,
            ServiceControl::ParamChange,
            ServiceControl::TimeChange,
        ] {
            assert_eq!(control_action(control), ControlAction::Ignore, "{control:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn service_status_values_follow_the_scm_contract() {
        use windows_service::service::{
            ServiceControlAccept, ServiceExitCode, ServiceState, ServiceType,
        };
        let (start_pending, running, stopped) = service_host::test_status_helpers();

        assert_eq!(start_pending.service_type, ServiceType::OWN_PROCESS);
        assert_eq!(start_pending.current_state, ServiceState::StartPending);
        assert_eq!(start_pending.controls_accepted, ServiceControlAccept::empty());
        assert!(start_pending.wait_hint > Duration::from_secs(0));
        assert_eq!(start_pending.checkpoint, 1);

        assert_eq!(running.current_state, ServiceState::Running);
        assert_eq!(
            running.controls_accepted,
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        );
        assert!(matches!(running.exit_code, ServiceExitCode::Win32(0)));
        assert_eq!(running.checkpoint, 0);

        assert_eq!(stopped.current_state, ServiceState::Stopped);
        assert_eq!(stopped.controls_accepted, ServiceControlAccept::empty());
        assert!(matches!(stopped.exit_code, ServiceExitCode::Win32(1)));
    }

    #[cfg(windows)]
    #[test]
    fn dispatcher_start_outside_the_scm_fails_without_blocking() {
        // A console process that was not launched by the SCM gets
        // ERROR_FAILED_SERVICE_CONTROLLER_CONNECT immediately (no elevation
        // needed, no side effects); the real service path is exercised only by
        // the SCM at `sc start` (unverified on this machine).
        extern "system" fn dummy_entry(_argc: u32, _argv: *mut *mut u16) {}
        let err = windows_service::service_dispatcher::start(SERVICE_NAME, dummy_entry)
            .expect_err("dispatcher must refuse a non-SCM process");
        let text = err.to_string();
        assert!(!text.is_empty());
    }

    #[test]
    fn install_registers_configures_starts_and_verifies() {
        let runner = FakeRunner::with_responses(vec![
            ok_exit(),  // create
            ok_exit(),  // description
            ok_exit(),  // failure
            ok_exit(),  // start
            ok_running(), // query
        ]);
        let verified = std::cell::Cell::new(0);
        let result = install_with(
            &runner,
            Path::new("C:\\bin\\duyarga-d-service.exe"),
            Path::new("C:\\data"),
            Duration::from_millis(200),
            Duration::from_millis(5),
            &|| {
                verified.set(verified.get() + 1);
                true
            },
        );
        assert_eq!(result, Ok(()));
        let calls = runner.calls();
        let sc_prog = sc_exe_path();
        assert!(sc_prog.ends_with("\\System32\\sc.exe"), "{sc_prog}");
        for call in &calls {
            assert_eq!(call[0], sc_prog, "every sc call uses the absolute System32 path: {call:?}");
        }
        let flat: Vec<String> = calls.iter().map(|c| c[1..].join(" ")).collect();
        assert_eq!(calls.len(), 5, "{flat:?}");
        assert!(flat[0].starts_with("create duyarga-d-service binPath= "), "{}", flat[0]);
        assert!(flat[1].starts_with("description duyarga-d-service "), "{}", flat[1]);
        assert!(flat[2].contains("failure duyarga-d-service reset= 86400 actions="), "{}", flat[2]);
        assert!(flat[2].contains("restart/5000/restart/10000/restart/30000"), "{}", flat[2]);
        assert_eq!(flat[3], "start duyarga-d-service");
        assert_eq!(flat[4], "query duyarga-d-service");
        assert_eq!(verified.get(), 1);
    }

    #[test]
    fn access_denied_on_create_maps_to_d_elevation_denied() {
        let runner = FakeRunner::with_responses(vec![Ok(CommandOutput {
            code: Some(5),
            stdout: String::new(),
            stderr: "Access is denied.".to_string(),
        })]);
        let err = install_with(
            &runner,
            Path::new("C:\\bin\\duyarga-d-service.exe"),
            Path::new("C:\\data"),
            Duration::from_millis(50),
            Duration::from_millis(5),
            &|| true,
        )
        .unwrap_err();
        assert!(err.starts_with(ELEVATION_DENIED_MARKER), "{err}");
        assert!(err.contains("register") && err.contains(SERVICE_NAME), "{err}");
        let calls = runner.calls();
        assert_eq!(calls.len(), 1, "no start attempt after a denied create");
    }

    #[test]
    fn start_failure_removes_the_half_installed_service() {
        let runner = FakeRunner::with_responses(vec![
            ok_exit(), // create
            ok_exit(), // description
            ok_exit(), // failure
            Ok(CommandOutput {
                code: Some(1053),
                stdout: String::new(),
                stderr: "The service did not respond to the start request in time.".to_string(),
            }), // start
            ok_exit(), // delete cleanup
        ]);
        let err = install_with(
            &runner,
            Path::new("C:\\bin\\duyarga-d-service.exe"),
            Path::new("C:\\data"),
            Duration::from_millis(50),
            Duration::from_millis(5),
            &|| true,
        )
        .unwrap_err();
        assert!(err.contains("sc start failed") && err.contains("1053"), "{err}");
        let calls = runner.calls();
        assert_eq!(
            calls.last().map(|c| c[1..].join(" ")).as_deref(),
            Some("delete duyarga-d-service"),
            "failed start rolls back the registration"
        );
    }

    #[test]
    fn verify_timeout_stops_and_deletes_the_service() {
        // create, description, failure, start succeed; every query reports
        // STOPPED so the verification window expires.
        let mut responses = vec![ok_exit(), ok_exit(), ok_exit(), ok_exit()];
        for _ in 0..40 {
            responses.push(ok_stopped());
        }
        let runner = FakeRunner::with_responses(responses);
        let err = install_with(
            &runner,
            Path::new("C:\\bin\\duyarga-d-service.exe"),
            Path::new("C:\\data"),
            Duration::from_millis(30),
            Duration::from_millis(5),
            &|| true,
        )
        .unwrap_err();
        assert!(err.contains("did not become ready"), "{err}");
        let calls = runner.calls();
        let flat: Vec<String> = calls.iter().map(|c| c[1..].join(" ")).collect();
        assert!(flat.contains(&"stop duyarga-d-service".to_string()), "{flat:?}");
        assert!(flat.contains(&"delete duyarga-d-service".to_string()), "{flat:?}");
    }

    #[test]
    fn install_fails_cleanly_when_the_runner_cannot_spawn_sc() {
        let runner = FakeRunner::with_responses(vec![Err("cannot run sc.exe: not found".to_string())]);
        let err = install_with(
            &runner,
            Path::new("C:\\bin\\duyarga-d-service.exe"),
            Path::new("C:\\data"),
            Duration::from_millis(30),
            Duration::from_millis(5),
            &|| true,
        )
        .unwrap_err();
        assert!(err.contains("cannot run sc.exe"), "{err}");
    }

    #[test]
    fn uninstall_is_idempotent_and_maps_access_denied() {
        let runner = FakeRunner::with_responses(vec![
            Ok(CommandOutput {
                code: Some(1060),
                stdout: String::new(),
                stderr: "not installed".to_string(),
            }),
            Ok(CommandOutput {
                code: Some(1060),
                stdout: String::new(),
                stderr: "not installed".to_string(),
            }),
        ]);
        assert_eq!(uninstall_with(&runner), Ok(()));
        let calls = runner.calls();
        assert_eq!(calls[0][0], sc_exe_path());
        assert_eq!(calls[0][1..].join(" "), "stop duyarga-d-service");
        assert_eq!(calls[1][0], sc_exe_path());
        assert_eq!(calls[1][1..].join(" "), "delete duyarga-d-service");

        let runner = FakeRunner::with_responses(vec![
            ok_exit(), // stop
            Ok(CommandOutput {
                code: Some(5),
                stdout: String::new(),
                stderr: "Access is denied.".to_string(),
            }), // delete
        ]);
        let err = uninstall_with(&runner).unwrap_err();
        assert!(err.starts_with(ELEVATION_DENIED_MARKER), "{err}");
    }

    #[test]
    fn status_reports_the_parsed_service_state() {
        let runner = FakeRunner::with_responses(vec![ok_running()]);
        assert_eq!(status_with(&runner).unwrap(), "duyarga-d-service: running");

        let runner = FakeRunner::with_responses(vec![ok_stopped()]);
        assert_eq!(status_with(&runner).unwrap(), "duyarga-d-service: stopped");

        let runner = FakeRunner::with_responses(vec![Ok(CommandOutput {
            code: Some(1060),
            stdout: String::new(),
            stderr: "FAILED 1060".to_string(),
        })]);
        assert_eq!(status_with(&runner).unwrap(), "duyarga-d-service: not installed");

        let runner = FakeRunner::with_responses(vec![Ok(CommandOutput {
            code: Some(0),
            stdout: "STATE : 2 START_PENDING".to_string(),
            stderr: String::new(),
        })]);
        assert!(status_with(&runner).unwrap().contains("unknown"));
    }

    #[test]
    fn scm_arguments_tolerate_the_service_name_as_first_vector() {
        let dir = std::env::temp_dir();
        let dir_text = dir.to_string_lossy().to_string();
        // Windows SCM ServiceMain lpServiceArgVectors starts with argv[0] = the
        // service name; the run verb and flags follow.
        let scm = vec![
            SERVICE_NAME.to_string(),
            "run".to_string(),
            "--data-dir".to_string(),
            dir_text.clone(),
        ];
        assert_eq!(
            scm_args(&scm),
            vec!["run".to_string(), "--data-dir".to_string(), dir_text.clone()]
        );
        assert_eq!(
            service_data_dir_from_args(&scm).unwrap(),
            PathBuf::from(&dir_text),
            "SCM form with leading service name resolves the data dir"
        );
        // Case-insensitive service name match.
        let upper = vec![
            "DUYARGA-D-SERVICE".to_string(),
            "run".to_string(),
            "--data-dir".to_string(),
            dir_text.clone(),
        ];
        assert_eq!(
            service_data_dir_from_args(&upper).unwrap(),
            PathBuf::from(&dir_text)
        );
        // Console-style form without the service name keeps working.
        let plain = vec!["run".to_string(), "--data-dir".to_string(), dir_text.clone()];
        assert_eq!(scm_args(&plain), plain);
        assert_eq!(
            service_data_dir_from_args(&plain).unwrap(),
            PathBuf::from(&dir_text)
        );
        assert_eq!(scm_args(&[]), Vec::<String>::new());
        assert_eq!(scm_args(&[SERVICE_NAME.to_string()]), Vec::<String>::new());
        // A service name alone or a wrong verb is an error, not a silent hang.
        assert!(service_data_dir_from_args(&[SERVICE_NAME.to_string()]).is_err());
        assert!(service_data_dir_from_args(&[
            SERVICE_NAME.to_string(),
            "install".to_string(),
            "--data-dir".to_string(),
            dir_text.clone(),
        ])
        .is_err());
        assert!(service_data_dir_from_args(&[
            SERVICE_NAME.to_string(),
            "run".to_string(),
            "--data-dir".to_string(),
            "relative/dir".to_string(),
        ])
        .is_err());
    }

    fn already_exists() -> Result<CommandOutput, String> {
        Ok(CommandOutput {
            code: Some(1073),
            stdout: String::new(),
            stderr: "The specified service already exists.".to_string(),
        })
    }

    #[test]
    fn install_recovers_from_an_existing_registration_once() {
        let runner = FakeRunner::with_responses(vec![
            already_exists(), // create -> 1073
            ok_exit(),        // stop (best effort)
            ok_exit(),        // delete (best effort)
            ok_exit(),        // create retry
            ok_exit(),        // description
            ok_exit(),        // failure
            ok_exit(),        // start
            ok_running(),     // query
        ]);
        let verified = std::cell::Cell::new(0);
        let result = install_with_retry_delay(
            &runner,
            Path::new("C:\\Program Files\\Duyarga\\duyarga-d-service.exe"),
            Path::new("C:\\data"),
            Duration::from_millis(200),
            Duration::from_millis(5),
            Duration::ZERO,
            &|| {
                verified.set(verified.get() + 1);
                true
            },
        );
        assert_eq!(result, Ok(()));
        let calls = runner.calls();
        let flat: Vec<String> = calls.iter().map(|c| c[1..].join(" ")).collect();
        assert_eq!(calls.len(), 8, "{flat:?}");
        assert!(flat[0].starts_with("create duyarga-d-service binPath= "), "{}", flat[0]);
        assert_eq!(flat[1], "stop duyarga-d-service");
        assert_eq!(flat[2], "delete duyarga-d-service");
        assert_eq!(flat[3], flat[0], "the retry re-runs the exact create command");
        assert_eq!(flat[6], "start duyarga-d-service");
        assert_eq!(flat[7], "query duyarga-d-service");
        assert_eq!(verified.get(), 1);
    }

    #[test]
    fn install_reports_a_persistent_existing_registration_after_one_retry() {
        let runner = FakeRunner::with_responses(vec![
            already_exists(), // create -> 1073
            ok_exit(),        // stop
            ok_exit(),        // delete
            already_exists(), // create retry still 1073
        ]);
        let err = install_with_retry_delay(
            &runner,
            Path::new("C:\\Program Files\\Duyarga\\duyarga-d-service.exe"),
            Path::new("C:\\data"),
            Duration::from_millis(50),
            Duration::from_millis(5),
            Duration::ZERO,
            &|| true,
        )
        .unwrap_err();
        assert!(err.contains("sc create failed") && err.contains("1073"), "{err}");
        let calls = runner.calls();
        assert_eq!(calls.len(), 4, "exactly one retry, no start attempt: {calls:?}");
        assert!(calls.iter().all(|c| !c[1].eq("start")), "the service is never started");
    }

    #[test]
    fn run_delegates_to_the_loop_and_reports_errors_unchanged() {
        // A missing database surfaces the loop's error unchanged (no sc calls).
        let dir = std::env::temp_dir().join(format!("duyarga-d-service-run-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let err = run(&dir, true).unwrap_err();
        assert!(err.contains("database not found"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_plan_registers_the_protected_program_files_copy_not_the_user_directory() {
        let plan = install_plan(
            Path::new("C:\\Program Files"),
            Path::new("C:\\Users\\me\\AppData\\Local\\Duyarga\\duyarga-d-service.exe"),
            Path::new("C:\\Users\\me\\AppData\\Roaming\\Duyarga"),
        );
        assert_eq!(
            plan.protected_exe,
            PathBuf::from("C:\\Program Files\\Duyarga\\duyarga-d-service.exe")
        );
        assert!(plan.copy_required);
        assert_eq!(
            plan.bin_path,
            "\"C:\\Program Files\\Duyarga\\duyarga-d-service.exe\" run --data-dir \"C:\\Users\\me\\AppData\\Roaming\\Duyarga\""
        );
        assert!(!plan.bin_path.contains("AppData\\Local"), "binPath must not point at the user-writable install dir");
        // The sc create arguments use the protected path too.
        let args = create_args(&plan.protected_exe, Path::new("C:\\data"));
        assert!(args[3].starts_with("\"C:\\Program Files\\Duyarga\\duyarga-d-service.exe\" run --data-dir "));

        // Already running from the protected path (re-install): no copy needed.
        let again = install_plan(
            Path::new("C:\\Program Files"),
            &plan.protected_exe,
            Path::new("C:\\data"),
        );
        assert!(!again.copy_required);
        // Case-insensitive comparison.
        let again = install_plan(
            Path::new("C:\\Program Files"),
            Path::new("c:\\program files\\duyarga\\DUYARGA-D-SERVICE.EXE"),
            Path::new("C:\\data"),
        );
        assert!(!again.copy_required);
    }

    #[test]
    fn prepare_protected_binary_copies_verifies_acl_and_rejects_writable_destinations() {
        let base = std::env::temp_dir().join(format!("duyarga-protected-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let source = base.join("user-dir").join(SERVICE_BIN_NAME);
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(&source, b"service-binary").unwrap();
        let program_files = base.join("Program Files");

        // ACL check fails -> refuse before any registration, copy may exist but
        // the function errors.
        let err = prepare_protected_binary(&source, &program_files, &|_| Ok(false)).unwrap_err();
        assert!(err.contains("writable by a non-administrator"), "{err}");
        assert_eq!(
            std::fs::read(program_files.join("Duyarga").join(SERVICE_BIN_NAME)).unwrap(),
            b"service-binary",
            "the binary is copied into the Program Files tree"
        );

        // ACL check succeeds -> returns the protected path and keeps contents.
        let protected = prepare_protected_binary(&source, &program_files, &|path| {
            assert_eq!(path, &program_files.join("Duyarga").join(SERVICE_BIN_NAME));
            Ok(true)
        })
        .unwrap();
        assert_eq!(protected, program_files.join("Duyarga").join(SERVICE_BIN_NAME));
        std::fs::write(&source, b"new-build").unwrap();
        let protected = prepare_protected_binary(&source, &program_files, &|_| Ok(true)).unwrap();
        assert_eq!(std::fs::read(&protected).unwrap(), b"new-build", "re-install refreshes the copy");

        // Removing the protected binary is best effort and cleans the directory.
        assert_eq!(remove_protected_binary(&program_files), None);
        assert!(!protected.exists());
        assert!(!program_files.join("Duyarga").exists());
        assert_eq!(remove_protected_binary(&program_files), None, "missing is fine");
        let _ = std::fs::remove_dir_all(&base);
    }
}
