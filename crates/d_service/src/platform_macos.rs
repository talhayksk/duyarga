//! macOS launchd integration for the D service (`app.duyarga.d-service`,
//! architecture §6.6, §13.5). `std::process::Command` is allowed only here and
//! in the Windows/Linux siblings inside module D.
//!
//! The service itself is a launchd LaunchDaemon that runs
//! `duyarga-d-service run --data-dir <abs> --foreground`; the Network
//! Extension capture lives in the Swift system extension
//! (`platform/macos/duyarga-ne/`) and is approved by the user in System
//! Settings (verified by `d_client/src/install/macos.rs` through
//! `systemextensionsctl`). The plist content builder and the `launchctl print`
//! parser are pure functions so they are unit-tested on every host.

#![allow(dead_code)]

use std::path::Path;

/// launchd service label and daemon plist path.
pub const LAUNCHD_LABEL: &str = "app.duyarga.d-service";
pub const LAUNCHD_PLIST_PATH: &str = "/Library/LaunchDaemons/app.duyarga.d-service.plist";

pub fn run(data_dir: &Path, foreground: bool) -> Result<(), String> {
    crate::run_loop::run_foreground(data_dir, foreground)
}

/// POSIX absolute path check (independent of the host OS running the tests).
pub fn is_posix_absolute(path: &Path) -> bool {
    path.to_string_lossy().starts_with('/')
}

/// Escapes XML text content/attributes for the generated plist.
pub fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Builds the LaunchDaemon plist XML for the D service.
///
/// `ProgramArguments` = `<program> run --data-dir <data_dir> --foreground`;
/// `RunAtLoad` starts it at boot; `KeepAlive.SuccessfulExit=false` restarts it
/// after a crash or non-zero exit but leaves a clean stop (exit 0) stopped.
pub fn build_launchd_plist(program_path: &str, data_dir: &Path) -> Result<String, String> {
    let program = program_path.trim();
    if program.is_empty() || !program.starts_with('/') {
        return Err("macOS D service program path must be an absolute path".to_string());
    }
    if !is_posix_absolute(data_dir) {
        return Err(format!(
            "macOS D service data directory must be an absolute path: {}",
            data_dir.display()
        ));
    }
    let program = xml_escape(program);
    let data_dir = xml_escape(&data_dir.to_string_lossy());
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LAUNCHD_LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{program}</string>
		<string>run</string>
		<string>--data-dir</string>
		<string>{data_dir}</string>
		<string>--foreground</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<dict>
		<key>SuccessfulExit</key>
		<false/>
	</dict>
	<key>ProcessType</key>
	<string>Background</string>
	<key>ThrottleInterval</key>
	<integer>10</integer>
</dict>
</plist>
"#
    ))
}

/// Parsed subset of `launchctl print system/<label>` output.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchctlPrint {
    pub loaded: bool,
    pub state: Option<String>,
    pub pid: Option<u32>,
    pub running: bool,
}

/// Parses `launchctl print system/app.duyarga.d-service` output.
pub fn parse_launchctl_print(output: &str) -> LaunchctlPrint {
    let mut state: Option<String> = None;
    let mut pid: Option<u32> = None;
    let header = format!("system/{LAUNCHD_LABEL}");
    let mut loaded = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with(&header) {
            loaded = true;
        }
        if let Some(value) = trimmed.strip_prefix("state = ") {
            state = Some(value.trim().to_string());
            loaded = true;
        }
        if let Some(value) = trimmed.strip_prefix("pid = ") {
            pid = value.trim().parse::<u32>().ok();
        }
    }
    let running = state.as_deref() == Some("running") && pid.is_some();
    LaunchctlPrint {
        loaded,
        state,
        pid,
        running,
    }
}

/// OS-level state of the launchd job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchdStatus {
    pub plist_installed: bool,
    pub loaded: bool,
    pub running: bool,
    pub pid: Option<u32>,
}

impl LaunchdStatus {
    pub fn from_parts(plist_installed: bool, print: LaunchctlPrint) -> Self {
        Self {
            plist_installed,
            loaded: print.loaded,
            running: print.running,
            pid: print.pid,
        }
    }

