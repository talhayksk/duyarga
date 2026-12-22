//! Read-only reader for the bundled (or downloaded) `kb.db` snapshot
//! (architecture §6.3 A5). Opens the file read-only; no query can write.

use crate::error::KnowledgeError;
use crate::range::{range_matches, RangeEvent};
use duyarga_contract::vocab::Severity;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

pub const KB_SCHEMA_VERSION: i64 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KbCounts {
    pub advisories: u32,
    pub kev: u32,
    pub epss: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KbMeta {
    pub schema_version: i64,
    pub version: String,
    pub built_at: String,
    pub source_label: String,
    pub ecosystems: Vec<String>,
    pub counts: KbCounts,
    pub sources_json: String,
    pub counts_json: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Advisory {
    pub osv_id: String,
    /// Canonical OSV ecosystem: `NuGet` or `npm`.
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KevEntry {
    pub cve: String,
    pub date_added: String,
    pub due_date: Option<String>,
    pub vulnerability_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EpssEntry {
    pub cve: String,
    pub epss: f64,
    pub percentile: Option<f64>,
    pub date: Option<String>,
}

pub struct Kb {
    conn: Mutex<Connection>,
    meta: KbMeta,
}

/// Canonical OSV ecosystem name for a lowercase dependency ecosystem.
pub fn canonical_ecosystem(ecosystem: &str) -> Option<&'static str> {
    match ecosystem.to_ascii_lowercase().as_str() {
        "nuget" => Some("NuGet"),
        "npm" => Some("npm"),
        _ => None,
    }
}

fn parse_json<T: serde::de::DeserializeOwned>(raw: &str, field: &str) -> Result<T, KnowledgeError> {
    serde_json::from_str(raw).map_err(|e| KnowledgeError::kb(format!("kb.db field {field}: {e}")))
}

impl Kb {
    pub fn open_readonly(path: &Path) -> Result<Kb, KnowledgeError> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| KnowledgeError::kb(format!("cannot open kb.db at {}: {e}", path.display())))?;
        conn.busy_timeout(std::time::Duration::from_millis(2000))
            .map_err(|e| KnowledgeError::kb(e.to_string()))?;

        let map: HashMap<String, String> = {
            let mut stmt = conn
                .prepare("SELECT key, value FROM kb_meta")
                .map_err(|e| KnowledgeError::kb(format!("kb.db has no kb_meta table: {e}")))?;
            let pairs: Vec<(String, String)> = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(|e| KnowledgeError::kb(e.to_string()))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| KnowledgeError::kb(e.to_string()))?;
            pairs.into_iter().collect()
        };
        let get = |key: &str| -> Result<String, KnowledgeError> {
            map.get(key)
                .cloned()
                .ok_or_else(|| KnowledgeError::kb(format!("kb_meta.{key} is missing")))
        };
        let schema_version: i64 = get("schema_version")?
            .parse()
            .map_err(|_| KnowledgeError::kb("kb_meta.schema_version is not an integer"))?;
        if schema_version != KB_SCHEMA_VERSION {
            return Err(KnowledgeError::kb(format!(
                "unsupported kb.db schema_version {schema_version}; expected {KB_SCHEMA_VERSION}"
            )));
        }
        let counts_json = get("counts_json")?;
        let counts: KbCounts = parse_json(&counts_json, "counts_json")?;
        let ecosystems: Vec<String> = parse_json(&get("ecosystems_json")?, "ecosystems_json")?;
        let meta = KbMeta {
            schema_version,
            version: get("version")?,
            built_at: get("built_at")?,
            source_label: get("source_label")?,
            ecosystems,
            counts,
            sources_json: get("sources_json")?,
            counts_json,
        };
        Ok(Kb {
            conn: Mutex::new(conn),
            meta,
        })
    }

    pub fn meta(&self) -> &KbMeta {
        &self.meta
    }

    pub fn version(&self) -> &str {
        &self.meta.version
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Looks up advisories for a package (case-insensitive name match).
    /// Withdrawn advisories are excluded.
    pub fn lookup(&self, ecosystem: &str, package: &str) -> Result<Vec<Advisory>, KnowledgeError> {
        let Some(canonical) = canonical_ecosystem(ecosystem) else {
            return Ok(Vec::new());
        };
        let conn = self.lock();
        let mut stmt = conn
            .prepare(
                "SELECT a.osv_id, a.ecosystem, a.package, a.affected_ranges_json, a.aliases_json, a.cve_ids_json,
                        a.cwe_ids_json, a.severity, a.severity_source, a.cvss_score, a.cvss_vector,
                        a.fixed_versions_json, a.summary, a.published, a.withdrawn, a.source_url
                 FROM pkg_index i JOIN advisory a
                   ON a.osv_id = i.osv_id AND a.ecosystem = i.ecosystem AND a.package = i.package
                 WHERE i.ecosystem = ?1 AND i.package = ?2 COLLATE NOCASE
                   AND (a.withdrawn IS NULL OR a.withdrawn = '')
                 ORDER BY a.osv_id ASC",
            )
            .map_err(|e| KnowledgeError::kb(e.to_string()))?;
        let rows = stmt
            .query_map(params![canonical, package], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, Option<f64>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    row.get::<_, String>(11)?,
                    row.get::<_, String>(12)?,
                    row.get::<_, Option<String>>(13)?,
                    row.get::<_, Option<String>>(14)?,
                    row.get::<_, Option<String>>(15)?,
                ))
            })
            .map_err(|e| KnowledgeError::kb(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let r = row.map_err(|e| KnowledgeError::kb(e.to_string()))?;
            let severity: Severity = r
                .7
                .parse()
                .map_err(|e| KnowledgeError::kb(format!("advisory {}: {e}", r.0)))?;
            out.push(Advisory {
                osv_id: r.0,
                ecosystem: r.1,
                package: r.2,
                ranges: parse_json(&r.3, "affected_ranges_json")?,
                aliases: parse_json(&r.4, "aliases_json")?,
                cve_ids: parse_json(&r.5, "cve_ids_json")?,
                cwe_ids: parse_json(&r.6, "cwe_ids_json")?,
                severity,
                severity_source: r.8,
                cvss_score: r.9,
                cvss_vector: r.10,
                fixed_versions: parse_json(&r.11, "fixed_versions_json")?,
                summary: r.12,
                published: r.13,
                withdrawn: r.14,
                source_url: r.15,
            });
        }
        Ok(out)
    }

    /// True when `version` falls inside one of the advisory's affected ranges.
    pub fn advisory_affects(advisory: &Advisory, version: &str) -> bool {
        range_matches(&advisory.ecosystem, version, &advisory.ranges)
    }

    pub fn kev(&self, cve: &str) -> Result<Option<KevEntry>, KnowledgeError> {
        let conn = self.lock();
        let row = conn
            .query_row(
                "SELECT cve, date_added, due_date, vulnerability_name FROM kev WHERE cve = ?1",
                params![cve],
                |row| {
                    Ok(KevEntry {
                        cve: row.get(0)?,
                        date_added: row.get(1)?,
                        due_date: row.get(2)?,
                        vulnerability_name: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(|e| KnowledgeError::kb(e.to_string()))?;
        Ok(row)
    }

    pub fn epss(&self, cve: &str) -> Result<Option<EpssEntry>, KnowledgeError> {
        let conn = self.lock();
        let row = conn
            .query_row(
                "SELECT cve, epss, percentile, date FROM epss WHERE cve = ?1",
                params![cve],
                |row| {
                    Ok(EpssEntry {
                        cve: row.get(0)?,
                        epss: row.get(1)?,
                        percentile: row.get(2)?,
                        date: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(|e| KnowledgeError::kb(e.to_string()))?;
        Ok(row)
    }
}
