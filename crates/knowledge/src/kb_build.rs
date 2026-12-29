//! Knowledge-base snapshot builder (architecture §6.3 A5): parses the OSV bulk
//! zips (NuGet + npm), CISA KEV JSON and FIRST EPSS API JSON into the bundled
//! `kb.db` format (schema version 2) and validates the result.

use crate::error::KnowledgeError;
use crate::kb::{Kb, KbCounts, KB_SCHEMA_VERSION};
use crate::range::RangeEvent;
use crate::version::compare;
use duyarga_contract::vocab::Severity;
use rusqlite::{params, Connection, OpenFlags};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::Path;

/// Maximum entries accepted in one OSV bulk zip.
pub const MAX_ZIP_ENTRIES: usize = 200_000;
/// Maximum uncompressed size of one zip entry (one OSV JSON record).
pub const MAX_ZIP_ENTRY_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum total uncompressed bytes read from one OSV bulk zip (zip-bomb guard).
pub const MAX_ZIP_TOTAL_UNCOMPRESSED: u64 = 512 * 1024 * 1024;
/// Maximum advisories kept per snapshot.
pub const MAX_ADVISORIES: usize = 250_000;

/// Snapshot `kb.db` DDL, schema version 2. `kbgen` (seed generator) keeps an
/// identical copy because it must build before this crate compiles.
pub const KB_SCHEMA_SQL_V2: &str = r#"
CREATE TABLE kb_meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE advisory (
  osv_id               TEXT NOT NULL,
  ecosystem            TEXT NOT NULL CHECK (ecosystem IN ('NuGet','npm')),
  package              TEXT NOT NULL,
  affected_ranges_json TEXT NOT NULL CHECK (json_valid(affected_ranges_json)),
  aliases_json         TEXT NOT NULL CHECK (json_valid(aliases_json)),
  cve_ids_json         TEXT NOT NULL CHECK (json_valid(cve_ids_json)),
  cwe_ids_json         TEXT NOT NULL CHECK (json_valid(cwe_ids_json)),
  severity             TEXT NOT NULL CHECK (severity IN ('critical','high','medium','low','info','unknown')),
  severity_source      TEXT NOT NULL CHECK (severity_source IN ('cvss_v3','cvss_v4','ghsa_label','unknown')),
  cvss_score           REAL,
  cvss_vector          TEXT,
  fixed_versions_json  TEXT NOT NULL CHECK (json_valid(fixed_versions_json)),
  summary              TEXT NOT NULL,
  published            TEXT,
  withdrawn            TEXT,
  source_url           TEXT,
  PRIMARY KEY (osv_id, ecosystem, package)
);

CREATE TABLE pkg_index (
  ecosystem TEXT NOT NULL,
  package   TEXT NOT NULL,
  osv_id    TEXT NOT NULL,
  PRIMARY KEY (ecosystem, package, osv_id),
  FOREIGN KEY (osv_id, ecosystem, package) REFERENCES advisory(osv_id, ecosystem, package) ON DELETE CASCADE
);

CREATE TABLE kev (
  cve                TEXT PRIMARY KEY,
  date_added         TEXT NOT NULL,
  due_date           TEXT,
  vulnerability_name TEXT
);

CREATE TABLE epss (
  cve        TEXT PRIMARY KEY,
  epss       REAL NOT NULL,
  percentile REAL,
  date       TEXT
);

CREATE INDEX idx_advisory_pkg ON advisory(ecosystem, package);
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KbFormatError {
    pub message: String,
}

