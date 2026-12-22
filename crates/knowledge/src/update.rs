//! Knowledge-base snapshot + rule-pack update logic (architecture §6.3 A5):
//! downloading feeds through the injected `FeedFetcher`, verifying signed rule
//! packs, staging a snapshot directory, checking for newer data, and the
//! `kb/active.json` pointer. Filesystem/DB activation is orchestrated by core.

use crate::feeds::*;
use crate::kb_build::*;
use crate::rulepack::{parse_rulepack, RulePack, PACK_IDS};
use crate::signing::{
    sha256_hex, verify_manifest_signature, verify_rule_pack, SignedRulePackManifest,
    SignatureError, SignatureErrorKind, TrustedRuleKey,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const SNAPSHOT_MANIFEST_SCHEMA: &str = "duyarga.kbsnapshot/v1";
pub const DOWNLOADED_SOURCE_LABEL: &str =
    "OSV/GHSA (NuGet, npm) + CISA KEV + FIRST EPSS — indirilen anlık görüntü";
pub const SEED_SOURCE_LABEL: &str = "OSV/GHSA (NuGet, npm) + FIRST EPSS — gömülü başlangıç";
/// CVEs requested per FIRST EPSS API call (comma-separated `cve=` list).
pub const EPSS_CHUNK_SIZE: usize = 100;

const LICENCE_GHSA: &str = "CC-BY-4.0 (GHSA records)";
const LICENCE_KEV: &str = "CC0";
const LICENCE_EPSS: &str = "FIRST EPSS (public data, attribution required)";

#[derive(Debug, Clone, PartialEq)]
pub enum UpdateErrorKind {
    /// No connectivity (connect failure / DNS / connect timeout).
    Offline,
    /// Transfer failed after connecting.
    Network,
    HttpStatus(u16),
    TooLarge,
    BlockedHost,
    BadFormat,
    RulePackBadFormat,
    RulePackBadSignature,
    Io,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UpdateError {
    pub kind: UpdateErrorKind,
    /// Feed/stage that failed: `osv_nuget`, `osv_npm`, `kev`, `epss`, `rule_channel`, `stage`, `active_pointer`, …
    pub source: &'static str,
    pub message: String,
}

impl UpdateError {
    pub fn new(kind: UpdateErrorKind, source: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            source,
            message: message.into(),
        }
    }

    pub fn retryable(&self) -> bool {
        matches!(
            self.kind,
            UpdateErrorKind::Offline | UpdateErrorKind::Network | UpdateErrorKind::HttpStatus(_)
        )
    }
}

fn from_fetch(source: &'static str, err: FetchError) -> UpdateError {
    let kind = match err.kind {
        FetchErrorKind::Offline => UpdateErrorKind::Offline,
        FetchErrorKind::Network => UpdateErrorKind::Network,
        FetchErrorKind::HttpStatus(code) => UpdateErrorKind::HttpStatus(code),
        FetchErrorKind::TooLarge => UpdateErrorKind::TooLarge,
        FetchErrorKind::BlockedHost => UpdateErrorKind::BlockedHost,
        FetchErrorKind::Io => UpdateErrorKind::Io,
    };
    UpdateError::new(kind, source, err.message)
}

fn format_err(source: &'static str, err: KbFormatError) -> UpdateError {
    UpdateError::new(UpdateErrorKind::BadFormat, source, err.message)
}

fn signature_err(source: &'static str, err: SignatureError) -> UpdateError {
    match err.kind {
        SignatureErrorKind::UnknownKey
        | SignatureErrorKind::BadSignatureEncoding
        | SignatureErrorKind::BadSignature
        | SignatureErrorKind::HashMismatch => UpdateError::new(UpdateErrorKind::RulePackBadSignature, source, err.message),
    }
}

/// One downloaded source as recorded in the snapshot manifest (`sources[]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceRecord {
    pub name: String,
    pub url: String,
    pub licence: String,
    pub sha256: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    pub fetched_at: String,
}

