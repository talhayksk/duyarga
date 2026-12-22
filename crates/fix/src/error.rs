//! Errors of the fix crate (mapped to contract error codes by the core).

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixErrorKind {
    /// Model output is not a valid, safe structured proposal, or an edit cannot be applied.
    BadResponse,
    /// The finding cannot be fixed by a file patch (no file / not open / unsupported).
    NotApplicable,
    /// Workspace I/O failed while preparing the patch.
    Io,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FixError {
    pub kind: FixErrorKind,
    pub message: String,
}

impl FixError {
    pub fn new(kind: FixErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn bad_response(message: impl Into<String>) -> Self {
        Self::new(FixErrorKind::BadResponse, message)
    }
}

impl fmt::Display for FixError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for FixError {}
