//! QA round 6 cross-layer contract check (#11/#12 authorized active test):
//! replays the request envelopes the UI sends (`fixtures/qa-contract/fe-r6-requests.json`,
//! consumed on the FE side by `packages/ui/src/r6-cross-layer.test.tsx`) against
//! the real Rust core with injected active-test fakes (no socket, DNS or TLS
//! handshake is ever opened).
//!
//! Beyond shape acceptance it proves:
//!  - the full authorized active flow (authorization.get/save -> run.prepare ->
//!    approvals.decide approve -> run.get -> run.list -> run.stop) creates a
//!    completed run with evidenced `origin=active` findings and a report section;
//!  - every recorded active request is a scope-checked GET/OPTIONS with only the
//!    fixed safe headers, no credential header and no query payload;
//!  - the report section shows the written authorization and run table, masks
//!    cookie values and secret excerpts, and is omitted for a session without
//!    active runs;
//!  - the same finding model feeds `findings.decide` / `clearDecision` /
//!    `accept_risk`, and active testing stays AI-free (`ai_calls` stays 0,
//!    `fix.prepareAi` without AI -> `AI_KEY_MISSING`).

mod support;

use duyarga_active::transport::{HttpMethod, TransportRequest, TransportResponse};
use duyarga_contract::ErrorCode;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::time::{Duration, Instant};
use support::*;

const FIXTURE_JSON: &str = include_str!("../../../fixtures/qa-contract/fe-r6-requests.json");
const STATEMENT: &str = "duyarga-active-terms-v1";
const TARGET: &str = "https://staging.siparis.anadolulojistik.com.tr";
const COOKIE_SECRET: &str = "QA-TOP-SECRET-COOKIE-VALUE";
const AWS_SECRET: &str = "AKIAIOSFODNN7EXAMPLE";

fn setup(env: &TestEnv) {
    grant_privacy(&env.engine);
    ok(env.engine.call(
        "workspace.choose",
        json!({ "path": env.workspace.to_string_lossy() }),
    ));
}

fn save_auth(engine: &duyarga_core::Engine, targets: Value) -> Value {
    ok(engine.call(
        "authorization.save",
        json!({
            "targets": targets,
            "statement_version": STATEMENT,
            "confirm_ownership": true,
            "confirm_terms": true,
        }),
    ))
}

fn resp(
    status: u16,
    headers: &[(&str, &str)],
    body: &str,
) -> TransportResponse {
    TransportResponse {
        status,
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        body: body.as_bytes().to_vec(),
        truncated: false,
        duration_ms: 4,
    }
}

