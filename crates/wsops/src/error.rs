//! Errors of the workspace operations crate.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsErrorKind {
    /// Relative path is absolute, has `..`, `.git`, a drive prefix, backslash or NUL.
    InvalidPath,
    /// Canonical path escapes the workspace root (e.g. a symlink outside).
    OutsideWorkspace,
    /// Target file or directory does not exist.
    NotFound,
    /// Target is not a regular file.
    NotAFile,
    /// Target is binary or not valid UTF-8.
    NotText,
    /// Target exceeds the allowed size for text edits.
    TooLarge,
    /// Snapshot directory or snapshot payload is missing/corrupt.
    SnapshotMissing,
    /// Filesystem I/O failure.
    Io,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WsError {
    pub kind: WsErrorKind,
    pub message: String,
}

impl WsError {
    pub fn new(kind: WsErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn io(context: &str, err: impl fmt::Display) -> Self {
        Self::new(WsErrorKind::Io, format!("{context}: {err}"))
    }
}

impl fmt::Display for WsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for WsError {}
