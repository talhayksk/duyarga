use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanErrorKind {
    /// Workspace root cannot be read: `not_found` | `not_a_directory` | `permission_denied`.
    UnreadableRoot,
    Io,
    RuleEngine,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScanError {
    pub kind: ScanErrorKind,
    /// Stable reason code for `UnreadableRoot` (`not_found`, …).
    pub reason: String,
    pub message: String,
}

impl ScanError {
    pub fn unreadable_root(reason: &str, message: impl Into<String>) -> Self {
        Self {
            kind: ScanErrorKind::UnreadableRoot,
            reason: reason.to_string(),
            message: message.into(),
        }
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self {
            kind: ScanErrorKind::Io,
            reason: "io".into(),
            message: message.into(),
        }
    }

    pub fn engine(message: impl Into<String>) -> Self {
        Self {
            kind: ScanErrorKind::RuleEngine,
            reason: "engine".into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for ScanError {}