fn source_record(
    name: &str,
    url: &str,
    licence: &str,
    bytes: &[u8],
    fetched: &FetchedBytes,
    fetched_at: &str,
) -> SourceRecord {
    SourceRecord {
        name: name.to_string(),
        url: url.to_string(),
        licence: licence.to_string(),
        sha256: sha256_hex(bytes),
        bytes: bytes.len() as u64,
        etag: fetched.etag.clone(),
        last_modified: fetched.last_modified.clone(),
        fetched_at: fetched_at.to_string(),
    }
}

/// Result of downloading + parsing every KB feed (no rule packs).
pub struct ParsedFeeds {
    pub advisories: Vec<AdvisoryRecord>,
    pub kev: Vec<KevSeedRow>,
    pub epss: Vec<EpssSeedRow>,
    pub sources: Vec<SourceRecord>,
    /// `url -> sha256` for the cheap "did anything change?" artefacts
    /// (OSV `modified_id.csv` per ecosystem and the KEV JSON).
    pub check_hashes: BTreeMap<String, String>,
}

/// Fetches and parses OSV bulk (NuGet + npm), KEV, OSV `modified_id.csv` and
/// FIRST EPSS (API, chunked by the CVE ids present in the OSV data).
pub fn download_feeds(
    fetcher: &dyn FeedFetcher,
    channel_base: &str,
    fetched_at: &str,
) -> Result<ParsedFeeds, UpdateError> {
    let mut sources: Vec<SourceRecord> = Vec::new();
    let mut check_hashes: BTreeMap<String, String> = BTreeMap::new();

    let nuget_all = checked_get(fetcher, OSV_NUGET_ALL_URL, MAX_OSV_ZIP_BYTES, channel_base)
        .map_err(|e| from_fetch("osv_nuget", e))?;
    let nuget_advisories = parse_osv_zip(&nuget_all.bytes, "NuGet").map_err(|e| format_err("osv_nuget", e))?;
    sources.push(source_record(
        "OSV bulk — NuGet (all.zip)",
        OSV_NUGET_ALL_URL,
        LICENCE_GHSA,
        &nuget_all.bytes,
        &nuget_all,
        fetched_at,
    ));

    let npm_all = checked_get(fetcher, OSV_NPM_ALL_URL, MAX_OSV_ZIP_BYTES, channel_base)
        .map_err(|e| from_fetch("osv_npm", e))?;
    let npm_advisories = parse_osv_zip(&npm_all.bytes, "npm").map_err(|e| format_err("osv_npm", e))?;
    sources.push(source_record(
        "OSV bulk — npm (all.zip)",
        OSV_NPM_ALL_URL,
        LICENCE_GHSA,
        &npm_all.bytes,
        &npm_all,
        fetched_at,
    ));

    for (source, url) in [
        ("osv_nuget", OSV_NUGET_MODIFIED_URL),
        ("osv_npm", OSV_NPM_MODIFIED_URL),
    ] {
        let modified = checked_get(fetcher, url, MAX_MODIFIED_CSV_BYTES, channel_base)
            .map_err(|e| from_fetch(source, e))?;
        check_hashes.insert(url.to_string(), sha256_hex(&modified.bytes));
        sources.push(source_record(
            "OSV modified_id.csv",
            url,
            LICENCE_GHSA,
            &modified.bytes,
            &modified,
            fetched_at,
        ));
    }

    let kev_fetched = checked_get(fetcher, KEV_URL, MAX_KEV_BYTES, channel_base)
        .map_err(|e| from_fetch("kev", e))?;
    let kev = parse_kev_json(&kev_fetched.bytes).map_err(|e| format_err("kev", e))?;
    check_hashes.insert(KEV_URL.to_string(), sha256_hex(&kev_fetched.bytes));
    sources.push(source_record(
        "CISA KEV",
        KEV_URL,
        LICENCE_KEV,
        &kev_fetched.bytes,
        &kev_fetched,
        fetched_at,
    ));

    // EPSS: batch API by the CVE ids present in the OSV data.
    let mut cves: Vec<String> = Vec::new();
    for adv in nuget_advisories.iter().chain(npm_advisories.iter()) {
        for cve in &adv.cve_ids {
            if !cves.contains(cve) {
                cves.push(cve.clone());
            }
        }
    }
    cves.sort();
    let mut epss_rows: Vec<EpssSeedRow> = Vec::new();
    let mut epss_bytes_total: u64 = 0;
    let mut epss_first_chunk_sha = String::new();
    for (index, chunk) in cves.chunks(EPSS_CHUNK_SIZE).enumerate() {
        let url = format!("{EPSS_API_BASE_URL}?cve={}", chunk.join(","));
        let fetched = checked_get(fetcher, &url, MAX_EPSS_BYTES, channel_base)
            .map_err(|e| from_fetch("epss", e))?;
        let rows = parse_epss_api_json(&fetched.bytes).map_err(|e| format_err("epss", e))?;
        if index == 0 {
            epss_first_chunk_sha = sha256_hex(&fetched.bytes);
        }
        epss_bytes_total += fetched.bytes.len() as u64;
        epss_rows.extend(rows);
    }
    epss_rows.sort_by(|a, b| a.cve.cmp(&b.cve));
    epss_rows.dedup_by(|a, b| a.cve == b.cve);
    if !cves.is_empty() {
        sources.push(SourceRecord {
            name: "FIRST EPSS API".to_string(),
            url: EPSS_API_BASE_URL.to_string(),
            licence: LICENCE_EPSS.to_string(),
            sha256: epss_first_chunk_sha,
            bytes: epss_bytes_total,
            etag: None,
            last_modified: None,
            fetched_at: fetched_at.to_string(),
        });
    }

    let mut advisories = nuget_advisories;
    advisories.extend(npm_advisories);
    advisories.sort_by(|a, b| {
        (a.ecosystem.as_str(), a.package.as_str(), a.osv_id.as_str()).cmp(&(
            b.ecosystem.as_str(),
            b.package.as_str(),
            b.osv_id.as_str(),
        ))
    });

    Ok(ParsedFeeds {
        advisories,
        kev,
        epss: epss_rows,
        sources,
        check_hashes,
    })
}

