//! QA round 2 acceptance tests for tickets #03 (.NET/C# rules) and #04
//! (Angular/TypeScript rules), added by the QA stage.
//!
//! The round-2 rules (`DUY-NET-004`, `DUY-NET-005`, `DUY-NG-003`, `DUY-NG-005`)
//! are exercised end to end through the real passive scan pipeline
//! (`workspace.choose` -> `scan.start` -> `findings.list`/`scan.summary`), not
//! only through the rule-engine unit tests: each test copies a clean fixture
//! project to a temp directory, optionally adds the round-2 vulnerable source
//! file, and inspects the persisted findings. The injected `MemoryFetcher`
//! proves the scan path performs zero network requests.

use chrono::Utc;
use duyarga_contract::event::Event;
use duyarga_contract::{ApiError, EventSink, Response};
use duyarga_core::{Engine, EngineConfig};
use duyarga_knowledge::devtools::MemoryFetcher;
use duyarga_knowledge::feeds::RULE_PACK_CHANNEL_BASE_URL;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

static COUNTER: AtomicU32 = AtomicU32::new(0);
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SEED_PACK_VERSION: &str = "2026.12.2";

struct NoopSink;
impl EventSink for NoopSink {
    fn emit(&self, _event: &Event) {}
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-qa-r2-rules-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copy_dir(&src, &dst);
        } else {
            fs::copy(&src, &dst).unwrap();
        }
    }
}

