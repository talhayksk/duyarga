//! Tree-sitter rule engine (architecture §6.3 A2): compiles the seed rule packs
//! into tree-sitter queries + closed-vocabulary predicates and evaluates them
//! against C# and TypeScript sources. Secret rules (regex + entropy) are
//! compiled here too and evaluated on every text file.

pub mod secrets;

use crate::walk::FileLang;
use duyarga_knowledge::rulepack::{Rule, RuleClass, RulePack};
use regex::{Regex, RegexBuilder};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use tree_sitter::{Language, Node, Parser, Query, QueryCursor, StreamingIterator};

pub use secrets::{mask_secret, redact_with, shannon_entropy};

const REGEX_SIZE_LIMIT: usize = 1 << 20;

pub enum CompiledPredicateKind {
    TextMatches(Regex),
    NotTextMatches(Regex),
    NotWithin { pattern: Regex, node_type: Option<String> },
    AncestorType { node_type: String, pattern: Option<Regex> },
    ArgumentCountMin(i64),
    ArgumentCountMax(i64),
    ConstPrefixMatches(Regex),
}

pub struct CompiledPredicate {
    pub on: String,
    pub kind: CompiledPredicateKind,
}

pub struct CompiledCodeRule {
    pub rule: Rule,
    pub pack_version: String,
    /// Queries compiled for the pack language (C# for dotnet, TypeScript for angular).
    pub queries: Vec<Query>,
    /// Angular packs only: the same queries compiled for the TSX grammar.
    pub tsx_queries: Vec<Query>,
    /// Raw-file rules (no tree-sitter query): regexes matched line-wise over text.
    pub raw_patterns: Vec<Regex>,
    pub file_path_predicates: Vec<Regex>,
    pub predicates: Vec<CompiledPredicate>,
}

pub struct CompiledSecretRule {
    pub rule: Rule,
    pub pack_version: String,
    pub regex: Regex,
    pub capture_group: u32,
    pub min_entropy: Option<f64>,
}

pub struct RuleEngine {
    pub dotnet_rules: Vec<CompiledCodeRule>,
    pub angular_rules: Vec<CompiledCodeRule>,
    pub secret_rules: Vec<CompiledSecretRule>,
    /// Rules skipped at compile time (query/regex failure); reported in the scan summary.
    pub skipped_rules: Vec<String>,
    /// (pack_id, version, rule_count) for `scans.rule_pack_versions_json` / `kb.status`.
    pub packs: Vec<(String, String, u32)>,
}

pub struct RuleHit<'a> {
    pub rule: &'a CompiledCodeRule,
    pub start_line: u32,
    pub end_line: u32,
    pub start_col: u32,
    pub end_col: u32,
    pub matched_text: String,
}

pub struct SecretHit<'a> {
    pub rule: &'a CompiledSecretRule,
    pub start_line: u32,
    pub end_line: u32,
    pub start_col: u32,
    pub fingerprint: String,
    /// Low confidence for documentation files (*.md, *.txt, *.rst).
    pub low_confidence: bool,
}

impl std::fmt::Debug for RuleHit<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuleHit")
            .field("rule_id", &self.rule.rule.id)
            .field("start_line", &self.start_line)
            .field("end_line", &self.end_line)
            .field("matched_text", &self.matched_text)
            .finish()
    }
}

impl std::fmt::Debug for SecretHit<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Deliberately excludes any raw secret value (none is stored in the hit).
        f.debug_struct("SecretHit")
            .field("rule_id", &self.rule.rule.id)
            .field("start_line", &self.start_line)
            .field("end_line", &self.end_line)
            .field("start_col", &self.start_col)
            .field("fingerprint", &self.fingerprint)
            .field("low_confidence", &self.low_confidence)
            .finish()
    }
}

fn build_regex(pattern: &str) -> Option<Regex> {
    RegexBuilder::new(pattern)
        .size_limit(REGEX_SIZE_LIMIT)
        .build()
        .ok()
}

fn csharp_language() -> Language {
    tree_sitter_c_sharp::LANGUAGE.into()
}

fn typescript_language() -> Language {
    tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
}