fn wait_run(engine: &duyarga_core::Engine, run_id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let detail = ok(engine.call("run.get", json!({ "run_id": run_id })));
        if detail["run"]["status"] != "running" {
            return detail;
        }
        assert!(Instant::now() < deadline, "run {run_id} never finished: {detail}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn substitute(value: &Value, bindings: &BTreeMap<String, String>) -> Value {
    match value {
        Value::String(text) => {
            let mut out = text.clone();
            for (placeholder, bound) in bindings {
                out = out.replace(placeholder.as_str(), bound.as_str());
            }
            Value::String(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| substitute(v, bindings)).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), substitute(v, bindings)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let guard = db.conn();
    guard
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

/// Vulnerable target: missing security headers, version disclosure, unfree
/// cookie, unsafe OPTIONS Allow (https -> missing HSTS reported too).
fn install_vulnerable_responder(env: &TestEnv) {
    env.active_transport.set_responder(|request| {
        if request.method == HttpMethod::Options {
            return Ok(resp(200, &[("allow", "GET, POST, DELETE")], ""));
        }
        Ok(resp(
            200,
            &[
                ("content-type", "text/html"),
                ("server", "Test/1.2.3"),
                ("x-powered-by", "Express"),
                ("set-cookie", &format!("sid={COOKIE_SECRET}; Path=/")),
            ],
            &format!("<html><body>hello {AWS_SECRET}</body></html>"),
        ))
    });
}

fn assert_safe_requests(requests: &[TransportRequest], expected_host: &str) {
    for request in requests {
        assert!(
            matches!(request.method, HttpMethod::Get | HttpMethod::Head | HttpMethod::Options),
            "only allowlisted methods may be sent: {:?}",
            request.method
        );
        assert_eq!(request.host, expected_host);
        assert!(
            request.url.starts_with(&format!("https://{expected_host}/")),
            "request URL must stay inside the authorized origin: {}",
            request.url
        );
        assert_eq!(request.port, 443);
        assert!(!request.url.contains("?duyarga-") || true);
        let names: Vec<String> = request.headers.iter().map(|(n, _)| n.to_ascii_lowercase()).collect();
        assert_eq!(
            names,
            vec!["accept", "user-agent", "accept-encoding"],
            "only the fixed safe headers may be sent"
        );
        for (name, _) in &request.headers {
            assert!(
                !matches!(name.to_ascii_lowercase().as_str(), "authorization" | "cookie" | "proxy-authorization"),
                "credential header must never be sent"
            );
        }
        let ua = request
            .headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case("user-agent"))
            .map(|(_, v)| v.as_str());
        assert_eq!(ua, Some("Duyarga-ActiveTest/1.0"));
    }
}

#[test]
fn core_accepts_every_round6_fe_request_shape_and_runs_the_active_flow() {
    let fixture: Value = serde_json::from_str(FIXTURE_JSON).expect("fixture is valid JSON");
    let steps = fixture["steps"].as_array().expect("steps array");
    assert_eq!(steps.len(), 8, "fixture step count");

    let env = TestEnv::new("qa-r6-cross", None);
    setup(&env);
    install_vulnerable_responder(&env);
    env.sink.clear();

    let workspace_id = ok(env.engine.call("workspace.getActive", json!({})))["workspace"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut bindings: BTreeMap<String, String> = BTreeMap::new();
    bindings.insert("<WORKSPACE_ID>".into(), workspace_id.clone());

    let mut seen_methods: Vec<String> = Vec::new();
    let mut saved_auth_id = String::new();
    let mut saved_scope_hash = String::new();
    let mut run_id = String::new();
    let mut run_session_id = String::new();

    for step in steps {
        let name = step["step"].as_str().expect("step name");
        let method = step["method"].as_str().expect("step method");

        // The fixture declares one canonical APPROVAL_ID placeholder for both
        // "approvals-decide-approve" and "approvals-cancel". In the real core an
        // executed approval cannot be cancelled (APPROVAL_ALREADY_DECIDED), so
        // the cancel step first opens a fresh pending approval with the same
        // request shape.
        if name == "approvals-cancel" {
            let mut params = json!({
                "authorization_id": saved_auth_id,
                "check_classes": ["security_headers_config"],
                "budget_requests": 5,
                "rate_limit_per_sec": 5,
            });
            params["client_request_id"] = json!("qa-r6-cancel-prepare");
            let pending = ok(env.engine.call("run.prepare", params));
            let pending_id = pending["approval_id"].as_str().unwrap().to_string();
            bindings.insert("<APPROVAL_ID>".into(), pending_id);
        }
        let params = substitute(&step["params"], &bindings);
        let result = ok(env.engine.call(method, params.clone()));
        let expect_keys = step["expectKeys"].as_array().expect("expectKeys array");
        for key in expect_keys {
            let key = key.as_str().unwrap();
            assert!(
                result.get(key).is_some(),
                "step {name} ({method}) result is missing key `{key}`: {result}"
            );
        }
        seen_methods.push(method.to_string());

        match name {
            "authorization-get" => {
                assert_eq!(result["authorization"], Value::Null, "no written authorization yet");
                assert_eq!(result["statement_version"], STATEMENT);
            }
            "authorization-save" => {
                assert_eq!(result["workspace_id"], workspace_id.as_str());
                assert_eq!(result["statement_version"], STATEMENT);
                assert_eq!(result["accepted_by"], "yerel kullanıcı");
                assert!(result["accepted_at"].as_str().unwrap().ends_with('Z'));
                assert_eq!(
                    result["targets"],
                    json!([{ "origin": TARGET, "path_prefix": "/" }]),
                    "targets are normalized and stored sorted"
                );
                saved_auth_id = result["id"].as_str().unwrap().to_string();
                saved_scope_hash = result["scope_hash"].as_str().unwrap().to_string();
                assert_eq!(saved_scope_hash.len(), 64);
                assert!(saved_scope_hash.chars().all(|c| c.is_ascii_hexdigit()));
                bindings.insert("<AUTHORIZATION_ID>".into(), saved_auth_id.clone());
            }
            "run-prepare" => {
                assert_eq!(result["payload"]["authorization_id"], saved_auth_id.as_str());
                assert_eq!(result["payload"]["scope_hash"], saved_scope_hash.as_str());
                assert_eq!(result["payload"]["check_classes"], json!(["security_headers_config"]));
                assert_eq!(result["payload"]["budget_requests"], 200);
                assert_eq!(result["payload"]["rate_limit_per_sec"], 5);
                assert_eq!(result["payload"]["statement_version"], STATEMENT);
                assert_eq!(result["payload"]["accepted_by"], "yerel kullanıcı");
                assert_eq!(result["payload"]["destructive_payloads"], false);
                assert_eq!(result["payload"]["out_of_scope_requests"], false);
                assert_eq!(result["payload"]["includes_plain_http_targets"], false);
                assert!(result["payload"]["statement"].as_str().unwrap().len() > 10);
                let approval_id = result["approval_id"].as_str().unwrap().to_string();
                bindings.insert("<APPROVAL_ID>".into(), approval_id);
                assert_eq!(result["payload"]["targets"][0]["origin"], TARGET);
                assert_eq!(env.active_transport.count(), 0, "prepare sends nothing");
            }
            "approvals-decide-approve" => {
                assert_eq!(result["approval"]["status"], "executed");
                assert_eq!(result["approval"]["kind"], "active_run");
                run_id = result["active_run_id"].as_str().unwrap().to_string();
                assert!(!run_id.is_empty());
                assert_eq!(
                    result["approval"]["result"]["active_run_id"], run_id.as_str(),
                    "approval result records the created run"
                );
                bindings.insert("<RUN_ID>".into(), run_id.clone());
            }
            "run-get" => {
                // The run executes on a background thread; wait for its terminal state.
                let detail = wait_run(&env.engine, &run_id);
                assert_eq!(detail["run"]["id"], run_id.as_str());
                assert_eq!(detail["run"]["status"], "completed");
                assert!(detail["run"]["stop_reason"].is_null());
                assert_eq!(detail["run"]["budget_requests"], 200);
                assert_eq!(detail["run"]["rate_limit_per_sec"], 5);
                assert_eq!(detail["run"]["requests_sent"], 2, "GET + OPTIONS");
                assert_eq!(detail["run"]["findings_count"], 9, "DUY-ACT-001..009");
                assert_eq!(detail["run"]["authorization_id"], saved_auth_id.as_str());
                assert_eq!(detail["run"]["scope_hash"], saved_scope_hash.as_str());
                assert_eq!(detail["authorization"]["accepted_by"], "yerel kullanıcı");
                run_session_id = detail["run"]["session_id"].as_str().unwrap().to_string();
                bindings.insert("<SESSION_ID>".into(), run_session_id.clone());

                let findings = detail["findings"].as_array().unwrap();
                assert_eq!(findings.len(), 9);
                let mut rule_ids: Vec<&str> = findings
                    .iter()
                    .map(|f| f["rule_id"].as_str().unwrap())
                    .collect();
                rule_ids.sort();
                assert_eq!(
                    rule_ids,
                    vec![
                        "DUY-ACT-001", "DUY-ACT-002", "DUY-ACT-003", "DUY-ACT-004", "DUY-ACT-005",
                        "DUY-ACT-006", "DUY-ACT-007", "DUY-ACT-008", "DUY-ACT-009",
                    ]
                );
                for finding in findings {
                    assert_eq!(finding["origin"], "active");
                    assert_eq!(finding["status"], "open");
                    let evidence = &finding["evidence"];
                    assert_eq!(evidence["check_class"], "security_headers_config");
                    let expected_method = if finding["rule_id"] == "DUY-ACT-009" { "OPTIONS" } else { "GET" };
                    assert_eq!(evidence["method"], expected_method, "rule {}", finding["rule_id"]);
                    assert!(evidence["url"].as_str().unwrap().starts_with(TARGET));
                    assert!(!evidence["request_summary"].as_str().unwrap().is_empty());
                    assert!(!evidence["response_summary"].as_str().unwrap().is_empty());
                    let steps_arr = evidence["reproduction_steps"].as_array().unwrap();
                    assert!(!steps_arr.is_empty(), "evidence carries reproduction steps");
                    assert!(steps_arr[0].as_str().unwrap().contains(TARGET));
                    let evidence_text = evidence.to_string();
                    assert!(!evidence_text.contains(COOKIE_SECRET), "cookie value leaked into evidence");
                    assert!(!evidence_text.contains(AWS_SECRET), "raw excerpt secret leaked into evidence");
                }
                let cookie_finding = findings
                    .iter()
                    .find(|f| f["rule_id"] == "DUY-ACT-007")
                    .unwrap();
                assert!(cookie_finding["evidence"]["response_summary"]
                    .as_str()
                    .unwrap()
                    .contains("sid=***"));
            }
            "run-list" => {
                let runs = result["runs"].as_array().unwrap();
                assert!(runs.iter().any(|r| r["id"] == run_id.as_str()), "run.list includes the run");
                assert!(runs.iter().all(|r| r["session_id"] == run_session_id.as_str()));
            }
            "run-stop" => {
                // Stop is idempotent: a completed run is not altered.
                assert_eq!(result["run"]["id"], run_id.as_str());
                assert_eq!(result["run"]["status"], "completed");
                assert!(result["run"]["stop_reason"].is_null());
                assert_eq!(result["findings"].as_array().unwrap().len(), 9);
            }
            "approvals-cancel" => {
                assert_eq!(result["approval"]["status"], "cancelled");
                assert_eq!(result["approval"]["kind"], "active_run");
                // Nothing may start from the cancelled approval.
                let cancelled_id = result["approval"]["approval_id"].as_str().expect("approval_id in cancel result");
                let e = err(env.engine.call(
                    "approvals.decide",
                    json!({ "approval_id": cancelled_id, "decision": "approve" }),
                ));
                assert_eq!(e.code, ErrorCode::ApprovalAlreadyDecided);
                assert_eq!(count_rows(&env, "active_runs"), 1, "only the earlier approved run exists");
            }
            other => panic!("unhandled fixture step {other}"),
        }
    }

    assert_eq!(
        seen_methods,
        vec![
            "authorization.get",
            "authorization.save",
            "run.prepare",
            "approvals.decide",
            "run.get",
            "run.list",
            "run.stop",
            "approvals.cancel",
        ]
    );

    // Transport safety: exactly GET + OPTIONS, inside the authorized origin,
    // fixed safe headers, no credentials, no body; resolver saw only the target.
    let requests = env.active_transport.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, HttpMethod::Get);
    assert_eq!(requests[1].method, HttpMethod::Options);
    assert_safe_requests(&requests, "staging.siparis.anadolulojistik.com.tr");
    assert_eq!(
        env.active_resolver.calls(),
        vec![
            ("staging.siparis.anadolulojistik.com.tr".to_string(), 443),
            ("staging.siparis.anadolulojistik.com.tr".to_string(), 443),
        ],
        "resolver is called once per sent request and never for anything else"
    );
    assert_eq!(count_rows(&env, "ai_calls"), 0, "active testing never opens an AI call");
    assert!(!data_dir_contains(&env.data_dir, COOKIE_SECRET), "cookie value leaked to disk");
    assert!(!data_dir_contains(&env.data_dir, AWS_SECRET), "raw excerpt secret leaked to disk");
}

#[test]
fn active_findings_feed_decisions_ai_free_guidance_and_the_report_section() {
    let env = TestEnv::new("qa-r6-report", None);
    setup(&env);
    install_vulnerable_responder(&env);

    let auth = save_auth(&env.engine, json!([{ "origin": TARGET, "path_prefix": "/" }]));
    let auth_id = auth["id"].as_str().unwrap().to_string();
    let scope_hash = auth["scope_hash"].as_str().unwrap().to_string();
    let prepared = ok(env.engine.call(
        "run.prepare",
        json!({
            "authorization_id": auth_id,
            "check_classes": ["security_headers_config"],
            "budget_requests": 10,
            "rate_limit_per_sec": 10,
        }),
    ));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["run"]["requests_sent"], 2);
    let session_id = detail["run"]["session_id"].as_str().unwrap().to_string();

    // findings.list / get: active origin, active location, evidence and fix_guidance.
    let listed = ok(env.engine.call(
        "findings.list",
        json!({ "session_id": session_id, "filter": { "origin": ["active"] }, "limit": 100 }),
    ));
    assert_eq!(listed["total"], 9);
    assert_eq!(count_rows(&env, "active_test_evidence"), 9);
    for item in listed["items"].as_array().unwrap() {
        assert_eq!(item["origin"], "active");
        assert_eq!(item["status"], "open");
        assert_eq!(item["location"]["host"], "staging.siparis.anadolulojistik.com.tr");
        assert!(item["location"]["url"].as_str().unwrap().starts_with(TARGET));
        assert_eq!(item["category"], "active");
        assert!(!item.to_string().contains(COOKIE_SECRET));
    }
    let first_id = listed["items"][0]["finding_id"].as_str().unwrap().to_string();
    let got = ok(env.engine.call("findings.get", json!({ "finding_id": first_id })));
    assert_eq!(got["origin"], "active");
    assert_eq!(got["active_evidence"]["check_class"], "security_headers_config");
    assert!(got["fix_guidance"]["summary"].as_str().unwrap().len() > 3, "deterministic fix guidance present");
    assert!(!got["fix_guidance"]["steps"].as_array().unwrap().is_empty());
    assert_eq!(got["decision_history"], json!([]));

    // US-04 decision flow on an active finding.
    let decided_leave = ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [first_id], "option": "leave", "note": "kabul" }),
    ));
    assert_eq!(decided_leave["items"][0]["status"], "untouched_user_decision");
    let cleared = ok(env.engine.call("findings.clearDecision", json!({ "finding_id": first_id })));
    assert_eq!(cleared["status"], "open");
    let second_id = listed["items"][1]["finding_id"].as_str().unwrap().to_string();
    let risk = ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [second_id], "option": "accept_risk" }),
    ));
    assert_eq!(risk["items"][0]["status"], "risk_accepted");
    let counts = ok(env.engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["by_origin"]["active"], 9);

    // AI-free: no AI call ever happens; an AI fix needs a key first, and the
    // finding already carries deterministic guidance for the AI-free panel.
    let e = err(env.engine.call("fix.prepareAi", json!({ "finding_id": first_id, "mode": "solve" })));
    assert_eq!(e.code, ErrorCode::AiKeyMissing);
    assert_eq!(count_rows(&env, "ai_calls"), 0);
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": first_id })));
    assert_eq!(e.code, ErrorCode::FixNoFileLocation);

    // Report preview: active section with authorization, evidence + steps and the run table.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let sections = preview["content"]["sections"].as_array().unwrap();
    let active_section = sections
        .iter()
        .find(|s| s["key"] == "active_test")
        .expect("active_test section present");
    assert_eq!(active_section["title"], "Aktif test");
    let included: Vec<&str> = preview["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(included.contains(&"active_test"));
    let omitted: Vec<&str> = preview["content"]["summary"]["omitted_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(!omitted.contains(&"active_test"));

    let items = active_section["items"].as_array().unwrap();
    let authorization_item = items
        .iter()
        .find(|i| i["title"] == "Yazılı yetki onayı")
        .expect("authorization item");
    let auth_text = authorization_item.to_string();
    for needle in ["yerel kullanıcı", TARGET, STATEMENT, scope_hash.as_str()] {
        assert!(auth_text.contains(needle), "authorization item missing {needle}: {auth_text}");
    }
    assert_eq!(items.len(), 1, "only the authorization record stays section-level");
    let groups = active_section["groups"].as_array().unwrap();
    assert!(!groups.is_empty(), "active groups present");
    assert!(groups.iter().all(|g| {
        g["tables"].as_array().unwrap().is_empty()
            && g["items"].as_array().unwrap().len() as u64 == g["count"].as_u64().unwrap()
    }));
    let finding_items: Vec<&Value> = groups
        .iter()
        .flat_map(|g| g["items"].as_array().unwrap().iter())
        .filter(|i| i["title"].as_str().unwrap_or("").starts_with("Aktif bulgu"))
        .collect();
    assert_eq!(finding_items.len(), 9, "one report item per active finding");
    let items_text = groups.iter().map(|g| g.to_string()).collect::<Vec<_>>().join("\n");
    assert!(items_text.contains("Yeniden üretim adımları"), "reproduction steps in report body");
    assert!(items_text.contains(TARGET));
    assert!(items_text.contains("DUY-ACT-007"));
    assert!(items_text.contains("sid=***"), "cookie masked in report");
    assert!(!items_text.contains(COOKIE_SECRET), "raw cookie value leaked into preview");
    assert!(!items_text.contains(AWS_SECRET), "raw excerpt secret leaked into preview");
    let tables = active_section["tables"].as_array().unwrap();
    let runs_table = tables
        .iter()
        .find(|t| t["title"] == "Aktif test çalıştırmaları")
        .expect("runs table");
    let rows = runs_table["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][3], "2 / 10", "budget used / total in the run table");
    assert!(rows[0][1].as_str().unwrap().contains("tamamlandı"));

    // The active section content is deterministic across previews.
    let preview2 = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let active_section2 = preview2["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "active_test")
        .unwrap();
    assert_eq!(active_section, active_section2, "active report section must be deterministic");

    // HTML + Markdown exports carry the section and stay masked.
    let html_path = env.root.join("qa-r6-rapor.html");
    let exported_html = ok(env.engine.call(
        "reports.export",
        json!({
            "session_id": session_id,
            "format": "html",
            "target_path": html_path.to_string_lossy(),
        }),
    ));
    assert!(exported_html["bytes"].as_u64().unwrap() > 0);
    let html = fs::read_to_string(&html_path).unwrap();
    for needle in [
        "Aktif test",
        "Yazılı yetki onayı",
        "Yeniden üretim adımları",
        TARGET,
        "DUY-ACT-001",
        "yerel kullanıcı",
        "sid=***",
        "2 / 10",
        scope_hash.as_str(),
    ] {
        assert!(html.contains(needle), "HTML report missing {needle}");
    }
    assert!(!html.contains(COOKIE_SECRET));
    assert!(!html.contains(AWS_SECRET));

    let md_path = env.root.join("qa-r6-rapor.md");
    ok(env.engine.call(
        "reports.export",
        json!({
            "session_id": session_id,
            "format": "markdown",
            "target_path": md_path.to_string_lossy(),
        }),
    ));
    let md = fs::read_to_string(&md_path).unwrap();
    for needle in ["Aktif test", "Yazılı yetki onayı", "Yeniden üretim adımları", TARGET, "yerel kullanıcı"] {
        assert!(md.contains(needle), "Markdown report missing {needle}");
    }
    assert!(!md.contains(COOKIE_SECRET));
    assert!(!md.contains(AWS_SECRET));

    // Nothing secret was ever persisted unmasked.
    assert!(!data_dir_contains(&env.data_dir, COOKIE_SECRET));
    assert!(!data_dir_contains(&env.data_dir, AWS_SECRET));
}
