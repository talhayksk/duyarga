//! Errors of the report crate (mapped to contract error codes by the core).

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportErrorKind {
    /// `pdf` export is not supported by this build.
    FormatUnsupported,
    /// The target path is relative, empty, points at a directory or has no existing parent directory.
    TargetInvalid,
    /// The target file already exists and `overwrite` was not true.
    TargetExists,
    /// Writing the file failed (permissions, disk, ...).
    WriteFailed,
    /// Stored session data could not be interpreted.
    InvalidData,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReportError {
    pub kind: ReportErrorKind,
    pub message: String,
}

impl ReportError {
    pub fn new(kind: ReportErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn format_unsupported(message: impl Into<String>) -> Self {
        Self::new(ReportErrorKind::FormatUnsupported, message)
    }

    pub fn target_invalid(message: impl Into<String>) -> Self {
        Self::new(ReportErrorKind::TargetInvalid, message)
    }

    pub fn target_exists(message: impl Into<String>) -> Self {
        Self::new(ReportErrorKind::TargetExists, message)
    }

    pub fn write_failed(message: impl Into<String>) -> Self {
        Self::new(ReportErrorKind::WriteFailed, message)
    }

    pub fn invalid_data(message: impl Into<String>) -> Self {
        Self::new(ReportErrorKind::InvalidData, message)
    }
}

impl fmt::Display for ReportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for ReportError {}