fn tsx_language() -> Language {
    tree_sitter_typescript::LANGUAGE_TSX.into()
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    format!("{:x}", hasher.finalize())
}

const LINES_MAX_SNIPPET: usize = 12;
const SNIPPET_LINE_CHAR_LIMIT: usize = 400;

/// Line index for fast byte-offset → (line, column) conversion (1-based).
pub struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(source: &str) -> Self {
        let mut starts = vec![0usize];
        for (idx, b) in source.bytes().enumerate() {
            if b == b'\n' {
                starts.push(idx + 1);
            }
        }
        Self { starts }
    }

    /// 1-based (line, column in bytes) for a byte offset within the text.
    pub fn line_col(&self, offset: usize) -> (u32, u32) {
        let idx = match self.starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.starts[idx];
        ((idx + 1) as u32, (offset - line_start + 1) as u32)
    }

    pub fn line_count(&self) -> u32 {
        self.starts.len() as u32
    }
}

/// Truncates a string to at most `max_chars` characters (char boundary safe).
pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Extracts a masked snippet (at most 12 lines) for a finding.
pub fn extract_snippet(
    source: &str,
    start_line: u32,
    end_line: u32,
    engine: &RuleEngine,
) -> Option<String> {
    if start_line == 0 {
        return None;
    }
    let span_lines = end_line.saturating_sub(start_line) + 1;
    if span_lines as usize > LINES_MAX_SNIPPET {
        // A secret or match spanning more than the snippet window: show nothing
        // of its content (a truncated PEM block must never leak).
        return Some("••••••••".to_string());
    }
    let lines: Vec<&str> = source.lines().collect();
    let start_idx = (start_line - 1) as usize;
    let end_idx = std::cmp::min(end_line as usize, lines.len());
    if start_idx >= lines.len() {
        return None;
    }
    let raw = lines[start_idx..end_idx].join("\n");
    let masked = engine.redact(&raw);
    let clipped: Vec<String> = masked
        .lines()
        .map(|l| truncate_chars(l, SNIPPET_LINE_CHAR_LIMIT))
        .collect();
    Some(clipped.join("\n"))
}

impl RuleEngine {
    /// Compiles all validated seed rule packs. A rule whose query or regex fails
    /// to compile is skipped and listed in `skipped_rules` (never silent).
    pub fn compile(packs: &[RulePack]) -> RuleEngine {
        let mut engine = RuleEngine {
            dotnet_rules: Vec::new(),
            angular_rules: Vec::new(),
            secret_rules: Vec::new(),
            skipped_rules: Vec::new(),
            packs: Vec::new(),
        };
        let mut seen_secret_ids: Vec<String> = Vec::new();
        for pack in packs {
            engine.packs.push((
                pack.pack_id.clone(),
                pack.version.clone(),
                pack.rules.len() as u32,
            ));
            let is_csharp = pack.language == "csharp";
            for rule in &pack.rules {
                match rule.class {
                    RuleClass::Code => {
                        let compiled = if is_csharp {
                            Self::compile_code_rule(rule, &pack.version, &csharp_language(), None)
                        } else {
                            Self::compile_code_rule(
                                rule,
                                &pack.version,
                                &typescript_language(),
                                Some(&tsx_language()),
                            )
                        };
                        match compiled {
                            Ok(c) => {
                                if is_csharp {
                                    engine.dotnet_rules.push(c);
                                } else {
                                    engine.angular_rules.push(c);
                                }
                            }
                            Err(reason) => engine.skipped_rules.push(format!("{}: {reason}", rule.id)),
                        }
                    }
                    RuleClass::Secret => {
                        if seen_secret_ids.contains(&rule.id) {
                            continue; // same secret rule from another pack -> first wins
                        }
                        match Self::compile_secret_rule(rule, &pack.version) {
                            Ok(c) => {
                                seen_secret_ids.push(rule.id.clone());
                                engine.secret_rules.push(c);
                            }
                            Err(reason) => engine.skipped_rules.push(format!("{}: {reason}", rule.id)),
                        }
                    }
                }
            }
        }
        engine
    }