// ---------------------------------------------------------------------------
// Rule-pack channel
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleChannelManifest {
    pub schema: String,
    pub packs: Vec<RuleChannelEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleChannelEntry {
    pub manifest: SignedRulePackManifest,
    /// Pack file path relative to the channel base (or an absolute HTTPS URL).
    #[serde(default)]
    pub path: Option<String>,
}

impl RuleChannelEntry {
    pub fn pack_url(&self, channel_base: &str) -> String {
        match &self.path {
            Some(path) if path.starts_with("https://") => path.clone(),
            Some(path) => format!(
                "{}/{}",
                channel_base.trim_end_matches('/'),
                path.trim_start_matches('/')
            ),
            None => format!(
                "{}/packs/{}-{}.rulepack.json",
                channel_base.trim_end_matches('/'),
                self.manifest.pack_id,
                self.manifest.version
            ),
        }
    }
}

/// Fetches and validates `{channel_base}/manifest.json`. All pack manifests
/// must carry a valid Ed25519 signature from a trusted key.
pub fn fetch_channel_entries(
    fetcher: &dyn FeedFetcher,
    channel_base: &str,
    trusted: &[TrustedRuleKey],
) -> Result<Vec<RuleChannelEntry>, UpdateError> {
    let url = format!("{}/manifest.json", channel_base.trim_end_matches('/'));
    let fetched = checked_get(fetcher, &url, MAX_RULE_CHANNEL_BYTES, channel_base)
        .map_err(|e| from_fetch("rule_channel", e))?;
    let channel: RuleChannelManifest = serde_json::from_slice(&fetched.bytes).map_err(|e| {
        UpdateError::new(
            UpdateErrorKind::RulePackBadFormat,
            "rule_channel",
            format!("rule channel manifest is not valid JSON: {e}"),
        )
    })?;
    if channel.schema != crate::signing::RULE_CHANNEL_SCHEMA {
        return Err(UpdateError::new(
            UpdateErrorKind::RulePackBadFormat,
            "rule_channel",
            format!("unsupported rule channel schema {:?}", channel.schema),
        ));
    }
    let mut seen: Vec<String> = Vec::new();
    for entry in &channel.packs {
        let m = &entry.manifest;
        if !PACK_IDS.iter().any(|(id, _)| *id == m.pack_id) {
            return Err(UpdateError::new(
                UpdateErrorKind::RulePackBadFormat,
                "rule_channel",
                format!("unknown pack_id {:?} in rule channel", m.pack_id),
            ));
        }
        if seen.contains(&m.pack_id) {
            return Err(UpdateError::new(
                UpdateErrorKind::RulePackBadFormat,
                "rule_channel",
                format!("duplicate pack_id {:?} in rule channel", m.pack_id),
            ));
        }
        if m.version.trim().is_empty()
            || m.engine_min_version.trim().is_empty()
            || m.released_at.trim().is_empty()
            || m.sha256.len() != 64
            || !m.sha256.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Err(UpdateError::new(
                UpdateErrorKind::RulePackBadFormat,
                "rule_channel",
                format!("rule pack manifest {} has missing or malformed fields", m.pack_id),
            ));
        }
        verify_manifest_signature(m, trusted).map_err(|e| signature_err("rule_channel", e))?;
        seen.push(m.pack_id.clone());
    }
    Ok(channel.packs)
}

