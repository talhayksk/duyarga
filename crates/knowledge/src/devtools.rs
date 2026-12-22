//! Test/dev helpers for the update system: deterministic feed fixtures, signed
//! rule packs for an explicit test key, and an in-memory `FeedFetcher`.
//!
//! Available in this crate's unit tests and, through the `test-fixtures`
//! feature (enabled only by `[dev-dependencies]` of dependent crates), to
//! integration tests. Never compiled into the application binary.

use crate::feeds::*;
use crate::rulepack::{parse_rulepack, RulePack};
use crate::seed::RULE_PACKS;
use crate::signing::{
    sha256_hex, sign_manifest, test_keypair, SignedRulePackManifest, TrustedRuleKey,
    RULE_CHANNEL_SCHEMA,
};
use crate::update::{RuleChannelEntry, RuleChannelManifest};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::sync::Mutex;

/// In-memory `FeedFetcher` for tests: URL → bytes or injected error, with a
/// call log. Unknown URLs return HTTP 404.
#[derive(Default)]
pub struct MemoryFetcher {
    routes: Mutex<BTreeMap<String, Result<Vec<u8>, FetchError>>>,
    calls: Mutex<Vec<FetchRequest>>,
}

impl MemoryFetcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_route(&self, url: &str, bytes: impl Into<Vec<u8>>) {
        self.routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(url.to_string(), Ok(bytes.into()));
    }

    pub fn add_error(&self, url: &str, error: FetchError) {
        self.routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(url.to_string(), Err(error));
    }

    pub fn remove_route(&self, url: &str) {
        self.routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(url);
    }

    pub fn calls(&self) -> Vec<FetchRequest> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn call_count(&self) -> usize {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn reset_calls(&self) {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

impl FeedFetcher for MemoryFetcher {
    fn get(&self, request: &FetchRequest) -> Result<FetchedBytes, FetchError> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(request.clone());
        let routes = self.routes.lock().unwrap_or_else(|e| e.into_inner());
        match routes.get(&request.url) {
            Some(Ok(bytes)) => {
                if bytes.len() as u64 > request.max_bytes {
                    return Err(FetchError::new(
                        FetchErrorKind::TooLarge,
                        "fixture response exceeds max_bytes",
                    ));
                }
                Ok(FetchedBytes {
                    bytes: bytes.clone(),
                    etag: None,
                    last_modified: None,
                })
            }
            Some(Err(err)) => Err(err.clone()),
            None => Err(FetchError::new(
                FetchErrorKind::HttpStatus(404),
                format!("no fixture route for {}", request.url),
            )),
        }
    }
}

/// Builds a zip archive from `(name, bytes)` entries (stored, deterministic).
pub fn zip_bytes(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    for (name, content) in entries {
        writer.start_file(name.as_str(), options).expect("start zip entry");
        writer.write_all(content).expect("write zip entry");
    }
    let cursor = writer.finish().expect("finish zip");
    cursor.into_inner()
}

pub fn nuget_advisory_fixture() -> Value {
    json!({
        "id": "GHSA-5crp-9r3c-p9vr",
        "summary": "Improper Handling of Exceptional Conditions in Newtonsoft.Json",
        "aliases": ["CVE-2024-21907"],
        "published": "2022-06-22T15:08:47Z",
        "severity": [{ "type": "CVSS_V3", "score": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H" }],
        "database_specific": { "severity": "HIGH", "cwe_ids": ["CWE-755"] },
        "affected": [{
            "package": { "name": "Newtonsoft.Json", "ecosystem": "NuGet" },
            "ranges": [{ "type": "ECOSYSTEM", "events": [{ "introduced": "0" }, { "fixed": "13.0.1" }] }]
        }]
    })
}

/// npm fixture: one OSV record that affects two packages (lodash + lodash-es).
pub fn npm_advisory_fixture() -> Value {
    json!({
        "id": "GHSA-p6mc-m468-83gw",
        "summary": "Prototype Pollution in lodash",
        "aliases": ["CVE-2020-8203"],
        "published": "2020-07-15T19:15:48Z",
        "severity": [{ "type": "CVSS_V3", "score": "CVSS:3.1/AV:N/AC:H/PR:N/UI:N/S:U/C:N/I:H/A:H" }],
        "database_specific": { "severity": "HIGH", "cwe_ids": ["CWE-1321", "CWE-770"] },
        "affected": [
            {
                "package": { "name": "lodash", "ecosystem": "npm" },
                "ranges": [{ "type": "SEMVER", "events": [{ "introduced": "3.7.0" }, { "fixed": "4.17.19" }] }]
            },
            {
                "package": { "name": "lodash-es", "ecosystem": "npm" },
                "ranges": [{ "type": "SEMVER", "events": [{ "introduced": "3.7.0" }, { "fixed": "4.17.20" }] }]
            }
        ]
    })
}

pub fn osv_zip_from_records(records: &[Value]) -> Vec<u8> {
    let entries: Vec<(String, Vec<u8>)> = records
        .iter()
        .map(|r| {
            let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("unknown");
            (format!("{id}.json"), serde_json::to_vec(r).expect("record serializes"))
        })
        .collect();
    zip_bytes(&entries)
}

pub fn kev_fixture_json() -> Vec<u8> {
    serde_json::to_vec_pretty(&json!({
        "title": "Test fixture (NOT the real CISA KEV feed)",
        "vulnerabilities": [{
            "cveID": "CVE-2020-8203",
            "vendorProject": "Fixture",
            "product": "lodash",
            "vulnerabilityName": "Test fixture entry (not a real KEV record)",
            "dateAdded": "2024-01-01",
            "dueDate": "2024-01-22"
        }]
    }))
    .expect("kev fixture serializes")
}

pub fn epss_fixture_json() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "status": "OK",
        "data": [
            { "cve": "CVE-2024-21907", "epss": "0.330000000", "percentile": "0.984000000", "date": "2026-12-21" },
            { "cve": "CVE-2020-8203", "epss": "0.060000000", "percentile": "0.930000000", "date": "2026-12-21" }
        ]
    }))
    .expect("epss fixture serializes")
}

