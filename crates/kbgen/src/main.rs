//! Reproducible generator for the bundled seed knowledge base (`kb/seed/kb.db`)
//! and its manifest (`kb/seed/manifest.json`).
//!
//! Input: hand-curated, verified source files under `kb/seed/sources/`:
//!   - advisories.json : advisories (OSV schema subset; verified via api.osv.dev)
//!   - kev.json        : CISA KEV entries (may be empty -> KEV lookups return NULL/unknown)
//!   - epss.json       : FIRST EPSS scores (verified via api.first.org)
//!
//! Output layout equals the `kb.db` snapshot format of architecture §6.3 A5 so
//! that a downloaded snapshot and the bundled seed share one reader.
//!
//! Usage (from the repository root): `cargo run -p kbgen` or `cargo run -p kbgen -- <seed_dir>`

use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

const KB_VERSION: &str = "2026.12.21";
const KB_BUILT_AT: &str = "2026-12-21T15:00:00.000Z";
const KB_SCHEMA_VERSION: i64 = 2;

#[derive(Debug, Deserialize)]
struct AdvisorySource {
    osv_id: String,
    ecosystem: String,
    package: String,
    ranges: Value,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    cve_ids: Vec<String>,
    #[serde(default)]
    cwe_ids: Vec<String>,
    severity: String,
    severity_source: String,
    cvss_score: Option<f64>,
    cvss_vector: Option<String>,
    #[serde(default)]
    fixed_versions: Vec<String>,
    summary: String,
    published: Option<String>,
    withdrawn: Option<String>,
    source_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AdvisoryFile {
    advisories: Vec<AdvisorySource>,
}

#[derive(Debug, Deserialize)]
struct KevSource {
    cve: String,
    date_added: String,
    due_date: Option<String>,
    vulnerability_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct KevFile {
    entries: Vec<KevSource>,
}

#[derive(Debug, Deserialize)]
struct EpssSource {
    cve: String,
    epss: f64,
    percentile: Option<f64>,
    date: Option<String>,
}

#[derive(Debug, Deserialize)]
struct EpssFile {
    scores: Vec<EpssSource>,
}

const SCHEMA_SQL: &str = r#"
CREATE TABLE kb_meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

-- Schema version 2: an OSV record can affect several packages in one
-- ecosystem (e.g. lodash and lodash-es), so the advisory key is the triple.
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

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> T {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("invalid JSON in {}: {e}", path.display()))
}

fn main() {
    let seed_dir: PathBuf = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("kb/seed"));
    let sources_dir = seed_dir.join("sources");
    let advisories: AdvisoryFile = read_json(&sources_dir.join("advisories.json"));
    let kev: KevFile = read_json(&sources_dir.join("kev.json"));
    let epss: EpssFile = read_json(&sources_dir.join("epss.json"));

    let db_path = seed_dir.join("kb.db");
    if db_path.exists() {
        fs::remove_file(&db_path).expect("remove old kb.db");
    }
    let mut conn = Connection::open(&db_path).expect("open kb.db");
    conn.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA foreign_keys=ON;")
        .expect("pragmas");
    conn.execute_batch(SCHEMA_SQL).expect("schema");

    // deterministic order: sorted by (ecosystem, package, osv_id)
    let mut advs = advisories.advisories;
    advs.sort_by(|a, b| {
        (a.ecosystem.as_str(), a.package.as_str(), a.osv_id.as_str()).cmp(&(
            b.ecosystem.as_str(),
            b.package.as_str(),
            b.osv_id.as_str(),
        ))
    });

