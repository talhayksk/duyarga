//! Unit tests for the knowledge crate internals added in round 2 (#05):
//! signing, snapshot builder, feed fetching rules, update planning and the
//! automatic-update schedule.

use crate::devtools::*;
use crate::feeds::*;
use crate::kb::{Kb, KbCounts, KB_SCHEMA_VERSION};
use crate::kb_build::*;
use crate::rulepack::{parse_rulepack, RulePack};
use crate::schedule::*;
use crate::signing::*;
use crate::update::*;
use chrono::{Duration, TimeZone, Utc};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-knowledge-unit-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const CHANNEL: &str = "https://rules.duyarga.invalid/v1";

// ---------------------------------------------------------------------------
// signing
// ---------------------------------------------------------------------------

fn signed_fixture(seed: u8) -> (SignedRulePackManifest, Vec<u8>, TrustedRuleKey) {
    let (signing, trusted) = test_keypair(seed);
    let pack_text = rule_pack_json_with_version("dotnet_csharp", "2026.12.3", "2026-12-22");
    let bytes = pack_text.into_bytes();
    let manifest = signed_manifest_for(
        &signing,
        &trusted.key_id,
        "dotnet_csharp",
        "2026.12.3",
        "1.0.0",
        "2026-12-22",
        &bytes,
    );
    (manifest, bytes, trusted)
}

