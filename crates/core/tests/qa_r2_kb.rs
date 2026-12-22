//! QA round 2 edge-case tests for ticket #05 (knowledge base + rule pack
//! updates), added by the QA stage. Complements `kb_update.rs` with the
//! failure/rollback and gate edges that were covered only at the knowledge
//! crate unit level or not at all:
//!
//!  - a tampered installed rule pack after restart falls back to the bundled
//!    seed pack only for that pack (error surfaced) while scanning keeps
//!    working offline;
//!  - an oversized OSV zip entry fails `kb.updateNow` with KB_BAD_FORMAT,
//!    leaves the active pointer/snapshot untouched and the last good seed KB
//!    keeping the last scan behaviour;
//!  - revoking the privacy consent re-arms the manual update/check gates
//!    (zero fetches) while local status/history stay readable;
//!  - `kb.history` limit clamps to 1..=100 and rejects invalid values.

use chrono::{DateTime, Duration, TimeZone, Utc};
use duyarga_contract::event::Event;
use duyarga_contract::{ApiError, ErrorCode, EventSink, Response};
use duyarga_core::{Engine, EngineConfig};
use duyarga_knowledge::devtools::*;
use duyarga_knowledge::feeds::*;
use duyarga_knowledge::kb_build::MAX_ZIP_ENTRY_BYTES;
use duyarga_knowledge::signing::TrustedRuleKey;
use duyarga_knowledge::update::read_active_pointer;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

static COUNTER: AtomicU32 = AtomicU32::new(0);
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const PACK_VERSION: &str = "2026.12.3";
const SEED_PACK_VERSION: &str = "2026.12.2";

struct NoopSink;
impl EventSink for NoopSink {
    fn emit(&self, _event: &Event) {}
}

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
        .to_string_lossy()
        .to_string()
}

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-qa-r2-kb-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 22, 9, 0, 0).unwrap()
}

struct Harness {
    engine: Arc<Engine>,
    fetcher: Arc<MemoryFetcher>,
    dir: PathBuf,
    trusted: Vec<TrustedRuleKey>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn open_harness(name: &str, feeds: &StandardFeeds) -> Harness {
    let dir = temp_dir(name);
    let fetcher = Arc::new(MemoryFetcher::new());
    feeds.install(&fetcher);
    let trusted = vec![feeds.trusted_key.clone()];
    let engine = Engine::open_with_config(
        &dir,
        Arc::new(NoopSink),
        EngineConfig {
            fetcher: fetcher.clone(),
            rule_keys: trusted.clone(),
            channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
            started_at: t0(),
        },
    )
    .expect("engine opens");
    Harness {
        engine: Arc::new(engine),
        fetcher,
        dir,
        trusted,
    }
}

fn reopen(h: &Harness) -> Arc<Engine> {
    Arc::new(
        Engine::open_with_config(
            &h.dir,
            Arc::new(NoopSink),
            EngineConfig {
                fetcher: h.fetcher.clone(),
                rule_keys: h.trusted.clone(),
                channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
                started_at: t0() + Duration::hours(3),
            },
        )
        .expect("engine reopens"),
    )
}

fn ok(resp: Response) -> Value {
    match resp {
        Response::Success { result, .. } => result,
        Response::Failure { error, .. } => panic!("expected success, got error: {error:?}"),
    }
}

fn err(resp: Response) -> ApiError {
    match resp {
        Response::Failure { error, .. } => error,
        other => panic!("expected error envelope, got: {other:?}"),
    }
}

fn grant_privacy(engine: &Engine) -> Value {
    ok(engine.call(
        "consents.grant",
        json!({
            "kind": "privacy_onboarding",
            "text_id": "privacy.v1",
            "text_version": "1.0",
            "text_sha256": SHA,
            "subject_label": "yerel kullanıcı"
        }),
    ))
}

fn choose(engine: &Engine, name: &str) -> Value {
    ok(engine.call("workspace.choose", json!({ "path": fixture(name) })))
}

fn pack<'a>(status: &'a Value, pack_id: &str) -> &'a Value {
    status["rule_packs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["pack_id"] == pack_id)
        .unwrap_or_else(|| panic!("pack {pack_id} missing from {status}"))
}

