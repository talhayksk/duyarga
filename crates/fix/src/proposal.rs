//! Structured AI fix proposal: tolerant JSON parsing + strict validation and
//! patch preparation against the workspace.
//!
//! Documented model output format (strictly validated after parsing):
//! ```json
//! { "summary": "<short Turkish summary>",
//!   "edits": [ { "path": "src/File.cs", "find": "<exact old text>", "replace": "<new text>" } ] }
//! ```
//! Tolerances: surrounding prose and Markdown code fences are ignored by
//! slicing from the first `{` to the last `}`. Validation: 1..=32 edits,
//! summary 1..=2000 chars, each `find` must occur exactly once in the evolving
//! file content, paths must stay inside the workspace (relative, no `..`,
//! no `.git`, text files ≤ 1 MiB), each edit must change something.

use crate::error::{FixError, FixErrorKind};
use duyarga_contract::commands::{FixFileItem, FixBaseFile};
use duyarga_wsops::diff::{unified_diff, LineDiff};
use duyarga_wsops::guard::{classify, is_test_file, GuardDecision, FilePatch};
use duyarga_wsops::{normalize_rel_path, read_text, sha256_hex, WsError, WsErrorKind};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

pub const MAX_EDITS: usize = 32;
pub const MAX_SUMMARY_CHARS: usize = 2000;
pub const MAX_ROOT_CAUSE_CHARS: usize = 2000;
pub const MAX_EDIT_TEXT_BYTES: usize = 64 * 1024;
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
pub const MAX_PROPOSAL_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuredEdit {
    pub path: String,
    pub find: String,
    pub replace: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuredProposal {
    pub summary: String,
    pub edits: Vec<StructuredEdit>,
}

/// Structured test-fix proposal (#16): the same `{summary, edits}` patch plus
/// an optional `root_cause` paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestFixProposal {
    pub summary: String,
    pub root_cause: Option<String>,
    pub edits: Vec<StructuredEdit>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreparedFile {
    pub path: String,
    pub before: String,
    pub after: String,
    pub before_sha256: String,
    pub after_sha256: String,
    pub diff: LineDiff,
    pub is_test_file: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreparedPatch {
    pub summary: String,
    pub edits: Vec<StructuredEdit>,
    pub files: Vec<PreparedFile>,
    pub guard: GuardDecision,
}

impl PreparedPatch {
    pub fn base_manifest(&self) -> Vec<FixBaseFile> {
        self.files
            .iter()
            .map(|f| FixBaseFile {
                path: f.path.clone(),
                sha256: f.before_sha256.clone(),
            })
            .collect()
    }

    pub fn file_items(&self) -> Vec<FixFileItem> {
        self.files
            .iter()
            .map(|f| FixFileItem {
                path: f.path.clone(),
                change_type: "modified".to_string(),
                added: f.diff.added,
                removed: f.diff.removed,
                is_test_file: f.is_test_file,
                diff: f.diff.unified.clone(),
            })
            .collect()
    }

    pub fn summary_added(&self) -> u32 {
        self.files.iter().map(|f| f.diff.added).sum()
    }

    pub fn summary_removed(&self) -> u32 {
        self.files.iter().map(|f| f.diff.removed).sum()
    }
}

fn bad(message: impl Into<String>) -> FixError {
    FixError::bad_response(message)
}

fn extract_proposal_value(text: &str) -> Result<Value, FixError> {
    if text.len() > MAX_PROPOSAL_BYTES {
        return Err(bad("model response is too large to be a proposal"));
    }
    let trimmed = text.trim();
    let start = trimmed
        .find('{')
        .ok_or_else(|| bad("model response contains no JSON object"))?;
    let end = trimmed
        .rfind('}')
        .ok_or_else(|| bad("model response contains no closing JSON brace"))?;
    if end < start {
        return Err(bad("model response JSON braces are malformed"));
    }
    serde_json::from_str(&trimmed[start..=end])
        .map_err(|e| bad(format!("model response is not valid JSON: {e}")))
}

fn parse_summary_and_edits(value: &Value) -> Result<(String, Vec<StructuredEdit>), FixError> {
    let summary = value
        .get("summary")
        .and_then(|s| s.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad("proposal has no summary"))?;
    if summary.chars().count() > MAX_SUMMARY_CHARS {
        return Err(bad("proposal summary is too long"));
    }
    let edits_value = value
        .get("edits")
        .and_then(|e| e.as_array())
        .ok_or_else(|| bad("proposal has no edits array"))?;
    if edits_value.is_empty() || edits_value.len() > MAX_EDITS {
        return Err(bad(format!("proposal must contain 1..={MAX_EDITS} edits")));
    }
    let mut edits = Vec::with_capacity(edits_value.len());
    for (idx, raw) in edits_value.iter().enumerate() {
        let path = raw
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| bad(format!("edit {idx} has no path")))?;
        let find = raw
            .get("find")
            .and_then(|v| v.as_str())
            .ok_or_else(|| bad(format!("edit {idx} has no find text")))?;
        let replace = raw
            .get("replace")
            .and_then(|v| v.as_str())
            .ok_or_else(|| bad(format!("edit {idx} has no replace text")))?;
        if find.is_empty() {
            return Err(bad(format!("edit {idx} has an empty find text")));
        }
        if find.len() > MAX_EDIT_TEXT_BYTES || replace.len() > MAX_EDIT_TEXT_BYTES {
            return Err(bad(format!("edit {idx} text is too large")));
        }
        let normalized = normalize_rel_path(path).map_err(|e| {
            FixError::new(
                FixErrorKind::BadResponse,
                format!("edit {idx} path is not allowed: {}", e.message),
            )
        })?;
        edits.push(StructuredEdit {
            path: normalized,
            find: find.to_string(),
            replace: replace.to_string(),
        });
    }
    Ok((summary, edits))
}

/// Tolerant parse of the model's JSON object into a strict structured proposal.
pub fn parse_proposal(text: &str) -> Result<StructuredProposal, FixError> {
    let value = extract_proposal_value(text)?;
    let (summary, edits) = parse_summary_and_edits(&value)?;
    Ok(StructuredProposal { summary, edits })
}

/// Tolerant parse of the test-fix model output (`#16`): the same strict
/// `{summary, edits}` shape plus an optional `root_cause` paragraph.
pub fn parse_test_fix_proposal(text: &str) -> Result<TestFixProposal, FixError> {
    let value = extract_proposal_value(text)?;
    let root_cause = match value.get("root_cause") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                if trimmed.chars().count() > MAX_ROOT_CAUSE_CHARS {
                    return Err(bad("proposal root_cause is too long"));
                }
                Some(trimmed.to_string())
            }
        }
        Some(_) => return Err(bad("proposal root_cause must be a string")),
    };
    let (summary, edits) = parse_summary_and_edits(&value)?;
    Ok(TestFixProposal {
        summary,
        root_cause,
        edits,
    })
}

