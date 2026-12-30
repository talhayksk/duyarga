//! Privileged module D service entry point (architecture §13.5, D2).
//!
//! Verbs: `run | install | uninstall | status | version`.
//! `--data-dir <abs>` is required for every verb except `version`; candidate
//! path is absolute (the service never resolves relative data directories).
//! Install/run/OS-state are delegated to `platform_<os>.rs`; S0 ships stubs
//! that fail clearly, S1/S2/S3 implement the platform backends. Exit codes:
//! 0 success, 1 operation failed, 2 usage/argument error.

#![forbid(unsafe_code)]

mod platform_linux;
mod platform_macos;
mod platform_windows;
mod run_loop;

use std::path::{Path, PathBuf};

/// Parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Run { data_dir: PathBuf, foreground: bool },
    Install { data_dir: PathBuf },
    Uninstall { data_dir: PathBuf },
    Status { data_dir: PathBuf },
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    MissingCommand,
    UnknownCommand(String),
    MissingDataDir,
    DataDirNotAbsolute(String),
    MissingValue(String),
    UnknownArgument(String),
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::MissingCommand => write!(f, "missing command (run|install|uninstall|status|version)"),
            ParseError::UnknownCommand(c) => write!(f, "unknown command '{c}' (expected run|install|uninstall|status|version)"),
            ParseError::MissingDataDir => write!(f, "--data-dir <abs> is required"),
            ParseError::DataDirNotAbsolute(p) => write!(f, "--data-dir must be an absolute path: {p}"),
            ParseError::MissingValue(flag) => write!(f, "missing value for {flag}"),
            ParseError::UnknownArgument(a) => write!(f, "unknown argument '{a}'"),
        }
    }
}

pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Command, ParseError> {
    let mut iter = args.into_iter();
    let verb = iter.next().ok_or(ParseError::MissingCommand)?;
    let rest: Vec<String> = iter.collect();

    if verb == "version" {
        if let Some(extra) = rest.first() {
            return Err(ParseError::UnknownArgument(extra.clone()));
        }
        return Ok(Command::Version);
    }
    if !matches!(verb.as_str(), "run" | "install" | "uninstall" | "status") {
        return Err(ParseError::UnknownCommand(verb));
    }

    let mut data_dir: Option<PathBuf> = None;
    let mut foreground = false;
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--data-dir" => {
                let Some(value) = rest.get(i + 1) else {
                    return Err(ParseError::MissingValue("--data-dir".to_string()));
                };
                data_dir = Some(PathBuf::from(value));
                i += 2;
            }
            "--foreground" if verb == "run" => {
                foreground = true;
                i += 1;
            }
            other => return Err(ParseError::UnknownArgument(other.to_string())),
        }
    }
    let data_dir = data_dir.ok_or(ParseError::MissingDataDir)?;
    if !data_dir.is_absolute() {
        return Err(ParseError::DataDirNotAbsolute(data_dir.to_string_lossy().to_string()));
    }
    Ok(match verb.as_str() {
        "run" => Command::Run { data_dir, foreground },
        "install" => Command::Install { data_dir },
        "uninstall" => Command::Uninstall { data_dir },
        "status" => Command::Status { data_dir },
        _ => unreachable!("verb checked above"),
    })
}

fn platform_run(data_dir: &Path, foreground: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        platform_windows::run(data_dir, foreground)
    }
    #[cfg(target_os = "linux")]
    {
        platform_linux::run(data_dir, foreground)
    }
    #[cfg(target_os = "macos")]
    {
        platform_macos::run(data_dir, foreground)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = (data_dir, foreground);
        Err("D service is not supported on this operating system".to_string())
    }
}

fn platform_install(data_dir: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        platform_windows::install(data_dir)
    }
    #[cfg(target_os = "linux")]
    {
        platform_linux::install(data_dir)
    }
    #[cfg(target_os = "macos")]
    {
        platform_macos::install(data_dir)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = data_dir;
        Err("D service is not supported on this operating system".to_string())
    }
}

fn platform_uninstall(data_dir: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        platform_windows::uninstall(data_dir)
    }
    #[cfg(target_os = "linux")]
    {
        platform_linux::uninstall(data_dir)
    }
    #[cfg(target_os = "macos")]
    {
        platform_macos::uninstall(data_dir)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = data_dir;
        Err("D service is not supported on this operating system".to_string())
    }
}

fn platform_status(data_dir: &Path) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        platform_windows::status(data_dir)
    }
    #[cfg(target_os = "linux")]
    {
        platform_linux::status(data_dir)
    }
    #[cfg(target_os = "macos")]
    {
        platform_macos::status(data_dir)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = data_dir;
        Err("D service is not supported on this operating system".to_string())
    }
}

