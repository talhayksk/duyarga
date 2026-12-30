//! Shared `page_submit` validation (architecture 13.4): used by the native
//! messaging host before forwarding/spooling and by the core-side `app_ipc`
//! listener before writing `d_extension_events`. Page content and field values
//! are never accepted: the contract payloads carry field types and file
//! metadata only and every unknown field (including nested file fields) is
//! rejected (`INVALID_PARAMS`).

use duyarga_contract::d_event::{DExtensionFile, DFieldType};
use duyarga_contract::d_ipc::{
    AppIpcPageSubmit, NmHello, NmPageSubmit, D_IPC_PROTOCOL_VERSION,
};
use serde_json::Value;

pub const SITE_HOST_MAX_LEN: usize = 253;
pub const SITE_HOST_LABEL_MAX_LEN: usize = 63;
pub const MAX_FILES: usize = 20;
pub const FILE_NAME_MAX_LEN: usize = 255;
pub const FILE_MIME_MAX_LEN: usize = 100;
pub const EXTENSION_VERSION_MAX_LEN: usize = 64;
pub const EXTENSION_ID_MAX_LEN: usize = 128;

const PAGE_SUBMIT_TOP_LEVEL_KEYS: &[&str] = &[
    "v",
    "type",
    "observed_at",
    "browser",
    "extension_version",
    "site_host",
    "kind",
    "field_types",
    "files",
];

const FILE_KEYS: &[&str] = &["name", "mime"];

/// One validation failure; `field` names the offending payload member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    pub field: &'static str,
    pub message: String,
}

