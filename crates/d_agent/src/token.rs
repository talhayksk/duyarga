//! Local IPC token file `{data_dir}/d_ipc_token` (architecture §8.2, §13.1 D9):
//! 64 lower-case hex characters (32 random bytes), a file rather than a table.
//! The core rotates the token on every start (`rotate_token_file`); the service
//! creates one when the file is missing/invalid and reads the current value on
//! every connection.
//!
//! Security round 3 (S3-03/S3-08): the token is written through a fresh
//! `create_new` temporary file with a random suffix (never following a
//! symbolic link / reparse point, `O_NOFOLLOW` + 0600 on Unix) and atomically
//! renamed into place; reading rejects a symbolic-link token file.

use crate::fs_guard::reject_symlink;
use duyarga_contract::d_ipc::D_IPC_TOKEN_FILE;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Length of a valid token in characters (32 random bytes as hex).
pub const TOKEN_HEX_LEN: usize = 64;

#[cfg(all(unix, target_os = "linux"))]
const O_NOFOLLOW: i32 = 0o400000;
#[cfg(all(unix, target_os = "macos"))]
const O_NOFOLLOW: i32 = 0x0100;
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
const O_NOFOLLOW: i32 = 0;
#[cfg(unix)]
const O_CLOEXEC: i32 = 0o2000000;

pub fn token_path(data_dir: &Path) -> PathBuf {
    data_dir.join(D_IPC_TOKEN_FILE)
}

/// True when `token` is exactly 64 ASCII hex characters.
pub fn is_valid_token(token: &str) -> bool {
    token.len() == TOKEN_HEX_LEN && token.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Reads `{data_dir}/d_ipc_token`, trims the trailing newline and validates it.
/// Returns `None` when the file is missing, a symbolic link/reparse point,
/// unreadable or malformed.
pub fn read_token_file(data_dir: &Path) -> Option<String> {
    let path = token_path(data_dir);
    let meta = fs::symlink_metadata(&path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }
    let raw = fs::read_to_string(&path).ok()?;
    let trimmed = raw.trim();
    if is_valid_token(trimmed) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Generates a fresh 64-hex-character token from 32 random bytes.
pub fn generate_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("random source failed: {e}"))?;
    Ok(bytes_to_hex(&bytes))
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing into a String cannot fail.
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Random suffix for the temporary token file (16 hex characters).
fn random_suffix() -> Result<String, String> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|e| format!("random source failed: {e}"))?;
    Ok(bytes_to_hex(&bytes))
}

/// Ensures `{data_dir}/d_ipc_token` exists and holds a valid token. An existing
/// valid token is kept (the core rotates it; the service never overrides a
/// live token). A missing/invalid file is replaced atomically (fresh
/// `create_new` temp file + rename) with mode 0600 on Unix.
pub fn ensure_token_file(data_dir: &Path) -> Result<String, String> {
    fs::create_dir_all(data_dir)
        .map_err(|e| format!("cannot create data directory {}: {e}", data_dir.display()))?;
    if let Some(existing) = read_token_file(data_dir) {
        return Ok(existing);
    }
    let token = generate_token()?;
    write_token_atomic(data_dir, &token)?;
    Ok(token)
}

/// Always writes a fresh token (core rotation on application start, S3-08) and
/// returns it. The core runs as the desktop user, so the token file is created
/// by the user (on Linux a root-owned 0600 file would be unreadable for the
/// unprivileged core; the service reads the file created here).
pub fn rotate_token_file(data_dir: &Path) -> Result<String, String> {
    fs::create_dir_all(data_dir)
        .map_err(|e| format!("cannot create data directory {}: {e}", data_dir.display()))?;
    let token = generate_token()?;
    write_token_atomic(data_dir, &token)?;
    Ok(token)
}

/// Writes `token` through a unique `create_new` temp file and renames it over
/// the target. A planted symlink/reparse point at the temp path makes
/// `create_new` fail (the entry exists) and a new random name is tried.
fn write_token_atomic(data_dir: &Path, token: &str) -> Result<(), String> {
    let target = token_path(data_dir);
    reject_symlink(&target, "token file")?;
    let mut last_err = String::new();
    for _ in 0..3 {
        let suffix = random_suffix()?;
        let tmp = data_dir.join(format!(
            "{D_IPC_TOKEN_FILE}.tmp-{}-{suffix}",
            std::process::id()
        ));
        let mut file = match open_new_token_tmp(&tmp) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = format!("token temp file {} already exists", tmp.display());
                continue;
            }
            Err(err) => {
                return Err(format!(
                    "cannot create token temp file {}: {err}",
                    tmp.display()
                ));
            }
        };
        let written = file
            .write_all(format!("{token}\n").as_bytes())
            .and_then(|_| file.flush());
        drop(file);
        if let Err(err) = written {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "cannot write token temp file {}: {err}",
                tmp.display()
            ));
        }
        if let Err(err) = restrict_permissions(&tmp) {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        return fs::rename(&tmp, &target).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("cannot move token file into {}: {e}", target.display())
        });
    }
    Err(format!("cannot create a fresh token temp file: {last_err}"))
}

