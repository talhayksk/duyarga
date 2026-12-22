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
}

#[derive(Debug, Clone, PartialEq)]
pub struct AiError {
    pub kind: AiErrorKind,
    pub message: String,
    pub provider_status: Option<u16>,
    pub retryable: bool,
}

impl AiError {
    pub fn new(kind: AiErrorKind, message: impl Into<String>) -> Self {
        let retryable = matches!(
            kind,
            AiErrorKind::RateLimited | AiErrorKind::Timeout | AiErrorKind::Offline
        );
        Self {
            kind,
            message: message.into(),
            provider_status: None,
            retryable,
        }
    }

    pub fn with_status(mut self, status: u16) -> Self {
        self.provider_status = Some(status);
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
        }
    }

    pub fn details(&self) -> Value {
        let mut details = json!({ "retryable": self.retryable });
        if let Some(status) = self.provider_status {
            details["provider_status"] = json!(status);
        }
        details
    }
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for AiError {}
