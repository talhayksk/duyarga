//! A3 rescan verification rule (architecture §6.3 A3).
//!
//! After a verification rescan, the parent finding is `verified` iff the new
//! scan no longer produces the same `(rule_id, file_path)` pair; when it still
//! does the finding stays `open` with the note `hâlâ açık` and the new finding
//! is linked through `supersedes_finding_id`. A cancelled/failed rescan yields
//! `unverified` (`fixed_unverified`), never `verified`.

use duyarga_contract::finding::FindingDraft;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RescanOutcome {
    Verified,
    StillOpen,
    Unverified,
}

impl RescanOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            RescanOutcome::Verified => "verified",
            RescanOutcome::StillOpen => "still_open",
            RescanOutcome::Unverified => "unverified",
        }
    }
}

pub const STILL_OPEN_NOTE: &str = "hâlâ açık";

/// Evaluates the rescan output against the parent finding's `(rule_id, file_path)`.
/// Returns the outcome and the indices of drafts that still match the parent.
pub fn evaluate_rescan(
    parent_rule_id: Option<&str>,
    parent_file_path: Option<&str>,
    drafts: &[FindingDraft],
) -> (RescanOutcome, Vec<usize>) {
    let (Some(rule_id), Some(file_path)) = (parent_rule_id, parent_file_path) else {
        // Without a rule/file identity the rescan cannot prove anything: never
        // report "verified" without evidence.
        return (RescanOutcome::StillOpen, Vec::new());
    };
    let matches: Vec<usize> = drafts
        .iter()
        .enumerate()
        .filter(|(_, d)| d.rule_id == rule_id && d.location.file_path() == Some(file_path))
        .map(|(i, _)| i)
        .collect();
    if matches.is_empty() {
        (RescanOutcome::Verified, matches)
    } else {
        (RescanOutcome::StillOpen, matches)
    }
}