impl KbFormatError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl From<KbFormatError> for KnowledgeError {
    fn from(err: KbFormatError) -> Self {
        KnowledgeError::kb(err.message)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdvisoryRecord {
    pub osv_id: String,
    pub ecosystem: String,
    pub package: String,
    pub ranges: Vec<RangeEvent>,
    pub aliases: Vec<String>,
    pub cve_ids: Vec<String>,
    pub cwe_ids: Vec<String>,
    pub severity: Severity,
    pub severity_source: String,
    pub cvss_score: Option<f64>,
    pub cvss_vector: Option<String>,
    pub fixed_versions: Vec<String>,
    pub summary: String,
    pub published: Option<String>,
    pub withdrawn: Option<String>,
    pub source_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KevSeedRow {
    pub cve: String,
    pub date_added: String,
    pub due_date: Option<String>,
    pub vulnerability_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EpssSeedRow {
    pub cve: String,
    pub epss: f64,
    pub percentile: Option<f64>,
    pub date: Option<String>,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn cvss_roundup(input: f64) -> f64 {
    // CVSS v3.1 specification, Appendix A "Roundup".
    let int_input = (input * 100_000.0).round() as i64;
    if int_input % 10_000 == 0 {
        int_input as f64 / 100_000.0
    } else {
        ((int_input as f64 / 10_000.0).floor() + 1.0) / 10.0
    }
}

/// Computes the CVSS v3.0/v3.1 base score from a vector string. Only base
/// metrics are supported (temporal/environmental metrics are ignored); returns
/// `None` for other CVSS versions or malformed vectors.
pub fn cvss_v3_base_score(vector: &str) -> Option<f64> {
    let mut parts = vector.split('/');
    let version = parts.next()?;
    if !(version.eq_ignore_ascii_case("CVSS:3.0") || version.eq_ignore_ascii_case("CVSS:3.1")) {
        return None;
    }
    let (mut av, mut ac, mut pr, mut ui, mut s, mut c, mut i, mut a) = (None, None, None, None, None, None, None, None);
    for metric in parts {
        let (key, value) = metric.split_once(':')?;
        match key {
            "AV" => av = Some(value),
            "AC" => ac = Some(value),
            "PR" => pr = Some(value),
            "UI" => ui = Some(value),
            "S" => s = Some(value),
            "C" => c = Some(value),
            "I" => i = Some(value),
            "A" => a = Some(value),
            _ => {}
        }
    }
    let scope_changed = match s? {
        "U" => false,
        "C" => true,
        _ => return None,
    };
    let av = match av? {
        "N" => 0.85,
        "A" => 0.62,
        "L" => 0.55,
        "P" => 0.2,
        _ => return None,
    };
    let ac = match ac? {
        "L" => 0.77,
        "H" => 0.44,
        _ => return None,
    };
    let pr = match (pr?, scope_changed) {
        ("N", _) => 0.85,
        ("L", false) => 0.62,
        ("L", true) => 0.68,
        ("H", false) => 0.27,
        ("H", true) => 0.5,
        _ => return None,
    };
    let ui = match ui? {
        "N" => 0.85,
        "R" => 0.62,
        _ => return None,
    };
    let cia = |v: &str| -> Option<f64> {
        match v {
            "H" => Some(0.56),
            "L" => Some(0.22),
            "N" => Some(0.0),
            _ => None,
        }
    };
    let (c, i, a) = (cia(c?)?, cia(i?)?, cia(a?)?);
    let iss = 1.0 - ((1.0 - c) * (1.0 - i) * (1.0 - a));
    let impact = if scope_changed {
        7.52 * (iss - 0.029) - 3.25 * (iss - 0.02).powi(15)
    } else {
        6.42 * iss
    };
    let exploitability = 8.22 * av * ac * pr * ui;
    if impact <= 0.0 {
        return Some(0.0);
    }
    let score = if scope_changed {
        (1.08 * (impact + exploitability)).min(10.0)
    } else {
        (impact + exploitability).min(10.0)
    };
    Some(cvss_roundup(score))
}

/// Maps a CVSS base score to the severity bands of architecture §6.3 A4.
pub fn severity_from_score(score: f64) -> Severity {
    if score >= 9.0 {
        Severity::Critical
    } else if score >= 7.0 {
        Severity::High
    } else if score >= 4.0 {
        Severity::Medium
    } else if score > 0.0 {
        Severity::Low
    } else {
        Severity::Info
    }
}

/// Maps a GHSA `database_specific.severity` label to the severity vocabulary.
pub fn severity_from_ghsa_label(label: &str) -> Option<Severity> {
    match label.to_ascii_uppercase().as_str() {
        "CRITICAL" => Some(Severity::Critical),
        "HIGH" => Some(Severity::High),
        "MODERATE" | "MEDIUM" => Some(Severity::Medium),
        "LOW" => Some(Severity::Low),
        _ => None,
    }
}

fn string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn non_empty_str(value: Option<&Value>) -> Option<String> {
    value
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

fn truncated_summary(value: &Value) -> String {
    if let Some(s) = non_empty_str(value.get("summary")) {
        return s;
    }
    if let Some(details) = value.get("details").and_then(|v| v.as_str()) {
        let first_line = details.lines().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("");
        if !first_line.is_empty() {
            return first_line.chars().take(400).collect();
        }
    }
    "(no summary)".to_string()
}

fn parse_ranges(affected: &Value) -> Vec<RangeEvent> {
    let mut events: Vec<RangeEvent> = Vec::new();
    if let Some(ranges) = affected.get("ranges").and_then(|r| r.as_array()) {
        for range in ranges {
            if let Some(list) = range.get("events").and_then(|e| e.as_array()) {
                for ev in list {
                    let event = RangeEvent {
                        introduced: non_empty_str(ev.get("introduced")),
                        fixed: non_empty_str(ev.get("fixed")),
                        last_affected: non_empty_str(ev.get("last_affected")),
                        limit: non_empty_str(ev.get("limit")),
                    };
                    if event.introduced.is_some()
                        || event.fixed.is_some()
                        || event.last_affected.is_some()
                        || event.limit.is_some()
                    {
                        events.push(event);
                    }
                }
            }
        }
    }
    events
}

fn severity_for(record: &Value) -> (Severity, String, Option<f64>, Option<String>) {
    // 1) CVSS v3/v4 numeric score from the vector (v3 computed, v4 recorded without score)
    for sev in record.get("severity").and_then(|s| s.as_array()).into_iter().flatten() {
        let kind = sev.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let score = sev.get("score").and_then(|s| s.as_str()).unwrap_or("");
        if kind == "CVSS_V3" {
            if let Some(computed) = cvss_v3_base_score(score) {
                return (
                    severity_from_score(computed),
                    "cvss_v3".to_string(),
                    Some(computed),
                    Some(score.to_string()),
                );
            }
        }
        if kind == "CVSS_V4" && score.starts_with("CVSS:4") {
            // CVSS v4 base scores are deliberately not computed here (no v4
            // calculator in this build); fall through to the GHSA label while
            // still recording the vector.
            let label = record
                .get("database_specific")
                .and_then(|d| d.get("severity"))
                .and_then(|s| s.as_str());
            if let Some(sev) = label.and_then(severity_from_ghsa_label) {
                return (sev, "ghsa_label".to_string(), None, Some(score.to_string()));
            }
            return (Severity::Unknown, "unknown".to_string(), None, Some(score.to_string()));
        }
    }
    // 2) GHSA label
    let label = record
        .get("database_specific")
        .and_then(|d| d.get("severity"))
        .and_then(|s| s.as_str());
    if let Some(sev) = label.and_then(severity_from_ghsa_label) {
        return (sev, "ghsa_label".to_string(), None, None);
    }
    (Severity::Unknown, "unknown".to_string(), None, None)
}

fn fixed_versions_sorted(ecosystem: &str, events: &[RangeEvent]) -> Vec<String> {
    let mut fixed: Vec<String> = events.iter().filter_map(|e| e.fixed.clone()).collect();
    fixed.sort_by(|a, b| compare(ecosystem, a, b).unwrap_or(Ordering::Equal));
    fixed.dedup();
    fixed
}

/// Parses one OSV bulk zip (`all.zip`) into advisory records for the expected
/// ecosystem (`NuGet` or `npm`). Withdrawn records and records without ranges
/// are skipped. Entry count, per-entry size and total uncompressed size are
/// bounded.
pub fn parse_osv_zip(bytes: &[u8], expected_ecosystem: &str) -> Result<Vec<AdvisoryRecord>, KbFormatError> {
    if !matches!(expected_ecosystem, "NuGet" | "npm") {
        return Err(KbFormatError::new(format!(
            "unsupported ecosystem for OSV bulk: {expected_ecosystem}"
        )));
    }
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor)
        .map_err(|e| KbFormatError::new(format!("OSV bulk is not a valid zip archive: {e}")))?;
    if archive.len() == 0 {
        return Err(KbFormatError::new("OSV bulk zip is empty"));
    }
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(KbFormatError::new(format!(
            "OSV bulk zip has {} entries (limit {MAX_ZIP_ENTRIES})",
            archive.len()
        )));
    }
    let mut out: Vec<AdvisoryRecord> = Vec::new();
    let mut total_uncompressed: u64 = 0;
    let mut buffer: Vec<u8> = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| KbFormatError::new(format!("cannot read OSV zip entry {index}: {e}")))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map(|n| n.to_string())
            .map_err(|e| KbFormatError::new(format!("OSV zip entry {index} has an invalid name: {e}")))?;
        if !name.ends_with(".json") {
            continue;
        }
        let declared = entry.size();
        if declared > MAX_ZIP_ENTRY_BYTES {
            return Err(KbFormatError::new(format!(
                "OSV entry {name} is {declared} bytes (limit {MAX_ZIP_ENTRY_BYTES})"
            )));
        }
        buffer.clear();
        let read = (&mut entry)
            .take(MAX_ZIP_ENTRY_BYTES + 1)
            .read_to_end(&mut buffer)
            .map_err(|e| KbFormatError::new(format!("OSV entry {name} cannot be decompressed: {e}")))?;
        if read as u64 > MAX_ZIP_ENTRY_BYTES {
            return Err(KbFormatError::new(format!(
                "OSV entry {name} exceeds the {MAX_ZIP_ENTRY_BYTES} byte limit"
            )));
        }
        total_uncompressed += read as u64;
        if total_uncompressed > MAX_ZIP_TOTAL_UNCOMPRESSED {
            return Err(KbFormatError::new(format!(
                "OSV bulk zip expands beyond {MAX_ZIP_TOTAL_UNCOMPRESSED} bytes"
            )));
        }
        let record: Value = serde_json::from_slice(&buffer)
            .map_err(|e| KbFormatError::new(format!("OSV entry {name} is not valid JSON: {e}")))?;
        let Some(osv_id) = non_empty_str(record.get("id")) else {
            continue;
        };
        if non_empty_str(record.get("withdrawn")).is_some() {
            continue;
        }
        let aliases = string_array(record.get("aliases"));
        let published = non_empty_str(record.get("published"));
        let summary = truncated_summary(&record);
        let (severity, severity_source, cvss_score, cvss_vector) = severity_for(&record);
        let top_cwes = record
            .get("database_specific")
            .map(|d| string_array(d.get("cwe_ids")))
            .unwrap_or_default();

        let Some(affected_list) = record.get("affected").and_then(|a| a.as_array()) else {
            continue;
        };
        for affected in affected_list {
            let Some(pkg) = affected.get("package") else {
                continue;
            };
            let ecosystem = pkg.get("ecosystem").and_then(|e| e.as_str()).unwrap_or("");
            if !ecosystem.eq_ignore_ascii_case(expected_ecosystem) {
                continue;
            }
            let Some(package) = non_empty_str(pkg.get("name")) else {
                continue;
            };
            let ranges = parse_ranges(affected);
            if ranges.is_empty() {
                continue;
            }
            let mut cve_ids: Vec<String> = Vec::new();
            let mut all_aliases = aliases.clone();
            if osv_id.starts_with("CVE-") && !all_aliases.contains(&osv_id) {
                all_aliases.push(osv_id.clone());
            }
            for alias in &all_aliases {
                if alias.starts_with("CVE-") && !cve_ids.contains(alias) {
                    cve_ids.push(alias.clone());
                }
            }
            let mut cwe_ids = top_cwes.clone();
            if let Some(per_affected) = affected.get("database_specific") {
                for cwe in string_array(per_affected.get("cwe_ids")) {
                    if !cwe_ids.contains(&cwe) {
                        cwe_ids.push(cwe);
                    }
                }
            }
            let fixed_versions = fixed_versions_sorted(ecosystem, &ranges);
            out.push(AdvisoryRecord {
                osv_id: osv_id.clone(),
                ecosystem: expected_ecosystem.to_string(),
                package: package.clone(),
                ranges,
                aliases: all_aliases,
                cve_ids,
                cwe_ids,
                severity,
                severity_source: severity_source.clone(),
                cvss_score,
                cvss_vector: cvss_vector.clone(),
                fixed_versions,
                summary: summary.clone(),
                published: published.clone(),
                withdrawn: None,
                source_url: Some(format!("https://osv.dev/vulnerability/{osv_id}")),
            });
            if out.len() > MAX_ADVISORIES {
                return Err(KbFormatError::new(format!(
                    "snapshot exceeds {MAX_ADVISORIES} advisories"
                )));
            }
        }
    }
    out.sort_by(|a, b| {
        (a.ecosystem.as_str(), a.package.as_str(), a.osv_id.as_str()).cmp(&(
            b.ecosystem.as_str(),
            b.package.as_str(),
            b.osv_id.as_str(),
        ))
    });
    Ok(out)
}

/// Parses the CISA KEV JSON feed (`vulnerabilities[]`).
pub fn parse_kev_json(bytes: &[u8]) -> Result<Vec<KevSeedRow>, KbFormatError> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|e| KbFormatError::new(format!("KEV feed is not valid JSON: {e}")))?;
    if value.get("vulnerabilities").and_then(|v| v.as_array()).is_none() {
        return Err(KbFormatError::new(
            "KEV feed is missing the vulnerabilities[] array",
        ));
    }
    let mut rows = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for entry in value["vulnerabilities"].as_array().into_iter().flatten() {
        let Some(cve) = non_empty_str(entry.get("cveID")) else {
            continue;
        };
        let date_added = non_empty_str(entry.get("dateAdded")).unwrap_or_default();
        if date_added.is_empty() {
            continue;
        }
        if !seen.insert(cve.clone()) {
            continue;
        }
        rows.push(KevSeedRow {
            cve,
            date_added,
            due_date: non_empty_str(entry.get("dueDate")),
            vulnerability_name: non_empty_str(entry.get("vulnerabilityName")),
        });
    }
    rows.sort_by(|a, b| a.cve.cmp(&b.cve));
    Ok(rows)
}