/// A verified rule pack downloaded from the channel.
pub struct VerifiedChannelPack {
    pub manifest: SignedRulePackManifest,
    pub pack: RulePack,
    pub bytes: Vec<u8>,
}

/// Downloads every pack listed in the channel manifest and verifies signature,
/// content hash, pack id/version consistency and `duyarga.rulepack/v1` format.
/// Any failure rejects the whole rule update (nothing is installed).
pub fn download_channel_packs(
    fetcher: &dyn FeedFetcher,
    channel_base: &str,
    trusted: &[TrustedRuleKey],
) -> Result<Vec<VerifiedChannelPack>, UpdateError> {
    let entries = fetch_channel_entries(fetcher, channel_base, trusted)?;
    let mut out = Vec::new();
    for entry in entries {
        let url = entry.pack_url(channel_base);
        let fetched = checked_get(fetcher, &url, MAX_RULE_PACK_BYTES, channel_base)
            .map_err(|e| from_fetch("rule_channel", e))?;
        let verified = verify_rule_pack(&fetched.bytes, &entry.manifest, trusted)
            .map_err(|e| signature_err("rule_channel", e))?;
        if verified.pack_id != entry.manifest.pack_id || verified.version != entry.manifest.version {
            return Err(UpdateError::new(
                UpdateErrorKind::RulePackBadSignature,
                "rule_channel",
                "verified pack identity does not match its signed manifest",
            ));
        }
        let text = std::str::from_utf8(&fetched.bytes).map_err(|_| {
            UpdateError::new(
                UpdateErrorKind::RulePackBadFormat,
                "rule_channel",
                "rule pack is not valid UTF-8",
            )
        })?;
        let pack = parse_rulepack(text).map_err(|e| {
            UpdateError::new(UpdateErrorKind::RulePackBadFormat, "rule_channel", e.message)
        })?;
        if pack.pack_id != entry.manifest.pack_id || pack.version != entry.manifest.version {
            return Err(UpdateError::new(
                UpdateErrorKind::RulePackBadSignature,
                "rule_channel",
                "rule pack content declares a different pack_id/version than its signed manifest",
            ));
        }
        out.push(VerifiedChannelPack {
            manifest: entry.manifest,
            pack,
            bytes: fetched.bytes,
        });
    }
    Ok(out)
}

