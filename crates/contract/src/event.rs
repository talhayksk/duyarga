//! Core → UI events (architecture §5.2): `evt.<area>.<event>`.
//! Events carry invalidation, not bulk data; the UI refetches queries.

use crate::d_cmd::DEventItem;
use crate::d_event::{
    DBrowser, DExtensionInstallState, DInstallStep, DInstallStepStatus, DServiceState,
};
use crate::commands::AppUpdateState;
use crate::vocab::{ActiveRunStatus, CiStatus, ScanStatus, ScanStep, TestRunStatus};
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

/// `evt.ai.updated`: an `ai_calls` row or the AI connection changed (invalidation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AiUpdatedEvent {
    /// Absent for connection-level events (`keySet` stores a key_verify call id; `keyRemove` has none).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ai_call_id: Option<String>,
    /// `awaiting_approval` | `denied` | `succeeded` | `failed` | `disconnected` | `cancelled`
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fix_id: Option<String>,
}

/// `evt.fix.updated`: a `fixes` row changed state or rescan outcome (invalidation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FixUpdatedEvent {
    pub fix_id: String,
    /// `proposed` | `rejected` | `invalidated` | `applied` | `failed` | `reverted`
    pub state: String,
    /// `verified` | `still_open` | `unverified`
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rescan_outcome: Option<String>,
}

/// `evt.active.progress`: live counters of a running active test (E-24).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActiveProgressEvent {
    pub run_id: String,
    pub requests_sent: u32,
    pub budget_requests: u32,
    pub last_request_summary: String,
}

/// `evt.active.updated`: an active run changed status (invalidation; UI refetches `run.get`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActiveUpdatedEvent {
    pub run_id: String,
    pub status: ActiveRunStatus,
}

/// `evt.tests.progress`: live counters of a running test run (E-30 "Testler çalışıyor… 24/51").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestsProgressEvent {
    pub run_id: String,
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub completed: u32,
    pub total: u32,
}

/// `evt.tests.updated`: a test run changed status (invalidation; UI refetches `tests.get`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TestsUpdatedEvent {
    pub run_id: String,
    pub status: TestRunStatus,
}

/// `evt.packages.updated`: a package inventory or update changed (invalidation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackagesUpdatedEvent {
    pub inventory_id: String,
}

/// `evt.packages.progress`: one update run step changed (E-28 live steps, #19).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PackagesProgressEvent {
    pub update_id: String,
    /// `snapshot` | `edit` | `restore` | `build` | `test`
    pub step: String,
    /// `running` | `done` | `failed` | `skipped`
    pub status: String,
    /// The inventory the update belongs to (lets the UI refetch `inventory.get`).
    pub inventory_id: String,
}

/// `evt.git.updated`: workspace git state / actions / pull requests changed (invalidation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GitUpdatedEvent {
    pub workspace_id: String,
}

/// `evt.ci.updated`: the last known CI status of a pull request changed (#22).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CiUpdatedEvent {
    pub pr_id: String,
    pub last_ci_status: CiStatus,
}

/// `evt.autoPlan.updated`: an auto-plan or one of its steps changed (#23).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AutoPlanUpdatedEvent {
    pub plan_id: String,
}

/// `evt.d.status`: D service state changed (invalidation; the UI refetches `d.status`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DStatusEvent {
    pub state: DServiceState,
    pub lost_events: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_event_at: Option<String>,
}

/// `evt.d.events`: batched live D events (`events.len() <= 200`, 250 ms batch).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DEventsEvent {
    pub events: Vec<DEventItem>,
    pub dropped: u32,
}

/// `evt.d.install_progress`: one OS install step of the D activation flow (E-44).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DInstallProgressEvent {
    pub step: DInstallStep,
    pub status: DInstallStepStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error_code: Option<String>,
}

/// `evt.d.extension_status`: one browser extension's state changed (E-48).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DExtensionStatusEvent {
    pub browser: DBrowser,
    pub state: DExtensionInstallState,
}

