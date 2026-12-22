//! Single error model for every command (architecture §5.1): a stable
//! UPPER_SNAKE `code`, an English diagnostic `message` (never shown to users)
//! and optional structured `details`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// The request itself could not be parsed into the envelope.
    InvalidRequest,
    /// Params are missing, malformed or carry an unsupported value.
    InvalidParams,
    /// No command handler is registered for `method`.
    UnknownMethod,
    /// Unexpected internal failure.
    InternalError,
    /// SQLite failure while reading or writing.
    DbError,
    /// SQLite refused a write (disk full, locked, read-only).
    DbWriteFailed,
    /// A schema migration failed; the application must not continue.
    SchemaMigrationFailed,
    /// The database schema is newer than this build understands.
    SchemaTooNew,
    /// Privacy onboarding consent has not been granted yet.
    ConsentRequired,
    /// The workspace path cannot be read (missing, not a directory, denied).
    WorkspaceUnreadable,
    /// No workspace with the given id exists.
    WorkspaceNotFound,
    /// An operation needs an active workspace, but none is selected.
    NoActiveWorkspace,
    /// No scan with the given id exists.
    ScanNotFound,
    /// Another scan is already running.
    ScanAlreadyRunning,
    /// No session with the given id exists.
    SessionNotFound,
    /// No finding with the given id exists.
    FindingNotFound,
    /// A requested consent record does not exist.
    ConsentNotFound,
    /// A generic record was not found.
    NotFound,
    /// The setting key is not part of the known settings.
    SettingUnknown,
    /// The bundled knowledge base could not be opened or is invalid.
    KbUnavailable,
    /// A rule pack violates the `duyarga.rulepack/v1` format.
    RulePackBadFormat,
    /// The knowledge-base feeds could not be reached (network / timeout).
    KbNetwork,
    /// A knowledge-base feed returned an unexpected HTTP status.
    KbHttpStatus,
    /// A knowledge-base feed (OSV zip, KEV JSON, EPSS JSON) was malformed or exceeded limits.
    KbBadFormat,
    /// The rule-pack channel could not be reached.
    RulePackNetwork,
    /// A rule pack or its manifest failed Ed25519 signature / hash verification.
    RulePackBadSignature,
    /// The operation needs network access, which is unavailable.
    Offline,
    /// The operation is recognised but not supported by this build.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    // `details` is an arbitrary JSON object; the wire shape omits it when absent.
    #[ts(type = "unknown")]
    pub details: Option<Value>,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: None,
        }
    }

    pub fn with_details(code: ErrorCode, message: impl Into<String>, details: Value) -> Self {
        Self {
            code,
            message: message.into(),
            details: Some(details),
        }
    }

    /// Invalid or missing parameter `field`.
    pub fn param(field: &str, message: impl Into<String>) -> Self {
        Self::with_details(
            ErrorCode::InvalidParams,
            message,
            json!({ "field": field }),
        )
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InternalError, message)
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code_str(), self.message)
    }
}

impl std::error::Error for ApiError {}

impl ErrorCode {
    /// Stable UPPER_SNAKE wire string (mirrors the serde representation).
    pub fn code_str(self) -> &'static str {
        use ErrorCode::*;
        match self {
            InvalidRequest => "INVALID_REQUEST",
            InvalidParams => "INVALID_PARAMS",
            UnknownMethod => "UNKNOWN_METHOD",
            InternalError => "INTERNAL_ERROR",
            DbError => "DB_ERROR",
            DbWriteFailed => "DB_WRITE_FAILED",
            SchemaMigrationFailed => "SCHEMA_MIGRATION_FAILED",
            SchemaTooNew => "SCHEMA_TOO_NEW",
            ConsentRequired => "CONSENT_REQUIRED",
            WorkspaceUnreadable => "WORKSPACE_UNREADABLE",
            WorkspaceNotFound => "WORKSPACE_NOT_FOUND",
            NoActiveWorkspace => "NO_ACTIVE_WORKSPACE",
            ScanNotFound => "SCAN_NOT_FOUND",
            ScanAlreadyRunning => "SCAN_ALREADY_RUNNING",
            SessionNotFound => "SESSION_NOT_FOUND",
            FindingNotFound => "FINDING_NOT_FOUND",
            ConsentNotFound => "CONSENT_NOT_FOUND",
            NotFound => "NOT_FOUND",
            SettingUnknown => "SETTING_UNKNOWN",
            KbUnavailable => "KB_UNAVAILABLE",
            RulePackBadFormat => "RULE_PACK_BAD_FORMAT",
            KbNetwork => "KB_NETWORK",
            KbHttpStatus => "KB_HTTP_STATUS",
            KbBadFormat => "KB_BAD_FORMAT",
            RulePackNetwork => "RULE_PACK_NETWORK",
            RulePackBadSignature => "RULE_PACK_BAD_SIGNATURE",
            Offline => "OFFLINE",
            Unsupported => "UNSUPPORTED",
        }
    }
}

impl ApiError {
    pub fn code_str(&self) -> &'static str {
        self.code.code_str()
    }
}