#[test]
fn signature_verifies_and_detects_tampering() {
    let (manifest, bytes, trusted) = signed_fixture(7);
    let verified = verify_rule_pack(&bytes, &manifest, &[trusted.clone()]).unwrap();
    assert_eq!(verified.pack_id, "dotnet_csharp");
    assert_eq!(verified.version, "2026.12.3");
    assert_eq!(verified.key_id, trusted.key_id);
    assert_eq!(verified.sha256, manifest.sha256);

    // canonical bytes: sorted keys, compact, only the five signed fields
    let canonical = String::from_utf8(manifest.canonical_bytes()).unwrap();
    assert!(canonical.starts_with(r#"{"engine_min_version":"1.0.0","pack_id":"dotnet_csharp","released_at":"2026-12-22","sha256":""#));
    assert!(canonical.ends_with(r#"","version":"2026.12.3"}"#));
    assert!(!canonical.contains("signature"));
    assert!(!canonical.contains("key_id"));

    // tampered pack bytes -> hash mismatch
    let mut tampered_bytes = bytes.clone();
    tampered_bytes.push(b' ');
    let err = verify_rule_pack(&tampered_bytes, &manifest, &[trusted.clone()]).unwrap_err();
    assert_eq!(err.kind, SignatureErrorKind::HashMismatch);

    // tampered manifest version -> signature does not verify
    let mut tampered_manifest = manifest.clone();
    tampered_manifest.version = "2026.12.9".into();
    let err = verify_rule_pack(&bytes, &tampered_manifest, &[trusted.clone()]).unwrap_err();
    assert_eq!(err.kind, SignatureErrorKind::BadSignature);

    // tampered signature text -> bad signature
    let mut bad_sig = manifest.clone();
    bad_sig.signature = "A".repeat(86);
    let err = verify_rule_pack(&bytes, &bad_sig, &[trusted.clone()]).unwrap_err();
    assert_eq!(err.kind, SignatureErrorKind::BadSignature);

    // malformed signature encoding
    let mut bad_enc = manifest.clone();
    bad_enc.signature = "not base64 !!!".into();
    let err = verify_rule_pack(&bytes, &bad_enc, &[trusted.clone()]).unwrap_err();
    assert_eq!(err.kind, SignatureErrorKind::BadSignatureEncoding);

    // unknown key id
    let mut unknown_key = manifest.clone();
    unknown_key.key_id = "someone-else".into();
    let err = verify_rule_pack(&bytes, &unknown_key, &[trusted.clone()]).unwrap_err();
    assert_eq!(err.kind, SignatureErrorKind::UnknownKey);

    // a different test key does not verify the signature
    let (_, other_trusted) = test_keypair(8);
    let err = verify_rule_pack(&bytes, &manifest, &[other_trusted]).unwrap_err();
    assert_eq!(err.kind, SignatureErrorKind::UnknownKey);
}

#[test]
fn embedded_default_key_is_well_formed_and_does_not_trust_test_keys() {
    let default_keys = default_trusted_keys();
    assert_eq!(default_keys.len(), 1);
    assert_eq!(default_keys[0].key_id, "duyarga-rules-dev-2026");
    assert!(ed25519_dalek::VerifyingKey::from_bytes(&default_keys[0].public_key).is_ok());

    let (manifest, bytes, _) = signed_fixture(9);
    let err = verify_rule_pack(&bytes, &manifest, &default_keys).unwrap_err();
    assert_eq!(err.kind, SignatureErrorKind::UnknownKey, "test keys are never trusted by default");
}

// ---------------------------------------------------------------------------
// CVSS + severity mapping
// ---------------------------------------------------------------------------

#[test]
fn cvss_v3_base_scores_match_known_vectors() {
    // verified via OSV for this project's seed advisories
    assert_eq!(cvss_v3_base_score("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H"), Some(7.5));
    assert_eq!(cvss_v3_base_score("CVSS:3.1/AV:N/AC:H/PR:N/UI:N/S:U/C:N/I:H/A:H"), Some(7.4));
    // textbook 9.8 (AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H)
    assert_eq!(cvss_v3_base_score("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H"), Some(9.8));
    // scope changed: AV:N/AC:L/PR:L/UI:N/S:C/C:H/I:H/A:H = 9.9
    assert_eq!(cvss_v3_base_score("CVSS:3.1/AV:N/AC:L/PR:L/UI:N/S:C/C:H/I:H/A:H"), Some(9.9));
    // zero impact
    assert_eq!(cvss_v3_base_score("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:N"), Some(0.0));
    // v3.0 accepted, temporal metrics ignored
    assert_eq!(
        cvss_v3_base_score("CVSS:3.0/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H/E:P/RL:O"),
        Some(7.5)
    );
    // v4 / malformed / unknown metrics -> None (caller falls back to the GHSA label)
    assert_eq!(cvss_v3_base_score("CVSS:4.0/AV:N/AC:L/AT:N/PR:N/UI:N/VC:H/VI:H/VA:H/SC:N/SI:N/SA:N"), None);
    assert_eq!(cvss_v3_base_score("CVSS:3.1/AV:X/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H"), None);
    assert_eq!(cvss_v3_base_score("nonsense"), None);
}

#[test]
fn severity_bands_and_ghsa_labels() {
    assert_eq!(severity_from_score(9.0), duyarga_contract::vocab::Severity::Critical);
    assert_eq!(severity_from_score(8.9), duyarga_contract::vocab::Severity::High);
    assert_eq!(severity_from_score(7.0), duyarga_contract::vocab::Severity::High);
    assert_eq!(severity_from_score(6.9), duyarga_contract::vocab::Severity::Medium);
    assert_eq!(severity_from_score(4.0), duyarga_contract::vocab::Severity::Medium);
    assert_eq!(severity_from_score(3.9), duyarga_contract::vocab::Severity::Low);
    assert_eq!(severity_from_score(0.1), duyarga_contract::vocab::Severity::Low);
    assert_eq!(severity_from_score(0.0), duyarga_contract::vocab::Severity::Info);
    assert_eq!(severity_from_ghsa_label("CRITICAL"), Some(duyarga_contract::vocab::Severity::Critical));
    assert_eq!(severity_from_ghsa_label("MODERATE"), Some(duyarga_contract::vocab::Severity::Medium));
    assert_eq!(severity_from_ghsa_label("HIGH"), Some(duyarga_contract::vocab::Severity::High));
    assert_eq!(severity_from_ghsa_label("weird"), None);
}

// ---------------------------------------------------------------------------
// OSV / KEV / EPSS parsing
// ---------------------------------------------------------------------------

#[test]
fn osv_zip_parsing_handles_multi_package_and_skips_noise() {
    let withdrawn = json!({
        "id": "GHSA-withdrawn",
        "summary": "withdrawn record",
        "withdrawn": "2025-01-01T00:00:00Z",
        "affected": [{ "package": { "name": "lodash", "ecosystem": "npm" },
                       "ranges": [{ "type": "SEMVER", "events": [{ "introduced": "0" }, { "fixed": "1.0.0" }] }] }]
    });
    let other_ecosystem = json!({
        "id": "GHSA-other-eco",
        "summary": "different ecosystem",
        "affected": [{ "package": { "name": "Serilog", "ecosystem": "NuGet" },
                       "ranges": [{ "type": "ECOSYSTEM", "events": [{ "introduced": "0" }, { "fixed": "1.0.0" }] }] }]
    });
    let zip = osv_zip_from_records(&[npm_advisory_fixture(), withdrawn, other_ecosystem]);
    let records = parse_osv_zip(&zip, "npm").unwrap();
    // one OSV record with two affected npm packages -> two advisory rows
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].osv_id, "GHSA-p6mc-m468-83gw");
    assert_eq!(records[0].package, "lodash");
    assert_eq!(records[0].fixed_versions, vec!["4.17.19".to_string()]);
    assert_eq!(records[0].severity, duyarga_contract::vocab::Severity::High);
    assert_eq!(records[0].severity_source, "cvss_v3");
    assert_eq!(records[0].cvss_score, Some(7.4));
    assert_eq!(records[0].cwe_ids, vec!["CWE-1321".to_string(), "CWE-770".to_string()]);
    assert_eq!(records[0].cve_ids, vec!["CVE-2020-8203".to_string()]);
    assert_eq!(records[1].package, "lodash-es");
    assert_eq!(records[1].fixed_versions, vec!["4.17.20".to_string()]);

    // NuGet parse of the same zip ignores the npm record and withdrawn record
    let nuget_records = parse_osv_zip(&zip, "NuGet").unwrap();
    assert_eq!(nuget_records.len(), 1);
    assert_eq!(nuget_records[0].package, "Serilog");
    let nuget_zip = osv_zip_from_records(&[nuget_advisory_fixture()]);
    let records = parse_osv_zip(&nuget_zip, "NuGet").unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].package, "Newtonsoft.Json");
    assert_eq!(records[0].cvss_score, Some(7.5));
    assert_eq!(records[0].source_url.as_deref(), Some("https://osv.dev/vulnerability/GHSA-5crp-9r3c-p9vr"));
}