/// `evt.appUpdate`: application update state changed (`available`, `downloading`,
/// `installing`, `failed`; E-10). Invalidation event; the UI refetches `appUpdate.check`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AppUpdateEvent {
    pub state: AppUpdateState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub latest_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    ScanProgress(ScanProgressEvent),
    ScanUpdated(ScanUpdatedEvent),
    FindingsUpdated(FindingsUpdatedEvent),
    KbUpdated(KbUpdatedEvent),
    AiUpdated(AiUpdatedEvent),
    FixUpdated(FixUpdatedEvent),
    ActiveProgress(ActiveProgressEvent),
    ActiveUpdated(ActiveUpdatedEvent),
    TestsProgress(TestsProgressEvent),
    TestsUpdated(TestsUpdatedEvent),
    PackagesUpdated(PackagesUpdatedEvent),
    PackagesProgress(PackagesProgressEvent),
    GitUpdated(GitUpdatedEvent),
    CiUpdated(CiUpdatedEvent),
    AutoPlanUpdated(AutoPlanUpdatedEvent),
    DStatus(DStatusEvent),
    DEvents(DEventsEvent),
    DInstallProgress(DInstallProgressEvent),
    DExtensionStatus(DExtensionStatusEvent),
    AppUpdate(AppUpdateEvent),
}

impl Event {
    pub const SCAN_PROGRESS: &'static str = "evt.scan.progress";
    pub const SCAN_UPDATED: &'static str = "evt.scan.updated";
    pub const FINDINGS_UPDATED: &'static str = "evt.findings.updated";
    pub const KB_UPDATED: &'static str = "evt.kb.updated";
    pub const AI_UPDATED: &'static str = "evt.ai.updated";
    pub const FIX_UPDATED: &'static str = "evt.fix.updated";
    pub const ACTIVE_PROGRESS: &'static str = "evt.active.progress";
    pub const ACTIVE_UPDATED: &'static str = "evt.active.updated";
    pub const TESTS_PROGRESS: &'static str = "evt.tests.progress";
    pub const TESTS_UPDATED: &'static str = "evt.tests.updated";
    pub const PACKAGES_UPDATED: &'static str = "evt.packages.updated";
    pub const PACKAGES_PROGRESS: &'static str = "evt.packages.progress";
    pub const GIT_UPDATED: &'static str = "evt.git.updated";
    pub const CI_UPDATED: &'static str = "evt.ci.updated";
    pub const AUTOPLAN_UPDATED: &'static str = "evt.autoPlan.updated";
    pub const D_STATUS: &'static str = "evt.d.status";
    pub const D_EVENTS: &'static str = "evt.d.events";
    pub const D_INSTALL_PROGRESS: &'static str = "evt.d.install_progress";
    pub const D_EXTENSION_STATUS: &'static str = "evt.d.extension_status";
    pub const APP_UPDATE: &'static str = "evt.appUpdate";

    pub fn name(&self) -> &'static str {
        match self {
            Event::ScanProgress(_) => Self::SCAN_PROGRESS,
            Event::ScanUpdated(_) => Self::SCAN_UPDATED,
            Event::FindingsUpdated(_) => Self::FINDINGS_UPDATED,
            Event::KbUpdated(_) => Self::KB_UPDATED,
            Event::AiUpdated(_) => Self::AI_UPDATED,
            Event::FixUpdated(_) => Self::FIX_UPDATED,
            Event::ActiveProgress(_) => Self::ACTIVE_PROGRESS,
            Event::ActiveUpdated(_) => Self::ACTIVE_UPDATED,
            Event::TestsProgress(_) => Self::TESTS_PROGRESS,
            Event::TestsUpdated(_) => Self::TESTS_UPDATED,
            Event::PackagesUpdated(_) => Self::PACKAGES_UPDATED,
            Event::PackagesProgress(_) => Self::PACKAGES_PROGRESS,
            Event::GitUpdated(_) => Self::GIT_UPDATED,
            Event::CiUpdated(_) => Self::CI_UPDATED,
            Event::AutoPlanUpdated(_) => Self::AUTOPLAN_UPDATED,
            Event::DStatus(_) => Self::D_STATUS,
            Event::DEvents(_) => Self::D_EVENTS,
            Event::DInstallProgress(_) => Self::D_INSTALL_PROGRESS,
            Event::DExtensionStatus(_) => Self::D_EXTENSION_STATUS,
            Event::AppUpdate(_) => Self::APP_UPDATE,
        }
    }

    pub fn payload(&self) -> Value {
        match self {
            Event::ScanProgress(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::ScanUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::FindingsUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::KbUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::AiUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::FixUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::ActiveProgress(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::ActiveUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::TestsProgress(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::TestsUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::PackagesUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::PackagesProgress(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::GitUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::CiUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::AutoPlanUpdated(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::DStatus(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::DEvents(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::DInstallProgress(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::DExtensionStatus(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Event::AppUpdate(e) => serde_json::to_value(e).unwrap_or(Value::Null),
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
