//! OS secret store boundary for BYOK API keys.
//!
//! The production store uses the OS keychain (`keyring` crate): service
//! `app.duyarga.desktop`, one account per provider (`ai:<provider>`). Tests
//! inject `MemorySecretStore`. The raw key never appears in errors, logs,
//! SQLite, events or responses — only `mask_key` output (`••••••••7kQ2`).

use crate::error::{AiError, AiErrorKind};
use duyarga_contract::vocab::AiProvider;
use std::collections::HashMap;
use std::sync::Mutex;

pub const SECRET_SERVICE: &str = "app.duyarga.desktop";

pub fn account_for(provider: AiProvider) -> String {
    format!("ai:{}", provider.as_str())
}

/// Injectable secret storage. Implementations must never echo the secret in errors.
pub trait SecretStore: Send + Sync {
    fn get(&self, account: &str) -> Result<Option<String>, AiError>;
    fn set(&self, account: &str, secret: &str) -> Result<(), AiError>;
    fn delete(&self, account: &str) -> Result<(), AiError>;
}

/// Production OS keychain store (`keyring` 3).
pub struct KeyringSecretStore {
    service: String,
}

impl KeyringSecretStore {
    pub fn new() -> Self {
        Self {
            service: SECRET_SERVICE.to_string(),
        }
    }

    fn entry(&self, account: &str) -> Result<keyring::Entry, AiError> {
        keyring::Entry::new(&self.service, account).map_err(|e| {
            AiError::new(
                AiErrorKind::SecretStore,
                format!("OS keychain entry could not be opened: {e}"),
            )
        })
    }
}

impl Default for KeyringSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, account: &str) -> Result<Option<String>, AiError> {
        let entry = self.entry(account)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(AiError::new(
                AiErrorKind::SecretStore,
                format!("OS keychain read failed: {e}"),
            )),
        }
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), AiError> {
        let entry = self.entry(account)?;
        entry.set_password(secret).map_err(|e| {
            AiError::new(
                AiErrorKind::SecretStore,
                format!("OS keychain write failed: {e}"),
            )
        })
    }

    fn delete(&self, account: &str) -> Result<(), AiError> {
        let entry = self.entry(account)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(AiError::new(
                AiErrorKind::SecretStore,
                format!("OS keychain delete failed: {e}"),
            )),
        }
    }
}

/// In-memory store for tests (and as a graceful fallback never used in production).
#[derive(Default)]
pub struct MemorySecretStore {
    items: Mutex<HashMap<String, String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn contains(&self, account: &str) -> bool {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).contains_key(account)
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, account: &str) -> Result<Option<String>, AiError> {
        Ok(self
            .items
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(account)
            .cloned())
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), AiError> {
        self.items
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(account.to_string(), secret.to_string());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), AiError> {
        self.items
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(account);
        Ok(())
    }
}

/// Last-4 mask shown in UI/status/events: `••••••••7kQ2` (never shortens the prefix).
pub fn mask_key(api_key: &str) -> String {
    let chars: Vec<char> = api_key.chars().collect();
    if chars.len() <= 4 {
        return "••••••••".to_string();
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("••••••••{tail}")
}

/// Validates the raw API key shape without echoing it in the error.
pub fn validate_api_key(api_key: &str) -> Result<(), AiError> {
    if api_key.len() < 8 || api_key.len() > 512 {
        return Err(AiError::new(
            AiErrorKind::Validation,
            "api_key must be between 8 and 512 characters",
        ));
    }
    if !api_key.chars().all(|c| c.is_ascii_graphic()) {
        return Err(AiError::new(
            AiErrorKind::Validation,
            "api_key must contain printable ASCII characters only (no whitespace)",
        ));
    }
    Ok(())
}

/// Replaces every occurrence of `secret` in diagnostic text with the mask.
pub fn redact_secret(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        return text.to_string();
    }
    text.replace(secret, &mask_key(secret))
}
