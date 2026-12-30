//! Stdio host loop: reads native-messaging frames from stdin, hands them to the
//! [`Bridge`](crate::bridge::Bridge) and writes the returned frames to stdout.
//! stdout carries protocol frames only; every diagnostic goes to the log writer
//! (stderr in production).

use crate::bridge::{nm_ack, Bridge, ERROR_INVALID_PARAMS};
use crate::framing::{read_frame_allowing_oversize, write_frame, FrameRead};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Tauri app data directory identifier (crates/app/tauri.conf.json).
pub const APP_DATA_DIR_NAME: &str = "app.duyarga.desktop";
/// Environment override for the data directory (native messaging cannot pass
/// arguments from the manifest).
pub const DATA_DIR_ENV: &str = "DUYARGA_DATA_DIR";

/// Parses `--data-dir <path>` / `--data-dir=<path>` from the host arguments.
/// Browser-supplied arguments (the caller origin, `--parent-window`) are
/// ignored.
pub fn parse_data_dir_arg(args: &[String]) -> Option<PathBuf> {
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--data-dir" {
            return args.get(index + 1).map(PathBuf::from);
        }
        if let Some(rest) = arg.strip_prefix("--data-dir=") {
            if !rest.is_empty() {
                return Some(PathBuf::from(rest));
            }
        }
        index += 1;
    }
    None
}

/// Data directory resolution: `--data-dir` argument, then `DUYARGA_DATA_DIR`,
/// then the platform default matching the Tauri `app_data_dir()`.
pub fn resolve_data_dir_with(
    args: &[String],
    env_data_dir: Option<&str>,
    default_dir: Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(dir) = parse_data_dir_arg(args) {
        return Some(dir);
    }
    if let Some(dir) = env_data_dir.map(str::trim).filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    default_dir
}

/// Production data directory resolution from the process environment.
pub fn resolve_data_dir(args: &[String]) -> Result<PathBuf, String> {
    let env_value = std::env::var(DATA_DIR_ENV).ok();
    resolve_data_dir_with(args, env_value.as_deref(), default_data_dir())
        .ok_or_else(|| format!("no data directory (pass --data-dir or set {DATA_DIR_ENV})"))
}

/// Platform default `{app_data_dir}` for the Duyarga desktop app.
pub fn default_data_dir() -> Option<PathBuf> {
    default_data_dir_from(std::env::var_os("APPDATA").map(PathBuf::from), std::env::var_os("HOME").map(PathBuf::from), std::env::var_os("XDG_DATA_HOME").map(PathBuf::from))
}

/// Pure platform-default helper (injectable for tests).
pub fn default_data_dir_from(
    appdata: Option<PathBuf>,
    home: Option<PathBuf>,
    xdg_data_home: Option<PathBuf>,
) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let _ = (&home, &xdg_data_home);
        appdata.map(|base| base.join(APP_DATA_DIR_NAME))
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (&appdata, &xdg_data_home);
        home.map(|base| {
            base.join("Library")
                .join("Application Support")
                .join(APP_DATA_DIR_NAME)
        })
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = &appdata;
        xdg_data_home
            .filter(|dir| !dir.as_os_str().is_empty())
            .or(home.map(|base| base.join(".local").join("share")))
            .map(|base| base.join(APP_DATA_DIR_NAME))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (&appdata, &home, &xdg_data_home);
        None
    }
}

/// Runs the native-messaging stdio loop until stdin closes (or the framing is
/// broken). Oversized frames are answered with `ack {ok:false}` and the loop
/// continues; invalid JSON / invalid payloads are answered by the bridge.
pub fn run_host<R: Read, W: Write>(
    mut input: R,
    mut output: W,
    bridge: &mut Bridge,
    log: &mut dyn Write,
) -> std::io::Result<()> {
    loop {
        match read_frame_allowing_oversize(&mut input) {
            Ok(FrameRead::Eof) => return Ok(()),
            Ok(FrameRead::Oversize { length }) => {
                let _ = writeln!(
                    log,
                    "duyarga-nm-host: rejected oversized extension message ({length} bytes)"
                );
                let payload = serde_json::to_vec(&nm_ack(false, Some(ERROR_INVALID_PARAMS)))
                    .unwrap_or_default();
                write_frame(&mut output, &payload)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            }
            Ok(FrameRead::Frame(payload)) => {
                for frame in bridge.handle_payload(&payload) {
                    write_frame(&mut output, &frame)
                        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                }
            }
            Err(err) => {
                let _ = writeln!(log, "duyarga-nm-host: framing error: {err}");
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, err));
            }
        }
    }
}

/// Returns the spool path for `data_dir` (thin convenience used by tests/docs).
pub fn spool_file(data_dir: &Path) -> PathBuf {
    crate::spool::spool_path(data_dir)
}
