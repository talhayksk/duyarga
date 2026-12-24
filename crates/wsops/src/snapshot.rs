//! Snapshots, atomic writes, empty-text checks and restores (architecture §6.2).
//!
//! A snapshot copies every target file into `<snapshot_dir>/files/<rel>` and
//! records `{path, existed, sha256_before, sha256_after, mode}` entries. Writes
//! go through a temporary file in the same directory followed by a rename.

use crate::error::{WsError, WsErrorKind};
use crate::path::{absolute_in_workspace, normalize_rel_path, resolve_in_workspace};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub path: String,
    pub existed: bool,
    pub sha256_before: Option<String>,
    pub sha256_after: Option<String>,
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakenSnapshot {
    pub manifest: Vec<ManifestEntry>,
    pub file_count: u32,
    pub bytes: u64,
}

/// Current SHA-256 of a workspace file, or `None` when the file does not exist.
pub fn file_sha256(root: &Path, rel: &str) -> Result<Option<String>, WsError> {
    let path = absolute_in_workspace(root, rel)?;
    match fs::read(&path) {
        Ok(bytes) => Ok(Some(sha256_hex(&bytes))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(WsError::io(&format!("read {rel}"), e)),
    }
}

/// Writes `bytes` to `dest` atomically: temp file in the same directory, fsync, rename.
pub fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<(), WsError> {
    let parent = dest
        .parent()
        .ok_or_else(|| WsError::new(WsErrorKind::InvalidPath, "destination has no parent directory"))?;
    fs::create_dir_all(parent).map_err(|e| WsError::io("create directory", e))?;
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| WsError::new(WsErrorKind::InvalidPath, "destination has no file name"))?;
    let seq = TMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let tmp = parent.join(format!(".{name}.duyarga-tmp-{}-{seq}", std::process::id()));
    let write_result = (|| -> Result<(), WsError> {
        let mut file = File::create(&tmp).map_err(|e| WsError::io("create temp file", e))?;
        file.write_all(bytes).map_err(|e| WsError::io("write temp file", e))?;
        file.sync_all().map_err(|e| WsError::io("sync temp file", e))?;
        drop(file);
        fs::rename(&tmp, dest).map_err(|e| WsError::io("rename over target", e))?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write_result
}

/// Copies the current content of every target file into `snapshot_dir/files/…`.
pub fn take_snapshot(
    snapshot_dir: &Path,
    root: &Path,
    files: &[String],
) -> Result<TakenSnapshot, WsError> {
    let files_dir = snapshot_dir.join("files");
    let mut manifest = Vec::with_capacity(files.len());
    let mut file_count = 0u32;
    let mut bytes_total = 0u64;
    for raw in files {
        let rel = normalize_rel_path(raw)?;
        let abs = absolute_in_workspace(root, &rel)?;
        match fs::read(&abs) {
            Ok(bytes) => {
                let dest = files_dir.join(&rel);
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent).map_err(|e| WsError::io("create snapshot directory", e))?;
                }
                fs::write(&dest, &bytes).map_err(|e| WsError::io("write snapshot copy", e))?;
                file_count += 1;
                bytes_total += bytes.len() as u64;
                manifest.push(ManifestEntry {
                    path: rel,
                    existed: true,
                    sha256_before: Some(sha256_hex(&bytes)),
                    sha256_after: None,
                    mode: None,
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                manifest.push(ManifestEntry {
                    path: rel,
                    existed: false,
                    sha256_before: None,
                    sha256_after: None,
                    mode: None,
                });
            }
            Err(e) => return Err(WsError::io(&format!("read {raw}"), e)),
        }
    }
    Ok(TakenSnapshot {
        manifest,
        file_count,
        bytes: bytes_total,
    })
}

/// Atomically writes `(relative path, bytes)` pairs inside the workspace and
/// returns the written SHA-256 per path. Existing files are resolved through
/// `resolve_in_workspace`; new generated files (#14) use the lexical
/// confinement of `absolute_in_workspace` (still rejecting symlinked parents
/// that escape the workspace).
pub fn apply_writes(root: &Path, writes: &[(String, Vec<u8>)]) -> Result<Vec<(String, String)>, WsError> {
    let mut out = Vec::with_capacity(writes.len());
    for (rel, bytes) in writes {
        let abs = match resolve_in_workspace(root, rel) {
            Ok(path) => path,
            Err(e) if e.kind == WsErrorKind::NotFound => absolute_in_workspace(root, rel)?,
            Err(e) => return Err(e),
        };
        write_atomic(&abs, bytes)?;
        out.push((rel.clone(), sha256_hex(bytes)));
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyPhase {
    Before,
    After,
}

/// Lists manifest paths whose current workspace hash differs from the expected phase.
pub fn verify_files(
    root: &Path,
    manifest: &[ManifestEntry],
    phase: VerifyPhase,
) -> Result<Vec<String>, WsError> {
    let mut changed = Vec::new();
    for entry in manifest {
        let expected = match phase {
            VerifyPhase::Before => entry.sha256_before.as_deref(),
            VerifyPhase::After => entry.sha256_after.as_deref(),
        };
        let current = file_sha256(root, &entry.path)?;
        if current.as_deref() != expected {
            changed.push(entry.path.clone());
        }
    }
    Ok(changed)
}

/// Restores every manifest entry from the snapshot copies (atomically per file).
pub fn restore_snapshot(
    snapshot_dir: &Path,
    root: &Path,
    manifest: &[ManifestEntry],
) -> Result<u32, WsError> {
    let mut restored = 0u32;
    for entry in manifest {
        if entry.existed {
            let source = snapshot_dir.join("files").join(&entry.path);
            let bytes = fs::read(&source).map_err(|e| {
                WsError::new(
                    WsErrorKind::SnapshotMissing,
                    format!("snapshot copy missing for {}: {e}", entry.path),
                )
            })?;
            let dest = resolve_in_workspace(root, &entry.path)?;
            write_atomic(&dest, &bytes)?;
            restored += 1;
        } else {
            let abs = absolute_in_workspace(root, &entry.path)?;
            if abs.exists() {
                fs::remove_file(&abs).map_err(|e| WsError::io(&format!("remove {}", entry.path), e))?;
                restored += 1;
            }
        }
    }
    Ok(restored)
}