    let tx = conn.transaction().expect("begin");
    for a in &advs {
        tx.execute(
            "INSERT INTO advisory (osv_id, ecosystem, package, affected_ranges_json, aliases_json, cve_ids_json,
                                   cwe_ids_json, severity, severity_source, cvss_score, cvss_vector,
                                   fixed_versions_json, summary, published, withdrawn, source_url)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                a.osv_id,
                a.ecosystem,
                a.package,
                serde_json::to_string(&a.ranges).unwrap(),
                serde_json::to_string(&a.aliases).unwrap(),
                serde_json::to_string(&a.cve_ids).unwrap(),
                serde_json::to_string(&a.cwe_ids).unwrap(),
                a.severity,
                a.severity_source,
                a.cvss_score,
                a.cvss_vector,
                serde_json::to_string(&a.fixed_versions).unwrap(),
                a.summary,
                a.published,
                a.withdrawn,
                a.source_url,
            ],
        )
        .expect("insert advisory");
        tx.execute(
            "INSERT INTO pkg_index (ecosystem, package, osv_id) VALUES (?1, ?2, ?3)",
            params![a.ecosystem, a.package, a.osv_id],
        )
        .expect("insert pkg_index");
    }
    let mut kev_entries = kev.entries;
    kev_entries.sort_by(|a, b| a.cve.cmp(&b.cve));
    for k in &kev_entries {
        tx.execute(
            "INSERT INTO kev (cve, date_added, due_date, vulnerability_name) VALUES (?1, ?2, ?3, ?4)",
            params![k.cve, k.date_added, k.due_date, k.vulnerability_name],
        )
        .expect("insert kev");
    }
    let mut epss_scores = epss.scores;
    epss_scores.sort_by(|a, b| a.cve.cmp(&b.cve));
    for e in &epss_scores {
        tx.execute(
            "INSERT INTO epss (cve, epss, percentile, date) VALUES (?1, ?2, ?3, ?4)",
            params![e.cve, e.epss, e.percentile, e.date],
        )
        .expect("insert epss");
    }

    let counts = json!({
        "advisories": advs.len(),
        "kev": kev_entries.len(),
        "epss": epss_scores.len(),
    });
    let ecosystems = json!(["NuGet", "npm"]);
    let sources = json!([
        {
            "name": "OSV / GitHub Advisory Database (subset, verified via api.osv.dev)",
            "url": "https://api.osv.dev/v1/vulns/",
            "licence": "CC-BY-4.0 (GHSA records)",
            "fetched_at": "2026-12-21"
        },
        {
            "name": "FIRST EPSS API",
            "url": "https://api.first.org/data/v1/epss",
            "licence": "FIRST EPSS (public data, attribution required)",
            "fetched_at": "2026-12-21"
        },
        {
            "name": "CISA KEV",
            "url": "https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json",
            "licence": "CC0",
            "fetched_at": null
        }
    ]);
    let meta: Vec<(&str, String)> = vec![
        ("schema_version", KB_SCHEMA_VERSION.to_string()),
        ("version", KB_VERSION.to_string()),
        ("built_at", KB_BUILT_AT.to_string()),
        ("source_label", "OSV/GHSA (NuGet, npm) + FIRST EPSS — gömülü başlangıç".to_string()),
        ("ecosystems_json", ecosystems.to_string()),
        ("counts_json", counts.to_string()),
        ("sources_json", sources.to_string()),
    ];
    for (k, v) in &meta {
        tx.execute(
            "INSERT INTO kb_meta (key, value) VALUES (?1, ?2)",
            params![k, v],
        )
        .expect("insert kb_meta");
    }
    tx.commit().expect("commit");
    drop(conn);

    let db_bytes = fs::read(&db_path).expect("read kb.db");
    let manifest = json!({
        "schema": "duyarga.kbseed/v1",
        "version": KB_VERSION,
        "built_at": KB_BUILT_AT,
        "kb_schema_version": KB_SCHEMA_VERSION,
        "generated_by": "crates/kbgen (cargo run -p kbgen)",
        "counts": counts,
        "ecosystems": ecosystems,
        "sources": sources,
        "files": [{
            "path": "kb.db",
            "sha256": sha256_hex(&db_bytes),
            "bytes": db_bytes.len(),
        }]
    });
    fs::write(
        seed_dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap() + "\n",
    )
    .expect("write manifest");

    println!(
        "kbgen: wrote {} ({} bytes, sha256 {}) — advisories={} kev={} epss={}",
        db_path.display(),
        db_bytes.len(),
        sha256_hex(&db_bytes),
        advs.len(),
        kev_entries.len(),
        epss_scores.len()
    );
}