    fn compile_code_rule(
        rule: &Rule,
        pack_version: &str,
        language: &Language,
        alt_language: Option<&Language>,
    ) -> Result<CompiledCodeRule, String> {
        let mut queries = Vec::new();
        let mut tsx_queries = Vec::new();
        if let Some(spec) = &rule.query {
            for q in spec.queries() {
                let compiled =
                    Query::new(language, q).map_err(|e| format!("tree-sitter query error: {e}"))?;
                queries.push(compiled);
                if let Some(alt) = alt_language {
                    let compiled_alt =
                        Query::new(alt, q).map_err(|e| format!("tree-sitter TSX query error: {e}"))?;
                    tsx_queries.push(compiled_alt);
                }
            }
        }
        let mut raw_patterns = Vec::new();
        let mut file_path_predicates = Vec::new();
        let mut predicates = Vec::new();
        for pred in &rule.predicates {
            let on = pred.on.clone().unwrap_or_else(|| "@node".to_string());
            match pred.kind.as_str() {
                "file_path_matches" => {
                    let p = pred.pattern.as_deref().ok_or("file_path_matches without pattern")?;
                    file_path_predicates.push(build_regex(p).ok_or("invalid file_path regex")?);
                }
                "text_matches" => {
                    let p = pred.pattern.as_deref().ok_or("text_matches without pattern")?;
                    if on == "@file" {
                        raw_patterns.push(build_regex(p).ok_or("invalid raw regex")?);
                    } else {
                        predicates.push(CompiledPredicate {
                            on,
                            kind: CompiledPredicateKind::TextMatches(
                                build_regex(p).ok_or("invalid regex")?,
                            ),
                        });
                    }
                }
                "not_text_matches" => {
                    let p = pred.pattern.as_deref().ok_or("not_text_matches without pattern")?;
                    predicates.push(CompiledPredicate {
                        on,
                        kind: CompiledPredicateKind::NotTextMatches(
                            build_regex(p).ok_or("invalid regex")?,
                        ),
                    });
                }
                "not_within" => {
                    let p = pred.pattern.as_deref().ok_or("not_within without pattern")?;
                    predicates.push(CompiledPredicate {
                        on,
                        kind: CompiledPredicateKind::NotWithin {
                            pattern: build_regex(p).ok_or("invalid regex")?,
                            node_type: pred.node_type.clone(),
                        },
                    });
                }
                "ancestor_type" => {
                    let node_type = pred.node_type.clone().ok_or("ancestor_type without node_type")?;
                    let pattern = match &pred.pattern {
                        Some(p) => Some(build_regex(p).ok_or("invalid regex")?),
                        None => None,
                    };
                    predicates.push(CompiledPredicate {
                        on,
                        kind: CompiledPredicateKind::AncestorType { node_type, pattern },
                    });
                }
                "argument_count_min" => predicates.push(CompiledPredicate {
                    on,
                    kind: CompiledPredicateKind::ArgumentCountMin(pred.value.unwrap_or(0)),
                }),
                "argument_count_max" => predicates.push(CompiledPredicate {
                    on,
                    kind: CompiledPredicateKind::ArgumentCountMax(pred.value.unwrap_or(0)),
                }),
                "const_prefix_matches" => {
                    let p = pred.pattern.as_deref().ok_or("const_prefix_matches without pattern")?;
                    predicates.push(CompiledPredicate {
                        on,
                        kind: CompiledPredicateKind::ConstPrefixMatches(
                            build_regex(p).ok_or("invalid regex")?,
                        ),
                    });
                }
                other => return Err(format!("unknown predicate kind {other}")),
            }
        }
        Ok(CompiledCodeRule {
            rule: rule.clone(),
            pack_version: pack_version.to_string(),
            queries,
            tsx_queries,
            raw_patterns,
            file_path_predicates,
            predicates,
        })
    }

    fn compile_secret_rule(rule: &Rule, pack_version: &str) -> Result<CompiledSecretRule, String> {
        let pattern = rule.pattern.as_deref().ok_or("secret rule without pattern")?;
        let regex = build_regex(pattern).ok_or("invalid secret regex")?;
        Ok(CompiledSecretRule {
            rule: rule.clone(),
            pack_version: pack_version.to_string(),
            regex,
            capture_group: rule.capture_group,
            min_entropy: rule.min_entropy,
        })
    }

