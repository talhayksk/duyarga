//! Duyarga core — command handlers behind the JSON envelope (architecture §6.2):
//! validates requests, enforces the privacy consent gate, runs the passive scan
//! pipeline and persists results through `store`, emits `evt.*` through an
//! `EventSink`. No networking, no file mutation in the workspace.

pub mod active_cmd;
pub mod ai_cmd;
pub mod approval_cmd;
pub mod auto_plan_cmd;
pub mod decision_cmd;
pub mod engine;
pub mod fix_cmd;
pub mod generate_cmd;
pub mod git_cmd;
pub mod kb_cmd;
pub mod mapping;
pub mod packages_cmd;
pub mod report_cmd;
pub mod scan_cmd;
pub mod settings;
pub mod test_fix_cmd;
pub mod tests_cmd;

pub use engine::{AiRuntime, Engine, EngineConfig};
pub use git_cmd::ForgeRuntime;
pub use packages_cmd::PackageRuntime;
pub use active_cmd::ActiveRuntime;
pub use kb_cmd::AutoTickOutcome;
pub use tests_cmd::TestRuntime;
