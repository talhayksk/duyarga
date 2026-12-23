//! Errors of the AI module and their mapping to contract error codes.

use duyarga_contract::error::ErrorCode;
use serde_json::{json, Value};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiErrorKind {
    KeyMissing,
    AuthFailed,
    RateLimited,
    Timeout,
    Offline,
    BadResponse,
    ContentFilter,
    BlockedHost,
    SecretStore,
    Validation,
    // #33 local AI discovery: allowlisted CLI agents + loopback endpoints.
    CliNotFound,
    CliFailed,
    LocalUnavailable,
    ModelNotFound,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AiError {
    pub kind: AiErrorKind,
    pub message: String,
    pub provider_status: Option<u16>,
    pub retryable: bool,
    /// Extra structured fields merged into `details()` (e.g. `agent_id`,
    /// `base_url`, `model`, `exit_code`). Never contains secrets or stderr.
    pub extra: serde_json::Map<String, Value>,
}

impl AiError {
    pub fn new(kind: AiErrorKind, message: impl Into<String>) -> Self {
        let retryable = matches!(
            kind,
            AiErrorKind::RateLimited
                | AiErrorKind::Timeout
                | AiErrorKind::Offline
                | AiErrorKind::LocalUnavailable
        );
        Self {
            kind,
            message: message.into(),
            provider_status: None,
            retryable,
            extra: serde_json::Map::new(),
        }
    }

    pub fn with_status(mut self, status: u16) -> Self {
        self.provider_status = Some(status);
        self
    }

    /// Adds one structured field to `details()` (e.g. `agent_id`, `base_url`).
    pub fn with_detail(mut self, key: &str, value: Value) -> Self {
        self.extra.insert(key.to_string(), value);
        self
    }

    pub fn error_code(&self) -> ErrorCode {
        match self.kind {
            AiErrorKind::KeyMissing => ErrorCode::AiKeyMissing,
            AiErrorKind::AuthFailed => ErrorCode::AiAuthFailed,
            AiErrorKind::RateLimited => ErrorCode::AiRateLimited,
            AiErrorKind::Timeout => ErrorCode::AiTimeout,
            AiErrorKind::Offline => ErrorCode::AiOffline,
            AiErrorKind::BadResponse => ErrorCode::AiBadResponse,
            AiErrorKind::ContentFilter => ErrorCode::AiContentFilter,
            AiErrorKind::BlockedHost | AiErrorKind::Validation => ErrorCode::InvalidParams,
            AiErrorKind::SecretStore => ErrorCode::AiKeyStoreFailed,
            AiErrorKind::CliNotFound => ErrorCode::AiCliNotFound,
            AiErrorKind::CliFailed => ErrorCode::AiCliFailed,
            AiErrorKind::LocalUnavailable => ErrorCode::AiLocalUnavailable,
            AiErrorKind::ModelNotFound => ErrorCode::AiModelNotFound,
        }
    }

    pub fn details(&self) -> Value {
        let mut map = self.extra.clone();
        if let Some(status) = self.provider_status {
            map.insert("provider_status".to_string(), json!(status));
        }
        map.insert("retryable".to_string(), json!(self.retryable));
        Value::Object(map)
    }
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for AiError {}
