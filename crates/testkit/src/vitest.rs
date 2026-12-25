//! Vitest JSON report mapping and sidecar result mapping (#15).
//!
//! The runtime mapping for Angular runs happens inside the Node sidecar
//! (`packages/runner/src/vitest.js`), which returns protocol results
//! (`runner.runUnit`, architecture §5.7). This module holds the same mapping
//! rules in Rust: `map_vitest_report` is the reference mapping of a raw Vitest
//! JSON report and `map_protocol_results` maps the protocol results the sidecar
//! returns into the single `TestResultData` model.

use crate::model::{normalize_path, truncate_chars, TestResultData, MAX_MESSAGE_CHARS, MAX_STACK_CHARS};
use duyarga_contract::vocab::{TestFramework, TestOutcome};
use regex::Regex;
use serde_json::Value;
use std::path::Path;
use std::sync::OnceLock;

/// Maps a Vitest assertion `status` to the single shared outcome:
/// `passed → passed`, `failed → failed`, `pending / todo / skipped / disabled`
/// and anything unknown → `skipped` (never `passed`).
pub fn map_vitest_status(raw: &str) -> TestOutcome {
    match raw.trim().to_ascii_lowercase().as_str() {
        "passed" => TestOutcome::Passed,
        "failed" => TestOutcome::Failed,
        _ => TestOutcome::Skipped,
    }
}

fn location_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:^|[\s(])((?:[A-Za-z]:)?[^\s():]+\.(?:ts|tsx|mts|cts|js|mjs|cjs|jsx)):(\d+)(?::\d+)?")
            .expect("vitest location regex compiles")
    })
}

/// Extracts `file:line` from Vitest failure messages. Prefers a frame that
/// belongs to the test file (`test_file`) when one exists, otherwise the first
/// frame with a source file.
pub fn parse_vitest_location(messages: &[String], test_file: Option<&str>, workspace: Option<&Path>) -> Option<(String, u32)> {
    let mut first: Option<(String, u32)> = None;
    let test_base = test_file
        .map(|f| f.replace('\\', "/"))
        .and_then(|f| f.rsplit('/').next().map(|s| s.to_string()));
    for message in messages {
        for line in message.lines() {
            for caps in location_regex().captures_iter(line) {
                let Some(file) = caps.get(1) else { continue };
                let Some(line_no) = caps.get(2) else { continue };
                let Ok(line_no) = line_no.as_str().parse::<u32>() else { continue };
                if line_no == 0 {
                    continue;
                }
                let normalized = normalize_path(file.as_str(), workspace);
                if let Some(base) = &test_base {
                    if normalized == test_file.unwrap_or("").replace('\\', "/") || normalized.ends_with(&format!("/{base}")) || normalized == *base {
                        return Some((normalized, line_no));
                    }
                }
                if first.is_none() {
                    first = Some((normalized, line_no));
                }
            }
        }
    }
    first
}

/// Maps a raw Vitest JSON report into the single result model. `workspace` is
/// used to relativise file paths. Returns an empty list for malformed input.
pub fn map_vitest_report(report: &Value, workspace: Option<&Path>) -> Vec<TestResultData> {
    let mut out: Vec<TestResultData> = Vec::new();
    let Some(files) = report.get("testResults").and_then(|v| v.as_array()) else {
        return out;
    };
    for file in files {
        let raw_file = file.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let rel_file = if raw_file.is_empty() {
            String::new()
        } else {
            normalize_path(raw_file, workspace)
        };
        let Some(assertions) = file.get("assertionResults").and_then(|v| v.as_array()) else {
            continue;
        };
        for assertion in assertions {
            let title = assertion
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let ancestors: Vec<String> = assertion
                .get("ancestorTitles")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|s| s.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            let mut full_name = assertion
                .get("fullName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if full_name.is_empty() {
                let mut parts = ancestors.clone();
                parts.push(title.clone());
                full_name = parts
                    .iter()
                    .filter(|p| !p.is_empty())
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" ");
            }
            if full_name.is_empty() {
                continue;
            }
            let status_raw = assertion.get("status").and_then(|v| v.as_str()).unwrap_or("");
            let outcome = map_vitest_status(status_raw);
            let duration_ms = assertion
                .get("duration")
                .and_then(|v| v.as_f64())
                .filter(|d| d.is_finite() && *d >= 0.0)
                .map(|d| d.round() as u64);
            let messages: Vec<String> = assertion
                .get("failureMessages")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| m.as_str().map(|s| s.to_string()))
                        .filter(|m| !m.trim().is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let (failure_message, location_file, location_line, stack_trace) = if outcome == TestOutcome::Failed {
                let joined = messages.join("\n\n");
                let message = if joined.trim().is_empty() {
                    None
                } else {
                    Some(truncate_chars(joined.trim(), MAX_MESSAGE_CHARS))
                };
                let location = parse_vitest_location(&messages, Some(&rel_file), workspace);
                let stack = if joined.trim().is_empty() {
                    None
                } else {
                    Some(truncate_chars(joined.trim(), MAX_STACK_CHARS))
                };
                (
                    message,
                    location.as_ref().map(|(f, _)| f.clone()),
                    location.as_ref().map(|(_, l)| *l),
                    stack,
                )
            } else {
                (None, None, None, None)
            };
            let test_key = if rel_file.is_empty() {
                full_name.clone()
            } else {
                format!("{rel_file} > {full_name}")
            };
            let name = if title.is_empty() { full_name.clone() } else { title };
            out.push(TestResultData {
                test_key,
                name,
                framework: TestFramework::Angular,
                outcome,
                duration_ms,
                failure_message,
                location_file,
                location_line,
                stack_trace,
                remaining_steps: None,
                screenshot_path: None,
                output_excerpt: None,
            });
        }
    }
    out
}