/// Parses a FIRST EPSS API response (`/data/v1/epss?cve=...`).
pub fn parse_epss_api_json(bytes: &[u8]) -> Result<Vec<EpssSeedRow>, KbFormatError> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|e| KbFormatError::new(format!("EPSS API response is not valid JSON: {e}")))?;
    let data = value
        .get("data")
        .and_then(|d| d.as_array())
        .ok_or_else(|| KbFormatError::new("EPSS API response is missing the data[] array"))?;
    let mut rows = Vec::new();
    for entry in data {
        let Some(cve) = non_empty_str(entry.get("cve")) else {
            continue;
        };
        let epss = entry
            .get("epss")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| entry.get("epss").and_then(|v| v.as_f64()));
        let Some(epss) = epss else {
            continue;
        };
        let percentile = entry
            .get("percentile")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| entry.get("percentile").and_then(|v| v.as_f64()));
        rows.push(EpssSeedRow {
            cve,
            epss,
            percentile,
            date: non_empty_str(entry.get("date")),
        });
    }
    rows.sort_by(|a, b| a.cve.cmp(&b.cve));
    rows.dedup_by(|a, b| a.cve == b.cve);
    Ok(rows)
}

/// Content of one snapshot to write into `kb.db`.
pub struct SnapshotContent<'a> {
    pub version: &'a str,
    pub built_at: &'a str,
    pub source_label: &'a str,
    pub ecosystems: Vec<String>,
    pub advisories: &'a [AdvisoryRecord],
    pub kev: &'a [KevSeedRow],
    pub epss: &'a [EpssSeedRow],
    pub sources_json: &'a str,
}

