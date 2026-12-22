//! Deterministic test-file guard (architecture §6.4 `wsops::guard`).
//!
//! Classification is purely lexical/diff-based (no code execution):
//!  - `blocked_test_removal_or_skip`: a test file is emptied, a test block is
//!    removed, or a skip/only/ignore directive is added;
//!  - `expectation_requires_confirm`: an expectation line (`Assert.*`,
//!    `expect(...)`, `[InlineData]`, matcher chains) is added or removed in a
//!    test file — requires the explicit `test_expectation_change` confirmation;
//!  - `ok`: production-code edits and non-expectation test additions.

use crate::diff::changed_lines;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardResult {
    Ok,
    ExpectationRequiresConfirm,
    BlockedTestRemovalOrSkip,
    BlockedOnlyDirective,
    BlockedBinary,
}

impl GuardResult {
    pub fn as_str(self) -> &'static str {
        match self {
            GuardResult::Ok => "ok",
            GuardResult::ExpectationRequiresConfirm => "expectation_requires_confirm",
            GuardResult::BlockedTestRemovalOrSkip => "blocked_test_removal_or_skip",
            GuardResult::BlockedOnlyDirective => "blocked_only_directive",
            GuardResult::BlockedBinary => "blocked_binary",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePatch {
    pub path: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardFileDecision {
    pub path: String,
    pub is_test_file: bool,
    pub added: u32,
    pub removed: u32,
    pub blocked: bool,
    pub expectation_touched: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardDecision {
    pub result: GuardResult,
    pub touches_tests: bool,
    pub test_expectation_changed: bool,
    pub files: Vec<GuardFileDecision>,
}

const BLOCK_PATTERNS: &[&str] = &[
    r"(?i)\.skip\s*\(",
    r"(?i)\b(?:xit|fit|xdescribe|fdescribe|xtest)\s*\(",
    r"(?i)\.only\s*\(",
    r"(?i)\b(?:it|test|describe)\.todo\s*\(",
    r"(?i)\bSkip\s*=",
    r"(?i)\[Ignore\b",
    r"(?i)\bif\s*\(\s*false\s*\)",
];

const DECLARATION_PATTERNS: &[&str] = &[
    r"(?i)\[(?:Fact|Theory|Test|TestMethod)\b",
    r"(?i)(?:^|[^\w.$])(?:it|test|fit|xit)(?:\.(?:skip|only|todo))?\s*\(",
];

const EXPECTATION_PATTERNS: &[&str] = &[
    r"(?i)\bAssert\s*\.",
    r"(?i)\bexpect\s*\(",
    r"(?i)\[InlineData\b",
    r"(?i)\.(?:toEqual|toBe|toContain|toThrow|toMatch|toHaveLength|toBeTruthy|toBeFalsy|toHaveBeenCalled|toHaveBeenCalledWith|toHaveText|toBeVisible|toHaveValue|toStrictEqual)\s*\(",
];

struct Compiled {
    block: Vec<Regex>,
    declarations: Vec<Regex>,
    expectations: Vec<Regex>,
}

fn compiled() -> &'static Compiled {
    static COMPILED: OnceLock<Compiled> = OnceLock::new();
    COMPILED.get_or_init(|| {
        let compile = |patterns: &[&str]| {
            patterns
                .iter()
                .map(|p| Regex::new(p).expect("guard regex compiles"))
                .collect::<Vec<_>>()
        };
        Compiled {
            block: compile(BLOCK_PATTERNS),
            declarations: compile(DECLARATION_PATTERNS),
            expectations: compile(EXPECTATION_PATTERNS),
        }
    })
}

/// True when the path (or, for ambiguous file names, the content) identifies a test file.
pub fn is_test_file(path: &str, content: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    let test_path = file_name.ends_with(".spec.ts")
        || file_name.ends_with(".test.ts")
        || file_name.ends_with(".spec.tsx")
        || file_name.ends_with(".test.tsx")
        || file_name.ends_with(".spec.js")
        || file_name.ends_with(".test.js")
        || file_name.ends_with(".spec.mjs")
        || file_name.ends_with(".test.mjs")
        || file_name.ends_with("tests.cs")
        || file_name.ends_with("test.cs")
        || file_name.starts_with("playwright.config.")
        || lower.starts_with("e2e/")
        || lower.contains("/e2e/")
        || lower.starts_with("tests/")
        || lower.contains("/tests/")
        || lower.starts_with("__tests__/")
        || lower.contains("/__tests__/");
    if test_path {
        return true;
    }
    if file_name.ends_with(".cs") {
        return content.contains("[Fact]")
            || content.contains("[Theory]")
            || content.contains("[Test]")
            || content.contains("[TestMethod]")
            || content.contains("Microsoft.NET.Test.Sdk")
            || content.contains("using Xunit")
            || content.contains("using NUnit.Framework")
            || content.contains("using Microsoft.VisualStudio.TestTools.UnitTesting");
    }
    if file_name.ends_with(".ts") || file_name.ends_with(".tsx") || file_name.ends_with(".js") || file_name.ends_with(".mjs") {
        return content.contains("describe(")
            || content.contains("it(")
            || content.contains("test(");
    }
    false
}

fn count_matches(regexes: &[Regex], text: &str) -> usize {
    regexes.iter().map(|r| r.find_iter(text).count()).sum()
}

fn any_match(regexes: &[Regex], line: &str) -> bool {
    regexes.iter().any(|r| r.is_match(line))
}

/// Classifies one file change; used both directly and by `classify`.
pub fn classify_file(patch: &FilePatch) -> GuardFileDecision {
    let (removed_lines, added_lines) = changed_lines(&patch.before, &patch.after);
    let is_test = is_test_file(&patch.path, &patch.before) || is_test_file(&patch.path, &patch.after);
    let added = added_lines.len() as u32;
    let removed = removed_lines.len() as u32;
    if !is_test {
        return GuardFileDecision {
            path: patch.path.clone(),
            is_test_file: false,
            added,
            removed,
            blocked: false,
            expectation_touched: false,
        };
    }
    let c = compiled();
    let mut blocked = false;
    // A test file may not be emptied (deleting every test).
    if !patch.before.trim().is_empty() && patch.after.trim().is_empty() {
        blocked = true;
    }
    // Skip / only / ignore directives added on any changed line.
    for line in &added_lines {
        if any_match(&c.block, line) {
            blocked = true;
        }
    }
    // Test declarations may not disappear.
    let decl_before = count_matches(&c.declarations, &patch.before);
    let decl_after = count_matches(&c.declarations, &patch.after);
    if decl_before > decl_after {
        blocked = true;
    }
    let expectation_touched = removed_lines
        .iter()
        .chain(added_lines.iter())
        .any(|line| any_match(&c.expectations, line));

    GuardFileDecision {
        path: patch.path.clone(),
        is_test_file: true,
        added,
        removed,
        blocked,
        expectation_touched,
    }
}

/// Aggregated guard decision over every changed file of a proposed fix.
pub fn classify(patches: &[FilePatch]) -> GuardDecision {
    let files: Vec<GuardFileDecision> = patches.iter().map(classify_file).collect();
    let touches_tests = files.iter().any(|f| f.is_test_file);
    let any_blocked = files.iter().any(|f| f.blocked);
    let expectation = files.iter().any(|f| f.is_test_file && f.expectation_touched);
    let result = if any_blocked {
        GuardResult::BlockedTestRemovalOrSkip
    } else if expectation {
        GuardResult::ExpectationRequiresConfirm
    } else {
        GuardResult::Ok
    };
    GuardDecision {
        result,
        touches_tests,
        test_expectation_changed: expectation,
        files,
    }
}