#[test]
fn tampered_installed_rule_pack_falls_back_to_seed_on_reopen_and_scan_stays_offline() {
    let today_owned = Utc::now().format("%Y.%m.%d").to_string();
    let today = today_owned.as_str();
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("tampered-reopen", &feeds);
    grant_privacy(&h.engine);

    // Start from a healthy downloaded state: KB snapshot + both packs 2026.12.3.
    let update = ok(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(update["updated"], true);
    assert_eq!(update["status"]["active_version"], today);
    let kb_dir = h.dir.join("kb");
    let pointer_before = read_active_pointer(&kb_dir).expect("active pointer");
    assert_eq!(pointer_before.rule_packs["dotnet_csharp"].version, PACK_VERSION);
    assert_eq!(pointer_before.rule_packs["angular_ts"].version, PACK_VERSION);

    // Tamper with the installed .NET rule pack on disk (append a byte/comment).
    let dotnet_file = kb_dir.join(&pointer_before.rule_packs["dotnet_csharp"].pack_file);
    let mut bytes = fs::read(&dotnet_file).unwrap();
    bytes.extend_from_slice(b"\n// tampered");
    fs::write(&dotnet_file, bytes).unwrap();

    h.fetcher.reset_calls();
    let reopened = reopen(&h);
    assert_eq!(h.fetcher.call_count(), 0, "opening re-verifies locally, zero fetches");

    // The corrupted pack falls back to the bundled seed pack for that pack only;
    // the other installed pack stays active; the error is surfaced.
    let status = ok(reopened.call("kb.status", json!({})));
    assert_eq!(status["active_version"], today, "downloaded KB snapshot stays active");
    assert_eq!(status["origin"], "downloaded");
    assert_eq!(status["state"], "error");
    assert_eq!(status["last_error_code"], "RULE_PACK_BAD_SIGNATURE");

    let dotnet = pack(&status, "dotnet_csharp");
    assert_eq!(dotnet["version"], SEED_PACK_VERSION, "falls back to the bundled pack");
    assert_eq!(dotnet["signature_status"], "bundled_seed");
    assert_eq!(dotnet["signer_key_id"], Value::Null);
    assert_eq!(dotnet["rule_count"], 14);
    let angular = pack(&status, "angular_ts");
    assert_eq!(angular["version"], PACK_VERSION, "untampered pack stays installed");
    assert_eq!(angular["signature_status"], "verified");
    assert_eq!(angular["signer_key_id"], "duyarga-rules-test-11");
    assert_eq!(angular["rule_count"], 5);

    // The pointer on disk is left as-is until the next successful update.
    let pointer_after = read_active_pointer(&kb_dir).expect("pointer still present");
    assert_eq!(pointer_after.rule_packs["dotnet_csharp"].version, PACK_VERSION);

    // Scanning still works offline, using the mixed effective packs.
    choose(&reopened, "sample-dotnet");
    let started = ok(reopened.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(started["status"], "completed");
    let summary = ok(reopened.call("scan.summary", json!({ "scan_id": started["scan_id"] })));
    assert_eq!(summary["kb_snapshot_version"], today);
    assert_eq!(
        summary["rule_pack_versions"],
        json!({ "angular_ts": PACK_VERSION, "dotnet_csharp": SEED_PACK_VERSION })
    );
    assert_eq!(summary["findings_total"], 6);
    assert_eq!(summary["by_class"]["code"], 2, "seed .NET rules still detect code findings");
    assert_eq!(h.fetcher.call_count(), 0, "scan performs zero fetches");
}

#[test]
fn oversized_osv_zip_entry_fails_update_now_with_kb_bad_format_and_keeps_the_last_good_version() {
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("oversized-zip", &feeds);
    grant_privacy(&h.engine);
    choose(&h.engine, "sample-dotnet");

    // A valid zip whose single entry exceeds MAX_ZIP_ENTRY_BYTES.
    let huge = vec![b' '; MAX_ZIP_ENTRY_BYTES as usize + 10];
    h.fetcher.add_route(
        OSV_NUGET_ALL_URL,
        zip_bytes(&[("GHSA-big.json".to_string(), huge)]),
    );

    let failure = err(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(failure.code, ErrorCode::KbBadFormat);
    assert_eq!(failure.details.as_ref().unwrap()["source"], "osv_nuget");

    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["state"], "error");
    assert_eq!(status["last_error_code"], "KB_BAD_FORMAT");
    assert_eq!(status["active_version"], "2026.12.21", "seed KB stays active");
    assert_eq!(status["origin"], "bundled_seed");
    assert_eq!(status["update_available"], false);
    assert!(status["last_checked_at"].is_string());
    for p in status["rule_packs"].as_array().unwrap() {
        assert_eq!(p["version"], SEED_PACK_VERSION);
        assert_eq!(p["signature_status"], "bundled_seed");
    }

    // Nothing was activated or left behind on disk.
    let kb_dir = h.dir.join("kb");
    assert!(!kb_dir.join("active.json").exists(), "no pointer written on failure");
    assert!(!kb_dir.join("snapshots").exists(), "no snapshot directory created");
    let staging_leftovers = fs::read_dir(kb_dir.join("staging"))
        .map(|rd| rd.count())
        .unwrap_or(0);
    assert_eq!(staging_leftovers, 0, "staging directory cleaned up");

    // The failed attempt is visible in history and not swallowed.
    let history = ok(h.engine.call("kb.history", json!({ "limit": 10 })));
    let items = history["items"].as_array().unwrap();
    assert!(!items.is_empty());
    assert_eq!(items[0]["status"], "failed");
    assert_eq!(items[0]["error_code"], "KB_BAD_FORMAT");
    let kb_run = items.iter().find(|i| i["kind"] == "kb").expect("kb run row");
    assert_eq!(kb_run["status"], "failed");
    assert_eq!(kb_run["trigger"], "manual");
    assert_eq!(kb_run["error_code"], "KB_BAD_FORMAT");
    assert!(kb_run["finished_at"].is_string());

    // The last good seed version still scans; scanning fetches nothing.
    let calls_before_scan = h.fetcher.call_count();
    let started = ok(h.engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(started["status"], "completed");
    assert_eq!(
        h.fetcher.call_count(),
        calls_before_scan,
        "scan performs zero fetches after a failed update"
    );
    let summary = ok(h.engine.call("scan.summary", json!({ "scan_id": started["scan_id"] })));
    assert_eq!(summary["kb_snapshot_version"], "2026.12.21");
    assert_eq!(
        summary["rule_pack_versions"],
        json!({ "angular_ts": SEED_PACK_VERSION, "dotnet_csharp": SEED_PACK_VERSION })
    );
    assert_eq!(summary["findings_total"], 6);
}

#[test]
fn consent_revoke_rearms_manual_gates_and_history_limit_is_clamped() {
    let today_owned = Utc::now().format("%Y.%m.%d").to_string();
    let today = today_owned.as_str();
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("revoke-history", &feeds);
    grant_privacy(&h.engine);
    choose(&h.engine, "clean-dotnet");

    // One successful update writes two history rows (kb + rule_pack).
    let update = ok(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(update["updated"], true);
    let all = ok(h.engine.call("kb.history", json!({})));
    assert_eq!(all["items"].as_array().unwrap().len(), 2);

    // limit 0 -> clamped to 1; large limits -> clamped to 100 (all 2 rows fit).
    let tiny = ok(h.engine.call("kb.history", json!({ "limit": 0 })));
    assert_eq!(tiny["items"].as_array().unwrap().len(), 1);
    let one = ok(h.engine.call("kb.history", json!({ "limit": 1 })));
    assert_eq!(one["items"].as_array().unwrap().len(), 1);
    for limit in [2u64, 10, 100, 1000, 100_000] {
        let page = ok(h.engine.call("kb.history", json!({ "limit": limit })));
        assert_eq!(page["items"].as_array().unwrap().len(), 2, "limit {limit}");
    }
    for params in [
        json!({ "limit": -1 }),
        json!({ "limit": "10" }),
        json!({ "limit": 1.5 }),
        json!({ "limit": 4_294_967_296u64 }),
        json!({ "limit": null, "extra": true }),
    ] {
        let bad = err(h.engine.call("kb.history", params.clone()));
        assert_eq!(bad.code, ErrorCode::InvalidParams, "params: {params} -> {bad:?}");
    }

    // Revoke the privacy consent: manual network commands are gated again and
    // perform zero fetches; local status/history remain readable.
    let id = ok(h.engine.call("consents.list", json!({})))["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(h.engine.call("consents.revoke", json!({ "id": id })));

    h.fetcher.reset_calls();
    let blocked = err(h.engine.call("kb.checkNow", json!({})));
    assert_eq!(blocked.code, ErrorCode::ConsentRequired);
    let blocked = err(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(blocked.code, ErrorCode::ConsentRequired);
    assert_eq!(h.fetcher.call_count(), 0, "gated calls never reach the fetcher");

    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["active_version"], today);
    assert_eq!(status["state"], "up_to_date");
    let history = ok(h.engine.call("kb.history", json!({})));
    assert_eq!(history["items"].as_array().unwrap().len(), 2);

    // Re-granting consent re-enables the gates; identical feeds -> no_update.
    grant_privacy(&h.engine);
    let again = ok(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(again["updated"], false);
    assert_eq!(again["kb_updated"], false);
    assert_eq!(again["rules_updated"], json!([]));
    assert_eq!(again["status"]["active_version"], today);
    assert_eq!(again["status"]["state"], "up_to_date");
    assert!(h.fetcher.call_count() > 0);
}