/// Applies every edit sequentially to the evolving file contents, computes
/// per-file unified diffs, base hashes and runs the test guard.
pub fn prepare_patch(root: &Path, proposal: &StructuredProposal) -> Result<PreparedPatch, FixError> {
    if proposal.edits.is_empty() || proposal.edits.len() > MAX_EDITS {
        return Err(bad(format!("proposal must contain 1..={MAX_EDITS} edits")));
    }
    let summary = proposal.summary.trim();
    if summary.is_empty() || summary.chars().count() > MAX_SUMMARY_CHARS {
        return Err(bad("proposal summary is empty or too long"));
    }
    let mut order: Vec<String> = Vec::new();
    let mut contents: HashMap<String, (String, String)> = HashMap::new();
    for (idx, edit) in proposal.edits.iter().enumerate() {
        let path = normalize_rel_path(&edit.path).map_err(|e| FixError::new(FixErrorKind::BadResponse, e.message))?;
        if edit.find.is_empty() {
            return Err(bad(format!("edit {idx} has an empty find text")));
        }
        if !contents.contains_key(&path) {
            let before = read_text(root, &path, MAX_FILE_BYTES).map_err(|e| map_ws_error(e, &path))?;
            order.push(path.clone());
            contents.insert(path.clone(), (before.clone(), before));
        }
        let (before, current) = contents.get(&path).expect("inserted above");
        let occurrences = current.matches(&edit.find).count();
        if occurrences != 1 {
            return Err(bad(format!(
                "edit {idx} for {path} must match exactly once (found {occurrences})"
            )));
        }
        let next = current.replacen(&edit.find, &edit.replace, 1);
        if next == *current {
            return Err(bad(format!("edit {idx} for {path} makes no change")));
        }
        if next.len() > MAX_FILE_BYTES as usize {
            return Err(bad(format!("edit {idx} would grow {path} beyond the size limit")));
        }
        contents.insert(path.clone(), (before.clone(), next));
    }

    let mut files = Vec::with_capacity(order.len());
    let mut patches = Vec::with_capacity(order.len());
    for path in order {
        let (before, after) = contents.remove(&path).expect("present");
        let diff = unified_diff(&path, &before, &after);
        if diff.added == 0 && diff.removed == 0 {
            return Err(bad(format!("proposal leaves {path} unchanged")));
        }
        let test_file = is_test_file(&path, &before) || is_test_file(&path, &after);
        let before_sha256 = sha256_hex(before.as_bytes());
        let after_sha256 = sha256_hex(after.as_bytes());
        patches.push(FilePatch {
            path: path.clone(),
            before: before.clone(),
            after: after.clone(),
        });
        files.push(PreparedFile {
            path,
            before,
            after,
            before_sha256,
            after_sha256,
            diff,
            is_test_file: test_file,
        });
    }
    let guard = classify(&patches);
    Ok(PreparedPatch {
        summary: summary.to_string(),
        edits: proposal.edits.clone(),
        files,
        guard,
    })
}

fn map_ws_error(e: WsError, path: &str) -> FixError {
    match e.kind {
        WsErrorKind::NotFound | WsErrorKind::NotAFile | WsErrorKind::NotText | WsErrorKind::TooLarge | WsErrorKind::InvalidPath | WsErrorKind::OutsideWorkspace => {
            FixError::new(FixErrorKind::BadResponse, format!("target file {path} is not editable: {}", e.message))
        }
        _ => FixError::new(FixErrorKind::BadResponse, e.message),
    }
}
