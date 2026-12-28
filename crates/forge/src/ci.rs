//! CI evaluation rules (architecture §6.5):
//!
//! * any check with conclusion in `{failure, timed_out, cancelled,
//!   action_required, startup_failure}` → `failed`, with the first failed
//!   check's name, details URL and summary (`failed_step_*`);
//! * otherwise every check terminal and every conclusion in
//!   `{success, skipped, neutral}` → `passed`;
//! * otherwise (`in_progress` / `queued` / no conclusion yet) → `pending`;
//! * no checks reported at all → `unknown` with an error note.
//!
//! Legacy commit statuses and Actions workflow runs are normalized into the
//! same `RawCheck` shape by `github.rs`.

use duyarga_contract::commands::{CiCheck, CiSummary};
use duyarga_contract::vocab::CiStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CiSource {
    CheckRun,
    Status,
    WorkflowRun,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawCheck {
    pub name: String,
    pub status: Option<String>,
    pub conclusion: Option<String>,
    pub url: Option<String>,
    pub summary: Option<String>,
    pub source: CiSource,
}

pub const FAILED_CONCLUSIONS: &[&str] = &[
    "failure",
    "timed_out",
    "cancelled",
    "action_required",
    "startup_failure",
];

pub const SUCCESS_CONCLUSIONS: &[&str] = &["success", "skipped", "neutral"];

fn is_failed(conclusion: &str) -> bool {
    FAILED_CONCLUSIONS.contains(&conclusion.to_ascii_lowercase().as_str())
}

fn is_success(conclusion: &str) -> bool {
    SUCCESS_CONCLUSIONS.contains(&conclusion.to_ascii_lowercase().as_str())
}

fn check_dto(check: &RawCheck) -> CiCheck {
    CiCheck {
        name: check.name.clone(),
        status: check.status.clone(),
        conclusion: check.conclusion.clone(),
        url: check.url.clone(),
    }
}

/// Evaluates the raw checks of the PR head commit into the single summary.
pub fn evaluate_checks(checks: &[RawCheck]) -> CiSummary {
    if checks.is_empty() {
        return CiSummary {
            overall: CiStatus::Unknown,
            failed_step_name: None,
            failed_step_url: None,
            failed_step_summary: None,
            checks: Vec::new(),
            error: Some("No CI checks were reported for the head commit.".to_string()),
        };
    }
    let dtos: Vec<CiCheck> = checks.iter().map(check_dto).collect();

    // Any failed conclusion wins; the first failed check in API order is reported.
    if let Some(failed) = checks
        .iter()
        .find(|c| c.conclusion.as_deref().map(is_failed).unwrap_or(false))
    {
        let summary = failed
            .summary
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        return CiSummary {
            overall: CiStatus::Failed,
            failed_step_name: Some(failed.name.clone()),
            failed_step_url: failed.url.clone(),
            failed_step_summary: summary,
            checks: dtos,
            error: None,
        };
    }

    // All checks terminal with a success-like conclusion → passed; otherwise pending.
    let all_success = checks.iter().all(|c| {
        c.conclusion
            .as_deref()
            .map(is_success)
            .unwrap_or(false)
    });
    CiSummary {
        overall: if all_success {
            CiStatus::Passed
        } else {
            CiStatus::Pending
        },
        failed_step_name: None,
        failed_step_url: None,
        failed_step_summary: None,
        checks: dtos,
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, status: Option<&str>, conclusion: Option<&str>) -> RawCheck {
        RawCheck {
            name: name.into(),
            status: status.map(|s| s.into()),
            conclusion: conclusion.map(|s| s.into()),
            url: Some(format!("https://github.com/o/r/runs/{name}")),
            summary: Some(format!("summary of {name}")),
            source: CiSource::CheckRun,
        }
    }

    #[test]
    fn failed_conclusions_win_and_report_the_first_failed_check() {
        for bad in FAILED_CONCLUSIONS {
            let checks = vec![
                check("build", Some("completed"), Some("success")),
                check("test", Some("completed"), Some(bad)),
                check("lint", Some("completed"), Some("failure")),
            ];
            let summary = evaluate_checks(&checks);
            assert_eq!(summary.overall, CiStatus::Failed, "conclusion {bad}");
            assert_eq!(summary.failed_step_name.as_deref(), Some("test"));
            assert_eq!(summary.failed_step_url.as_deref(), Some("https://github.com/o/r/runs/test"));
            assert_eq!(summary.failed_step_summary.as_deref(), Some("summary of test"));
            assert_eq!(summary.checks.len(), 3);
        }
        // A failed check is reported even while another is still running.
        let mixed = vec![
            check("test", Some("in_progress"), None),
            check("lint", Some("completed"), Some("timed_out")),
        ];
        let summary = evaluate_checks(&mixed);
        assert_eq!(summary.overall, CiStatus::Failed);
        assert_eq!(summary.failed_step_name.as_deref(), Some("lint"));
    }

    #[test]
    fn all_success_skipped_neutral_is_passed_and_running_is_pending() {
        let passed = evaluate_checks(&[
            check("a", Some("completed"), Some("success")),
            check("b", Some("completed"), Some("skipped")),
            check("c", Some("completed"), Some("neutral")),
        ]);
        assert_eq!(passed.overall, CiStatus::Passed);
        assert!(passed.failed_step_name.is_none());

        let pending = evaluate_checks(&[
            check("a", Some("completed"), Some("success")),
            check("b", Some("in_progress"), None),
        ]);
        assert_eq!(pending.overall, CiStatus::Pending);

        let queued = evaluate_checks(&[check("a", Some("queued"), None)]);
        assert_eq!(queued.overall, CiStatus::Pending);
    }

    #[test]
    fn no_checks_is_unknown_with_an_error_note() {
        let summary = evaluate_checks(&[]);
        assert_eq!(summary.overall, CiStatus::Unknown);
        assert!(summary.error.is_some());
        assert!(summary.checks.is_empty());
    }
}