#[test]
fn osv_zip_rejects_broken_or_oversized_inputs() {
    let err = parse_osv_zip(b"not a zip", "npm").unwrap_err();
    assert!(err.message.contains("not a valid zip"));
    let empty = zip_bytes(&[]);
    let err = parse_osv_zip(&empty, "npm").unwrap_err();
    assert!(err.message.contains("empty"));

    // corrupt JSON inside a zip entry
    let bad_json = zip_bytes(&[("GHSA-x.json".to_string(), b"{ not json".to_vec())]);
    assert!(parse_osv_zip(&bad_json, "npm").unwrap_err().message.contains("not valid JSON"));

    // one entry larger than MAX_ZIP_ENTRY_BYTES
    let huge = vec![b' '; MAX_ZIP_ENTRY_BYTES as usize + 10];
    let zip = zip_bytes(&[("GHSA-big.json".to_string(), huge)]);
    let err = parse_osv_zip(&zip, "npm").unwrap_err();
    assert!(err.message.contains("limit") || err.message.contains("exceeds"));
}

#[test]
fn kev_and_epss_parsing_validate_shape() {
    let kev = parse_kev_json(&kev_fixture_json()).unwrap();
    assert_eq!(kev.len(), 1);
    assert_eq!(kev[0].cve, "CVE-2020-8203");
    assert_eq!(kev[0].date_added, "2024-01-01");
    assert_eq!(kev[0].due_date.as_deref(), Some("2024-01-22"));
    assert!(parse_kev_json(b"{}").is_err(), "missing vulnerabilities[] must be rejected");
    assert!(parse_kev_json(b"not json").is_err());

    let epss = parse_epss_api_json(&epss_fixture_json()).unwrap();
    assert_eq!(epss.len(), 2);
    assert_eq!(epss[1].cve, "CVE-2024-21907");
    assert!((epss[1].epss - 0.33).abs() < 1e-12);
    assert!((epss[1].percentile.unwrap() - 0.984).abs() < 1e-12);
    assert!(parse_epss_api_json(b"{\"status\":\"OK\"}").is_err());
}

// ---------------------------------------------------------------------------
// feeds / allowlist
// ---------------------------------------------------------------------------

