//! Typed errors of the active crate. `core` maps them to the contract's
//! `ACTIVE_*` / `AUTHORIZATION_*` error codes.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveErrorKind {
    /// The URL or method is outside the authorized scope / allowlist (never sent).
    OutOfScope,
    /// The target could not be reached (DNS, connect, IO).
    Network,
    /// The request exceeded the time limit.
    Timeout,
    /// Scope validation failed (invalid target origin, path prefix, parameter, ...).
    InvalidScope,
    /// The control class is not part of the closed catalog.
    UnknownCheckClass,
    /// A required run limit was out of range.
    InvalidRunLimit,
    /// The authorization scope is missing or no longer valid.
    AuthorizationRequired,
    /// The authorization no longer matches the scope the caller presented.
    AuthorizationScopeMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveError {
    pub kind: ActiveErrorKind,
    pub message: String,
    /// Parameter field for `INVALID_PARAMS { field }` mapping (`None` for non-param errors).
    pub field: Option<&'static str>,
}

impl ActiveError {
    pub fn new(kind: ActiveErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            field: None,
        }
    }

    pub fn with_field(kind: ActiveErrorKind, field: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            field: Some(field),
        }
    }
}

impl fmt::Display for ActiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for ActiveError {}