#[cfg(unix)]
fn open_new_token_tmp(path: &Path) -> std::io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(O_NOFOLLOW | O_CLOEXEC)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_new_token_tmp(path: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("cannot restrict permissions on {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> Result<(), String> {
    // Windows: the token lives under the per-user profile directory whose ACL
    // only grants the user (and SYSTEM/Administrators); no extra ACL edit is
    // possible without unsafe Win32 calls in this crate.
    Ok(())
}

/// Constant-time comparison of two token strings (length check is not secret:
/// tokens have a fixed length).
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_data_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("duyarga-d-agent-token-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn generates_64_hex_tokens_that_are_unique() {
        let a = generate_token().unwrap();
        let b = generate_token().unwrap();
        assert_eq!(a.len(), TOKEN_HEX_LEN);
        assert!(is_valid_token(&a));
        assert!(is_valid_token(&b));
        assert_ne!(a, b);
        assert!(a.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)));
    }

    #[test]
    fn creates_the_token_file_when_missing_and_keeps_an_existing_valid_one() {
        let dir = temp_data_dir("create");
        let token = ensure_token_file(&dir).unwrap();
        assert!(is_valid_token(&token));
        assert_eq!(read_token_file(&dir).as_deref(), Some(token.as_str()));
        // Second call keeps the same token (the core owns rotation).
        assert_eq!(ensure_token_file(&dir).unwrap(), token);
        let raw = fs::read_to_string(token_path(&dir)).unwrap();
        assert_eq!(raw, format!("{token}\n"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotation_always_replaces_the_token_and_leaves_no_temp_files() {
        let dir = temp_data_dir("rotate");
        let first = rotate_token_file(&dir).unwrap();
        let second = rotate_token_file(&dir).unwrap();
        assert!(is_valid_token(&first) && is_valid_token(&second));
        assert_ne!(first, second, "rotation must produce a fresh token");
        assert_eq!(read_token_file(&dir).as_deref(), Some(second.as_str()));
        let leftovers: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "temp files left behind: {leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replaces_an_invalid_token_file() {
        let dir = temp_data_dir("invalid");
        fs::create_dir_all(&dir).unwrap();
        fs::write(token_path(&dir), "too-short\n").unwrap();
        assert_eq!(read_token_file(&dir), None);
        let token = ensure_token_file(&dir).unwrap();
        assert_eq!(read_token_file(&dir), Some(token));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_and_constant_time_comparison() {
        let token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert!(is_valid_token(token));
        assert!(!is_valid_token(&token[..63]));
        assert!(!is_valid_token(&format!("{token}0")));
        assert!(!is_valid_token(&"g".repeat(64)));
        assert!(constant_time_eq(token, token));
        let mut other = token.to_string();
        other.replace_range(63..64, "e");
        assert!(!constant_time_eq(token, &other));
        assert!(!constant_time_eq(token, &token[..63]));
    }

    #[test]
    fn create_new_temp_file_never_follows_an_existing_entry() {
        let dir = temp_data_dir("createnew");
        fs::create_dir_all(&dir).unwrap();
        let existing = dir.join("d_ipc_token.tmp-1-preexisting");
        fs::write(&existing, b"attacker").unwrap();
        let err = open_new_token_tmp(&existing).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&existing).unwrap(), b"attacker", "existing content untouched");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_token_target_is_rejected_and_victim_is_untouched() {
        use std::os::unix::fs::symlink;
        let dir = temp_data_dir("symlink");
        fs::create_dir_all(&dir).unwrap();
        let victim = dir.join("victim.txt");
        fs::write(&victim, b"do not overwrite").unwrap();
        symlink(&victim, token_path(&dir)).unwrap();
        // A symlinked token file is never read...
        assert_eq!(read_token_file(&dir), None);
        // ...and ensure refuses to write through the link; the victim stays intact.
        let err = ensure_token_file(&dir).unwrap_err();
        assert!(err.contains("symbolic link"), "{err}");
        assert_eq!(fs::read(&victim).unwrap(), b"do not overwrite");
        let meta = fs::symlink_metadata(token_path(&dir)).unwrap();
        assert!(meta.file_type().is_symlink(), "the planted link itself is left untouched");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_temp_target_is_rejected_by_create_new() {
        use std::os::unix::fs::symlink;
        let dir = temp_data_dir("symlinktmp");
        fs::create_dir_all(&dir).unwrap();
        let victim = dir.join("victim.txt");
        fs::write(&victim, b"keep").unwrap();
        let tmp = dir.join("d_ipc_token.tmp-x");
        symlink(&victim, &tmp).unwrap();
        assert!(open_new_token_tmp(&tmp).is_err());
        assert_eq!(fs::read(&victim).unwrap(), b"keep");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn token_file_is_owner_only_on_unix() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_data_dir("perms");
        ensure_token_file(&dir).unwrap();
        let mode = fs::metadata(token_path(&dir)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        rotate_token_file(&dir).unwrap();
        let mode = fs::metadata(token_path(&dir)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }
}