#[test]
fn host_allowlist_and_checked_get_block_unlisted_urls() {
    assert!(url_allowed(OSV_NUGET_ALL_URL, CHANNEL));
    assert!(url_allowed(KEV_URL, CHANNEL));
    assert!(url_allowed(&format!("{EPSS_API_BASE_URL}?cve=CVE-2020-8203"), CHANNEL));
    assert!(url_allowed(&channel_manifest_url(CHANNEL), CHANNEL));
    assert!(!url_allowed("http://storage.googleapis.com/osv-vulnerabilities/NuGet/all.zip", CHANNEL));
    assert!(!url_allowed("https://evil.example.com/osv.zip", CHANNEL));
    assert!(!url_allowed("https://api.github.com/repos/x", CHANNEL));
    assert!(!url_allowed("file:///C:/secrets.json", CHANNEL));
    assert_eq!(host_of("https://www.cisa.gov:443/feeds/kev.json"), Some("www.cisa.gov".to_string()));

    let fetcher = MemoryFetcher::new();
    fetcher.add_route("https://evil.example.com/x", b"data".to_vec());
    let err = checked_get(&fetcher, "https://evil.example.com/x", 1024, CHANNEL).unwrap_err();
    assert_eq!(err.kind, FetchErrorKind::BlockedHost);
    assert_eq!(fetcher.call_count(), 0, "blocked URLs never reach the fetcher");
}

// ---------------------------------------------------------------------------
// update flow (fixture feeds through the injected fetcher)
// ---------------------------------------------------------------------------

