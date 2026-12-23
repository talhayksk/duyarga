//! Round 2 (#05): knowledge-base + rule-pack update system through the core
//! command envelope, using deterministic fixture feeds and test signing keys
//! (no real network, no sleeping).

use chrono::{DateTime, Duration, TimeZone, Utc};
use duyarga_contract::event::Event;
use duyarga_contract::{ErrorCode, EventSink, Response};
use duyarga_core::{AutoTickOutcome, Engine, EngineConfig};
use duyarga_knowledge::devtools::*;
use duyarga_knowledge::feeds::*;
use duyarga_knowledge::signing::TrustedRuleKey;
use duyarga_knowledge::update::{read_active_pointer, RuleChannelEntry};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

static COUNTER: AtomicU32 = AtomicU32::new(0);
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const PACK_VERSION: &str = "2026.12.3";
const SEED_PACK_VERSION: &str = "2026.12.2";

#[derive(Default)]
struct Sink {
    events: Mutex<Vec<Event>>,
}

impl Sink {
    fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }
    fn kb_events(&self) -> Vec<Value> {
        self.events()
            .iter()
            .filter(|e| e.name() == Event::KB_UPDATED)
            .map(|e| e.payload())
            .collect()
    }
    fn clear(&self) {
        self.events.lock().unwrap().clear();
    }
}

impl EventSink for Sink {
    fn emit(&self, event: &Event) {
        self.events.lock().unwrap().push(event.clone());
    }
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
        "duyarga-core-kb-{}-{}-{}",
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
    sink: Arc<Sink>,
    fetcher: Arc<MemoryFetcher>,
    dir: PathBuf,
    trusted: Vec<TrustedRuleKey>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn open_harness(name: &str, feeds: &StandardFeeds, started_at: DateTime<Utc>) -> Harness {
    let dir = temp_dir(name);
    let sink = Arc::new(Sink::default());
    let fetcher = Arc::new(MemoryFetcher::new());
    feeds.install(&fetcher);
    let trusted = vec![feeds.trusted_key.clone()];
    let engine = Arc::new(
        Engine::open_with_config(
            &dir,
            sink.clone(),
            EngineConfig {
                fetcher: fetcher.clone(),
                rule_keys: trusted.clone(),
                channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
                started_at,
            },
        )
        .expect("engine opens"),
    );
    Harness {
        engine,
        sink,
        fetcher,
        dir,
        trusted,
    }
}

fn reopen(h: &Harness, started_at: DateTime<Utc>) -> (Arc<Engine>, Arc<Sink>) {
    let sink = Arc::new(Sink::default());
    let engine = Arc::new(
        Engine::open_with_config(
            &h.dir,
            sink.clone(),
            EngineConfig {
                fetcher: h.fetcher.clone(),
                rule_keys: h.trusted.clone(),
                channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
                started_at,
            },
        )
        .expect("engine reopens"),
    );
    (engine, sink)
}

fn ok(resp: Response) -> Value {
    match resp {
        Response::Success { result, .. } => result,
        Response::Failure { error, .. } => panic!("expected success, got error: {error:?}"),
    }
}

fn err(resp: Response) -> duyarga_contract::ApiError {
    match resp {
        Response::Failure { error, .. } => error,
        other => panic!("expected error envelope, got: {other:?}"),
    }
}

fn consent(engine: &Engine) -> Value {
    ok(engine.call(
        "consents.grant",
        json!({
            "kind": "privacy_onboarding",
            "text_id": "privacy.v1",
            "text_version": "1.0",
            "text_sha256": SHA,
            "subject_label": "Elif Kaya"
        }),
    ))
}

fn choose(engine: &Engine, fixture_name: &str) -> Value {
    ok(engine.call("workspace.choose", json!({ "path": fixture(fixture_name) })))
}

// ---------------------------------------------------------------------------
// consent + auto-update schedule gates
// ---------------------------------------------------------------------------

#[test]
fn nothing_is_fetched_before_consent_or_before_the_schedule_is_due() {
    // The update below is driven by the injected clock, so its snapshot
    // version is derived from that clock, not from the wall clock.
    let today_owned = (t0() + Duration::minutes(10)).format("%Y.%m.%d").to_string();
    let today = today_owned.as_str();
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("gates", &feeds, t0());
    assert_eq!(h.fetcher.call_count(), 0, "opening the engine performs no network access");

    // before privacy consent: manual update/check are blocked and fetch nothing
    let blocked = err(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(blocked.code, ErrorCode::ConsentRequired);
    let blocked = err(h.engine.call("kb.checkNow", json!({})));
    assert_eq!(blocked.code, ErrorCode::ConsentRequired);
    assert_eq!(h.engine.auto_update_tick(t0() + Duration::hours(1)), AutoTickOutcome::SkippedNoConsent);
    assert_eq!(h.fetcher.call_count(), 0);

    consent(&h.engine);
    // 9 minutes after start: not due yet
    assert_eq!(h.engine.auto_update_tick(t0() + Duration::minutes(9)), AutoTickOutcome::NotDue);
    assert_eq!(h.fetcher.call_count(), 0);

    // auto-update disabled via settings -> skipped even when due
    ok(h.engine.call(
        "settings.setMany",
        json!({ "values": { "auto_update_kb": false, "auto_update_rules": false } }),
    ));
    assert_eq!(h.engine.auto_update_tick(t0() + Duration::minutes(10)), AutoTickOutcome::SkippedDisabled);
    assert_eq!(h.fetcher.call_count(), 0);

    // re-enabled: due at start + 10 minutes, performs the update
    ok(h.engine.call(
        "settings.setMany",
        json!({ "values": { "auto_update_kb": true, "auto_update_rules": true } }),
    ));
    assert_eq!(
        h.engine.auto_update_tick(t0() + Duration::minutes(10)),
        AutoTickOutcome::Attempted { updated: true, error_code: None }
    );
    assert!(h.fetcher.call_count() > 0);
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["active_version"], today);
    assert_eq!(status["state"], "up_to_date");
    assert_eq!(status["last_checked_at"], "2026-12-22T09:10:00.000Z");

    // 24h interval: next tick one minute later is not due and fetches nothing
    let calls_after_update = h.fetcher.call_count();
    assert_eq!(
        h.engine.auto_update_tick(t0() + Duration::minutes(11)),
        AutoTickOutcome::NotDue
    );
    assert_eq!(h.fetcher.call_count(), calls_after_update);

    // same feeds one day later: due again, runs, nothing newer -> updated false
    assert_eq!(
        h.engine.auto_update_tick(t0() + Duration::minutes(10) + Duration::hours(24)),
        AutoTickOutcome::Attempted { updated: false, error_code: None }
    );
    assert!(h.fetcher.call_count() > calls_after_update);
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["active_version"], today);