    /// Redacts all known secret patterns in `text` (first 4 + •••••••• + last 4;
    /// values shorter than 16 characters are masked completely).
    pub fn redact(&self, text: &str) -> String {
        redact_with(&self.secret_rules, text)
    }

    fn rule_applies_to_file(rule: &CompiledCodeRule, rel_path: &str) -> bool {
        rule.file_path_predicates.iter().all(|re| re.is_match(rel_path))
    }

    fn raw_rules_for(&self, lang: &FileLang) -> Vec<&CompiledCodeRule> {
        let family = match lang {
            FileLang::CSharp | FileLang::Razor => &self.dotnet_rules,
            FileLang::TypeScript | FileLang::Tsx | FileLang::JavaScript => &self.angular_rules,
            _ => return Vec::new(),
        };
        family
            .iter()
            .filter(|r| !r.raw_patterns.is_empty() && r.queries.is_empty())
            .collect()
    }

    fn query_rules_for(&self, lang: &FileLang) -> Vec<&CompiledCodeRule> {
        let family = match lang {
            FileLang::CSharp => &self.dotnet_rules,
            FileLang::TypeScript | FileLang::Tsx | FileLang::JavaScript => &self.angular_rules,
            _ => return Vec::new(),
        };
        family
            .iter()
            .filter(|r| !r.queries.is_empty() && r.raw_patterns.is_empty())
            .collect()
    }

    /// Evaluates the code rules that apply to a file. Never fails: parse errors
    /// simply produce no AST matches.
    pub fn scan_code(&self, lang: &FileLang, rel_path: &str, source: &str) -> Vec<RuleHit<'_>> {
        let mut hits: Vec<RuleHit<'_>> = Vec::new();
        let index = LineIndex::new(source);

        // 1) raw-file regex rules (Razor XSS)
        for rule in self.raw_rules_for(lang) {
            if !Self::rule_applies_to_file(rule, rel_path) {
                continue;
            }
            for pattern in &rule.raw_patterns {
                for m in pattern.find_iter(source) {
                    if m.start() == m.end() {
                        continue;
                    }
                    let (sl, sc) = index.line_col(m.start());
                    let (el, _ec) = index.line_col(m.end().saturating_sub(1));
                    hits.push(RuleHit {
                        rule,
                        start_line: sl,
                        end_line: el.max(sl),
                        start_col: sc,
                        end_col: sc,
                        matched_text: m.as_str().to_string(),
                    });
                }
            }
        }

