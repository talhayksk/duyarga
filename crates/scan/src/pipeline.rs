//! Passive scan pipeline (A1 → A2 → A4 → report): detection, .NET rules,
//! Angular/TS rules, secrets, dependencies and summary. Pure computation: the
//! caller (core) owns persistence and event emission.

use crate::deps::{collect_dependencies, scan_dependencies};
use crate::detect::detect_from_walk;
use crate::error::ScanError;
use crate::rules::{extract_snippet, RuleEngine, RuleHit};
use crate::walk::{walk_workspace, FileLang, MAX_SECRET_FILE_BYTES};
use duyarga_contract::commands::{SkippedFile, WorkspaceDetection};
use duyarga_contract::finding::{FindingDraft, Location};
use duyarga_contract::vocab::{Confidence, Origin, ScanStep, Severity};
use duyarga_knowledge::kb::Kb;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

pub const TOTAL_STEPS: u32 = 6;

pub struct PassiveScanInput<'a> {
    pub root: &'a Path,
    pub engine: &'a RuleEngine,
    pub kb: &'a Kb,
    pub cancel: &'a AtomicBool,
    pub on_progress: &'a mut dyn FnMut(ScanStep, u32, u32),
}

pub struct PassiveScanOutput {
    pub detection: WorkspaceDetection,
    pub findings: Vec<FindingDraft>,
    pub files_total: u32,
    pub files_scanned: u32,
    pub skipped: Vec<SkippedFile>,
    pub by_class: BTreeMap<String, u32>,
    pub by_severity: BTreeMap<String, u32>,
    pub unsupported_files: u32,
    pub skipped_rules: Vec<String>,
    pub secret_scan_skipped_files: u32,
    pub kb_version: String,
    pub rule_pack_versions: BTreeMap<String, String>,
    pub duration_ms: u64,
    pub cancelled: bool,
}

fn is_cancelled(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::SeqCst)
}

fn read_source(path: &Path) -> Option<String> {
    fs::read(path)
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
}

fn code_draft(
    hit: &RuleHit<'_>,
    rel_path: &str,
    source: &str,
    engine: &RuleEngine,
) -> FindingDraft {
    let rule = &hit.rule.rule;
    let snippet = extract_snippet(source, hit.start_line, hit.end_line, engine);
    let fingerprint = RuleEngine::code_fingerprint(&rule.id, rel_path, &hit.matched_text);
    FindingDraft {
        origin: Origin::Code,
        rule_id: rule.id.clone(),
        rule_pack_version: Some(hit.rule.pack_version.clone()),
        title: rule.title.clone(),
        description: rule.message.clone(),
        why: rule.why.clone(),
        cwe_id: Some(rule.cwe.clone()),
        cwe_title: rule.cwe_title.clone(),
        category: Some(rule.category.clone()),
        severity: rule.severity,
        severity_source: Some("rule".into()),
        confidence: Some(rule.confidence),
        location: Location::File {
            file: rel_path.to_string(),
            start_line: hit.start_line,
            end_line: hit.end_line,
            start_col: None,
            end_col: None,
        },
        snippet_masked: snippet,
        dependency: None,
        fix_guidance: Some(rule.fix_guidance.clone()),
        fingerprint,
    }
}

fn empty_counts() -> (BTreeMap<String, u32>, BTreeMap<String, u32>) {
    let mut by_class = BTreeMap::new();
    for origin in Origin::ALL {
        by_class.insert(origin.as_str().to_string(), 0);
    }
    let mut by_severity = BTreeMap::new();
    for severity in Severity::ALL {
        by_severity.insert(severity.as_str().to_string(), 0);
    }
    (by_class, by_severity)
}