    pub fn to_line(&self) -> String {
        format!(
            "label={} installed={} loaded={} running={} pid={}",
            LAUNCHD_LABEL,
            self.plist_installed,
            self.loaded,
            self.running,
            self.pid
                .map(|value| value.to_string())
                .unwrap_or_else(|| "-".to_string())
        )
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use std::path::PathBuf;

    fn run_tool(program: &str, args: &[&str]) -> Result<std::process::Output, String> {
        std::process::Command::new(program)
            .args(args)
            .output()
            .map_err(|err| format!("failed to run {program}: {err}"))
    }

    fn stderr_or_stdout(output: &std::process::Output) -> String {
        let text = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if text.is_empty() {
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        } else {
            text
        }
    }

    fn plist_path() -> PathBuf {
        PathBuf::from(LAUNCHD_PLIST_PATH)
    }

    pub fn install(data_dir: &Path) -> Result<(), String> {
        let exe = std::env::current_exe()
            .map_err(|err| format!("cannot resolve duyarga-d-service executable path: {err}"))?;
        let program = exe.to_string_lossy().to_string();
        let plist = build_launchd_plist(&program, data_dir)?;
        let target = plist_path();
        let temp = target.with_extension("plist.tmp");
        std::fs::write(&temp, plist.as_bytes())
            .map_err(|err| format!("cannot write {}: {err}", temp.display()))?;
        std::fs::rename(&temp, &target)
            .map_err(|err| format!("cannot install {}: {err}", target.display()))?;

        let label = format!("system/{LAUNCHD_LABEL}");
        // Best effort: remove a previously loaded copy before re-bootstrapping.
        let _ = run_tool("launchctl", &["bootout", &label]);
        // Undo any previous `disable` so a re-install starts at boot again.
        let enable = run_tool("launchctl", &["enable", &label])?;
        if !enable.status.success() {
            return Err(format!(
                "launchctl enable {label} failed: {}",
                stderr_or_stdout(&enable)
            ));
        }
        let plist_arg = target.to_string_lossy().to_string();
        let bootstrap = run_tool("launchctl", &["bootstrap", "system", &plist_arg])?;
        if !bootstrap.status.success() {
            return Err(format!(
                "launchctl bootstrap system failed: {}",
                stderr_or_stdout(&bootstrap)
            ));
        }
        Ok(())
    }

    pub fn uninstall(_data_dir: &Path) -> Result<(), String> {
        let label = format!("system/{LAUNCHD_LABEL}");
        // Stop + unload the job; ignore "not loaded" errors.
        let _ = run_tool("launchctl", &["bootout", &label]);
        // Keep it disabled so a lingering registration cannot restart at boot.
        let _ = run_tool("launchctl", &["disable", &label]);
        let target = plist_path();
        match std::fs::remove_file(&target) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("cannot remove {}: {err}", target.display())),
        }
    }

    pub fn status(_data_dir: &Path) -> Result<String, String> {
        let installed = plist_path().exists();
        let label = format!("system/{LAUNCHD_LABEL}");
        let print = match run_tool("launchctl", &["print", &label]) {
            Ok(output) if output.status.success() => {
                parse_launchctl_print(&String::from_utf8_lossy(&output.stdout))
            }
            Ok(_) => LaunchctlPrint::default(),
            Err(_) => LaunchctlPrint::default(),
        };
        Ok(LaunchdStatus::from_parts(installed, print).to_line())
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;

    const NOT_MACOS: &str = "macOS D service launchd integration is only available on macOS";

    pub fn install(_data_dir: &Path) -> Result<(), String> {
        Err(format!("{NOT_MACOS}; use the macOS build of duyarga-d-service"))
    }

    pub fn uninstall(_data_dir: &Path) -> Result<(), String> {
        Err(format!("{NOT_MACOS}; use the macOS build of duyarga-d-service"))
    }

    pub fn status(_data_dir: &Path) -> Result<String, String> {
        Err(format!("{NOT_MACOS}; use the macOS build of duyarga-d-service"))
    }
}

pub fn install(data_dir: &Path) -> Result<(), String> {
    imp::install(data_dir)
}

pub fn uninstall(data_dir: &Path) -> Result<(), String> {
    imp::uninstall(data_dir)
}