        // 2) tree-sitter query rules
        let query_rules = self.query_rules_for(lang);
        if query_rules.is_empty() {
            return dedupe_hits(hits);
        }
        let grammar_lang = match lang {
            FileLang::CSharp => csharp_language(),
            FileLang::TypeScript | FileLang::JavaScript => typescript_language(),
            FileLang::Tsx => tsx_language(),
            _ => return dedupe_hits(hits),
        };
        let mut parser = Parser::new();
        if parser.set_language(&grammar_lang).is_err() {
            return dedupe_hits(hits);
        }
        let Some(tree) = parser.parse(source, None) else {
            return dedupe_hits(hits);
        };
        let root = tree.root_node();
        let bytes = source.as_bytes();
        let use_tsx = matches!(lang, FileLang::Tsx);
        for rule in query_rules {
            if !Self::rule_applies_to_file(rule, rel_path) {
                continue;
            }
            let queries = if use_tsx { &rule.tsx_queries } else { &rule.queries };
            for query in queries {
                let mut cursor = QueryCursor::new();
                let mut matches = cursor.matches(query, root, bytes);
                let names = query.capture_names();
                while let Some(m) = matches.next() {
                    let mut captures: HashMap<&str, Node> = HashMap::new();
                    let mut span_start = usize::MAX;
                    let mut span_end = 0usize;
                    let mut node_capture: Option<Node> = None;
                    for cap in m.captures {
                        let Some(raw_name) = names.get(cap.index as usize) else {
                            continue;
                        };
                        // tree-sitter exposes capture names without the leading '@'
                        let name = raw_name.strip_prefix('@').unwrap_or(raw_name);
                        let node = cap.node;
                        if name == "node" {
                            node_capture = Some(node);
                        }
                        captures.entry(name).or_insert(node);
                        span_start = span_start.min(node.start_byte());
                        span_end = span_end.max(node.end_byte());
                    }
                    let target = node_capture.unwrap_or_else(|| {
                        // fall back to the widest capture (already tracked by span)
                        captures.values().next().copied().unwrap_or(root)
                    });
                    if node_capture.is_none() {
                        // recompute span over all captures (target is only a placeholder)
                        span_start = usize::MAX;
                        span_end = 0;
                        for node in captures.values() {
                            span_start = span_start.min(node.start_byte());
                            span_end = span_end.max(node.end_byte());
                        }
                    }
                    if span_start == usize::MAX || span_end <= span_start || span_end > bytes.len() {
                        continue;
                    }
                    if !predicates_hold(rule, &captures, bytes) {
                        continue;
                    }
                    let (sl, sc) = index.line_col(span_start);
                    let (el, ec) = index.line_col(span_end.saturating_sub(1));
                    let text = String::from_utf8_lossy(&bytes[span_start..span_end]).to_string();
                    let _ = target;
                    hits.push(RuleHit {
                        rule,
                        start_line: sl,
                        end_line: el.max(sl),
                        start_col: sc,
                        end_col: ec,
                        matched_text: text,
                    });
                }
            }
        }
        dedupe_hits(hits)
    }

    /// Evaluates all secret rules on a text file. Raw secret values never leave
    /// this function; only the location and a hashed fingerprint are returned.
    pub fn scan_secrets(&self, rel_path: &str, source: &str, low_confidence: bool) -> Vec<SecretHit<'_>> {
        let mut hits: Vec<SecretHit<'_>> = Vec::new();
        let index = LineIndex::new(source);
        let lower = rel_path.to_ascii_lowercase();
        let is_doc = lower.ends_with(".md") || lower.ends_with(".txt") || lower.ends_with(".rst");
        let low_conf = low_confidence || is_doc;
        for rule in &self.secret_rules {
            let mut per_rule = 0usize;
            for caps in rule.regex.captures_iter(source) {
                let Some(m) = caps
                    .get(rule.capture_group as usize)
                    .or_else(|| caps.get(0))
                else {
                    continue;
                };
                if m.start() == m.end() {
                    continue;
                }
                let value = m.as_str();
                if secrets::is_placeholder(value) {
                    continue;
                }
                if let Some(min_entropy) = rule.min_entropy {
                    if secrets::shannon_entropy(value) < min_entropy {
                        continue;
                    }
                }
                let (sl, sc) = index.line_col(m.start());
                let (el, _ec) = index.line_col(m.end().saturating_sub(1));
                let value_sha = sha256_hex(value);
                let fingerprint = sha256_hex(&format!(
                    "secret|{}|{}|{}",
                    rule.rule.id, rel_path, value_sha
                ));
                hits.push(SecretHit {
                    rule,
                    start_line: sl,
                    end_line: el.max(sl),
                    start_col: sc,
                    fingerprint,
                    low_confidence: low_conf,
                });
                per_rule += 1;
                // Bound the number of findings per rule per file (shortcut: avoids runaway output).
                if per_rule >= 50 {
                    break;
                }
            }
        }
        hits.sort_by(|a, b| {
            (a.start_line, a.start_col, &a.rule.rule.id).cmp(&(b.start_line, b.start_col, &b.rule.rule.id))
        });
        hits.dedup_by(|a, b| {
            a.start_line == b.start_line
                && a.start_col == b.start_col
                && a.rule.rule.id == b.rule.rule.id
        });
        hits
    }
}

fn span_contains(a: &RuleHit<'_>, b: &RuleHit<'_>) -> bool {
    let a_start = (a.start_line, a.start_col);
    let a_end = (a.end_line, a.end_col);
    let b_start = (b.start_line, b.start_col);
    let b_end = (b.end_line, b.end_col);
    a_start <= b_start && a_end >= b_end && (a_start != b_start || a_end != b_end)
}

