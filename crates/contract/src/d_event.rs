//! Module D event model (architecture §6.6, §13.2): application, target,
//! time, direction and byte metadata only. Captured content is never visible
//! (`content_visibility` is always `not_visible`); browser-extension enrichment
//! lives in a separate `d_extension_events` row and is matched at read time.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use ts_rs::TS;

macro_rules! d_string_enum {
    ($name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
        #[ts(export)]
        pub enum $name {
            $(#[serde(rename = $wire)] $variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire),+
                }
            }

            pub const ALL: &'static [$name] = &[$(Self::$variant),+];
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = String;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($wire => Ok(Self::$variant),)+
                    other => Err(format!(
                        "unknown {} value: {}",
                        stringify!($name),
                        other
                    )),
                }
            }
        }
    };
}

d_string_enum!(DHostSource {
    Dns => "dns",
    Sni => "sni",
    FlowHostname => "flow_hostname",
    Unknown => "unknown",
});

d_string_enum!(DProtocol {
    Tcp => "tcp",
    Udp => "udp",
    Quic => "quic",
    Unknown => "unknown",
});

d_string_enum!(DDirection {
    Outbound => "outbound",
});

d_string_enum!(DContentVisibility {
    NotVisible => "not_visible",
});

d_string_enum!(DBytesQuality {
    Exact => "exact",
    Approximate => "approximate",
    Unavailable => "unavailable",
});

d_string_enum!(DCaptureBackend {
    WinEtwKernelNetwork => "win_etw_kernel_network",
    MacosNeFilter => "macos_ne_filter",
    LinuxEbpf => "linux_ebpf",
    Unknown => "unknown",
});

d_string_enum!(DBrowser {
    Chrome => "chrome",
    Edge => "edge",
    Firefox => "firefox",
});

d_string_enum!(DExtensionKind {
    FormSubmit => "form_submit",
    XhrSubmit => "xhr_submit",
});

d_string_enum!(DFieldType {
    Password => "password",
    Email => "email",
    Tel => "tel",
    Number => "number",
    Search => "search",
    Files => "files",
    Text => "text",
});

d_string_enum!(DExtensionInstallState {
    NotInstalled => "not_installed",
    InstalledDisabled => "installed_disabled",
    Enabled => "enabled",
});

d_string_enum!(DServiceState {
    Disabled => "disabled",
    Enabling => "enabling",
    Enabled => "enabled",
    Stopping => "stopping",
    Error => "error",
});

d_string_enum!(DPlatform {
    Windows => "windows",
    Macos => "macos",
    Linux => "linux",
});

d_string_enum!(DStopReason {
    UserStop => "user_stop",
    Uninstall => "uninstall",
    Upgrade => "upgrade",
    Crash => "crash",
    PermissionRevoked => "permission_revoked",
});

d_string_enum!(DRecordsAction {
    Pending => "pending",
    Kept => "kept",
    Deleted => "deleted",
});

d_string_enum!(DStopChoiceAction {
    Keep => "keep",
    Delete => "delete",
});

d_string_enum!(DInstallStep {
    Elevation => "elevation",
    Register => "register",
    Start => "start",
    Verify => "verify",
});

d_string_enum!(DInstallStepStatus {
    Pending => "pending",
    Ok => "ok",
    Failed => "failed",
    Denied => "denied",
});

/// Application identity of a captured outbound event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DApp {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub signer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bundle_id: Option<String>,
}

/// Destination of a captured outbound event (host or IP, never content).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DDest {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub host: Option<String>,
    pub host_source: DHostSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sni: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub port: Option<u16>,
    pub protocol: DProtocol,
}

/// One captured outbound network event (`d_events` wire shape).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DEvent {
    pub event_uuid: String,
    pub ts_utc: String,
    pub app: DApp,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pid: Option<u32>,
    pub dest: DDest,
    pub direction: DDirection,
    #[ts(type = "number")]
    pub bytes_out: u64,
    pub bytes_quality: DBytesQuality,
    pub capture_backend: DCaptureBackend,
    pub content_visibility: DContentVisibility,
    pub agent_version: String,
}

/// One file metadata entry of a browser-extension event (name + MIME only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DExtensionFile {
    pub name: String,
    pub mime: String,
}

/// One browser-extension submission event (`d_extension_events`; field types
/// and file metadata only, never values or content).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DExtensionEvent {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub period_id: Option<String>,
    pub ts_utc: String,
    pub browser: DBrowser,
    pub extension_version: String,
    pub site_host: String,
    pub kind: DExtensionKind,
    pub field_types: Vec<DFieldType>,
    pub files: Vec<DExtensionFile>,
}

/// Read-time match between a captured network event and a browser-extension
/// submission (same host, same browser process, `|Δts| ≤ 5 s`, nearest one).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DExtensionMatch {
    pub event_id: String,
    pub browser: DBrowser,
    pub extension_version: String,
    pub site_host: String,
    pub kind: DExtensionKind,
    pub field_types: Vec<DFieldType>,
    pub files: Vec<DExtensionFile>,
    pub observed_at: String,
}

/// Per-browser installation/enablement state of the companion extension.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DExtensionStatus {
    pub browser: DBrowser,
    pub state: DExtensionInstallState,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub extension_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub connected_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_seen_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub disabled_at: Option<String>,
}

/// One monitoring period record (`d_monitoring_periods`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DMonitoringPeriod {
    pub id: String,
    pub started_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ended_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stop_reason: Option<DStopReason>,
    pub records_action: DRecordsAction,
    pub event_count: u32,
}