/// Maps the protocol `results[]` array of `runner.runUnit` (architecture §5.7)
/// into the single result model. Each entry is
/// `{test_key, test_name, full_name, suite, outcome, duration_ms, failure:{message,file,line,stack}}`.
pub fn map_protocol_results(results: &Value) -> Vec<TestResultData> {
    map_protocol_results_for(results, TestFramework::Angular)
}

/// Shared protocol result mapping for the Angular unit runner (`angular`) and
/// the Playwright e2e runner (`angular_e2e`, #17). E2e entries additionally
/// carry `failure.remaining_steps[]` (or top-level `remaining_steps`),
/// `screenshot_path` and `output_excerpt`; non-failed results keep them empty.
pub fn map_protocol_results_for(results: &Value, framework: TestFramework) -> Vec<TestResultData> {
    let Some(items) = results.as_array() else {
        return Vec::new();
    };
    let mut out: Vec<TestResultData> = Vec::new();
    for item in items {
        let full_name = item
            .get("full_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let test_name = item
            .get("test_name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let test_key = item
            .get("test_key")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let Some(test_key) = test_key.or_else(|| {
            if full_name.is_empty() {
                None
            } else {
                Some(full_name.clone())
            }
        }) else {
            continue;
        };
        let name = test_name.unwrap_or_else(|| {
            if full_name.is_empty() {
                test_key.clone()
            } else {
                full_name.clone()
            }
        });
        let outcome_raw = item.get("outcome").and_then(|v| v.as_str()).unwrap_or("");
        let outcome = match outcome_raw.trim() {
            "passed" => TestOutcome::Passed,
            "failed" => TestOutcome::Failed,
            _ => TestOutcome::Skipped,
        };
        let duration_ms = item
            .get("duration_ms")
            .and_then(|v| v.as_u64());
        let failure = item.get("failure").filter(|v| v.is_object());
        let failure_message = failure
            .and_then(|f| f.get("message"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| truncate_chars(s, MAX_MESSAGE_CHARS));
        let location_file = failure
            .and_then(|f| f.get("file"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| normalize_path(s, None));
        let location_line = failure
            .and_then(|f| f.get("line"))
            .and_then(|v| v.as_u64())
            .filter(|l| *l > 0 && *l <= u32::MAX as u64)
            .map(|l| l as u32);
        let stack_trace = failure
            .and_then(|f| f.get("stack"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| truncate_chars(s, MAX_STACK_CHARS));
        let steps_array = failure
            .and_then(|f| f.get("remaining_steps"))
            .and_then(|v| v.as_array())
            .or_else(|| item.get("remaining_steps").and_then(|v| v.as_array()));
        let remaining_steps = steps_array.map(|arr| {
            arr.iter()
                .filter_map(|s| s.as_str().map(|s| s.to_string()))
                .collect::<Vec<_>>()
        });
        let screenshot_path = item
            .get("screenshot_path")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let output_excerpt = item
            .get("output_excerpt")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| truncate_chars(s, crate::model::MAX_OUTPUT_CHARS));
        out.push(TestResultData {
            test_key,
            name,
            framework,
            outcome,
            duration_ms,
            failure_message,
            location_file,
            location_line,
            stack_trace,
            remaining_steps,
            screenshot_path,
            output_excerpt,
        });
    }
    out
}