    // revoking consent re-arms the gate for automatic updates too
    let consent_id = ok(h.engine.call("consents.list", json!({})))["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(h.engine.call("consents.revoke", json!({ "id": consent_id })));
    assert_eq!(
        h.engine.auto_update_tick(t0() + Duration::minutes(10) + Duration::hours(48)),
        AutoTickOutcome::SkippedNoConsent
    );
}

#[test]
fn auto_update_settings_control_kb_and_rule_updates_separately() {
    // Injected-clock update: version comes from the tick time passed to the engine.
    let today_owned = (t0() + Duration::minutes(10)).format("%Y.%m.%d").to_string();
    let today = today_owned.as_str();
    // auto_update_kb=false, auto_update_rules=true -> only the rule channel is fetched
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("rules-only", &feeds, t0());
    consent(&h.engine);
    ok(h.engine.call("settings.set", json!({ "key": "auto_update_kb", "value": false })));
    assert_eq!(
        h.engine.auto_update_tick(t0() + Duration::minutes(10)),
        AutoTickOutcome::Attempted { updated: true, error_code: None }
    );
    let calls = h.fetcher.calls();
    assert!(calls.iter().all(|c| !c.url.contains("storage.googleapis.com")), "KB feeds must not be fetched");
    assert!(calls.iter().any(|c| c.url == channel_manifest_url(RULE_PACK_CHANNEL_BASE_URL)));
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["active_version"], "2026.12.21", "seed KB stays active");
    assert_eq!(status["origin"], "bundled_seed");
    let packs = status["rule_packs"].as_array().unwrap();
    assert!(packs.iter().all(|p| p["version"] == PACK_VERSION && p["signature_status"] == "verified"));