pub fn modified_csv_fixture(ecosystem: &str) -> Vec<u8> {
    let id = if ecosystem == "nuget" {
        "GHSA-5crp-9r3c-p9vr"
    } else {
        "GHSA-p6mc-m468-83gw"
    };
    format!("2026-12-21T23:30:05.000000000Z,{id}\n").into_bytes()
}

/// The EPSS API URL the updater builds for the fixture's CVE set.
pub fn epss_fixture_url() -> String {
    format!("{EPSS_API_BASE_URL}?cve=CVE-2020-8203,CVE-2024-21907")
}

pub fn channel_manifest_url(channel_base: &str) -> String {
    format!("{}/manifest.json", channel_base.trim_end_matches('/'))
}

pub fn pack_url(channel_base: &str, pack_id: &str, version: &str) -> String {
    format!(
        "{}/packs/{}-{}.rulepack.json",
        channel_base.trim_end_matches('/'),
        pack_id,
        version
    )
}

/// Re-serializes an embedded seed rule pack with a new version/release date.
pub fn rule_pack_json_with_version(pack_id: &str, version: &str, released_at: &str) -> String {
    let embedded = RULE_PACKS
        .iter()
        .find(|p| p.name == pack_id)
        .expect("seed pack exists");
    let mut value: Value = serde_json::from_str(embedded.json).expect("seed pack JSON");
    value["version"] = json!(version);
    value["released_at"] = json!(released_at);
    let pack: RulePack = parse_rulepack(&serde_json::to_string(&value).unwrap()).expect("modified pack validates");
    let mut out = value;
    out["rules"] = serde_json::to_value(pack.rules).unwrap();
    serde_json::to_string(&out).expect("pack serializes")
}

/// Creates a signed manifest for a pack using the deterministic test key.
pub fn signed_manifest_for(
    signing_key: &ed25519_dalek::SigningKey,
    key_id: &str,
    pack_id: &str,
    version: &str,
    engine_min_version: &str,
    released_at: &str,
    pack_bytes: &[u8],
) -> SignedRulePackManifest {
    let manifest = SignedRulePackManifest {
        key_id: key_id.to_string(),
        pack_id: pack_id.to_string(),
        version: version.to_string(),
        sha256: sha256_hex(pack_bytes),
        engine_min_version: engine_min_version.to_string(),
        released_at: released_at.to_string(),
        signature: String::new(),
    };
    sign_manifest(manifest, signing_key)
}

pub fn channel_manifest_json(entries: &[RuleChannelEntry]) -> Vec<u8> {
    serde_json::to_vec(&RuleChannelManifest {
        schema: RULE_CHANNEL_SCHEMA.to_string(),
        packs: entries.to_vec(),
    })
    .expect("channel manifest serializes")
}

/// Complete deterministic route set for an update from the bundled seed:
/// OSV NuGet/npm zips, KEV, EPSS, modified_id.csv files and a signed rule
/// channel publishing both packs at `pack_version`.
pub struct StandardFeeds {
    pub routes: BTreeMap<String, Vec<u8>>,
    pub trusted_key: TrustedRuleKey,
    pub signing_key: ed25519_dalek::SigningKey,
    pub pack_version: String,
}

impl StandardFeeds {
    pub fn install(&self, fetcher: &MemoryFetcher) {
        for (url, bytes) in &self.routes {
            fetcher.add_route(url, bytes.clone());
        }
    }
}

pub fn standard_feeds(pack_version: &str, channel_base: &str, key_seed: u8) -> StandardFeeds {
    let (signing_key, trusted_key) = test_keypair(key_seed);
    let mut routes: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    routes.insert(OSV_NUGET_ALL_URL.to_string(), osv_zip_from_records(&[nuget_advisory_fixture()]));
    routes.insert(OSV_NPM_ALL_URL.to_string(), osv_zip_from_records(&[npm_advisory_fixture()]));
    routes.insert(OSV_NUGET_MODIFIED_URL.to_string(), modified_csv_fixture("nuget"));
    routes.insert(OSV_NPM_MODIFIED_URL.to_string(), modified_csv_fixture("npm"));
    routes.insert(KEV_URL.to_string(), kev_fixture_json());
    routes.insert(epss_fixture_url(), epss_fixture_json());

    let mut entries = Vec::new();
    for pack_id in ["dotnet_csharp", "angular_ts"] {
        let pack_text = rule_pack_json_with_version(pack_id, pack_version, "2026-12-22");
        let bytes = pack_text.into_bytes();
        let manifest = signed_manifest_for(
            &signing_key,
            &trusted_key.key_id,
            pack_id,
            pack_version,
            "1.0.0",
            "2026-12-22",
            &bytes,
        );
        routes.insert(pack_url(channel_base, pack_id, pack_version), bytes);
        entries.push(RuleChannelEntry {
            manifest,
            path: Some(format!("packs/{pack_id}-{pack_version}.rulepack.json")),
        });
    }
    routes.insert(channel_manifest_url(channel_base), channel_manifest_json(&entries));
    StandardFeeds {
        routes,
        trusted_key,
        signing_key,
        pack_version: pack_version.to_string(),
    }
}