pub fn status(data_dir: &Path) -> Result<String, String> {
    imp::status(data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_contains_label_arguments_and_keepalive() {
        let plist = build_launchd_plist(
            "/Library/Application Support/Duyarga/duyarga-d-service",
            Path::new("/Library/Application Support/Duyarga/data"),
        )
        .unwrap();
        assert!(plist.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(plist.contains("<string>app.duyarga.d-service</string>"));
        assert!(plist.contains("<string>/Library/Application Support/Duyarga/duyarga-d-service</string>"));
        assert!(plist.contains("<string>run</string>"));
        assert!(plist.contains("<string>--data-dir</string>"));
        assert!(plist.contains("<string>/Library/Application Support/Duyarga/data</string>"));
        assert!(plist.contains("<string>--foreground</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert!(plist.contains("<key>KeepAlive</key>"));
        assert!(plist.contains("<key>SuccessfulExit</key>\n\t\t<false/>"));
        assert_eq!(plist.matches("<key>Label</key>").count(), 1);
        assert!(plist.trim_end().ends_with("</plist>"));
    }

    #[test]
    fn plist_escapes_xml_special_characters_in_paths() {
        let plist = build_launchd_plist(
            "/Applications/A&B <Tools>/duyarga-d-service",
            Path::new("/tmp/data \"quoted\" & <x>"),
        )
        .unwrap();
        assert!(plist.contains("/Applications/A&amp;B &lt;Tools&gt;/duyarga-d-service"));
        assert!(plist.contains("/tmp/data &quot;quoted&quot; &amp; &lt;x&gt;"));
        assert!(!plist.contains("A&B"));
        assert_eq!(
            xml_escape("a&b<c>d\"e'f"),
            "a&amp;b&lt;c&gt;d&quot;e&apos;f"
        );
    }

    #[test]
    fn plist_builder_rejects_relative_program_or_data_dir() {
        assert!(build_launchd_plist("duyarga-d-service", Path::new("/tmp/data")).is_err());
        assert!(build_launchd_plist("", Path::new("/tmp/data")).is_err());
        assert!(build_launchd_plist("/usr/local/bin/duyarga-d-service", Path::new("relative/data")).is_err());
    }

    #[test]
    fn launchctl_print_parser_reads_running_job() {
        let sample = "\
system/app.duyarga.d-service = {
\tactive count = 1
\tpath = /Library/LaunchDaemons/app.duyarga.d-service.plist
\ttype = LaunchDaemon
\tstate = running

\tprogram = /Library/Application Support/Duyarga/duyarga-d-service
\targuments = {
\t\t/Library/Application Support/Duyarga/duyarga-d-service
\t\trun
\t}
\tpid = 4242
\tlast exit code = 0
}
";
        let parsed = parse_launchctl_print(sample);
        assert!(parsed.loaded);
        assert!(parsed.running);
        assert_eq!(parsed.state.as_deref(), Some("running"));
        assert_eq!(parsed.pid, Some(4242));
    }

    #[test]
    fn launchctl_print_parser_handles_loaded_but_not_running_and_empty_output() {
        let waiting = "\
system/app.duyarga.d-service = {
\tstate = waiting
\tlast exit code = 0
}
";
        let parsed = parse_launchctl_print(waiting);
        assert!(parsed.loaded);
        assert!(!parsed.running);
        assert_eq!(parsed.state.as_deref(), Some("waiting"));
        assert_eq!(parsed.pid, None);

        let empty = parse_launchctl_print("");
        assert!(!empty.loaded);
        assert!(!empty.running);
        assert_eq!(empty.pid, None);
    }

    #[test]
    fn status_line_is_stable_and_includes_all_fields() {
        let running = LaunchdStatus::from_parts(
            true,
            LaunchctlPrint {
                loaded: true,
                state: Some("running".to_string()),
                pid: Some(99),
                running: true,
            },
        );
        assert_eq!(
            running.to_line(),
            "label=app.duyarga.d-service installed=true loaded=true running=true pid=99"
        );
        let missing = LaunchdStatus::from_parts(false, LaunchctlPrint::default());
        assert_eq!(
            missing.to_line(),
            "label=app.duyarga.d-service installed=false loaded=false running=false pid=-"
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn off_macos_install_uninstall_status_report_a_clear_error() {
        let messages = [
            install(Path::new("/tmp/data")).unwrap_err(),
            uninstall(Path::new("/tmp/data")).unwrap_err(),
            status(Path::new("/tmp/data")).unwrap_err(),
        ];
        for err in messages {
            assert!(err.contains("only available on macOS"), "err: {err}");
        }
    }
}
