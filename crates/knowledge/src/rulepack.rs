//! Rule pack format `duyarga.rulepack/v1` (architecture §6.3 A2) — parser and
//! strict validator. A pack that violates the format is rejected with
//! `RULE_PACK_BAD_FORMAT`; unknown predicate kinds are rejected (closed
//! vocabulary, no arbitrary code, no path analysis).

use crate::error::KnowledgeError;
use duyarga_contract::finding::FixGuidance;
use duyarga_contract::vocab::{Confidence, Severity};
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const RULEPACK_SCHEMA: &str = "duyarga.rulepack/v1";
pub const ENGINE_VERSION: &str = "1.0.0";
pub const MAX_PATTERN_LEN: usize = 512;
pub const REGEX_SIZE_LIMIT: usize = 1 << 20;
pub const PACK_IDS: &[(&str, &str)] = &[("dotnet_csharp", "csharp"), ("angular_ts", "typescript")];
pub const PREDICATE_KINDS: &[&str] = &[
    "text_matches",
    "not_text_matches",
    "not_within",
    "ancestor_type",
    "argument_count_min",
    "argument_count_max",
    "file_path_matches",
    "const_prefix_matches",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RuleClass {
    #[default]
    Code,
    Secret,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum QuerySpec {
    One(String),
    Many(Vec<String>),
}

impl QuerySpec {
    pub fn queries(&self) -> Vec<&str> {
        match self {
            QuerySpec::One(q) => vec![q.as_str()],
            QuerySpec::Many(qs) => qs.iter().map(|q| q.as_str()).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Predicate {
    /// Capture name the predicate applies to (e.g. `@node`, `@call`).
    /// `file_path_matches` may omit it; raw-file rules use `@file`.
    #[serde(default)]
    pub on: Option<String>,
    pub kind: String,
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub node_type: Option<String>,
    #[serde(default)]
    pub value: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub title: String,
    pub cwe: String,
    #[serde(default)]
    pub cwe_title: Option<String>,
    pub severity: Severity,
    pub category: String,
    pub confidence: Confidence,
    #[serde(default)]
    pub class: RuleClass,
    #[serde(default)]
    pub query: Option<QuerySpec>,
    #[serde(default)]
    pub predicates: Vec<Predicate>,
    /// Secret rules only: regex whose captured group holds the secret value.
    #[serde(default)]
    pub pattern: Option<String>,
    /// Secret rules only: capture group index (0 = whole match).
    #[serde(default = "default_capture_group")]
    pub capture_group: u32,
    /// Secret rules only: minimum Shannon entropy (bits per character) of the value.
    #[serde(default)]
    pub min_entropy: Option<f64>,
    pub message: String,
    #[serde(default)]
    pub why: Option<String>,
    pub fix_guidance: FixGuidance,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

fn default_capture_group() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RulePack {
    pub schema: String,
    pub pack_id: String,
    pub version: String,
    pub language: String,
    pub engine_min_version: String,
    pub released_at: String,
    pub rules: Vec<Rule>,
}

impl RulePack {
    /// True for rules without a tree-sitter query (whole-file regex rules).
    pub fn is_raw_file_rule(rule: &Rule) -> bool {
        rule.class == RuleClass::Code && rule.query.is_none()
    }
}

fn compile_pattern(pattern: &str, context: &str) -> Result<regex::Regex, KnowledgeError> {
    if pattern.is_empty() {
        return Err(KnowledgeError::rulepack(format!(
            "{context}: regex pattern must not be empty"
        )));
    }
    if pattern.chars().count() > MAX_PATTERN_LEN {
        return Err(KnowledgeError::rulepack(format!(
            "{context}: regex pattern is longer than {MAX_PATTERN_LEN} characters"
        )));
    }
    RegexBuilder::new(pattern)
        .size_limit(REGEX_SIZE_LIMIT)
        .build()
        .map_err(|e| KnowledgeError::rulepack(format!("{context}: invalid regex: {e}")))
}

fn check_cwe_rule_id(cwe: &str, id: &str) -> bool {
    let cwe_ok = cwe
        .strip_prefix("CWE-")
        .map(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false);
    let id_ok = {
        let mut parts = id.split('-');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            // id shape: DUY-<AREA>-<suffix>, e.g. DUY-NET-001 or DUY-SEC-AWSKEY
            (Some("DUY"), Some(area), Some(suffix), None) => {
                (2..=6).contains(&area.len())
                    && area.chars().all(|c| c.is_ascii_uppercase())
                    && (2..=12).contains(&suffix.len())
                    && suffix
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            }
            _ => false,
        }
    };
    cwe_ok && id_ok
}

/// Parses and validates a rule pack JSON document.
pub fn parse_rulepack(json: &str) -> Result<RulePack, KnowledgeError> {
    let pack: RulePack = serde_json::from_str(json).map_err(|e| {
        KnowledgeError::rulepack(format!("invalid rule pack format (duyarga.rulepack/v1): {e}"))
    })?;
    validate_rulepack(&pack)?;
    Ok(pack)
}

/// Validates an already-parsed rule pack.
pub fn validate_rulepack(pack: &RulePack) -> Result<(), KnowledgeError> {
    if pack.schema != RULEPACK_SCHEMA {
        return Err(KnowledgeError::rulepack(format!(
            "unsupported schema {:?}; expected {RULEPACK_SCHEMA}",
            pack.schema
        )));
    }
    let Some((_, expected_language)) = PACK_IDS.iter().find(|(id, _)| *id == pack.pack_id) else {
        return Err(KnowledgeError::rulepack(format!(
            "unknown pack_id {:?}",
            pack.pack_id
        )));
    };
    if pack.language != *expected_language {
        return Err(KnowledgeError::rulepack(format!(
            "pack {} must declare language {expected_language}, found {}",
            pack.pack_id, pack.language
        )));
    }
    if pack.version.trim().is_empty()
        || pack.engine_min_version.trim().is_empty()
        || pack.released_at.trim().is_empty()
    {
        return Err(KnowledgeError::rulepack(
            "version, engine_min_version and released_at are required",
        ));
    }
    if pack.rules.is_empty() {
        return Err(KnowledgeError::rulepack("a rule pack must contain at least one rule"));
    }

    let mut seen_ids: HashSet<&str> = HashSet::new();
    for rule in &pack.rules {
        let ctx = format!("rule {}", rule.id);
        if !seen_ids.insert(rule.id.as_str()) {
            return Err(KnowledgeError::rulepack(format!("{ctx}: duplicate rule id")));
        }
        if !check_cwe_rule_id(&rule.cwe, &rule.id) {
            return Err(KnowledgeError::rulepack(format!(
                "{ctx}: id must match DUY-<AREA>-<3 digits> and cwe must match CWE-<number>"
            )));
        }
        if rule.title.trim().is_empty()
            || rule.message.trim().is_empty()
            || rule.category.trim().is_empty()
        {
            return Err(KnowledgeError::rulepack(format!(
                "{ctx}: title, category and message are required"
            )));
        }
        if rule.fix_guidance.summary.trim().is_empty() {
            return Err(KnowledgeError::rulepack(format!(
                "{ctx}: fix_guidance.summary is required"
            )));
        }
        if rule.fix_guidance.steps.is_empty() {
            return Err(KnowledgeError::rulepack(format!(
                "{ctx}: fix_guidance.steps must contain at least one step"
            )));
        }

        match rule.class {
            RuleClass::Code => validate_code_rule(rule, &ctx)?,
            RuleClass::Secret => validate_secret_rule(rule, &ctx)?,
        }
    }
    Ok(())
}

fn validate_code_rule(rule: &Rule, ctx: &str) -> Result<(), KnowledgeError> {
    if rule.pattern.is_some() || rule.min_entropy.is_some() {
        return Err(KnowledgeError::rulepack(format!(
            "{ctx}: code rules must not declare pattern/min_entropy"
        )));
    }
    let raw_file = RulePack::is_raw_file_rule(rule);
    if !raw_file {
        let Some(query) = &rule.query else {
            return Err(KnowledgeError::rulepack(format!(
                "{ctx}: code rules need a query or raw-file predicates"
            )));
        };
        let queries = query.queries();
        if queries.is_empty() || queries.iter().any(|q| q.trim().is_empty()) {
            return Err(KnowledgeError::rulepack(format!(
                "{ctx}: query must not be empty"
            )));
        }
    }

    for (idx, pred) in rule.predicates.iter().enumerate() {
        let pctx = format!("{ctx} predicate[{idx}]");
        if !PREDICATE_KINDS.contains(&pred.kind.as_str()) {
            return Err(KnowledgeError::rulepack(format!(
                "{pctx}: unknown predicate kind {:?}",
                pred.kind
            )));
        }
        if let Some(on) = &pred.on {
            if !on.starts_with('@') || on.len() < 2 {
                return Err(KnowledgeError::rulepack(format!(
                    "{pctx}: capture name {on:?} must start with '@'"
                )));
            }
        }
        match pred.kind.as_str() {
            "text_matches" | "not_text_matches" | "not_within" | "const_prefix_matches" => {
                let Some(pattern) = &pred.pattern else {
                    return Err(KnowledgeError::rulepack(format!(
                        "{pctx}: {} requires a pattern",
                        pred.kind
                    )));
                };
                compile_pattern(pattern, &pctx)?;
                if pred.kind == "text_matches" && raw_file && pred.on.as_deref() != Some("@file") {
                    return Err(KnowledgeError::rulepack(format!(
                        "{pctx}: raw-file rules must evaluate text_matches on @file"
                    )));
                }
            }
            "ancestor_type" => {
                let Some(node_type) = &pred.node_type else {
                    return Err(KnowledgeError::rulepack(format!(
                        "{pctx}: ancestor_type requires node_type"
                    )));
                };
                if node_type.trim().is_empty() {
                    return Err(KnowledgeError::rulepack(format!(
                        "{pctx}: node_type must not be empty"
                    )));
                }
                if let Some(pattern) = &pred.pattern {
                    compile_pattern(pattern, &pctx)?;
                }
            }
            "argument_count_min" | "argument_count_max" => {
                let Some(value) = pred.value else {
                    return Err(KnowledgeError::rulepack(format!(
                        "{pctx}: {} requires an integer value",
                        pred.kind
                    )));
                };
                if value < 0 {
                    return Err(KnowledgeError::rulepack(format!(
                        "{pctx}: value must be non-negative"
                    )));
                }
            }
            "file_path_matches" => {
                let Some(pattern) = &pred.pattern else {
                    return Err(KnowledgeError::rulepack(format!(
                        "{pctx}: file_path_matches requires a pattern"
                    )));
                };
                compile_pattern(pattern, &pctx)?;
            }
            _ => unreachable!("predicate kind checked above"),
        }
        if raw_file && pred.kind != "text_matches" {
            return Err(KnowledgeError::rulepack(format!(
                "{pctx}: raw-file rules only support text_matches on @file"
            )));
        }
    }
    if raw_file && rule.predicates.is_empty() {
        return Err(KnowledgeError::rulepack(format!(
            "{ctx}: raw-file rules need at least one text_matches predicate"
        )));
    }
    if rule.query.is_none() && rule.predicates.is_empty() {
        return Err(KnowledgeError::rulepack(format!(
            "{ctx}: rule has neither query nor predicates"
        )));
    }
    Ok(())
}

fn validate_secret_rule(rule: &Rule, ctx: &str) -> Result<(), KnowledgeError> {
    if rule.query.is_some() || !rule.predicates.is_empty() {
        return Err(KnowledgeError::rulepack(format!(
            "{ctx}: secret rules must not declare query/predicates"
        )));
    }
    let Some(pattern) = &rule.pattern else {
        return Err(KnowledgeError::rulepack(format!(
            "{ctx}: secret rules require a pattern"
        )));
    };
    let re = compile_pattern(pattern, ctx)?;
    let groups = re.captures_len();
    if rule.capture_group as usize >= groups {
        return Err(KnowledgeError::rulepack(format!(
            "{ctx}: capture_group {} does not exist in pattern (has {} groups incl. 0)",
            rule.capture_group,
            groups - 1
        )));
    }
    if let Some(e) = rule.min_entropy {
        if !(0.0..=8.0).contains(&e) {
            return Err(KnowledgeError::rulepack(format!(
                "{ctx}: min_entropy must be between 0 and 8"
            )));
        }
    }
    Ok(())
}