/// Removes exact duplicates and nested duplicates of the same rule (e.g. when a
/// rule's outer query node merely contains an inner match of the same rule on
/// the same line). Sibling matches on one line are kept.
fn dedupe_hits(mut hits: Vec<RuleHit<'_>>) -> Vec<RuleHit<'_>> {
    hits.sort_by(|a, b| {
        (a.rule.rule.id.as_str(), a.start_line, a.start_col, a.end_line, a.end_col).cmp(&(
            b.rule.rule.id.as_str(),
            b.start_line,
            b.start_col,
            b.end_line,
            b.end_col,
        ))
    });
    hits.dedup_by(|a, b| {
        a.rule.rule.id == b.rule.rule.id
            && a.start_line == b.start_line
            && a.start_col == b.start_col
            && a.end_line == b.end_line
    });
    let n = hits.len();
    let mut keep = vec![true; n];
    for i in 0..n {
        for j in 0..n {
            if i != j && hits[i].rule.rule.id == hits[j].rule.rule.id && span_contains(&hits[i], &hits[j]) {
                keep[i] = false;
                break;
            }
        }
    }
    hits.into_iter()
        .zip(keep)
        .filter_map(|(hit, keep)| keep.then_some(hit))
        .collect()
}

fn node_text<'a>(node: Node<'_>, bytes: &'a [u8]) -> &'a str {
    let start = node.start_byte().min(bytes.len());
    let end = node.end_byte().min(bytes.len());
    std::str::from_utf8(&bytes[start..end]).unwrap_or("")
}

fn predicates_hold(
    rule: &CompiledCodeRule,
    captures: &HashMap<&str, Node>,
    bytes: &[u8],
) -> bool {
    for pred in &rule.predicates {
        let key = pred.on.strip_prefix('@').unwrap_or(pred.on.as_str());
        let Some(node) = captures.get(key).copied() else {
            return false;
        };
        let text = node_text(node, bytes);
        let ok = match &pred.kind {
            CompiledPredicateKind::TextMatches(re) => re.is_match(text),
            CompiledPredicateKind::NotTextMatches(re) => !re.is_match(text),
            CompiledPredicateKind::ConstPrefixMatches(re) => re.is_match(text),
            CompiledPredicateKind::ArgumentCountMin(min) => {
                (named_argument_count(node) as i64) >= *min
            }
            CompiledPredicateKind::ArgumentCountMax(max) => {
                (named_argument_count(node) as i64) <= *max
            }
            CompiledPredicateKind::AncestorType { node_type, pattern } => {
                let mut current = node.parent();
                let mut found = false;
                while let Some(parent) = current {
                    if parent.kind() == node_type {
                        match pattern {
                            Some(re) => {
                                if re.is_match(node_text(parent, bytes)) {
                                    found = true;
                                    break;
                                }
                            }
                            None => {
                                found = true;
                                break;
                            }
                        }
                    }
                    current = parent.parent();
                }
                found
            }
            CompiledPredicateKind::NotWithin { pattern, node_type } => {
                // Fails when any (optionally type-filtered) ancestor text matches.
                let mut current = node.parent();
                let mut within = false;
                while let Some(parent) = current {
                    let type_matches = match node_type {
                        Some(kind) => parent.kind() == kind,
                        None => true,
                    };
                    if type_matches && pattern.is_match(node_text(parent, bytes)) {
                        within = true;
                        break;
                    }
                    current = parent.parent();
                }
                !within
            }
        };
        if !ok {
            return false;
        }
    }
    true
}

/// Number of named children of an argument-list-like node.
fn named_argument_count(node: Node<'_>) -> u32 {
    let mut cursor = node.walk();
    let mut count = 0u32;
    for child in node.named_children(&mut cursor) {
        if child.kind() == "comment" {
            continue;
        }
        count += 1;
    }
    count
}

impl RuleEngine {
    /// Builds the deterministic fingerprint for a code finding.
    pub fn code_fingerprint(rule_id: &str, rel_path: &str, matched_text: &str) -> String {
        let normalized = matched_text.split_whitespace().collect::<Vec<_>>().join(" ");
        sha256_hex(&format!("code|{rule_id}|{rel_path}|{normalized}"))
    }
}
