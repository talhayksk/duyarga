//! File-system guards for the privileged D service (security round 3, S3-03).
//!
//! The service runs as SYSTEM/root while the data directory belongs to the
//! desktop user. A symbolic link (or Windows reparse point) planted by the
//! user at a path the service is about to create/open/rename would redirect
//! the privileged write. Every such path is checked with `symlink_metadata`
//! (lstat semantics: never follows the final link) before use.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Rejects a symbolic link / reparse point at `path`. A missing path passes
/// (it will be created fresh); any other inspection error is reported.
pub fn reject_symlink(path: &Path, label: &str) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "{label} {} must not be a symbolic link or reparse point",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("cannot inspect {label} {}: {err}", path.display())),
    }
}

/// Rejects a symbolic link / reparse point at a directory path that either
/// does not exist yet or must be a real directory.
pub fn reject_symlink_dir(path: &Path, label: &str) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "{label} {} must not be a symbolic link or reparse point",
                    path.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!("{label} {} exists but is not a directory", path.display()));
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("cannot inspect {label} {}: {err}", path.display())),
    }
}

/// Rejects a symbolic link / reparse point at the SQLite database and its
/// `-wal` / `-shm` sidecar files.
pub fn reject_symlink_sqlite_files(db_path: &Path) -> Result<(), String> {
    reject_symlink(db_path, "database file")?;
    for suffix in ["-wal", "-shm"] {
        let mut name: OsString = db_path.as_os_str().to_os_string();
        name.push(suffix);
        reject_symlink(&PathBuf::from(name), "database sidecar")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "duyarga-d-agent-fsguard-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_paths_pass_and_regular_files_and_dirs_pass() {
        let dir = temp_dir("regular");
        let file = dir.join("duyarga.db");
        assert_eq!(reject_symlink(&file, "db"), Ok(()));
        assert_eq!(reject_symlink_dir(&dir, "data"), Ok(()));
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(reject_symlink(&file, "db"), Ok(()));
        assert_eq!(reject_symlink_sqlite_files(&file), Ok(()));
        // A directory where a file is expected is not a symlink, still allowed
        // by this guard (the DB open fails on its own).
        assert_eq!(reject_symlink(&dir, "db"), Ok(()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_to_file_dir_and_sqlite_sidecar_is_rejected() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("symlink");
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"keep").unwrap();
        let link = dir.join("duyarga.db");
        symlink(&victim, &link).unwrap();
        let err = reject_symlink(&link, "database file").unwrap_err();
        assert!(err.contains("symbolic link"), "{err}");
        assert!(reject_symlink_sqlite_files(&link).is_err());
        // Sidecars are checked too.
        let plain = dir.join("clean.db");
        std::fs::write(&plain, b"").unwrap();
        let wal = dir.join("clean.db-wal");
        symlink(&victim, &wal).unwrap();
        let err = reject_symlink_sqlite_files(&plain).unwrap_err();
        assert!(err.contains("sidecar"), "{err}");
        // Directory links are rejected by reject_symlink_dir.
        let dlink = dir.join("data");
        symlink(&dir, &dlink).unwrap();
        assert!(reject_symlink_dir(&dlink, "data directory").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