struct Harness {
    engine: Arc<Engine>,
    fetcher: Arc<MemoryFetcher>,
    dir: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn open_harness(name: &str) -> Harness {
    let dir = temp_dir(name);
    let fetcher = Arc::new(MemoryFetcher::new());
    let engine = Engine::open_with_config(
        &dir.join("data"),
        Arc::new(NoopSink),
        EngineConfig {
            fetcher: fetcher.clone(),
            rule_keys: vec![],
            channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
            started_at: Utc::now(),
        },
    )
    .expect("engine opens offline");
    Harness {
        engine: Arc::new(engine),
        fetcher,
        dir,
    }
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

fn scan_workspace(engine: &Engine, path: &Path) -> (Value, String, String) {
    let chosen = ok(engine.call(
        "workspace.choose",
        json!({ "path": path.to_string_lossy() }),
    ));
    let started = ok(engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(started["status"], "completed");
    let session_id = started["session_id"].as_str().unwrap().to_string();
    let scan_id = started["scan_id"].as_str().unwrap().to_string();
    (chosen, session_id, scan_id)
}

/// Groups the session's findings by rule id, keeping the full JSON items.
fn findings_by_rule(engine: &Engine, session_id: &str) -> BTreeMap<String, Vec<Value>> {
    let list = ok(engine.call(
        "findings.list",
        json!({ "session_id": session_id, "limit": 200 }),
    ));
    let mut by_rule: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for item in list["items"].as_array().unwrap() {
        let rule = item["rule_id"].as_str().unwrap_or("<none>").to_string();
        by_rule.entry(rule).or_default().push(item.clone());
    }
    by_rule
}

/// Every finding produced by a code rule must carry its CWE, severity,
/// location, description and deterministic fix guidance.
fn assert_code_finding(item: &Value, rule: &str, cwe: &str, severity: &str, file: &str) {
    assert_eq!(item["rule_id"], rule, "item: {item}");
    assert_eq!(item["origin"], "code", "item: {item}");
    assert_eq!(item["cwe_id"], cwe, "item: {item}");
    assert!(
        item["cwe_title"].as_str().map(|s| !s.is_empty()).unwrap_or(false),
        "cwe_title must be present: {item}"
    );
    assert_eq!(item["severity"], severity, "item: {item}");
    assert!(
        item["title"].as_str().map(|s| !s.is_empty()).unwrap_or(false),
        "title: {item}"
    );
    assert!(
        item["description"].as_str().map(|s| s.len() > 10).unwrap_or(false),
        "short description: {item}"
    );
    assert_eq!(item["status"], "open", "new findings start open: {item}");
    let loc = &item["location"];
    assert!(
        loc["file"].as_str().unwrap_or("").replace('\\', "/").ends_with(file),
        "location file must be {file}: {item}"
    );
    assert!(
        loc["start_line"].as_u64().unwrap_or(0) >= 1,
        "location must include a line number: {item}"
    );
    assert!(
        loc["end_line"].as_u64().unwrap_or(0) >= loc["start_line"].as_u64().unwrap_or(0),
        "end line >= start line: {item}"
    );
    let guidance = &item["fix_guidance"];
    assert!(
        guidance["summary"].as_str().map(|s| !s.is_empty()).unwrap_or(false),
        "deterministic fix summary: {item}"
    );
    assert!(
        guidance["steps"].as_array().map(|a| !a.is_empty()).unwrap_or(false),
        "fix steps: {item}"
    );
    assert_eq!(
        item["rule_pack_version"], SEED_PACK_VERSION,
        "finding records the rule pack version it was produced with: {item}"
    );
}

#[test]
fn round2_dotnet_rules_are_detected_end_to_end_by_the_passive_scan() {
    let h = open_harness("dotnet");
    grant_privacy(&h.engine);

    // A clean .NET project plus fixtures/rules-dotnet/Vulnerable.cs.
    let ws = h.dir.join("ws-dotnet");
    copy_dir(&fixtures().join("clean-dotnet"), &ws);
    fs::copy(
        fixtures().join("rules-dotnet/Vulnerable.cs"),
        ws.join("Vulnerable.cs"),
    )
    .unwrap();

    let (chosen, session_id, scan_id) = scan_workspace(&h.engine, &ws);
    assert_eq!(chosen["detection"]["kind"], "dotnet");
    assert_eq!(
        h.fetcher.call_count(),
        0,
        "passive scan with the round-2 rules performs zero network requests"
    );

    let by_rule = findings_by_rule(&h.engine, &session_id);
    let rules: Vec<&String> = by_rule.keys().collect();
    assert_eq!(rules, vec!["DUY-NET-004", "DUY-NET-005"], "only the two new .NET rules fire");

    let net004 = &by_rule["DUY-NET-004"];
    assert_eq!(net004.len(), 1);
    assert_code_finding(&net004[0], "DUY-NET-004", "CWE-321", "high", "Vulnerable.cs");
    let net005 = &by_rule["DUY-NET-005"];
    assert_eq!(net005.len(), 1);
    assert_code_finding(&net005[0], "DUY-NET-005", "CWE-352", "medium", "Vulnerable.cs");

    // The finding detail (drawer data) carries the explanation and safe example.
    let detail = ok(h.engine.call(
        "findings.get",
        json!({ "finding_id": net004[0]["finding_id"] }),
    ));
    assert_eq!(detail["rule_id"], "DUY-NET-004");
    assert_eq!(detail["cwe_id"], "CWE-321");
    assert!(detail["why"].as_str().map(|s| !s.is_empty()).unwrap_or(false));
    assert!(detail["fix_guidance"]["steps"].as_array().unwrap().len() >= 1);
    assert!(
        detail["fix_guidance"]["safe_example"]
            .as_str()
            .map(|s| !s.is_empty())
            .unwrap_or(false),
        "round-2 rules ship a safe example: {detail}"
    );

    // Summary: class counts and rule pack version updated to the round-2 pack.
    let summary = ok(h.engine.call("scan.summary", json!({ "scan_id": scan_id })));
    assert_eq!(summary["status"], "completed");
    assert_eq!(summary["findings_total"], 2);
    assert_eq!(summary["by_class"]["code"], 2);
    assert_eq!(summary["by_class"]["secret"], 0);
    assert_eq!(summary["by_class"]["dependency"], 0);
    assert_eq!(summary["rule_pack_versions"]["dotnet_csharp"], SEED_PACK_VERSION);
    assert_eq!(summary["rule_pack_versions"]["angular_ts"], SEED_PACK_VERSION);
    assert_eq!(summary["kb_snapshot_version"], "2026.12.21");

    let counts = ok(h.engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["total"], 2);
    assert_eq!(counts["by_status"]["open"], 2);
}

#[test]
fn round2_angular_rules_are_detected_end_to_end_by_the_passive_scan() {
    let h = open_harness("angular");
    grant_privacy(&h.engine);

    let ws = h.dir.join("ws-angular");
    copy_dir(&fixtures().join("clean-angular"), &ws);
    fs::copy(
        fixtures().join("rules-angular/vulnerable.component.ts"),
        ws.join("src/app/vulnerable.component.ts"),
    )
    .unwrap();

    let (chosen, session_id, scan_id) = scan_workspace(&h.engine, &ws);
    assert_eq!(chosen["detection"]["kind"], "angular");
    assert_eq!(h.fetcher.call_count(), 0, "passive scan performs zero network requests");

    let by_rule = findings_by_rule(&h.engine, &session_id);
    let rules: Vec<&String> = by_rule.keys().collect();
    assert_eq!(rules, vec!["DUY-NG-003", "DUY-NG-005"], "only the two new Angular rules fire");

    let ng003 = &by_rule["DUY-NG-003"];
    assert_eq!(ng003.len(), 2, "variable URL and template interpolation both hit SSRF");
    for item in ng003 {
        assert_code_finding(
            item,
            "DUY-NG-003",
            "CWE-918",
            "high",
            "vulnerable.component.ts",
        );
    }
    let ng005 = &by_rule["DUY-NG-005"];
    assert_eq!(ng005.len(), 1);
    assert_code_finding(
        &ng005[0],
        "DUY-NG-005",
        "CWE-922",
        "high",
        "vulnerable.component.ts",
    );

    let summary = ok(h.engine.call("scan.summary", json!({ "scan_id": scan_id })));
    assert_eq!(summary["status"], "completed");
    assert_eq!(summary["findings_total"], 3);
    assert_eq!(summary["by_class"]["code"], 3);
    assert_eq!(summary["by_class"]["secret"], 0);
    assert_eq!(summary["by_class"]["dependency"], 0);
    assert_eq!(summary["rule_pack_versions"]["dotnet_csharp"], SEED_PACK_VERSION);
    assert_eq!(summary["rule_pack_versions"]["angular_ts"], SEED_PACK_VERSION);
}

#[test]
fn clean_projects_with_the_round2_packs_still_produce_zero_findings() {
    let h = open_harness("clean");
    grant_privacy(&h.engine);

    // Clean .NET project (no Vulnerable.cs): no false positives from NET-004/005.
    let ws_dotnet = h.dir.join("ws-clean-dotnet");
    copy_dir(&fixtures().join("clean-dotnet"), &ws_dotnet);
    let (_chosen, session_dotnet, scan_dotnet) = scan_workspace(&h.engine, &ws_dotnet);
    let summary = ok(h.engine.call("scan.summary", json!({ "scan_id": scan_dotnet })));
    assert_eq!(summary["findings_total"], 0, "clean .NET project: {summary}");
    assert_eq!(summary["rule_pack_versions"]["dotnet_csharp"], SEED_PACK_VERSION);
    let list = ok(h.engine.call(
        "findings.list",
        json!({ "session_id": session_dotnet, "limit": 200 }),
    ));
    assert_eq!(list["total"], 0);
    assert_eq!(list["items"], json!([]));

    // Clean Angular project (no vulnerable.component.ts): no false positives from NG-003/005.
    let ws_angular = h.dir.join("ws-clean-angular");
    copy_dir(&fixtures().join("clean-angular"), &ws_angular);
    let (_chosen, session_angular, scan_angular) = scan_workspace(&h.engine, &ws_angular);
    let summary = ok(h.engine.call("scan.summary", json!({ "scan_id": scan_angular })));
    assert_eq!(summary["findings_total"], 0, "clean Angular project: {summary}");
    assert_eq!(summary["rule_pack_versions"]["angular_ts"], SEED_PACK_VERSION);
    let list = ok(h.engine.call(
        "findings.list",
        json!({ "session_id": session_angular, "limit": 200 }),
    ));
    assert_eq!(list["total"], 0);

    assert_eq!(h.fetcher.call_count(), 0);
}

#[test]
fn unsupported_workspace_behaviour_is_unchanged_with_the_round2_packs() {
    let h = open_harness("unsupported");
    grant_privacy(&h.engine);

    let chosen = ok(h.engine.call(
        "workspace.choose",
        json!({ "path": fixtures().join("sample-unsupported").to_string_lossy() }),
    ));
    assert_eq!(chosen["workspace"]["kind"], "unsupported");
    let started = ok(h.engine.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(started["status"], "completed");
    let summary = ok(h.engine.call("scan.summary", json!({ "scan_id": started["scan_id"] })));
    assert_eq!(summary["findings_total"], 0);
    assert!(summary["unsupported_files"].as_u64().unwrap() >= 1);
    assert_eq!(summary["rule_pack_versions"]["dotnet_csharp"], SEED_PACK_VERSION);
    assert_eq!(summary["rule_pack_versions"]["angular_ts"], SEED_PACK_VERSION);
    assert_eq!(h.fetcher.call_count(), 0);
}

#[test]
fn update_now_with_valid_packs_keeps_round2_rules_across_restart_and_scans_offline() {
    // Sanity guard: a (fixture) rule-pack update that keeps the same rule ids at
    // a newer pack version does not lose the round-2 detections.
    use duyarga_knowledge::devtools::standard_feeds;
    use duyarga_knowledge::feeds::*;
    use duyarga_knowledge::signing::TrustedRuleKey;

    let dir = temp_dir("after-update");
    let feeds = standard_feeds("2026.12.3", RULE_PACK_CHANNEL_BASE_URL, 11);
    let fetcher = Arc::new(MemoryFetcher::new());
    feeds.install(&fetcher);
    let trusted: Vec<TrustedRuleKey> = vec![feeds.trusted_key.clone()];
    let engine = Arc::new(
        Engine::open_with_config(
            &dir.join("data"),
            Arc::new(NoopSink),
            EngineConfig {
                fetcher: fetcher.clone(),
                rule_keys: trusted.clone(),
                channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
                started_at: Utc::now(),
            },
        )
        .unwrap(),
    );
    grant_privacy(&engine);
    let ws = dir.join("ws-dotnet");
    copy_dir(&fixtures().join("clean-dotnet"), &ws);
    fs::copy(
        fixtures().join("rules-dotnet/Vulnerable.cs"),
        ws.join("Vulnerable.cs"),
    )
    .unwrap();

    let update = ok(engine.call("kb.updateNow", json!({})));
    assert_eq!(update["updated"], true);
    assert_eq!(update["kb_updated"], true);
    assert_eq!(update["rules_updated"], json!(["dotnet_csharp", "angular_ts"]));
    let today = Utc::now().format("%Y.%m.%d").to_string();
    assert_eq!(update["status"]["active_version"], today);

    let (_chosen, session_id, scan_id) = scan_workspace(&engine, &ws);
    let by_rule = findings_by_rule(&engine, &session_id);
    let rules: Vec<&String> = by_rule.keys().collect();
    assert_eq!(rules, vec!["DUY-NET-004", "DUY-NET-005"]);
    for item in by_rule.values().flatten() {
        assert_eq!(item["rule_pack_version"], "2026.12.3");
    }
    let summary = ok(engine.call("scan.summary", json!({ "scan_id": scan_id })));
    assert_eq!(summary["kb_snapshot_version"], today);
    assert_eq!(summary["rule_pack_versions"]["dotnet_csharp"], "2026.12.3");
    assert_eq!(summary["rule_pack_versions"]["angular_ts"], "2026.12.3");
    assert_eq!(summary["findings_total"], 2);

    // Restart: same detections, still zero fetches on open + scan.
    drop(engine);
    fetcher.reset_calls();
    let reopened = Engine::open_with_config(
        &dir.join("data"),
        Arc::new(NoopSink),
        EngineConfig {
            fetcher: fetcher.clone(),
            rule_keys: trusted,
            channel_base: RULE_PACK_CHANNEL_BASE_URL.to_string(),
            started_at: Utc::now(),
        },
    )
    .unwrap();
    assert_eq!(fetcher.call_count(), 0);
    let started = ok(reopened.call("scan.start", json!({ "kind": "passive" })));
    assert_eq!(started["status"], "completed");
    let again = findings_by_rule(&reopened, started["session_id"].as_str().unwrap());
    assert_eq!(
        again.keys().map(String::as_str).collect::<Vec<_>>(),
        vec!["DUY-NET-004", "DUY-NET-005"]
    );
    assert_eq!(fetcher.call_count(), 0);
    let _ = fs::remove_dir_all(&dir);
}