/// Runs the CLI and returns the process exit code (0 ok, 1 failed, 2 usage).
pub fn run_cli<I: IntoIterator<Item = String>>(args: I) -> i32 {
    let cmd = match parse_args(args) {
        Ok(cmd) => cmd,
        Err(err) => {
            eprintln!("duyarga-d-service: {err}");
            eprintln!("usage: duyarga-d-service <run|install|uninstall|status|version> --data-dir <abs> [--foreground]");
            return 2;
        }
    };
    let result = match cmd {
        Command::Version => {
            println!("duyarga-d-service {}", run_loop::service_version());
            return 0;
        }
        Command::Run { data_dir, foreground } => platform_run(&data_dir, foreground),
        Command::Install { data_dir } => platform_install(&data_dir),
        Command::Uninstall { data_dir } => platform_uninstall(&data_dir),
        Command::Status { data_dir } => match platform_status(&data_dir) {
            Ok(text) => {
                println!("{text}");
                return 0;
            }
            Err(e) => Err(e),
        },
    };
    match result {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("duyarga-d-service: {err}");
            1
        }
    }
}

fn main() {
    let code = run_cli(std::env::args().skip(1));
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn abs() -> String {
        std::env::temp_dir().to_string_lossy().to_string()
    }

    #[test]
    fn parses_all_verbs_and_requires_an_absolute_data_dir() {
        let dir = abs();
        let run = parse_args(["run".to_string(), "--data-dir".to_string(), dir.clone()]).unwrap();
        assert_eq!(run, Command::Run { data_dir: PathBuf::from(&dir), foreground: false });
        let run_fg = parse_args([
            "run".to_string(),
            "--foreground".to_string(),
            "--data-dir".to_string(),
            dir.clone(),
        ])
        .unwrap();
        assert_eq!(run_fg, Command::Run { data_dir: PathBuf::from(&dir), foreground: true });
        assert_eq!(
            parse_args(["install".to_string(), "--data-dir".to_string(), dir.clone()]).unwrap(),
            Command::Install { data_dir: PathBuf::from(&dir) }
        );
        assert_eq!(
            parse_args(["uninstall".to_string(), "--data-dir".to_string(), dir.clone()]).unwrap(),
            Command::Uninstall { data_dir: PathBuf::from(&dir) }
        );
        assert_eq!(
            parse_args(["status".to_string(), "--data-dir".to_string(), dir.clone()]).unwrap(),
            Command::Status { data_dir: PathBuf::from(&dir) }
        );
        assert_eq!(parse_args(["version".to_string()]).unwrap(), Command::Version);
    }

    #[test]
    fn rejects_bad_arguments_with_typed_errors() {
        assert_eq!(parse_args(Vec::<String>::new()), Err(ParseError::MissingCommand));
        assert_eq!(
            parse_args(["serve".to_string()]),
            Err(ParseError::UnknownCommand("serve".to_string()))
        );
        assert_eq!(parse_args(["run".to_string()]), Err(ParseError::MissingDataDir));
        assert_eq!(parse_args(["install".to_string()]), Err(ParseError::MissingDataDir));
        assert_eq!(parse_args(["status".to_string()]), Err(ParseError::MissingDataDir));
        assert_eq!(
            parse_args(["run".to_string(), "--data-dir".to_string()]),
            Err(ParseError::MissingValue("--data-dir".to_string()))
        );
        assert_eq!(
            parse_args(["run".to_string(), "--data-dir".to_string(), "relative/data".to_string()]),
            Err(ParseError::DataDirNotAbsolute("relative/data".to_string()))
        );
        assert_eq!(
            parse_args(["version".to_string(), "--data-dir".to_string()]),
            Err(ParseError::UnknownArgument("--data-dir".to_string()))
        );
        assert_eq!(
            parse_args(["install".to_string(), "--foreground".to_string(), "--data-dir".to_string(), abs()]),
            Err(ParseError::UnknownArgument("--foreground".to_string()))
        );
        assert_eq!(
            parse_args(["status".to_string(), "--data-dir".to_string(), abs(), "--bogus".to_string()]),
            Err(ParseError::UnknownArgument("--bogus".to_string()))
        );
    }

    #[test]
    fn exit_codes_are_0_for_version_and_2_for_usage_errors() {
        assert_eq!(run_cli(["version".to_string()]), 0);
        assert_eq!(run_cli(Vec::<String>::new()), 2);
        assert_eq!(run_cli(["bogus".to_string()]), 2);
        assert_eq!(run_cli(["run".to_string()]), 2);
        assert_eq!(
            run_cli(["run".to_string(), "--data-dir".to_string(), "rel".to_string()]),
            2
        );
    }
}
