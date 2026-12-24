//! Unified test result model shared by both frameworks (#13/#15):
//! every test maps to exactly one outcome `passed | failed | skipped`;
//! `skipped` is always separate and never counted as `passed`.

use duyarga_contract::vocab::{TestFramework, TestOutcome};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Cooperative cancellation flag handed to a running test process loop.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// One test outcome normalised from a framework's output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResultData {
    /// Stable identity inside the framework: .NET `FullyQualifiedName`; Angular `<file> > <fullName>`.
    pub test_key: String,
    /// Display name (test title / fully qualified name).
    pub name: String,
    pub framework: TestFramework,
    pub outcome: TestOutcome,
    pub duration_ms: Option<u64>,
    pub failure_message: Option<String>,
    /// Workspace-relative file path (forward slashes) when the failure location is known.
    pub location_file: Option<String>,
    pub location_line: Option<u32>,
    pub stack_trace: Option<String>,
    pub remaining_steps: Option<Vec<String>>,
    pub screenshot_path: Option<String>,
    pub output_excerpt: Option<String>,
}

/// Aggregated counters; `total` always equals passed + failed + skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunTotals {
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub total: u32,
}

impl RunTotals {
    pub fn from_results(results: &[TestResultData]) -> Self {
        let mut totals = RunTotals::default();
        for result in results {
            match result.outcome {
                TestOutcome::Passed => totals.passed += 1,
                TestOutcome::Failed => totals.failed += 1,
                TestOutcome::Skipped => totals.skipped += 1,
            }
        }
        totals.total = totals.passed + totals.failed + totals.skipped;
        totals
    }

    pub fn as_tuple(self) -> (u32, u32, u32, u32) {
        (self.passed, self.failed, self.skipped, self.total)
    }
}

/// Upper bounds applied to captured messages so a single failing test cannot
/// bloat the database (shortcut: fixed caps, raise when real suites need more).
pub const MAX_MESSAGE_CHARS: usize = 8000;
pub const MAX_STACK_CHARS: usize = 4000;
pub const MAX_OUTPUT_CHARS: usize = 2000;

/// Truncates `text` to at most `max_chars` characters, appending `…` when cut.
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Makes workspace-relative file paths uniform (`/` separators, no leading `./`).
/// An absolute path under `workspace` is stripped to a relative path.
pub fn normalize_path(raw: &str, workspace: Option<&std::path::Path>) -> String {
    let mut text = raw.trim().trim_matches('"').replace('\\', "/");
    if let Some(ws) = workspace {
        let ws_text = ws.to_string_lossy().replace('\\', "/");
        let ws_trimmed = ws_text.trim_end_matches('/');
        if let Some(rest) = text.strip_prefix(&format!("{ws_trimmed}/")) {
            text = rest.to_string();
        }
    }
    while let Some(rest) = text.strip_prefix("./") {
        text = rest.to_string();
    }
    text
}

/// Guarantees unique `test_key` values within one run (a framework can report the
/// same display name twice, e.g. a data-driven test). Later duplicates get a
/// ` [2]`, ` [3]` suffix so every result is kept and totals stay exact.
pub fn disambiguate_keys(results: &mut [TestResultData]) {
    let mut seen: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    for result in results.iter_mut() {
        let count = seen.entry(result.test_key.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            result.test_key = format!("{} [{}]", result.test_key, *count);
        }
    }
}