impl ValidationError {
    pub fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self {
            field,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

impl std::error::Error for ValidationError {}

/// Validates `site_host`: 1..=253 chars, `[a-z0-9.-]` only, no `..`, labels
/// 1..=63 chars and no leading/trailing hyphen.
pub fn validate_site_host(host: &str) -> Result<(), ValidationError> {
    if host.is_empty() {
        return Err(ValidationError::new("site_host", "site_host is required"));
    }
    if host.len() > SITE_HOST_MAX_LEN {
        return Err(ValidationError::new(
            "site_host",
            format!("site_host exceeds {SITE_HOST_MAX_LEN} characters"),
        ));
    }
    if host.contains("..") {
        return Err(ValidationError::new("site_host", "site_host must not contain '..'"));
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
    {
        return Err(ValidationError::new(
            "site_host",
            "site_host must use only [a-z0-9.-]",
        ));
    }
    for label in host.split('.') {
        if label.is_empty() {
            return Err(ValidationError::new(
                "site_host",
                "site_host must not start or end with '.' or contain an empty label",
            ));
        }
        if label.len() > SITE_HOST_LABEL_MAX_LEN {
            return Err(ValidationError::new(
                "site_host",
                format!("site_host label exceeds {SITE_HOST_LABEL_MAX_LEN} characters"),
            ));
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(ValidationError::new(
                "site_host",
                "site_host labels must not start or end with '-'",
            ));
        }
    }
    Ok(())
}

/// Validates `observed_at`: ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SS` + optional
/// 1..=9 fractional digits + `Z`), calendar-checked, no timezone offset.
pub fn validate_observed_at(value: &str) -> Result<(), ValidationError> {
    let bytes = value.as_bytes();
    let invalid = |message: &str| ValidationError::new("observed_at", message.to_string());
    if bytes.len() < 20 || bytes.len() > 40 {
        return Err(invalid("observed_at must be an ISO-8601 UTC timestamp"));
    }
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return Err(invalid("observed_at must be an ISO-8601 UTC timestamp"));
    }
    if bytes[bytes.len() - 1] != b'Z' {
        return Err(invalid("observed_at must be UTC (ending with 'Z')"));
    }
    if bytes.len() > 20 {
        if bytes[19] != b'.' {
            return Err(invalid("observed_at must be an ISO-8601 UTC timestamp"));
        }
        let digits = &bytes[20..bytes.len() - 1];
        if digits.is_empty()
            || digits.len() > 9
            || !digits.iter().all(|d| d.is_ascii_digit())
        {
            return Err(invalid("observed_at fraction must be 1..=9 digits"));
        }
    }
    let year = two_or_four(&bytes[0..4]).ok_or_else(|| invalid("observed_at year is invalid"))?;
    let month = two_digits(&bytes[5..7]).ok_or_else(|| invalid("observed_at month is invalid"))?;
    let day = two_digits(&bytes[8..10]).ok_or_else(|| invalid("observed_at day is invalid"))?;
    let hour = two_digits(&bytes[11..13]).ok_or_else(|| invalid("observed_at hour is invalid"))?;
    let minute = two_digits(&bytes[14..16]).ok_or_else(|| invalid("observed_at minute is invalid"))?;
    let second = two_digits(&bytes[17..19]).ok_or_else(|| invalid("observed_at second is invalid"))?;
    if !(1..=12).contains(&month) {
        return Err(invalid("observed_at month must be 01..=12"));
    }
    let max_day = days_in_month(year, month);
    if day < 1 || day > max_day {
        return Err(invalid("observed_at day is out of range for the month"));
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(invalid("observed_at time is out of range"));
    }
    Ok(())
}

fn two_digits(slice: &[u8]) -> Option<u32> {
    if slice.len() != 2 || !slice.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((slice[0] - b'0') as u32 * 10 + (slice[1] - b'0') as u32)
}

fn two_or_four(slice: &[u8]) -> Option<u32> {
    if !slice.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut value = 0u32;
    for b in slice {
        value = value * 10 + (b - b'0') as u32;
    }
    Some(value)
}

fn is_leap_year(year: u32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn has_control_chars(value: &str) -> bool {
    value.chars().any(|c| c.is_control())
}

/// Validates the extension version carried by `hello` / `page_submit`: 1..=64
/// printable characters.
pub fn validate_extension_version(version: &str) -> Result<(), ValidationError> {
    if version.is_empty() {
        return Err(ValidationError::new(
            "extension_version",
            "extension_version is required",
        ));
    }
    if version.chars().count() > EXTENSION_VERSION_MAX_LEN {
        return Err(ValidationError::new(
            "extension_version",
            format!("extension_version exceeds {EXTENSION_VERSION_MAX_LEN} characters"),
        ));
    }
    if has_control_chars(version) {
        return Err(ValidationError::new(
            "extension_version",
            "extension_version must not contain control characters",
        ));
    }
    Ok(())
}

/// Validates the extension id declared by `hello` / `auth`: 1..=128 ASCII
/// graphic characters (Chrome/Edge ids and the Firefox gecko id).
pub fn validate_extension_id(ext_id: &str) -> Result<(), ValidationError> {
    if ext_id.is_empty() {
        return Err(ValidationError::new("ext_id", "ext_id is required"));
    }
    if ext_id.len() > EXTENSION_ID_MAX_LEN {
        return Err(ValidationError::new(
            "ext_id",
            format!("ext_id exceeds {EXTENSION_ID_MAX_LEN} characters"),
        ));
    }
    if !ext_id.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(ValidationError::new(
            "ext_id",
            "ext_id must be ASCII without whitespace or control characters",
        ));
    }
    Ok(())
}

/// Validates the file metadata list: at most 20 entries; each `name` 1..=255
/// and `mime` 1..=100 characters, no control characters.
pub fn validate_files(files: &[DExtensionFile]) -> Result<(), ValidationError> {
    if files.len() > MAX_FILES {
        return Err(ValidationError::new(
            "files",
            format!("files exceeds the {MAX_FILES} entry limit"),
        ));
    }
    for file in files {
        if file.name.is_empty() || file.name.chars().count() > FILE_NAME_MAX_LEN {
            return Err(ValidationError::new(
                "files.name",
                format!("file name must be 1..={FILE_NAME_MAX_LEN} characters"),
            ));
        }
        if has_control_chars(&file.name) {
            return Err(ValidationError::new(
                "files.name",
                "file name must not contain control characters",
            ));
        }
        if file.mime.is_empty() || file.mime.chars().count() > FILE_MIME_MAX_LEN {
            return Err(ValidationError::new(
                "files.mime",
                format!("file mime must be 1..={FILE_MIME_MAX_LEN} characters"),
            ));
        }
        if has_control_chars(&file.mime) {
            return Err(ValidationError::new(
                "files.mime",
                "file mime must not contain control characters",
            ));
        }
    }
    Ok(())
}

/// Validates `field_types`: the contract enum already enforces the closed list
/// (`password|email|tel|number|search|files|text`); this only bounds the count.
pub fn validate_field_types(field_types: &[DFieldType]) -> Result<(), ValidationError> {
    // Bounded by the 8 KiB message cap in practice; 64 fields is a generous cap
    // that still rejects pathological inputs early.
    if field_types.len() > 64 {
        return Err(ValidationError::new(
            "field_types",
            "field_types exceeds the 64 entry limit",
        ));
    }
    Ok(())
}

/// Validates one core-forwarded `page_submit` (nm-host -> core).
pub fn validate_page_submit(submit: &AppIpcPageSubmit) -> Result<(), ValidationError> {
    if submit.v != D_IPC_PROTOCOL_VERSION {
        return Err(ValidationError::new(
            "v",
            format!("unsupported protocol version {}", submit.v),
        ));
    }
    validate_observed_at(&submit.observed_at)?;
    validate_extension_version(&submit.extension_version)?;
    validate_site_host(&submit.site_host)?;
    validate_field_types(&submit.field_types)?;
    validate_files(&submit.files)?;
    Ok(())
}

/// Validates one extension `hello` payload.
pub fn validate_hello(hello: &NmHello) -> Result<(), ValidationError> {
    if hello.v != D_IPC_PROTOCOL_VERSION {
        return Err(ValidationError::new(
            "v",
            format!("unsupported protocol version {}", hello.v),
        ));
    }
    validate_extension_version(&hello.ext_version)?;
    validate_extension_id(&hello.ext_id)?;
    Ok(())
}

/// Rejects unknown top-level keys and unknown nested `files[*]` keys before
/// deserialization (`DExtensionFile` in the contract has no
/// `deny_unknown_fields`, so the nested check is done here on raw JSON).
fn reject_unknown_keys(value: &Value, allow_extension_version: bool) -> Result<(), ValidationError> {
    let Some(object) = value.as_object() else {
        return Err(ValidationError::new(
            "page_submit",
            "message must be a JSON object",
        ));
    };
    for key in object.keys() {
        let allowed = PAGE_SUBMIT_TOP_LEVEL_KEYS.contains(&key.as_str())
            && (allow_extension_version || key != "extension_version");
        if !allowed {
            return Err(ValidationError::new(
                "page_submit",
                format!("unknown field '{key}'"),
            ));
        }
    }
    if let Some(files) = object.get("files") {
        if let Some(items) = files.as_array() {
            for item in items {
                let Some(file) = item.as_object() else {
                    return Err(ValidationError::new(
                        "files",
                        "each files entry must be a JSON object",
                    ));
                };
                for key in file.keys() {
                    if !FILE_KEYS.contains(&key.as_str()) {
                        return Err(ValidationError::new(
                            "files",
                            format!("unknown file field '{key}'"),
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Strictly parses and validates one core `page_submit` NDJSON line (also the
/// spool line format). Unknown fields (including nested file fields) fail.
pub fn parse_page_submit_json(raw: &[u8]) -> Result<AppIpcPageSubmit, ValidationError> {
    let value: Value = serde_json::from_slice(raw)
        .map_err(|e| ValidationError::new("json", format!("invalid JSON: {e}")))?;
    reject_unknown_keys(&value, true)?;
    let submit: AppIpcPageSubmit = serde_json::from_value(value)
        .map_err(|e| ValidationError::new("page_submit", format!("invalid page_submit: {e}")))?;
    validate_page_submit(&submit)?;
    Ok(submit)
}

/// Strictly parses and validates one extension `page_submit` payload. The
/// extension payload has no `extension_version`; the host adds it from `hello`.
pub fn parse_nm_page_submit_json(raw: &[u8]) -> Result<NmPageSubmit, ValidationError> {
    let value: Value = serde_json::from_slice(raw)
        .map_err(|e| ValidationError::new("json", format!("invalid JSON: {e}")))?;
    reject_unknown_keys(&value, false)?;
    let submit: NmPageSubmit = serde_json::from_value(value)
        .map_err(|e| ValidationError::new("page_submit", format!("invalid page_submit: {e}")))?;
    if submit.v != D_IPC_PROTOCOL_VERSION {
        return Err(ValidationError::new(
            "v",
            format!("unsupported protocol version {}", submit.v),
        ));
    }
    validate_observed_at(&submit.observed_at)?;
    validate_site_host(&submit.site_host)?;
    validate_field_types(&submit.field_types)?;
    validate_files(&submit.files)?;
    Ok(submit)
}