/// Compares dotted version strings numerically per segment (`2026.12.10` >
/// `2026.12.2`); falls back to lexical comparison for non-numeric segments.
pub fn version_is_newer(candidate: &str, current: &str) -> bool {
    fn segments(v: &str) -> Vec<&str> {
        v.split('.').collect()
    }
    let (a, b) = (segments(candidate), segments(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or("0"), b.get(i).copied().unwrap_or("0"));
        match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(nx), Ok(ny)) => {
                if nx != ny {
                    return nx > ny;
                }
            }
            _ => {
                if x != y {
                    return x > y;
                }
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------
// checkNow (#05)
// ---------------------------------------------------------------------------

pub struct CheckOutcome {
    pub kb_update_available: bool,
    /// True when the active version is the bundled seed (no downloaded check
    /// hashes exist yet), so any reachable feed counts as an available update.
    pub rules_update_available: bool,
    /// Pack ids whose channel version is newer than the active one.
    pub newer_rule_packs: Vec<String>,
}

/// Lightweight availability check: compares the cheap check artefacts
/// (`modified_id.csv` for NuGet + npm, KEV JSON hashes) with the active
/// snapshot's recorded `check_hashes` and the signed channel manifest versions
/// with the active rule-pack versions. Installs nothing.
pub fn check_for_updates(
    fetcher: &dyn FeedFetcher,
    channel_base: &str,
    active_check_hashes: Option<&BTreeMap<String, String>>,
    active_rule_versions: &BTreeMap<String, String>,
    trusted: &[TrustedRuleKey],
) -> Result<CheckOutcome, UpdateError> {
    let mut current_hashes: BTreeMap<String, String> = BTreeMap::new();
    for (source, url, max) in [
        ("osv_nuget", OSV_NUGET_MODIFIED_URL, MAX_MODIFIED_CSV_BYTES),
        ("osv_npm", OSV_NPM_MODIFIED_URL, MAX_MODIFIED_CSV_BYTES),
        ("kev", KEV_URL, MAX_KEV_BYTES),
    ] {
        let fetched = checked_get(fetcher, url, max, channel_base).map_err(|e| from_fetch(source, e))?;
        current_hashes.insert(url.to_string(), sha256_hex(&fetched.bytes));
    }
    let kb_update_available = match active_check_hashes {
        None => true,
        Some(recorded) => recorded.is_empty()
            || current_hashes
                .iter()
                .any(|(url, hash)| recorded.get(url) != Some(hash)),
    };

    let entries = fetch_channel_entries(fetcher, channel_base, trusted)?;
    let mut newer_rule_packs = Vec::new();
    for entry in &entries {
        let m = &entry.manifest;
        match active_rule_versions.get(&m.pack_id) {
            Some(current) if !version_is_newer(&m.version, current) => {}
            _ => newer_rule_packs.push(m.pack_id.clone()),
        }
    }
    Ok(CheckOutcome {
        kb_update_available,
        rules_update_available: !newer_rule_packs.is_empty(),
        newer_rule_packs,
    })
}

// ---------------------------------------------------------------------------
// Snapshot staging
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotFile {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
}

/// `manifest.json` written next to a snapshot's `kb.db`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotManifest {
    pub schema: String,
    pub version: String,
    pub built_at: String,
    pub kb_schema_version: i64,
    pub source_label: String,
    pub counts: crate::kb::KbCounts,
    pub ecosystems: Vec<String>,
    pub sources: Vec<SourceRecord>,
    pub check_hashes: BTreeMap<String, String>,
    pub files: Vec<SnapshotFile>,
}

pub struct StagedSnapshot {
    pub manifest: SnapshotManifest,
    pub manifest_json: String,
}

/// Builds `kb.db` + `manifest.json` inside `staging_dir` and validates the
/// database (`PRAGMA integrity_check`, counts, reader sample query).
pub fn stage_snapshot(
    staging_dir: &Path,
    version: &str,
    built_at: &str,
    feeds: &ParsedFeeds,
) -> Result<StagedSnapshot, UpdateError> {
    if version.trim().is_empty() {
        return Err(UpdateError::new(
            UpdateErrorKind::BadFormat,
            "stage",
            "snapshot version must not be empty",
        ));
    }
    if staging_dir.exists() {
        fs::remove_dir_all(staging_dir).map_err(|e| {
            UpdateError::new(
                UpdateErrorKind::Io,
                "stage",
                format!("cannot clear staging dir {}: {e}", staging_dir.display()),
            )
        })?;
    }
    fs::create_dir_all(staging_dir).map_err(|e| {
        UpdateError::new(
            UpdateErrorKind::Io,
            "stage",
            format!("cannot create staging dir {}: {e}", staging_dir.display()),
        )
    })?;
    let db_path = staging_dir.join("kb.db");
    let sources_json = serde_json::to_string(&feeds.sources).map_err(|e| {
        UpdateError::new(UpdateErrorKind::BadFormat, "stage", e.to_string())
    })?;
    let ecosystems = vec!["NuGet".to_string(), "npm".to_string()];
    let content = SnapshotContent {
        version,
        built_at,
        source_label: DOWNLOADED_SOURCE_LABEL,
        ecosystems: ecosystems.clone(),
        advisories: &feeds.advisories,
        kev: &feeds.kev,
        epss: &feeds.epss,
        sources_json: &sources_json,
    };
    let counts = write_kb_db(&db_path, &content).map_err(|e| format_err("stage", e))?;
    validate_kb_db(&db_path, &counts).map_err(|e| format_err("stage", e))?;
    let db_bytes = fs::read(&db_path).map_err(|e| {
        UpdateError::new(UpdateErrorKind::Io, "stage", format!("cannot read built kb.db: {e}"))
    })?;
    let manifest = SnapshotManifest {
        schema: SNAPSHOT_MANIFEST_SCHEMA.to_string(),
        version: version.to_string(),
        built_at: built_at.to_string(),
        kb_schema_version: crate::kb::KB_SCHEMA_VERSION,
        source_label: DOWNLOADED_SOURCE_LABEL.to_string(),
        counts,
        ecosystems,
        sources: feeds.sources.clone(),
        check_hashes: feeds.check_hashes.clone(),
        files: vec![SnapshotFile {
            path: "kb.db".to_string(),
            sha256: sha256_hex(&db_bytes),
            bytes: db_bytes.len() as u64,
        }],
    };
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| UpdateError::new(UpdateErrorKind::BadFormat, "stage", e.to_string()))?
        + "\n";
    fs::write(staging_dir.join("manifest.json"), manifest_json.as_bytes()).map_err(|e| {
        UpdateError::new(UpdateErrorKind::Io, "stage", format!("cannot write manifest.json: {e}"))
    })?;
    Ok(StagedSnapshot {
        manifest,
        manifest_json,
    })
}

