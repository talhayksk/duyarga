//! Known settings, their documented defaults (architecture §4.2 `settings`)
//! and type/range validation for `settings.set`.

use duyarga_contract::error::{ApiError, ErrorCode};
use serde_json::{json, Value};

/// Internal key prefix: never returned by `settings.get`, not settable.
pub const INTERNAL_PREFIX: &str = "internal.";

pub const ACTIVE_WORKSPACE_KEY: &str = "internal.active_workspace_id";

pub const KNOWN_KEYS: &[&str] = &[
    "auto_update_kb",
    "auto_update_rules",
    "system_notifications_enabled",
    "telemetry_enabled",
    "active_test_default_budget",
    "active_test_default_rate",
    "active_test_max_budget",
    "active_test_max_rate",
    "d_retention_days",
    "d_retention_max_events",
    "update_channel",
    "auto_select_enabled",
];

/// Default values. Telemetry and system notifications default to off
/// (PRD K14 / #01: no network request and no telemetry without explicit consent).
pub fn defaults() -> Vec<(&'static str, Value)> {
    vec![
        ("auto_update_kb", json!(true)),
        ("auto_update_rules", json!(true)),
        ("system_notifications_enabled", json!(false)),
        ("telemetry_enabled", json!(false)),
        ("active_test_default_budget", json!(200)),
        ("active_test_default_rate", json!(5)),
        ("active_test_max_budget", json!(1000)),
        ("active_test_max_rate", json!(20)),
        ("d_retention_days", json!(30)),
        ("d_retention_max_events", json!(1_000_000)),
        ("update_channel", json!("stable")),
        ("auto_select_enabled", json!(false)),
    ]
}

pub fn is_known(key: &str) -> bool {
    KNOWN_KEYS.contains(&key)
}

fn unknown(key: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::SettingUnknown,
        format!("Unknown setting key: {key}"),
        json!({ "key": key }),
    )
}

fn invalid(key: &str, expected: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::InvalidParams,
        format!("Invalid value for setting {key}: expected {expected}"),
        json!({ "field": "value", "key": key, "expected": expected }),
    )
}

fn int_in_range(value: &Value, min: i64, max: i64) -> bool {
    value.as_i64().map(|v| v >= min && v <= max).unwrap_or(false)
}

/// Validates a setting key and its value before persisting.
pub fn validate_setting(key: &str, value: &Value) -> Result<(), ApiError> {
    match key {
        "auto_update_kb"
        | "auto_update_rules"
        | "system_notifications_enabled"
        | "telemetry_enabled"
        | "auto_select_enabled" => {
            if value.is_boolean() {
                Ok(())
            } else {
                Err(invalid(key, "boolean"))
            }
        }
        "active_test_default_budget" => {
            if int_in_range(value, 1, 1000) { Ok(()) } else { Err(invalid(key, "integer 1..=1000")) }
        }
        "active_test_max_budget" => {
            if int_in_range(value, 1, 1000) { Ok(()) } else { Err(invalid(key, "integer 1..=1000")) }
        }
        "active_test_default_rate" => {
            if int_in_range(value, 1, 20) { Ok(()) } else { Err(invalid(key, "integer 1..=20")) }
        }
        "active_test_max_rate" => {
            if int_in_range(value, 1, 20) { Ok(()) } else { Err(invalid(key, "integer 1..=20")) }
        }
        "d_retention_days" => {
            if int_in_range(value, 1, 3650) { Ok(()) } else { Err(invalid(key, "integer 1..=3650")) }
        }
        "d_retention_max_events" => {
            if int_in_range(value, 1, 100_000_000) {
                Ok(())
            } else {
                Err(invalid(key, "integer 1..=100000000"))
            }
        }
        "update_channel" => match value.as_str() {
            Some("stable") | Some("beta") => Ok(()),
            _ => Err(invalid(key, "\"stable\" or \"beta\"")),
        },
        other => Err(unknown(other)),
    }
}