    // auto_update_kb=true, auto_update_rules=false -> only KB feeds are fetched
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("kb-only", &feeds, t0());
    consent(&h.engine);
    ok(h.engine.call("settings.set", json!({ "key": "auto_update_rules", "value": false })));
    assert_eq!(
        h.engine.auto_update_tick(t0() + Duration::minutes(10)),
        AutoTickOutcome::Attempted { updated: true, error_code: None }
    );
    let calls = h.fetcher.calls();
    assert!(calls.iter().all(|c| !c.url.contains("rules.duyarga.invalid")));
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["active_version"], today);
    assert_eq!(status["origin"], "downloaded");
    let packs = status["rule_packs"].as_array().unwrap();
    assert!(packs.iter().all(|p| p["version"] == SEED_PACK_VERSION && p["signature_status"] == "bundled_seed"));
    // only the kb run row was recorded
    let history = ok(h.engine.call("kb.history", json!({})));
    let kinds: Vec<&str> = history["items"].as_array().unwrap().iter().map(|i| i["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, vec!["kb"]);
    assert_eq!(history["items"][0]["trigger"], "auto");
}

// ---------------------------------------------------------------------------
// manual updateNow end to end
// ---------------------------------------------------------------------------

#[test]
fn update_now_activates_snapshot_and_rule_packs_and_survives_restart() {
    let today_owned = Utc::now().format("%Y.%m.%d").to_string();
    let today = today_owned.as_str();
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("update", &feeds, t0());
    consent(&h.engine);

    // Scan BEFORE the update: seed KB (2026.12.21) and seed rule packs (2026.12.2).
    choose(&h.engine, "sample-dotnet");
    let scan_before = ok(h.engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(scan_before["status"], "completed");
    let old_scan_id = scan_before["scan_id"].as_str().unwrap().to_string();
    let old_session_id = scan_before["session_id"].as_str().unwrap().to_string();
    let old_findings = ok(h.engine.call(
        "findings.list",
        json!({ "session_id": old_session_id, "filter": { "origin": ["code"] } }),
    ));
    let old_first = old_findings["items"][0].clone();
    assert_eq!(old_first["rule_pack_version"], SEED_PACK_VERSION);
    let old_dep = ok(h.engine.call(
        "findings.list",
        json!({ "session_id": old_session_id, "filter": { "origin": ["dependency"] } }),
    ));
    assert_eq!(old_dep["items"].as_array().unwrap().len(), 1);
    assert!(old_dep["items"][0]["dependency"]["kev"].is_null(), "seed KB has no KEV rows");
    assert!(old_dep["items"][0]["dependency"]["epss"].is_null(), "seed KB has no EPSS row for this CVE");
    let old_summary = ok(h.engine.call("scan.summary", json!({ "scan_id": old_scan_id })));
    assert_eq!(old_summary["kb_snapshot_version"], "2026.12.21");
    // scanning itself did not fetch anything (offline scan path)
    assert_eq!(h.fetcher.call_count(), 0);

    h.sink.clear();
    let update = ok(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(update["updated"], true);
    assert_eq!(update["kb_updated"], true);
    assert_eq!(update["previous_version"], "2026.12.21");
    assert_eq!(update["rules_updated"], json!(["dotnet_csharp", "angular_ts"]));
    let status = &update["status"];
    assert_eq!(status["active_version"], today);
    assert_eq!(status["origin"], "downloaded");
    assert_eq!(status["signature_status"], "unsigned_https");
    assert_eq!(status["state"], "up_to_date");
    assert_eq!(status["update_available"], false);
    assert_eq!(status["counts"], json!({ "advisories": 3, "kev": 1, "epss": 2 }));
    assert!(status["source_label"].as_str().unwrap().contains("CISA KEV"));
    assert!(status["last_checked_at"].is_string());
    assert!(status["last_success_at"].is_string());
    assert!(status["last_error_code"].is_null());
    let packs = status["rule_packs"].as_array().unwrap();
    assert_eq!(packs.len(), 2);
    for pack in packs {
        assert_eq!(pack["version"], PACK_VERSION);
        assert_eq!(pack["state"], "active");
        assert_eq!(pack["signature_status"], "verified");
        assert_eq!(pack["signer_key_id"], "duyarga-rules-test-11");
    }

    // event sequence: updating -> up_to_date
    assert_eq!(
        h.sink.kb_events(),
        vec![
            json!({ "state": "updating", "active_version": "2026.12.21" }),
            json!({ "state": "up_to_date", "active_version": today }),
        ]
    );

    // on-disk layout: active pointer, snapshot dir + manifest, installed rule files
    let kb_dir = h.dir.join("kb");
    let pointer = read_active_pointer(&kb_dir).expect("active.json written");
    assert_eq!(pointer.kb_version.as_deref(), Some(today));
    assert_eq!(pointer.origin.as_deref(), Some("downloaded"));
    assert_eq!(pointer.rule_packs.len(), 2);
    assert_eq!(pointer.rule_packs["dotnet_csharp"].version, PACK_VERSION);
    assert!(!kb_dir.join("active.json.tmp").exists(), "temp pointer file is renamed away");
    let snap_dir = kb_dir.join("snapshots").join(today);
    assert!(snap_dir.join("kb.db").exists());
    let manifest: Value = serde_json::from_str(&fs::read_to_string(snap_dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["schema"], "duyarga.kbsnapshot/v1");
    assert_eq!(manifest["counts"], json!({ "advisories": 3, "kev": 1, "epss": 2 }));
    let sources = manifest["sources"].as_array().unwrap();
    assert!(sources.iter().any(|s| s["licence"].as_str().unwrap().contains("CC-BY-4.0")));
    assert!(sources.iter().all(|s| s["sha256"].as_str().unwrap().len() == 64));
    assert!(!kb_dir.join("staging").join(today).exists(), "staging dir is moved/cleaned");
    assert!(kb_dir.join("rules").join(format!("dotnet_csharp-{PACK_VERSION}.rulepack.json")).exists());
    assert!(kb_dir.join("rules").join(format!("dotnet_csharp-{PACK_VERSION}.manifest.json")).exists());
    // seed stays on disk as the bundled fallback
    assert!(kb_dir.join("seed").join("2026.12.21").join("kb.db").exists());

    // history: one kb + one rule_pack run, both succeeded
    h.sink.clear();
    let history = ok(h.engine.call("kb.history", json!({})));
    let items = history["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let kb_run = items.iter().find(|i| i["kind"] == "kb").unwrap();
    assert_eq!(kb_run["trigger"], "manual");
    assert_eq!(kb_run["status"], "succeeded");
    assert_eq!(kb_run["from_version"], "2026.12.21");
    assert_eq!(kb_run["to_version"], today);
    assert_eq!(kb_run["source"], "osv+kev+epss");
    assert!(kb_run["bytes_in"].as_u64().unwrap() > 0);
    assert!(kb_run["error_code"].is_null());
    let rule_run = items.iter().find(|i| i["kind"] == "rule_pack").unwrap();
    assert_eq!(rule_run["status"], "succeeded");
    assert_eq!(rule_run["from_version"], format!("angular_ts={SEED_PACK_VERSION},dotnet_csharp={SEED_PACK_VERSION}"));
    assert_eq!(rule_run["to_version"], format!("angular_ts={PACK_VERSION},dotnet_csharp={PACK_VERSION}"));
    assert_eq!(rule_run["source"], "rule_channel");
    assert_eq!(ok(h.engine.call("kb.history", json!({ "limit": 1 })))["items"].as_array().unwrap().len(), 1);

    // a scan AFTER the update records the new versions and the new KB data
    h.fetcher.reset_calls();
    let scan_after = ok(h.engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(scan_after["status"], "completed");
    assert_eq!(h.fetcher.call_count(), 0, "scanning never fetches");
    let new_scan_id = scan_after["scan_id"].as_str().unwrap().to_string();
    let new_summary = ok(h.engine.call("scan.summary", json!({ "scan_id": new_scan_id })));
    assert_eq!(new_summary["kb_snapshot_version"], today);
    assert_eq!(
        new_summary["rule_pack_versions"],
        json!({ "angular_ts": PACK_VERSION, "dotnet_csharp": PACK_VERSION })
    );
    let new_session_id = scan_after["session_id"].as_str().unwrap().to_string();
    let new_findings = ok(h.engine.call(
        "findings.list",
        json!({ "session_id": new_session_id, "filter": { "origin": ["dependency"] } }),
    ));
    // the dependency finding produced by the post-update scan carries the data
    // of the downloaded KB: KEV feed present -> kev=false (not listed), EPSS=0.33
    let deps: Vec<&Value> = new_findings["items"].as_array().unwrap().iter().collect();
    let new_dep = deps
        .iter()
        .find(|d| d["dependency"]["kev"] == json!(false))
        .expect("dependency finding of the new scan (KEV known, not listed)");
    assert_eq!(new_dep["dependency"]["name"], "Newtonsoft.Json");
    assert!((new_dep["dependency"]["epss"].as_f64().unwrap() - 0.33).abs() < 1e-9);
    assert_eq!(new_dep["rule_pack_version"], Value::Null);
    assert!(new_dep["fix_guidance"]["summary"].as_str().unwrap().contains("13.0.1"));

    // the previous scan record keeps its own versions
    let old_again = ok(h.engine.call("scan.get", json!({ "scan_id": old_scan_id })));
    assert_eq!(old_again["kb_snapshot_version"], "2026.12.21");
    assert_eq!(old_again["rule_pack_versions"]["dotnet_csharp"], SEED_PACK_VERSION);
    // the old finding keeps its rule-pack version too
    let old_finding = ok(h.engine.call("findings.get", json!({ "finding_id": old_first["finding_id"] })));
    assert_eq!(old_finding["rule_pack_version"], SEED_PACK_VERSION);

    // a second updateNow with identical feeds is a no_update (no new snapshot written)
    let again = ok(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(again["updated"], false);
    assert_eq!(again["kb_updated"], false);
    assert_eq!(again["rules_updated"], json!([]));
    assert_eq!(again["status"]["active_version"], today);
    let history = ok(h.engine.call("kb.history", json!({})));
    assert_eq!(history["items"].as_array().unwrap().len(), 4);
    assert_eq!(
        history["items"].as_array().unwrap().iter().filter(|i| i["status"] == "no_update").count(),
        2
    );

    // restart: the downloaded snapshot + installed rule packs stay active, no fetch on open
    h.fetcher.reset_calls();
    let (reopened, _sink2) = reopen(&h, t0() + Duration::hours(2));
    assert_eq!(h.fetcher.call_count(), 0, "opening performs no network access");
    let status = ok(reopened.call("kb.status", json!({})));
    assert_eq!(status["active_version"], today);
    assert_eq!(status["origin"], "downloaded");
    assert_eq!(status["signature_status"], "unsigned_https");
    assert_eq!(status["counts"], json!({ "advisories": 3, "kev": 1, "epss": 2 }));
    assert!(status["last_success_at"].is_string());
    assert_eq!(status["state"], "up_to_date");
    let packs = status["rule_packs"].as_array().unwrap();
    assert!(packs.iter().all(|p| p["version"] == PACK_VERSION && p["signature_status"] == "verified"));
    assert_eq!(reopened.kb_db_path(), kb_dir.join("snapshots").join(today).join("kb.db"));
    // history survives restart
    let history = ok(reopened.call("kb.history", json!({})));
    assert_eq!(history["items"].as_array().unwrap().len(), 4);
    // scanning after restart uses the new versions
    let scan = ok(reopened.call("scan.start", json!({ "kind": "passive" })));
    let summary = ok(reopened.call("scan.summary", json!({ "scan_id": scan["scan_id"] })));
    assert_eq!(summary["kb_snapshot_version"], today);
    assert_eq!(summary["rule_pack_versions"]["dotnet_csharp"], PACK_VERSION);
}

#[test]
fn same_day_update_replaces_the_snapshot_and_prunes_old_directories() {
    let today_owned = Utc::now().format("%Y.%m.%d").to_string();
    let today = today_owned.as_str();
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("same-day", &feeds, t0());
    consent(&h.engine);
    choose(&h.engine, "clean-dotnet");
    ok(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(ok(h.engine.call("kb.status", json!({})))["counts"]["advisories"], 3);

    // new data later the same day: add a second NuGet advisory
    let mut extra = nuget_advisory_fixture();
    extra["id"] = json!("GHSA-test-serilog-0001");
    extra["summary"] = json!("Test fixture advisory for Serilog");
    extra["aliases"] = json!([]);
    extra["affected"][0]["package"]["name"] = json!("Serilog");
    extra["affected"][0]["ranges"][0]["events"][1]["fixed"] = json!("4.0.1");
    h.fetcher.add_route(OSV_NUGET_ALL_URL, osv_zip_from_records(&[nuget_advisory_fixture(), extra.clone()]));
    h.fetcher.add_route(OSV_NUGET_MODIFIED_URL, b"2026-12-22T10:00:00Z,GHSA-test-serilog-0001\n".to_vec());
    h.fetcher.add_route(&epss_fixture_url(), epss_fixture_json());

    let update = ok(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(update["updated"], true);
    assert_eq!(update["kb_updated"], true);
    assert_eq!(update["status"]["active_version"], today, "same-day version");
    assert_eq!(update["status"]["counts"], json!({ "advisories": 4, "kev": 1, "epss": 2 }));

    let scans = ok(h.engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(scans["status"], "completed");
    let summary = ok(h.engine.call("scan.summary", json!({ "scan_id": scans["scan_id"] })));
    assert_eq!(summary["kb_snapshot_version"], today);
    // the previous directory stays readable until the next successful update;
    // the newly activated snapshot lives in a fresh same-day directory
    let kb_dir = h.dir.join("kb");
    let pointer = read_active_pointer(&kb_dir).expect("active pointer");
    assert_eq!(pointer.kb_version.as_deref(), Some(today), "the public version stays the build date");
    let active_dir = pointer.snapshot_dir().expect("snapshot dir").to_string();
    assert_ne!(active_dir, today, "same-day replacement uses a fresh directory (Windows locks open db files)");
    assert!(active_dir.starts_with(today));
    assert!(kb_dir.join("snapshots").join(&active_dir).join("kb.db").exists());
    let mut names: Vec<String> = fs::read_dir(kb_dir.join("snapshots"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    let mut expected = vec![today.to_string(), active_dir.clone()];
    expected.sort();
    assert_eq!(names, expected, "current + previous snapshot directories are kept");
    assert!(!kb_dir.join("staging").join(&active_dir).exists(), "staging dir is moved into place");
    // reopening activates the directory named in the pointer
    h.fetcher.reset_calls();
    let (reopened, _sink2) = reopen(&h, t0() + Duration::hours(3));
    let status = ok(reopened.call("kb.status", json!({})));
    assert_eq!(status["counts"], json!({ "advisories": 4, "kev": 1, "epss": 2 }));
    assert_eq!(reopened.kb_db_path(), kb_dir.join("snapshots").join(&active_dir).join("kb.db"));
}

// ---------------------------------------------------------------------------
// failures keep the last good version
// ---------------------------------------------------------------------------

#[test]
fn tampered_rule_packs_are_rejected_and_last_good_versions_survive() {
    let today_owned = Utc::now().format("%Y.%m.%d").to_string();
    let today = today_owned.as_str();
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("tampered", &feeds, t0());
    consent(&h.engine);
    choose(&h.engine, "sample-dotnet");
    ok(h.engine.call("kb.updateNow", json!({})));
    let pointer_before = read_active_pointer(&h.dir.join("kb")).unwrap();

    // 1) channel advertises 2026.12.4 but the dotnet pack bytes were tampered after signing
    let newer = standard_feeds("2026.12.4", RULE_PACK_CHANNEL_BASE_URL, 11);
    for (url, bytes) in &newer.routes {
        h.fetcher.add_route(url, bytes.clone());
    }
    let tampered_url = pack_url(RULE_PACK_CHANNEL_BASE_URL, "dotnet_csharp", "2026.12.4");
    let mut bytes = newer.routes.get(&tampered_url).unwrap().clone();
    bytes.extend_from_slice(b"\n // injected");
    h.fetcher.add_route(&tampered_url, bytes);

    h.sink.clear();
    // Snapshot directories present before the tampered attempt (the first
    // update already created today's snapshot; the failed attempt must add none).
    let snapshot_dirs_before = {
        let mut names: Vec<String> = fs::read_dir(h.dir.join("kb").join("snapshots"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    };
    let failure = err(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(failure.code, ErrorCode::RulePackBadSignature);
    assert_eq!(failure.details.as_ref().unwrap()["source"], "rule_channel");
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["active_version"], today, "KB snapshot not switched either");
    assert_eq!(status["state"], "error");
    assert_eq!(status["update_available"], false);
    assert_eq!(status["last_error_code"], "RULE_PACK_BAD_SIGNATURE");
    assert!(status["last_checked_at"].is_string());
    let packs = status["rule_packs"].as_array().unwrap();
    assert!(packs.iter().all(|p| p["version"] == PACK_VERSION), "previous rule packs stay active");
    assert_eq!(read_active_pointer(&h.dir.join("kb")).unwrap(), pointer_before);
    assert!(!h.dir.join("kb").join("rules").join("dotnet_csharp-2026.12.4.rulepack.json").exists());
    let snapshot_dirs_after = {
        let mut names: Vec<String> = fs::read_dir(h.dir.join("kb").join("snapshots"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    };
    assert_eq!(
        snapshot_dirs_after, snapshot_dirs_before,
        "the tampered update created no snapshot directory"
    );
    assert_eq!(
        h.sink.kb_events(),
        vec![
            json!({ "state": "updating", "active_version": today }),
            json!({ "state": "error", "active_version": today, "error_code": "RULE_PACK_BAD_SIGNATURE" }),
        ]
    );
    let history = ok(h.engine.call("kb.history", json!({ "limit": 2 })));
    for item in history["items"].as_array().unwrap() {
        assert_eq!(item["status"], "failed");
        assert_eq!(item["error_code"], "RULE_PACK_BAD_SIGNATURE");
        assert!(item["finished_at"].is_string());
    }
    // scanning keeps working offline with the last good KB + rule packs
    let scan = ok(h.engine.call("scan.start", json!({ "kind": "passive" })));
    let summary = ok(h.engine.call("scan.summary", json!({ "scan_id": scan["scan_id"] })));
    assert_eq!(summary["kb_snapshot_version"], today);
    assert_eq!(summary["rule_pack_versions"]["dotnet_csharp"], PACK_VERSION);
    let pack_count = summary["findings_total"].as_u64().unwrap();
    assert!(pack_count >= 6);

    // 2) a validly signed pack with invalid rule-pack format -> RULE_PACK_BAD_FORMAT
    let bad_pack = br#"{"schema":"duyarga.rulepack/v1","pack_id":"dotnet_csharp","version":"2026.12.5","language":"csharp","engine_min_version":"1.0.0","released_at":"2026-12-22","rules":[]}"#.to_vec();
    let manifest = signed_manifest_for(
        &feeds.signing_key,
        &feeds.trusted_key.key_id,
        "dotnet_csharp",
        "2026.12.5",
        "1.0.0",
        "2026-12-22",
        &bad_pack,
    );
    let entries = vec![RuleChannelEntry {
        manifest,
        path: Some("packs/dotnet_csharp-2026.12.5.rulepack.json".into()),
    }];
    h.fetcher.add_route(&channel_manifest_url(RULE_PACK_CHANNEL_BASE_URL), channel_manifest_json(&entries));
    h.fetcher.add_route(&pack_url(RULE_PACK_CHANNEL_BASE_URL, "dotnet_csharp", "2026.12.5"), bad_pack);
    let failure = err(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(failure.code, ErrorCode::RulePackBadFormat);
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["state"], "error");
    assert_eq!(status["last_error_code"], "RULE_PACK_BAD_FORMAT");
    assert_eq!(status["active_version"], today);

    // 3) unknown signing key -> RULE_PACK_BAD_SIGNATURE
    let rogue = standard_feeds("2026.12.6", RULE_PACK_CHANNEL_BASE_URL, 77);
    for (url, bytes) in &rogue.routes {
        h.fetcher.add_route(url, bytes.clone());
    }
    let failure = err(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(failure.code, ErrorCode::RulePackBadSignature);
    assert_eq!(ok(h.engine.call("kb.status", json!({})))["active_version"], today);
}

#[test]
fn offline_and_feed_failures_keep_the_last_good_version() {
    let today_owned = Utc::now().format("%Y.%m.%d").to_string();
    let today = today_owned.as_str();
    // offline during updateNow -> OFFLINE
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("offline", &feeds, t0());
    consent(&h.engine);
    choose(&h.engine, "clean-dotnet");
    h.fetcher.add_error(OSV_NUGET_ALL_URL, FetchError::new(FetchErrorKind::Offline, "offline (test)"));
    h.sink.clear();
    let failure = err(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(failure.code, ErrorCode::Offline);
    assert_eq!(failure.details.as_ref().unwrap()["source"], "osv_nuget");
    assert_eq!(failure.details.as_ref().unwrap()["retryable"], true);
    assert_eq!(failure.details.as_ref().unwrap()["retryable"], true);
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["state"], "offline");
    assert_eq!(status["last_error_code"], "OFFLINE");
    assert_eq!(status["active_version"], "2026.12.21");
    assert_eq!(status["update_available"], false);
    assert_eq!(
        h.sink.kb_events(),
        vec![
            json!({ "state": "updating", "active_version": "2026.12.21" }),
            json!({ "state": "offline", "active_version": "2026.12.21", "error_code": "OFFLINE" }),
        ]
    );
    assert!(!h.dir.join("kb").join("active.json").exists(), "no pointer written on failure");
    let history = ok(h.engine.call("kb.history", json!({})));
    for item in history["items"].as_array().unwrap() {
        assert_eq!(item["status"], "offline");
        assert_eq!(item["error_code"], "OFFLINE");
    }
    // the last good (seed) version still scans offline
    let scan = ok(h.engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(scan["status"], "completed");
    let summary = ok(h.engine.call("scan.summary", json!({ "scan_id": scan["scan_id"] })));
    assert_eq!(summary["kb_snapshot_version"], "2026.12.21");
    assert_eq!(summary["findings_total"], 0);

    // checkNow while offline -> OFFLINE, no runtime corruption
    for url in [OSV_NUGET_MODIFIED_URL, OSV_NPM_MODIFIED_URL, KEV_URL] {
        h.fetcher.add_error(url, FetchError::new(FetchErrorKind::Offline, "offline (test)"));
    }
    let failure = err(h.engine.call("kb.checkNow", json!({})));
    assert_eq!(failure.code, ErrorCode::Offline);
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["state"], "offline");
    assert_eq!(status["last_error_code"], "OFFLINE");
    let history = ok(h.engine.call("kb.history", json!({ "limit": 1 })));
    assert_eq!(history["items"][0]["kind"], "version_metadata");
    assert_eq!(history["items"][0]["status"], "offline");

    // malformed KEV JSON -> KB_BAD_FORMAT (nothing activated)
    let h = open_harness("bad-format", &feeds, t0());
    consent(&h.engine);
    h.fetcher.add_route(KEV_URL, b"this is not json".to_vec());
    let failure = err(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(failure.code, ErrorCode::KbBadFormat);
    assert_eq!(failure.details.as_ref().unwrap()["source"], "kev");
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["state"], "error");
    assert_eq!(status["last_error_code"], "KB_BAD_FORMAT");
    assert_eq!(status["active_version"], "2026.12.21");

    // HTTP 503 from a KB feed -> KB_HTTP_STATUS with the status in details
    let h = open_harness("http-503", &feeds, t0());
    consent(&h.engine);
    h.fetcher.add_error(KEV_URL, FetchError::new(FetchErrorKind::HttpStatus(503), "service unavailable (test)"));
    let failure = err(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(failure.code, ErrorCode::KbHttpStatus);
    assert_eq!(failure.details.as_ref().unwrap()["status"], 503);
    assert_eq!(failure.details.as_ref().unwrap()["retryable"], true);

    // rule channel 404 -> RULE_PACK_NETWORK, and the KB part is not activated either
    let h = open_harness("rule-404", &feeds, t0());
    consent(&h.engine);
    h.fetcher.remove_route(&channel_manifest_url(RULE_PACK_CHANNEL_BASE_URL));
    let failure = err(h.engine.call("kb.updateNow", json!({})));
    assert_eq!(failure.code, ErrorCode::RulePackNetwork);
    assert_eq!(failure.details.as_ref().unwrap()["status"], 404);
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["active_version"], "2026.12.21", "KB snapshot is not activated when rules fail");
    assert!(status["rule_packs"].as_array().unwrap().iter().all(|p| p["version"] == SEED_PACK_VERSION));
    assert!(!h.dir.join("kb").join("active.json").exists());
    assert!(!h.dir.join("kb").join("snapshots").join(today).exists());
    assert!(!h.dir.join("kb").join("staging").join(today).exists(), "staging cleaned up");
    assert!(!h.dir.join("kb").join("rules").exists() || fs::read_dir(h.dir.join("kb").join("rules")).unwrap().next().is_none());
}

// ---------------------------------------------------------------------------
// checkNow
// ---------------------------------------------------------------------------

#[test]
fn check_now_reports_newer_feeds_and_changes_without_installing() {
    let today_owned = Utc::now().format("%Y.%m.%d").to_string();
    let today = today_owned.as_str();
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("check", &feeds, t0());
    consent(&h.engine);
    let scan_calls_before = h.fetcher.call_count();
    assert_eq!(scan_calls_before, 0);

    // seed active: any reachable feed is newer
    h.sink.clear();
    let checked = ok(h.engine.call("kb.checkNow", json!({})));
    assert_eq!(checked["active_version"], "2026.12.21");
    assert_eq!(checked["kb_update_available"], true);
    assert_eq!(checked["rules_update_available"], true);
    assert_eq!(checked["available_version"], today);
    assert_eq!(checked["newer_rule_packs"], json!(["dotnet_csharp", "angular_ts"]));
    assert!(checked["checked_at"].is_string());
    // a check never downloads the bulk zips / packs; it only installs nothing
    let calls = h.fetcher.calls();
    assert!(calls.iter().all(|c| !c.url.ends_with("all.zip") && !c.url.contains("/packs/")));
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["state"], "update_available");
    assert_eq!(status["update_available"], true);
    assert_eq!(status["active_version"], "2026.12.21");
    assert_eq!(
        h.sink.kb_events(),
        vec![json!({ "state": "update_available", "active_version": "2026.12.21" })]
    );
    let history = ok(h.engine.call("kb.history", json!({})));
    assert_eq!(history["items"][0]["kind"], "version_metadata");
    assert_eq!(history["items"][0]["status"], "succeeded");
    assert_eq!(history["items"][0]["trigger"], "manual");
    assert_eq!(history["items"][0]["to_version"], today);

    // install, then check again with unchanged feeds -> nothing newer
    ok(h.engine.call("kb.updateNow", json!({})));
    h.sink.clear();
    let checked = ok(h.engine.call("kb.checkNow", json!({})));
    assert_eq!(checked["active_version"], today);
    assert_eq!(checked["kb_update_available"], false);
    assert_eq!(checked["rules_update_available"], false);
    assert!(checked["available_version"].is_null());
    assert_eq!(checked["newer_rule_packs"], json!([]));
    let status = ok(h.engine.call("kb.status", json!({})));
    assert_eq!(status["state"], "up_to_date");
    assert_eq!(status["update_available"], false);
    assert_eq!(
        h.sink.kb_events(),
        vec![json!({ "state": "up_to_date", "active_version": today })]
    );
    let history = ok(h.engine.call("kb.history", json!({ "limit": 1 })));
    assert_eq!(history["items"][0]["status"], "no_update");

    // feed change detected via modified_id.csv hash -> kb update available only
    h.fetcher.add_route(OSV_NPM_MODIFIED_URL, b"2026-12-22T12:00:00Z,GHSA-new-entry\n".to_vec());
    let checked = ok(h.engine.call("kb.checkNow", json!({})));
    assert_eq!(checked["kb_update_available"], true);
    assert_eq!(checked["rules_update_available"], false);
    assert_eq!(checked["available_version"], today);
    assert_eq!(ok(h.engine.call("kb.status", json!({})))["state"], "update_available");

    // channel advertises newer rule packs -> rules update available only
    h.fetcher.add_route(OSV_NPM_MODIFIED_URL, modified_csv_fixture("npm"));
    let newer = standard_feeds("2026.12.9", RULE_PACK_CHANNEL_BASE_URL, 11);
    for (url, bytes) in &newer.routes {
        if url.contains("rules.duyarga.invalid") {
            h.fetcher.add_route(url, bytes.clone());
        }
    }
    let checked = ok(h.engine.call("kb.checkNow", json!({})));
    assert_eq!(checked["kb_update_available"], false);
    assert_eq!(checked["rules_update_available"], true);
    assert_eq!(checked["newer_rule_packs"], json!(["dotnet_csharp", "angular_ts"]));
    assert_eq!(ok(h.engine.call("kb.status", json!({})))["active_version"], today);
}

// ---------------------------------------------------------------------------
// validation + envelope details
// ---------------------------------------------------------------------------

#[test]
fn kb_commands_validate_params_and_errors() {
    let feeds = standard_feeds(PACK_VERSION, RULE_PACK_CHANNEL_BASE_URL, 11);
    let h = open_harness("validation", &feeds, t0());
    // kb.history works before consent (local metadata) and validates params
    let history = ok(h.engine.call("kb.history", json!({})));
    assert_eq!(history["items"], json!([]));
    let bad = err(h.engine.call("kb.history", json!({ "limit": "many" })));
    assert_eq!(bad.code, ErrorCode::InvalidParams);
    let bad = err(h.engine.call("kb.history", json!({ "limit": 5, "unexpected": true })));
    assert_eq!(bad.code, ErrorCode::InvalidParams);
    let bad = err(h.engine.call("kb.history", json!([1, 2, 3])));
    assert_eq!(bad.code, ErrorCode::InvalidParams);

    consent(&h.engine);
    // The allowlist only permits static feed hosts plus the host of the
    // configured rule-channel base: a failing channel never contacts any other
    // host, and a failed check records the error while keeping the seed active.
    let dir = temp_dir("blocked-host");
    let sink = Arc::new(Sink::default());
    let fetcher = Arc::new(MemoryFetcher::new());
    feeds.install(&fetcher);
    let engine = Engine::open_with_config(
        &dir,
        sink.clone(),
        EngineConfig {
            fetcher: fetcher.clone(),
            rule_keys: vec![feeds.trusted_key.clone()],
            channel_base: "https://evil.example.com/v1".to_string(),
            started_at: t0(),
        },
    )
    .unwrap();
    consent(&engine);
    let failure = err(engine.call("kb.checkNow", json!({})));
    assert_eq!(failure.code, ErrorCode::RulePackNetwork);
    assert_eq!(failure.details.as_ref().unwrap()["source"], "rule_channel");
    let calls = fetcher.calls();
    assert!(!calls.is_empty(), "the allowlisted metadata feeds are still checked");
    assert!(
        calls
            .iter()
            .all(|c| c.url.starts_with("https://storage.googleapis.com/")
                || c.url == KEV_URL
                || c.url.starts_with("https://evil.example.com/v1/")),
        "only allowlisted hosts (and the configured channel base) are contacted"
    );
    let status = ok(engine.call("kb.status", json!({})));
    assert_eq!(status["state"], "error");
    assert_eq!(status["last_error_code"], "RULE_PACK_NETWORK");
    assert_eq!(status["active_version"], "2026.12.21");
    drop(engine);
    let _ = fs::remove_dir_all(&dir);
}