fn counts_json(advisories: usize, kev: usize, epss: usize) -> String {
    serde_json::json!({ "advisories": advisories, "kev": kev, "epss": epss }).to_string()
}

/// Writes `kb.db` (schema v2) for a snapshot. The database is built in place;
/// callers stage it in a temporary directory and swap it in atomically.
pub fn write_kb_db(path: &Path, content: &SnapshotContent<'_>) -> Result<KbCounts, KbFormatError> {
    if path.exists() {
        fs::remove_file(path).map_err(|e| KbFormatError::new(format!("cannot replace {}: {e}", path.display())))?;
    }
    let mut conn = Connection::open(path)
        .map_err(|e| KbFormatError::new(format!("cannot create kb.db: {e}")))?;
    conn.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA foreign_keys=ON;")
        .map_err(|e| KbFormatError::new(e.to_string()))?;
    conn.execute_batch(KB_SCHEMA_SQL_V2)
        .map_err(|e| KbFormatError::new(format!("kb schema failed: {e}")))?;
    let counts = KbCounts {
        advisories: content.advisories.len() as u32,
        kev: content.kev.len() as u32,
        epss: content.epss.len() as u32,
    };
    let counts_str = counts_json(counts.advisories as usize, counts.kev as usize, counts.epss as usize);
    let ecosystems_json = serde_json::to_string(&content.ecosystems)
        .map_err(|e| KbFormatError::new(e.to_string()))?;
    let tx = conn.transaction().map_err(|e| KbFormatError::new(e.to_string()))?;
    {
        let mut insert_advisory = tx
            .prepare(
                "INSERT INTO advisory (osv_id, ecosystem, package, affected_ranges_json, aliases_json, cve_ids_json,
                                       cwe_ids_json, severity, severity_source, cvss_score, cvss_vector,
                                       fixed_versions_json, summary, published, withdrawn, source_url)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            )
            .map_err(|e| KbFormatError::new(e.to_string()))?;
        let mut insert_index = tx
            .prepare("INSERT INTO pkg_index (ecosystem, package, osv_id) VALUES (?1, ?2, ?3)")
            .map_err(|e| KbFormatError::new(e.to_string()))?;
        for adv in content.advisories {
            let ranges_json = serde_json::to_string(&adv.ranges).map_err(|e| KbFormatError::new(e.to_string()))?;
            let aliases_json = serde_json::to_string(&adv.aliases).map_err(|e| KbFormatError::new(e.to_string()))?;
            let cves_json = serde_json::to_string(&adv.cve_ids).map_err(|e| KbFormatError::new(e.to_string()))?;
            let cwes_json = serde_json::to_string(&adv.cwe_ids).map_err(|e| KbFormatError::new(e.to_string()))?;
            let fixed_json = serde_json::to_string(&adv.fixed_versions).map_err(|e| KbFormatError::new(e.to_string()))?;
            insert_advisory
                .execute(params![
                    adv.osv_id,
                    adv.ecosystem,
                    adv.package,
                    ranges_json,
                    aliases_json,
                    cves_json,
                    cwes_json,
                    adv.severity.as_str(),
                    adv.severity_source,
                    adv.cvss_score,
                    adv.cvss_vector,
                    fixed_json,
                    adv.summary,
                    adv.published,
                    adv.withdrawn,
                    adv.source_url,
                ])
                .map_err(|e| KbFormatError::new(format!("advisory insert failed: {e}")))?;
            insert_index
                .execute(params![adv.ecosystem, adv.package, adv.osv_id])
                .map_err(|e| KbFormatError::new(format!("pkg_index insert failed: {e}")))?;
        }
        let mut insert_kev = tx
            .prepare("INSERT OR REPLACE INTO kev (cve, date_added, due_date, vulnerability_name) VALUES (?1, ?2, ?3, ?4)")
            .map_err(|e| KbFormatError::new(e.to_string()))?;
        for row in content.kev {
            insert_kev
                .execute(params![row.cve, row.date_added, row.due_date, row.vulnerability_name])
                .map_err(|e| KbFormatError::new(format!("kev insert failed: {e}")))?;
        }
        let mut insert_epss = tx
            .prepare("INSERT OR REPLACE INTO epss (cve, epss, percentile, date) VALUES (?1, ?2, ?3, ?4)")
            .map_err(|e| KbFormatError::new(e.to_string()))?;
        for row in content.epss {
            insert_epss
                .execute(params![row.cve, row.epss, row.percentile, row.date])
                .map_err(|e| KbFormatError::new(format!("epss insert failed: {e}")))?;
        }
    }
    let meta: Vec<(&str, String)> = vec![
        ("schema_version", KB_SCHEMA_VERSION.to_string()),
        ("version", content.version.to_string()),
        ("built_at", content.built_at.to_string()),
        ("source_label", content.source_label.to_string()),
        ("ecosystems_json", ecosystems_json),
        ("counts_json", counts_str),
        ("sources_json", content.sources_json.to_string()),
    ];
    for (key, value) in &meta {
        tx.execute(
            "INSERT INTO kb_meta (key, value) VALUES (?1, ?2)",
            params![key, value],
        )
        .map_err(|e| KbFormatError::new(format!("kb_meta insert failed: {e}")))?;
    }
    tx.commit().map_err(|e| KbFormatError::new(e.to_string()))?;
    Ok(counts)
}