// ---------------------------------------------------------------------------
// Active pointer (`kb/active.json`) and installed rule packs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveRulePackRef {
    pub version: String,
    /// Path relative to the `kb/` directory.
    pub pack_file: String,
    /// Path relative to the `kb/` directory.
    pub manifest_file: String,
    pub sha256: String,
    pub key_id: String,
}

/// `kb/active.json`: which snapshot and which installed rule packs are active.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ActivePointer {
    #[serde(default)]
    pub kb_version: Option<String>,
    /// `"downloaded"` or `"bundled_seed"`.
    #[serde(default)]
    pub origin: Option<String>,
    /// Directory name under `kb/snapshots/` holding the active snapshot. When
    /// absent it equals `kb_version`. A same-day replacement gets a suffix so
    /// the previously active directory stays readable (Windows keeps open
    /// files locked) until the next successful update prunes it.
    #[serde(default)]
    pub kb_dir: Option<String>,
    /// `snapshots/<dir>/manifest.json` relative to `kb/`.
    #[serde(default)]
    pub kb_manifest: Option<String>,
    #[serde(default)]
    pub rule_packs: BTreeMap<String, ActiveRulePackRef>,
}

impl ActivePointer {
    /// Directory name under `kb/snapshots/` for the active downloaded snapshot.
    pub fn snapshot_dir(&self) -> Option<&str> {
        self.kb_dir
            .as_deref()
            .or_else(|| if self.origin.as_deref() == Some("downloaded") { self.kb_version.as_deref() } else { None })
            .filter(|s| !s.trim().is_empty())
    }
}

pub fn active_pointer_path(kb_dir: &Path) -> PathBuf {
    kb_dir.join("active.json")
}

