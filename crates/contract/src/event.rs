//! Core → UI events (architecture §5.2): `evt.<area>.<event>`.
//! Events carry invalidation, not bulk data; the UI refetches queries.

use crate::vocab::{ScanStatus, ScanStep};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ScanProgressEvent {
    pub scan_id: String,
    pub step: ScanStep,
    pub current: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ScanUpdatedEvent {
    pub scan_id: String,
    pub status: ScanStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FindingsUpdatedEvent {
    pub session_id: String,
}

/// `evt.kb.updated`: knowledge-base / rule-pack state changed (invalidation
/// event; the UI refetches `kb.status` and `kb.history`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct KbUpdatedEvent {
    /// `up_to_date` | `update_available` | `updating` | `error` | `offline`
    pub state: String,
    pub active_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    ScanProgress(ScanProgressEvent),
    ScanUpdated(ScanUpdatedEvent),
    FindingsUpdated(FindingsUpdatedEvent),
    KbUpdated(KbUpdatedEvent),
}

impl Event {
    pub const SCAN_PROGRESS: &'static str = "evt.scan.progress";
    pub const SCAN_UPDATED: &'static str = "evt.scan.updated";
    pub const FINDINGS_UPDATED: &'static str = "evt.findings.updated";
    pub const KB_UPDATED: &'static str = "evt.kb.updated";

    pub fn name(&self) -> &'static str {
        match self {
            Event::ScanProgress(_) => Self::SCAN_PROGRESS,
            Event::ScanUpdated(_) => Self::SCAN_UPDATED,
            Event::FindingsUpdated(_) => Self::FINDINGS_UPDATED,
            Event::KbUpdated(_) => Self::KB_UPDATED,
        }
    }

    pub fn payload(&self) -> Value {
        match self {
            Event::ScanProgress(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::ScanUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::FindingsUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::KbUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
        }
    }

    /// `{ "name": "evt.…", "payload": { … } }` — the shape a transport adapter
    /// forwards to the WebView.
    pub fn to_json(&self) -> Value {
        json!({ "name": self.name(), "payload": self.payload() })
    }
}

/// Sink the core emits events into. Tauri forwards to the WebView; tests record.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: &Event);
}