#[test]
fn download_feeds_builds_and_validates_a_snapshot() {
    let feeds = standard_feeds("2026.12.3", CHANNEL, 11);
    let fetcher = MemoryFetcher::new();
    feeds.install(&fetcher);
    let parsed = download_feeds(&fetcher, CHANNEL, "2026-12-22T09:30:00.000Z").unwrap();
    assert_eq!(parsed.advisories.len(), 3, "1 NuGet + lodash + lodash-es");
    assert_eq!(parsed.kev.len(), 1);
    assert_eq!(parsed.epss.len(), 2);
    assert_eq!(parsed.sources.len(), 6);
    assert_eq!(parsed.check_hashes.len(), 3);
    assert!(parsed.check_hashes.contains_key(OSV_NUGET_MODIFIED_URL));
    assert!(parsed.check_hashes.contains_key(OSV_NPM_MODIFIED_URL));
    assert!(parsed.check_hashes.contains_key(KEV_URL));
    // every request was a GET with a size limit and an allowlisted URL
    let calls = fetcher.calls();
    assert!(calls.len() >= 6);
    assert!(calls.iter().all(|c| c.max_bytes > 0 && url_allowed(&c.url, CHANNEL)));

    let dir = temp_dir("snapshot");
    let staging = dir.join("2026.12.22.staging");
    let staged = stage_snapshot(&staging, "2026.12.22", "2026-12-22T09:30:00.000Z", &parsed).unwrap();
    assert_eq!(staged.manifest.schema, "duyarga.kbsnapshot/v1");
    assert_eq!(staged.manifest.version, "2026.12.22");
    assert_eq!(staged.manifest.kb_schema_version, KB_SCHEMA_VERSION);
    assert_eq!(staged.manifest.counts, KbCounts { advisories: 3, kev: 1, epss: 2 });
    assert_eq!(staged.manifest.files.len(), 1);
    assert_eq!(staged.manifest.files[0].path, "kb.db");
    assert_eq!(staged.manifest.files[0].bytes, std::fs::metadata(staging.join("kb.db")).unwrap().len());
    assert!(staging.join("manifest.json").exists());
    assert!(staged.manifest_json.contains("\"schema\": \"duyarga.kbsnapshot/v1\""));

    // the built snapshot opens with the read-only reader and answers lookups
    let kb = Kb::open_readonly(&staging.join("kb.db")).unwrap();
    assert_eq!(kb.version(), "2026.12.22");
    assert_eq!(kb.meta().source_label, DOWNLOADED_SOURCE_LABEL);
    let newtonsoft = kb.lookup("nuget", "newtonsoft.json").unwrap();
    assert_eq!(newtonsoft.len(), 1);
    assert_eq!(newtonsoft[0].cvss_score, Some(7.5));
    assert!(Kb::advisory_affects(&newtonsoft[0], "12.0.3"));
    assert!(!Kb::advisory_affects(&newtonsoft[0], "13.0.1"));

    let lodash = kb.lookup("npm", "lodash").unwrap();
    assert_eq!(lodash.len(), 1);
    assert_eq!(lodash[0].fixed_versions, vec!["4.17.19".to_string()]);
    let lodash_es = kb.lookup("npm", "lodash-es").unwrap();
    assert_eq!(lodash_es.len(), 1, "second package of the same OSV record is indexed");
    assert_eq!(lodash_es[0].fixed_versions, vec!["4.17.20".to_string()]);
    assert!(Kb::advisory_affects(&lodash_es[0], "4.17.19"));
    assert!(!Kb::advisory_affects(&lodash_es[0], "4.17.20"));

    // KEV/EPSS from the downloaded feeds
    let kev = kb.kev("CVE-2020-8203").unwrap().expect("fixture KEV entry");
    assert_eq!(kev.due_date.as_deref(), Some("2024-01-22"));
    let epss = kb.epss("CVE-2024-21907").unwrap().expect("fixture EPSS row");
    assert!((epss.epss - 0.33).abs() < 1e-12);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn download_feeds_maps_transport_and_format_failures() {
    let feeds = standard_feeds("2026.12.3", CHANNEL, 11);
    let fetcher = MemoryFetcher::new();
    feeds.install(&fetcher);
    fetcher.add_error(OSV_NPM_ALL_URL, FetchError::new(FetchErrorKind::Offline, "offline (test)"));
    let err = download_feeds(&fetcher, CHANNEL, "t").err().unwrap();
    assert_eq!(err.kind, UpdateErrorKind::Offline);
    assert_eq!(err.source, "osv_npm");

    let fetcher = MemoryFetcher::new();
    feeds.install(&fetcher);
    fetcher.add_error(KEV_URL, FetchError::new(FetchErrorKind::HttpStatus(503), "503"));
    let err = download_feeds(&fetcher, CHANNEL, "t").err().unwrap();
    assert_eq!(err.kind, UpdateErrorKind::HttpStatus(503));
    assert_eq!(err.source, "kev");

    let fetcher = MemoryFetcher::new();
    feeds.install(&fetcher);
    fetcher.add_route(OSV_NUGET_ALL_URL, b"this is not a zip".to_vec());
    let err = download_feeds(&fetcher, CHANNEL, "t").err().unwrap();
    assert_eq!(err.kind, UpdateErrorKind::BadFormat);
    assert_eq!(err.source, "osv_nuget");

    let fetcher = MemoryFetcher::new();
    feeds.install(&fetcher);
    fetcher.add_route(KEV_URL, b"{\"vulnerabilities\": 5}".to_vec());
    let err = download_feeds(&fetcher, CHANNEL, "t").err().unwrap();
    assert_eq!(err.kind, UpdateErrorKind::BadFormat);
}

#[test]
fn channel_packs_verify_signature_hash_and_format() {
    let feeds = standard_feeds("2026.12.3", CHANNEL, 11);
    let fetcher = MemoryFetcher::new();
    feeds.install(&fetcher);
    let packs = download_channel_packs(&fetcher, CHANNEL, &[feeds.trusted_key.clone()]).unwrap();
    assert_eq!(packs.len(), 2);
    let ids: Vec<&str> = packs.iter().map(|p| p.manifest.pack_id.as_str()).collect();
    assert_eq!(ids, vec!["dotnet_csharp", "angular_ts"]);
    assert!(packs.iter().all(|p| p.pack.version == "2026.12.3"));

    // tampered pack file -> hash mismatch -> RULE_PACK_BAD_SIGNATURE
    let fetcher = MemoryFetcher::new();
    feeds.install(&fetcher);
    let mut tampered = fetcher.routes_for_test(&pack_url(CHANNEL, "dotnet_csharp", "2026.12.3")).unwrap();
    tampered.extend_from_slice(b"\n// tampered");
    fetcher.add_route(&pack_url(CHANNEL, "dotnet_csharp", "2026.12.3"), tampered);
    let err = download_channel_packs(&fetcher, CHANNEL, &[feeds.trusted_key.clone()]).err().unwrap();
    assert_eq!(err.kind, UpdateErrorKind::RulePackBadSignature);

    // wrong trusted key -> unknown key -> RULE_PACK_BAD_SIGNATURE
    let fetcher = MemoryFetcher::new();
    feeds.install(&fetcher);
    let (_, other_key) = test_keypair(42);
    let err = download_channel_packs(&fetcher, CHANNEL, &[other_key]).err().unwrap();
    assert_eq!(err.kind, UpdateErrorKind::RulePackBadSignature);

    // validly signed but schema-invalid pack -> RULE_PACK_BAD_FORMAT
    let (signing, key) = test_keypair(12);
    let bad_pack = br#"{"schema":"duyarga.rulepack/v1","pack_id":"dotnet_csharp","version":"2026.12.9","language":"csharp","engine_min_version":"1.0.0","released_at":"2026-12-22","rules":[]}"#.to_vec();
    let manifest = signed_manifest_for(&signing, &key.key_id, "dotnet_csharp", "2026.12.9", "1.0.0", "2026-12-22", &bad_pack);
    let entries = vec![crate::update::RuleChannelEntry {
        manifest,
        path: Some("packs/dotnet_csharp-2026.12.9.rulepack.json".into()),
    }];
    let fetcher = MemoryFetcher::new();
    fetcher.add_route(&channel_manifest_url(CHANNEL), channel_manifest_json(&entries));
    fetcher.add_route(&pack_url(CHANNEL, "dotnet_csharp", "2026.12.9"), bad_pack);
    let err = download_channel_packs(&fetcher, CHANNEL, &[key]).err().unwrap();
    assert_eq!(err.kind, UpdateErrorKind::RulePackBadFormat);
}

trait MemoryFetcherTestExt {
    fn routes_for_test(&self, url: &str) -> Option<Vec<u8>>;
}

impl MemoryFetcherTestExt for MemoryFetcher {
    fn routes_for_test(&self, url: &str) -> Option<Vec<u8>> {
        // initial routes were installed before tampering; fetch through the trait
        let req = FetchRequest {
            url: url.to_string(),
            max_bytes: MAX_RULE_PACK_BYTES,
        };
        self.get(&req).ok().map(|f| f.bytes)
    }
}

#[test]
fn version_comparison_for_pack_versions() {
    assert!(version_is_newer("2026.12.3", "2026.12.2"));
    assert!(version_is_newer("2026.12.10", "2026.12.2"));
    assert!(version_is_newer("2027.1.1", "2026.12.31"));
    assert!(!version_is_newer("2026.12.2", "2026.12.2"));
    assert!(!version_is_newer("2026.12.1", "2026.12.2"));
}

#[test]
fn check_for_updates_compares_hashes_and_pack_versions() {
    let feeds = standard_feeds("2026.12.3", CHANNEL, 11);
    let fetcher = MemoryFetcher::new();
    feeds.install(&fetcher);
    let parsed = download_feeds(&fetcher, CHANNEL, "t").unwrap();

    let active_versions = BTreeMap::from([
        ("dotnet_csharp".to_string(), "2026.12.3".to_string()),
        ("angular_ts".to_string(), "2026.12.3".to_string()),
    ]);
    let outcome = check_for_updates(
        &fetcher,
        CHANNEL,
        Some(&parsed.check_hashes),
        &active_versions,
        &[feeds.trusted_key.clone()],
    )
    .unwrap();
    assert!(!outcome.kb_update_available, "same feed hashes -> nothing newer");
    assert!(!outcome.rules_update_available);
    assert!(outcome.newer_rule_packs.is_empty());

    // no recorded hashes (bundled seed) -> update available
    let outcome = check_for_updates(&fetcher, CHANNEL, None, &active_versions, &[feeds.trusted_key.clone()]).unwrap();
    assert!(outcome.kb_update_available);

    // a changed modified_id.csv -> update available
    let mut changed = parsed.check_hashes.clone();
    changed.insert(OSV_NPM_MODIFIED_URL.to_string(), "0".repeat(64));
    let outcome = check_for_updates(&fetcher, CHANNEL, Some(&changed), &active_versions, &[feeds.trusted_key.clone()]).unwrap();
    assert!(outcome.kb_update_available);

    // older active rule packs -> newer packs reported
    let older = BTreeMap::from([
        ("dotnet_csharp".to_string(), "2026.12.2".to_string()),
        ("angular_ts".to_string(), "2026.12.2".to_string()),
    ]);
    let outcome = check_for_updates(&fetcher, CHANNEL, Some(&parsed.check_hashes), &older, &[feeds.trusted_key.clone()]).unwrap();
    assert!(outcome.rules_update_available);
    assert_eq!(outcome.newer_rule_packs, vec!["dotnet_csharp".to_string(), "angular_ts".to_string()]);

    // offline during check -> Offline error
    let fetcher = MemoryFetcher::new();
    feeds.install(&fetcher);
    fetcher.add_error(KEV_URL, FetchError::new(FetchErrorKind::Offline, "offline (test)"));
    let err = check_for_updates(&fetcher, CHANNEL, Some(&parsed.check_hashes), &older, &[feeds.trusted_key.clone()]).err().unwrap();
    assert_eq!(err.kind, UpdateErrorKind::Offline);
}

// ---------------------------------------------------------------------------
// active pointer + installed rule pack loading
// ---------------------------------------------------------------------------

#[test]
fn active_pointer_round_trips_atomically_and_installed_packs_reverify() {
    let dir = temp_dir("pointer");
    let kb_dir = dir.join("kb");
    assert!(read_active_pointer(&kb_dir).is_none());

    let feeds = standard_feeds("2026.12.3", CHANNEL, 11);
    let fetcher = MemoryFetcher::new();
    feeds.install(&fetcher);
    let packs = download_channel_packs(&fetcher, CHANNEL, &[feeds.trusted_key.clone()]).unwrap();
    let rules_dir = kb_dir.join("rules");
    std::fs::create_dir_all(&rules_dir).unwrap();
    let mut pointer = ActivePointer {
        kb_version: Some("2026.12.22".into()),
        origin: Some("downloaded".into()),
        kb_dir: None,
        kb_manifest: Some("snapshots/2026.12.22/manifest.json".into()),
        rule_packs: BTreeMap::new(),
    };
    // Without `kb_dir` the snapshot directory defaults to the version (legacy pointer).
    assert_eq!(pointer.snapshot_dir(), Some("2026.12.22"));
    pointer.kb_dir = Some("2026.12.22-101500".into());
    assert_eq!(pointer.snapshot_dir(), Some("2026.12.22-101500"));
    pointer.kb_dir = None;
    for pack in &packs {
        let pack_file = format!("rules/{}-{}.rulepack.json", pack.manifest.pack_id, pack.manifest.version);
        let manifest_file = format!("rules/{}-{}.manifest.json", pack.manifest.pack_id, pack.manifest.version);
        std::fs::write(kb_dir.join(&pack_file), &pack.bytes).unwrap();
        std::fs::write(kb_dir.join(&manifest_file), serde_json::to_string_pretty(&pack.manifest).unwrap()).unwrap();
        pointer.rule_packs.insert(
            pack.manifest.pack_id.clone(),
            ActiveRulePackRef {
                version: pack.manifest.version.clone(),
                pack_file,
                manifest_file,
                sha256: pack.manifest.sha256.clone(),
                key_id: pack.manifest.key_id.clone(),
            },
        );
    }
    write_active_pointer_atomic(&kb_dir, &pointer).unwrap();
    assert!(!kb_dir.join("active.json.tmp").exists());
    let read = read_active_pointer(&kb_dir).unwrap();
    assert_eq!(read, pointer);

    let dotnet_ref = &pointer.rule_packs["dotnet_csharp"];
    let loaded: RulePack = load_installed_rule_pack(&kb_dir, dotnet_ref, &[feeds.trusted_key.clone()]).unwrap();
    assert_eq!(loaded.pack_id, "dotnet_csharp");
    assert_eq!(loaded.version, "2026.12.3");
    assert!(loaded.rules.iter().any(|r| r.id == "DUY-NET-004"));

    // installed file tampered after activation -> re-verification fails
    let mut tampered = std::fs::read(kb_dir.join(&dotnet_ref.pack_file)).unwrap();
    tampered.extend_from_slice(b" ");
    std::fs::write(kb_dir.join(&dotnet_ref.pack_file), tampered).unwrap();
    let err = load_installed_rule_pack(&kb_dir, dotnet_ref, &[feeds.trusted_key.clone()]).err().unwrap();
    assert_eq!(err.kind, UpdateErrorKind::RulePackBadSignature);

    // corrupt pointer is treated as "no pointer" (falls back to seed)
    std::fs::write(kb_dir.join("active.json"), b"{ not json").unwrap();
    assert!(read_active_pointer(&kb_dir).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// schedule
// ---------------------------------------------------------------------------

#[test]
fn auto_check_schedule_due_logic() {
    let start = Utc.with_ymd_and_hms(2026, 12, 22, 9, 0, 0).unwrap();
    // never checked: due 10 minutes after start
    let due = next_auto_check_at(start, None);
    assert_eq!(due, start + Duration::minutes(10));
    assert!(!is_auto_check_due(start + Duration::minutes(9), start, None));
    assert!(is_auto_check_due(start + Duration::minutes(10), start, None));
    assert!(is_auto_check_due(start + Duration::hours(3), start, None));

    // checked at start+11m -> next due 24h after that check
    let checked = start + Duration::minutes(11);
    let due = next_auto_check_at(start, Some(checked));
    assert_eq!(due, checked + Duration::hours(24));
    assert!(!is_auto_check_due(checked + Duration::hours(23), start, Some(checked)));
    assert!(is_auto_check_due(checked + Duration::hours(24), start, Some(checked)));

    // last check was 23h before start -> the 24h interval ends 1h after start,
    // which is later than start+10m, so the next check is at start+1h
    let old_check = start - Duration::hours(23);
    let due = next_auto_check_at(start, Some(old_check));
    assert_eq!(due, start + Duration::hours(1));

    // last check 2 days before start -> due at start+10m as well
    let stale = start - Duration::hours(48);
    assert_eq!(next_auto_check_at(start, Some(stale)), start + Duration::minutes(10));

    // timestamp parsing used by the core runtime state
    let parsed = parse_utc_timestamp("2026-12-22T09:05:00.000Z").unwrap();
    assert_eq!(parsed, Utc.with_ymd_and_hms(2026, 12, 22, 9, 5, 0).unwrap());
    assert!(parse_utc_timestamp("not a timestamp").is_none());
}

// ---------------------------------------------------------------------------
// seed kb schema version (v2)
// ---------------------------------------------------------------------------

#[test]
fn seed_kb_schema_is_version_2_with_composite_advisory_key() {
    let dir = temp_dir("seed-schema");
    let path = dir.join("kb.db");
    std::fs::write(&path, crate::seed::KB_SEED_BYTES).unwrap();
    let kb = Kb::open_readonly(&path).unwrap();
    assert_eq!(kb.meta().schema_version, 2);
    assert_eq!(KB_SCHEMA_VERSION, 2);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let pk: String = conn
        .query_row(
            "SELECT group_concat(name, ',') FROM pragma_table_info('advisory') WHERE pk > 0 ORDER BY cid",
            [],
            |r| r.get(0),
        )
        .unwrap_or_default();
    // PRAGMA table_info lists PK columns in cid order; pragma_table_info 'pk' column > 0
    let mut stmt = conn
        .prepare("SELECT name FROM pragma_table_info('advisory') WHERE pk > 0 ORDER BY pk")
        .unwrap();
    let pk_cols: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let _ = pk;
    assert_eq!(pk_cols, vec!["osv_id".to_string(), "ecosystem".to_string(), "package".to_string()]);
    // seed still answers lookups
    let advs = kb.lookup("nuget", "Newtonsoft.Json").unwrap();
    assert_eq!(advs.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parse_rulepack_rejects_unknown_predicate_even_in_channel_packs() {
    // sanity: channel verification relies on parse_rulepack's closed vocabulary
    let text = r#"{"schema":"duyarga.rulepack/v1","pack_id":"angular_ts","version":"2026.12.9","language":"typescript","engine_min_version":"1.0.0","released_at":"2026-12-22","rules":[{"id":"DUY-NG-900","title":"t","cwe":"CWE-79","severity":"high","category":"x","confidence":"high","query":"(identifier) @node","predicates":[{"on":"@node","kind":"exec_shell","pattern":"x"}],"message":"m","fix_guidance":{"summary":"s","steps":["a"]}}]}"#;
    assert!(parse_rulepack(text).is_err());
}
