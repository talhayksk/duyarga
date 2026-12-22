//! Path confinement inside the workspace and bounded text reads
//! (architecture §8.1: relative paths only, `..`/symlink escapes rejected).

use crate::error::{WsError, WsErrorKind};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const MAX_REL_PATH_LEN: usize = 1024;
pub const MAX_EDIT_FILE_BYTES: u64 = 1024 * 1024;

/// Validates a workspace-relative path: `/` separators only, no absolute
/// paths, no drive prefixes, no `..`/`.` components, no `.git` component.
pub fn normalize_rel_path(rel: &str) -> Result<String, WsError> {
    let invalid = |msg: &str| Err(WsError::new(WsErrorKind::InvalidPath, format!("{msg}: {rel:?}")));
    if rel.is_empty() {
        return invalid("path must not be empty");
    }
    if rel.len() > MAX_REL_PATH_LEN {
        return invalid("path is too long");
    }
    if rel.contains('\0') || rel.contains('\\') {
        return invalid("path must use '/' separators and contain no NUL");
    }
    if rel.starts_with('/') {
        return invalid("absolute paths are not allowed");
    }
    if rel.contains(':') {
        return invalid("drive letters and ':' are not allowed");
    }
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return invalid("path contains an empty, '.' or '..' component");
        }
        if part.eq_ignore_ascii_case(".git") {
            return invalid("paths inside .git are not allowed");
        }
    }
    Ok(rel.to_string())
}

fn canonical_root(root: &Path) -> Result<PathBuf, WsError> {
    fs::canonicalize(root)
        .map_err(|e| WsError::new(WsErrorKind::NotFound, format!("workspace {}: {e}", root.display())))
}

/// Absolute path for an existing file inside the workspace. Both the root and
/// the joined path are canonicalised, so symlinks escaping the workspace are
/// rejected.
pub fn resolve_in_workspace(root: &Path, rel: &str) -> Result<PathBuf, WsError> {
    let rel = normalize_rel_path(rel)?;
    let root_canon = canonical_root(root)?;
    let joined = root_canon.join(&rel);
    let meta = fs::symlink_metadata(&joined).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            WsError::new(WsErrorKind::NotFound, format!("file not found: {rel}"))
        } else {
            WsError::io(&format!("stat {rel}"), e)
        }
    })?;
    if meta.file_type().is_symlink() {
        return Err(WsError::new(
            WsErrorKind::OutsideWorkspace,
            format!("symlinks are not followed: {rel}"),
        ));
    }
    let canon = fs::canonicalize(&joined).map_err(|e| WsError::io(&format!("resolve {rel}"), e))?;
    if !canon.starts_with(&root_canon) {
        return Err(WsError::new(
            WsErrorKind::OutsideWorkspace,
            format!("path escapes the workspace: {rel}"),
        ));
    }
    Ok(canon)
}

/// Lexical absolute path (does not require the file to exist). Used for
/// verifying that files known to the manifests are unchanged.
pub fn absolute_in_workspace(root: &Path, rel: &str) -> Result<PathBuf, WsError> {
    let rel = normalize_rel_path(rel)?;
    let root_canon = fs::canonicalize(root)
        .map_err(|e| WsError::new(WsErrorKind::NotFound, format!("workspace {}: {e}", root.display())))?;
    let joined = root_canon.join(&rel);
    if joined.exists() {
        let _ = resolve_in_workspace(&root_canon, &rel)?;
    }
    // Reject any parent directory that is a symlink escaping the root.
    if let Some(parent) = joined.parent() {
        if parent.exists() {
            let parent_canon = fs::canonicalize(parent).map_err(|e| WsError::io("resolve parent", e))?;
            if !parent_canon.starts_with(&root_canon) {
                return Err(WsError::new(
                    WsErrorKind::OutsideWorkspace,
                    format!("path escapes the workspace: {rel}"),
                ));
            }
        }
    }
    let mut clean = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::Normal(p) => clean.push(p),
            Component::Prefix(_) | Component::RootDir => clean.push(comp.as_os_str()),
            Component::CurDir | Component::ParentDir => {}
        }
    }
    Ok(clean)
}

/// Reads a text file inside the workspace with a byte limit. Binary content
/// (NUL byte in the first 1024 bytes) and invalid UTF-8 are rejected.
pub fn read_text(root: &Path, rel: &str, max_bytes: u64) -> Result<String, WsError> {
    let path = resolve_in_workspace(root, rel)?;
    let meta = fs::metadata(&path).map_err(|e| WsError::io(&format!("stat {rel}"), e))?;
    if !meta.is_file() {
        return Err(WsError::new(WsErrorKind::NotAFile, format!("not a regular file: {rel}")));
    }
    if meta.len() > max_bytes {
        return Err(WsError::new(
            WsErrorKind::TooLarge,
            format!("{rel} is {} bytes (limit {max_bytes})", meta.len()),
        ));
    }
    let bytes = fs::read(&path).map_err(|e| WsError::io(&format!("read {rel}"), e))?;
    if bytes.len() as u64 > max_bytes {
        return Err(WsError::new(WsErrorKind::TooLarge, format!("{rel} grew while reading")));
    }
    if looks_binary(&bytes) {
        return Err(WsError::new(WsErrorKind::NotText, format!("{rel} is binary")));
    }
    String::from_utf8(bytes).map_err(|_| WsError::new(WsErrorKind::NotText, format!("{rel} is not valid UTF-8")))
}

/// NUL byte within the first 1024 bytes marks a binary file (same heuristic as the scanner).
pub fn looks_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(1024).any(|b| *b == 0)
}