/// Reads `kb/active.json`; a missing or corrupt pointer means "bundled seed,
/// no downloaded rule packs".
pub fn read_active_pointer(kb_dir: &Path) -> Option<ActivePointer> {
    let raw = fs::read_to_string(active_pointer_path(kb_dir)).ok()?;
    serde_json::from_str::<ActivePointer>(&raw).ok()
}

/// Atomically replaces `kb/active.json`: write temp + fsync + rename.
pub fn write_active_pointer_atomic(kb_dir: &Path, pointer: &ActivePointer) -> Result<(), UpdateError> {
    fs::create_dir_all(kb_dir).map_err(|e| {
        UpdateError::new(UpdateErrorKind::Io, "active_pointer", format!("cannot create kb dir: {e}"))
    })?;
    let bytes = serde_json::to_vec_pretty(pointer)
        .map_err(|e| UpdateError::new(UpdateErrorKind::Io, "active_pointer", e.to_string()))?;
    let tmp = kb_dir.join("active.json.tmp");
    let final_path = active_pointer_path(kb_dir);
    {
        use std::io::Write;
        let mut file = fs::File::create(&tmp).map_err(|e| {
            UpdateError::new(UpdateErrorKind::Io, "active_pointer", format!("cannot write temp pointer: {e}"))
        })?;
        file.write_all(&bytes).map_err(|e| {
            UpdateError::new(UpdateErrorKind::Io, "active_pointer", format!("cannot write temp pointer: {e}"))
        })?;
        file.sync_all().map_err(|e| {
            UpdateError::new(UpdateErrorKind::Io, "active_pointer", format!("cannot sync temp pointer: {e}"))
        })?;
    }
    fs::rename(&tmp, &final_path).map_err(|e| {
        UpdateError::new(UpdateErrorKind::Io, "active_pointer", format!("cannot replace active pointer: {e}"))
    })?;
    Ok(())
}

/// Loads and re-verifies an installed rule pack from `kb/<pack_file>` +
/// `kb/<manifest_file>` (signature, hash, manifest identity, pack format).
pub fn load_installed_rule_pack(
    kb_dir: &Path,
    pack_ref: &ActiveRulePackRef,
    trusted: &[TrustedRuleKey],
) -> Result<RulePack, UpdateError> {
    let pack_path = kb_dir.join(&pack_ref.pack_file);
    let manifest_path = kb_dir.join(&pack_ref.manifest_file);
    let bytes = fs::read(&pack_path).map_err(|e| {
        UpdateError::new(
            UpdateErrorKind::Io,
            "installed_rule_pack",
            format!("cannot read installed rule pack {}: {e}", pack_path.display()),
        )
    })?;
    let manifest_raw = fs::read_to_string(&manifest_path).map_err(|e| {
        UpdateError::new(
            UpdateErrorKind::Io,
            "installed_rule_pack",
            format!("cannot read rule pack manifest {}: {e}", manifest_path.display()),
        )
    })?;
    let manifest: SignedRulePackManifest = serde_json::from_str(&manifest_raw).map_err(|e| {
        UpdateError::new(
            UpdateErrorKind::RulePackBadFormat,
            "installed_rule_pack",
            format!("installed manifest is not valid JSON: {e}"),
        )
    })?;
    let verified = verify_rule_pack(&bytes, &manifest, trusted)
        .map_err(|e| signature_err("installed_rule_pack", e))?;
    if verified.version != pack_ref.version
        || verified.pack_id != manifest.pack_id
        || manifest.key_id != pack_ref.key_id
        || verified.sha256 != pack_ref.sha256
    {
        return Err(UpdateError::new(
            UpdateErrorKind::RulePackBadSignature,
            "installed_rule_pack",
            "installed rule pack no longer matches the active pointer",
        ));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| {
        UpdateError::new(
            UpdateErrorKind::RulePackBadFormat,
            "installed_rule_pack",
            "installed rule pack is not valid UTF-8",
        )
    })?;
    parse_rulepack(text)
        .map_err(|e| UpdateError::new(UpdateErrorKind::RulePackBadFormat, "installed_rule_pack", e.message))
}
