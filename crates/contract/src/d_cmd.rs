//! Module D command DTOs (architecture §13.2): `d.*` commands, results and the
//! read-time extension matching shape. Parameter structs reject unknown fields
//! (`deny_unknown_fields`); absent optionals are omitted on the wire.

use crate::commands::Approval;
use crate::d_event::{
    DBrowser, DExtensionMatch, DExtensionStatus, DEvent, DMonitoringPeriod, DPlatform,
    DRecordsAction, DServiceState, DStopChoiceAction,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

// ---------------------------------------------------------------------------
// Parameters (strict: deny_unknown_fields)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DNoParams {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DPrepareActivateParams {
    pub consent_ids: Vec<String>,
    #[serde(default)]
    #[ts(optional)]
    pub client_request_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DResolveStopChoiceParams {
    pub period_id: String,
    pub action: DStopChoiceAction,
}

/// All filter fields are ANDed; absent fields do not filter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DEventsFilter {
    #[serde(default)]
    #[ts(optional)]
    pub app_name: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub dest_host: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub dest_ip: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub from_utc: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub to_utc: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub period_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DEventsListParams {
    pub filter: DEventsFilter,
    #[serde(default)]
    #[ts(optional)]
    pub cursor: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DEventsGetParams {
    pub event_uuid: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DEventsDeleteParams {
    pub event_uuids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct DExtensionSetEnabledParams {
    pub browser: DBrowser,
    pub enabled: bool,
    #[serde(default)]
    #[ts(optional)]
    pub consent_id: Option<String>,
}

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

/// Current D state (`d.status`). Synthesised as `disabled` + platform +
/// `supported` when no `d_service_state` row exists yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DStatus {
    pub state: DServiceState,
    pub platform: DPlatform,
    pub supported: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub unsupported_reason_code: Option<String>,
    pub service_installed: bool,
    pub service_running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub consent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub service_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub enabled_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stopped_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_event_at: Option<String>,
    pub lost_events: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_error_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub active_period: Option<DMonitoringPeriod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pending_stop_period: Option<DMonitoringPeriod>,
    pub retention_days: u32,
    pub retention_max_events: u32,
    pub extension: Vec<DExtensionStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DPrepareActivateResult {
    pub approval_id: String,
    pub approval: Approval,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DStopResult {
    pub state: DServiceState,
    pub period_id: String,
    pub event_count: u32,
    pub records_action: DRecordsAction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DResolveStopChoiceResult {
    pub period_id: String,
    pub records_action: DRecordsAction,
    pub deleted_events: u32,
    pub deleted_extension_events: u32,
}

/// One captured event returned by `d.events.list` / `d.events.get`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DEventItem {
    #[ts(type = "number")]
    pub id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub period_id: Option<String>,
    pub event: DEvent,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub extension_match: Option<DExtensionMatch>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DEventsListResult {
    pub items: Vec<DEventItem>,
    /// Extension submissions in the same time window that matched none of the
    /// page's events (shown as independent "Web gönderimi (tarayıcı eklentisi)" rows).
    pub extension_items: Vec<DExtensionMatch>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DDeleteEventsResult {
    pub deleted_events: u32,
    pub deleted_extension_events: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DDeleteAllResult {
    pub deleted_events: u32,
    pub deleted_extension_events: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DExtensionStatusResult {
    /// Always three entries in order: chrome, edge, firefox.
    pub items: Vec<DExtensionStatus>,
    pub d_enabled: bool,
}
