//! Module D local IPC and browser native-messaging wire types (architecture
//! §13.4). No TCP/UDP port anywhere: Windows named pipes / Unix domain sockets
//! + NDJSON lines (max 256 KiB), native messaging stdio (4-byte little-endian
//! length + UTF-8 JSON, max 8 KiB extension message).

use crate::d_event::{
    DBrowser, DEvent, DExtensionFile, DExtensionKind, DFieldType, DMonitoringPeriod, DServiceState,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// D IPC / app IPC / extension protocol version.
pub const D_IPC_PROTOCOL_VERSION: u32 = 1;
/// Max bytes of one NDJSON line on the local pipes (architecture §13.4).
pub const D_IPC_MAX_LINE_BYTES: usize = 256 * 1024;
/// Max bytes of one browser-extension native messaging message.
pub const D_NM_MAX_MESSAGE_BYTES: usize = 8 * 1024;
/// Max lines kept in `extension-spool.ndjson` while the core is not running.
pub const D_SPOOL_MAX_LINES: usize = 10_000;

pub const D_IPC_PIPE_NAME: &str = r"\\.\pipe\duyarga-d-ipc";
pub const D_APP_IPC_PIPE_NAME: &str = r"\\.\pipe\duyarga-app-ipc";
pub const D_IPC_SOCKET_FILE: &str = "d_ipc.sock";
pub const D_APP_IPC_SOCKET_FILE: &str = "app_ipc.sock";
pub const D_IPC_TOKEN_FILE: &str = "d_ipc_token";
pub const D_SPOOL_FILE: &str = "extension-spool.ndjson";

macro_rules! wire_tag {
    ($name:ident, $wire:literal) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
        #[ts(export)]
        pub enum $name {
            #[serde(rename = $wire)]
            Tag,
        }
    };
}

wire_tag!(DMsgAuth, "auth");
wire_tag!(DMsgAuthOk, "auth_ok");
wire_tag!(DMsgReq, "req");
wire_tag!(DMsgRes, "res");
wire_tag!(DMsgEvents, "events");
wire_tag!(DMsgStatus, "status");
wire_tag!(DMsgConfig, "config");
wire_tag!(DMsgPageSubmit, "page_submit");
wire_tag!(DMsgAck, "ack");
wire_tag!(DMsgHello, "hello");

// ---------------------------------------------------------------------------
// d_ipc (core ↔ D service)
// ---------------------------------------------------------------------------

/// First line sent by the client: `{"v":1,"type":"auth","token":"<64 hex>"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcAuth {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgAuth,
    pub token: String,
}

/// Service answer to a valid `auth` line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcAuthOk {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgAuthOk,
    pub service_version: String,
}

/// Fixed verb catalogue of the D service IPC (D5): no delete/purge verbs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum DIpcMethod {
    Status,
    StartPeriod,
    Stop,
    SetConfig,
    Ping,
}

/// `{"v":1,"type":"req","id":"<uuid>","method":"…","params":{…}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcReq {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgReq,
    pub id: String,
    pub method: DIpcMethod,
    #[serde(default)]
    #[ts(type = "unknown")]
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcError {
    pub code: String,
    pub message: String,
}

/// `{"v":1,"type":"res","id":"…","ok":true,"result":{…}}` or `ok:false,error`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcRes {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgRes,
    pub id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    #[ts(type = "unknown")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<DIpcError>,
}

/// Server push: up to 200 events per message (architecture §13.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcEvents {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgEvents,
    pub period_id: String,
    pub events: Vec<DEvent>,
    pub lost_events: u32,
}

/// Server push: service state changed (invalidation; the UI refetches `d.status`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcStatusPush {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgStatus,
    pub state: DServiceState,
    pub lost_events: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_event_at: Option<String>,
}

// Method params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcStartPeriodParams {
    pub period_id: String,
    pub agent_version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcSetConfigParams {
    pub retention_days: u32,
    pub retention_max_events: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcEmptyParams {}

// Method results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcStatusResult {
    pub state: DServiceState,
    pub running: bool,
    pub service_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub active_period: Option<DMonitoringPeriod>,
    pub lost_events: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_event_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcStartPeriodResult {
    pub period_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcStopResult {
    pub period_id: Option<String>,
    pub ended_at: Option<String>,
    pub event_count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcSetConfigResult {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DIpcPingResult {}

// ---------------------------------------------------------------------------
// app_ipc (nm-host ↔ core)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AppIpcAuth {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgAuth,
    pub token: String,
    pub browser: DBrowser,
    pub ext_id: String,
    pub ext_version: String,
}

/// Pushed after `hello` and whenever the D / extension status changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AppIpcConfig {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgConfig,
    pub d_enabled: bool,
    pub collect: bool,
}

/// Strict `page_submit` payload forwarded by nm-host (field types and file
/// metadata only; any unknown field is rejected — no page content accepted).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AppIpcPageSubmit {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgPageSubmit,
    pub observed_at: String,
    pub browser: DBrowser,
    pub extension_version: String,
    pub site_host: String,
    #[serde(rename = "kind")]
    pub submission_kind: DExtensionKind,
    pub field_types: Vec<DFieldType>,
    #[serde(default)]
    pub files: Vec<DExtensionFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct AppIpcAck {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgAck,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_code: Option<String>,
}

// ---------------------------------------------------------------------------
// Browser extension ↔ nm-host (native messaging stdio payloads)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct NmHello {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgHello,
    pub browser: DBrowser,
    pub ext_version: String,
    pub ext_id: String,
}

/// Strict submission payload from the content script (no values, no page content).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct NmPageSubmit {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgPageSubmit,
    pub observed_at: String,
    pub browser: DBrowser,
    pub site_host: String,
    #[serde(rename = "kind")]
    pub submission_kind: DExtensionKind,
    pub field_types: Vec<DFieldType>,
    #[serde(default)]
    pub files: Vec<DExtensionFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct NmConfig {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgConfig,
    pub d_enabled: bool,
    pub collect: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct NmAck {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: DMsgAck,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_code: Option<String>,
}