/// Validates a freshly built `kb.db`: SQLite integrity check, expected counts
/// and a sample lookup through the read-only reader.
pub fn validate_kb_db(path: &Path, expected: &KbCounts) -> Result<(), KbFormatError> {
    {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| KbFormatError::new(format!("built kb.db cannot be opened: {e}")))?;
        let check: String = conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(|e| KbFormatError::new(format!("integrity_check failed: {e}")))?;
        if check != "ok" {
            return Err(KbFormatError::new(format!("kb.db integrity_check returned {check}")));
        }
        let count = |table: &str| -> Result<i64, KbFormatError> {
            conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))
                .map_err(|e| KbFormatError::new(format!("count {table} failed: {e}")))
        };
        if count("advisory")? != expected.advisories as i64 {
            return Err(KbFormatError::new("advisory count does not match the snapshot"));
        }
        if count("kev")? != expected.kev as i64 {
            return Err(KbFormatError::new("kev count does not match the snapshot"));
        }
        if count("epss")? != expected.epss as i64 {
            return Err(KbFormatError::new("epss count does not match the snapshot"));
        }
        let _ = count("pkg_index")?;
    }
    let kb = Kb::open_readonly(path).map_err(|e| KbFormatError::new(format!("built kb.db rejected by reader: {e}")))?;
    let meta = kb.meta();
    if meta.counts != *expected {
        return Err(KbFormatError::new("kb_meta counts do not match the snapshot"));
    }
    // Sample query through the public reader (must not fail on schema issues).
    kb.lookup("nuget", "Newtonsoft.Json")
        .map_err(|e| KbFormatError::new(format!("sample lookup failed: {e}")))?;
    Ok(())
}