pub fn run_passive(input: PassiveScanInput<'_>) -> Result<PassiveScanOutput, ScanError> {
    let started = Instant::now();
    let engine = input.engine;
    let kb = input.kb;
    let cancel = input.cancel;
    let on_progress = input.on_progress;

    let mut rule_pack_versions: BTreeMap<String, String> = BTreeMap::new();
    for (pack_id, version, _count) in &engine.packs {
        rule_pack_versions.insert(pack_id.clone(), version.clone());
    }

    // --- 1) detect ---------------------------------------------------------
    on_progress(ScanStep::Detect, 1, TOTAL_STEPS);
    let walk = walk_workspace(input.root)?;
    let detection = detect_from_walk(&walk.root, &walk);
    let mut findings: Vec<FindingDraft> = Vec::new();
    let mut secret_scan_skipped: u32 = 0;

    let make_output = |detection: WorkspaceDetection,
                       findings: Vec<FindingDraft>,
                       skipped: Vec<SkippedFile>,
                       secret_scan_skipped: u32,
                       cancelled: bool|
     -> PassiveScanOutput {
        let (mut by_class, mut by_severity) = empty_counts();
        for f in &findings {
            *by_class.entry(f.origin.as_str().to_string()).or_insert(0) += 1;
            *by_severity.entry(f.severity.as_str().to_string()).or_insert(0) += 1;
        }
        PassiveScanOutput {
            files_total: detection.counts.total,
            files_scanned: detection.counts.scanned,
            unsupported_files: detection.counts.unsupported,
            skipped,
            by_class,
            by_severity,
            skipped_rules: engine.skipped_rules.clone(),
            secret_scan_skipped_files: secret_scan_skipped,
            kb_version: kb.version().to_string(),
            rule_pack_versions: rule_pack_versions.clone(),
            duration_ms: started.elapsed().as_millis() as u64,
            detection,
            findings,
            cancelled,
        }
    };

    if is_cancelled(cancel) {
        return Ok(make_output(detection, Vec::new(), walk.skipped.clone(), 0, true));
    }

    // --- 2) .NET rules -----------------------------------------------------
    on_progress(ScanStep::DotnetRules, 2, TOTAL_STEPS);
    if detection.dotnet.is_some() {
        for file in &walk.files {
            if is_cancelled(cancel) {
                return Ok(make_output(detection, Vec::new(), walk.skipped.clone(), 0, true));
            }
            if !matches!(file.lang, FileLang::CSharp | FileLang::Razor) {
                continue;
            }
            let Some(source) = read_source(&file.abs_path) else {
                continue;
            };
            for hit in engine.scan_code(&file.lang, &file.rel_path, &source) {
                findings.push(code_draft(&hit, &file.rel_path, &source, engine));
            }
        }
    }

    // --- 3) Angular/TS rules ----------------------------------------------
    on_progress(ScanStep::AngularRules, 3, TOTAL_STEPS);
    if detection.angular.is_some() {
        for file in &walk.files {
            if is_cancelled(cancel) {
                return Ok(make_output(detection, Vec::new(), walk.skipped.clone(), 0, true));
            }
            if !matches!(
                file.lang,
                FileLang::TypeScript | FileLang::Tsx | FileLang::JavaScript
            ) {
                continue;
            }
            let Some(source) = read_source(&file.abs_path) else {
                continue;
            };
            for hit in engine.scan_code(&file.lang, &file.rel_path, &source) {
                findings.push(code_draft(&hit, &file.rel_path, &source, engine));
            }
        }
    }

    // --- 4) secrets --------------------------------------------------------
    on_progress(ScanStep::Secrets, 4, TOTAL_STEPS);
    for file in &walk.files {
        if is_cancelled(cancel) {
            return Ok(make_output(detection, Vec::new(), walk.skipped.clone(), 0, true));
        }
        if !file.lang.is_text_like() {
            continue;
        }
        if file.size > MAX_SECRET_FILE_BYTES {
            secret_scan_skipped += 1;
            continue;
        }
        let Some(source) = read_source(&file.abs_path) else {
            continue;
        };
        for hit in engine.scan_secrets(&file.rel_path, &source, false) {
            let rule = &hit.rule.rule;
            let snippet = extract_snippet(&source, hit.start_line, hit.end_line, engine);
            findings.push(FindingDraft {
                origin: Origin::Secret,
                rule_id: rule.id.clone(),
                rule_pack_version: Some(hit.rule.pack_version.clone()),
                title: rule.title.clone(),
                description: rule.message.clone(),
                why: rule.why.clone(),
                cwe_id: Some(rule.cwe.clone()),
                cwe_title: rule.cwe_title.clone(),
                category: Some(rule.category.clone()),
                severity: rule.severity,
                severity_source: Some("rule".into()),
                confidence: Some(if hit.low_confidence {
                    Confidence::Low
                } else {
                    rule.confidence
                }),
                location: Location::File {
                    file: file.rel_path.clone(),
                    start_line: hit.start_line,
                    end_line: hit.end_line,
                    start_col: None,
                    end_col: None,
                },
                snippet_masked: snippet,
                dependency: None,
                fix_guidance: Some(rule.fix_guidance.clone()),
                fingerprint: hit.fingerprint.clone(),
            });
        }
    }

    // --- 5) dependencies ---------------------------------------------------
    on_progress(ScanStep::Dependencies, 5, TOTAL_STEPS);
    if is_cancelled(cancel) {
        return Ok(make_output(detection, Vec::new(), walk.skipped.clone(), 0, true));
    }
    let deps = collect_dependencies(&walk);
    findings.extend(scan_dependencies(&deps, kb));

    // --- 6) report ---------------------------------------------------------
    on_progress(ScanStep::Report, 6, TOTAL_STEPS);
    if is_cancelled(cancel) {
        return Ok(make_output(detection, Vec::new(), walk.skipped.clone(), 0, true));
    }
    // De-duplicate by fingerprint and sort deterministically.
    let mut seen: HashSet<String> = HashSet::new();
    findings.retain(|f| seen.insert(f.fingerprint.clone()));
    findings.sort_by(|a, b| a.fingerprint.cmp(&b.fingerprint));

    Ok(make_output(
        detection,
        findings,
        walk.skipped.clone(),
        secret_scan_skipped,
        false,
    ))
}
