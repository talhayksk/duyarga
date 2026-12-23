//! QA round 6 edge-case tests (#11/#12 authorized active test), added by QA.
//!
//! Focuses on boundaries the build tests do not pin directly:
//!  - the passive scan path never touches the active transport/resolver;
//!  - manual redirects stay inside the authorized multi-target scope, an
//!    out-of-scope `Location` is never requested (run `stopped_out_of_scope`),
//!    and redirect hops consume the exact request budget;
//!  - several runs in one session (including duplicate rule findings) all
//!    complete without persistence failures;
//!  - a clean/hardened target produces zero findings, the report section is
//!    omitted before any active run and still present (with zero finding items)
//!    for a completed zero-finding run;
//!  - changing the written authorization between prepare and approve invalidates
//!    the stale approval (no request, no run) while the fresh approval runs only
//!    in the new scope; unknown/malformed ids return their typed errors and an
//!    offline prepare never creates an approval row.

mod support;

use duyarga_active::transport::{HttpMethod, TransportRequest, TransportResponse};
use duyarga_contract::ErrorCode;
use serde_json::{json, Value};
use std::fs;
use std::time::{Duration, Instant};
use support::*;

const STATEMENT: &str = "duyarga-active-terms-v1";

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

fn resp(status: u16, headers: &[(&str, &str)], body: &str) -> TransportResponse {
    TransportResponse {
        status,
        headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: body.as_bytes().to_vec(),
        truncated: false,
        duration_ms: 3,
    }
}

fn prepare_and_approve(
    env: &TestEnv,
    authorization_id: &str,
    budget: u32,
    rate: u32,
) -> (String, String) {
    let prepared = ok(env.engine.call(
        "run.prepare",
        json!({
            "authorization_id": authorization_id,
            "check_classes": ["security_headers_config"],
            "budget_requests": budget,
            "rate_limit_per_sec": rate,
        }),
    ));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    (approval_id, run_id)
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

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let guard = db.conn();
    guard
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn assert_safe(request: &TransportRequest) {
    assert!(
        matches!(request.method, HttpMethod::Get | HttpMethod::Head | HttpMethod::Options),
        "unsafe method recorded: {:?}",
        request.method
    );
    let names: Vec<String> = request.headers.iter().map(|(n, _)| n.to_ascii_lowercase()).collect();
    assert_eq!(names, vec!["accept", "user-agent", "accept-encoding"]);
    assert!(!request.url.contains("Authorization"));
}

fn clean_https_headers() -> Vec<(&'static str, &'static str)> {
    vec![
        ("content-type", "text/html; charset=utf-8"),
        ("content-security-policy", "default-src 'self'; frame-ancestors 'none'"),
        ("strict-transport-security", "max-age=31536000; includeSubDomains"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "strict-origin-when-cross-origin"),
        ("permissions-policy", "camera=(), microphone=()"),
        ("set-cookie", "sid=abc; Secure; HttpOnly; SameSite=Lax"),
        ("server", "nginx"),
    ]
}

#[test]
fn passive_scan_is_active_free_and_redirects_stay_in_scope_within_budget() {
    let env = TestEnv::new("qa-r6-edges-scope", Some("sample-dotnet"));
    let (_passive_session, _scan) = setup_scanned(&env);
    assert_eq!(
        env.active_transport.count(),
        0,
        "the passive scan path must never send an active request"
    );
    assert!(
        env.active_resolver.calls().is_empty(),
        "the passive scan must never resolve an active-test host"
    );

    let auth = save_auth(
        &env.engine,
        json!([
            { "origin": "https://a.example", "path_prefix": "/" },
            { "origin": "https://b.example", "path_prefix": "/app" },
        ]),
    );
    let auth_id = auth["id"].as_str().unwrap().to_string();

    // --- Run 1: redirect across two authorized targets stays in scope -------
    env.active_transport.set_responder(|request| {
        if request.url == "https://a.example/" && request.method == HttpMethod::Get {
            return Ok(resp(302, &[("location", "https://b.example/app/ok")], ""));
        }
        if request.url == "https://b.example/app/ok" {
            return Ok(resp(200, &[("content-type", "text/html")], "<html>ok</html>"));
        }
        if request.method == HttpMethod::Options {
            return Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""));
        }
        Ok(resp(404, &[("content-type", "text/plain")], "unexpected"))
    });
    let (_a1, run1) = prepare_and_approve(&env, &auth_id, 10, 10);
    let detail1 = wait_run(&env.engine, &run1);
    assert_eq!(detail1["run"]["status"], "completed");
    assert!(detail1["run"]["stop_reason"].is_null());
    assert_eq!(
        detail1["run"]["requests_sent"], 5,
        "target a: GET a/ (redirect hop to b.example/app/ok counts too) + OPTIONS a/; target b: GET b/app + OPTIONS b/app"
    );
    let requests = env.active_transport.requests();
    let urls: Vec<(&HttpMethod, &str)> = requests.iter().map(|r| (&r.method, r.url.as_str())).collect();
    assert_eq!(
        urls,
        vec![
            (&HttpMethod::Get, "https://a.example/"),
            (&HttpMethod::Get, "https://b.example/app/ok"),
            (&HttpMethod::Options, "https://a.example/"),
            (&HttpMethod::Get, "https://b.example/app"),
            (&HttpMethod::Options, "https://b.example/app"),
        ]
    );
    for request in &requests {
        assert_safe(request);
    }
    let resolver_hosts: Vec<String> = env.active_resolver.calls().into_iter().map(|(h, _)| h).collect();
    assert_eq!(
        resolver_hosts,
        vec![
            "a.example".to_string(),
            "b.example".to_string(),
            "a.example".to_string(),
            "b.example".to_string(),
            "b.example".to_string(),
        ],
        "resolved once per request, only for authorized hosts"
    );
    let session_id = detail1["run"]["session_id"].as_str().unwrap().to_string();

    // --- Run 2: out-of-scope redirect is refused before any request ----------
    env.active_transport.clear_requests();
    let resolver_baseline = env.active_resolver.calls().len();
    env.active_transport.set_responder(|request| {
        if request.method == HttpMethod::Get && request.url == "https://a.example/" {
            return Ok(resp(302, &[("location", "https://evil.example/x")], ""));
        }
        Ok(resp(200, &[("content-type", "text/html")], "<html>ok</html>"))
    });
    let (_a2, run2) = prepare_and_approve(&env, &auth_id, 10, 10);
    let detail2 = wait_run(&env.engine, &run2);
    assert_eq!(detail2["run"]["status"], "stopped_out_of_scope");
    assert_eq!(detail2["run"]["stop_reason"], "out_of_scope_redirect");
    assert_eq!(detail2["run"]["requests_sent"], 1, "only the in-scope GET was sent");
    let requests2 = env.active_transport.requests();
    assert_eq!(requests2.len(), 1);
    assert_eq!(requests2[0].url, "https://a.example/");
    assert!(
        requests2.iter().all(|r| !r.url.contains("evil.example") && !r.host.contains("evil.example")),
        "nothing may ever be sent to the out-of-scope redirect target"
    );
    let resolver_tail = &env.active_resolver.calls()[resolver_baseline..];
    assert_eq!(resolver_tail.len(), 1);
    assert!(
        resolver_tail.iter().all(|(h, _)| h == "a.example"),
        "the out-of-scope host must not even be resolved: {resolver_tail:?}"
    );

    // --- Run 3: redirect hops consume the exact budget ------------------------
    env.active_transport.clear_requests();
    env.active_transport.set_responder(|request| {
        if request.method == HttpMethod::Get && request.url == "https://a.example/" {
            return Ok(resp(302, &[("location", "https://a.example/next")], ""));
        }
        if request.method == HttpMethod::Get && request.url == "https://a.example/next" {
            return Ok(resp(302, &[("location", "https://a.example/next2")], ""));
        }
        Ok(resp(200, &[("content-type", "text/html")], "<html>ok</html>"))
    });
    let (_a3, run3) = prepare_and_approve(&env, &auth_id, 2, 10);
    let detail3 = wait_run(&env.engine, &run3);
    assert_eq!(detail3["run"]["status"], "completed");
    assert_eq!(detail3["run"]["stop_reason"], "budget_exhausted");
    assert_eq!(detail3["run"]["requests_sent"], 2, "budget 2 is never exceeded");
    assert_eq!(detail3["run"]["budget_requests"], 2);
    let requests3 = env.active_transport.requests();
    let urls3: Vec<&str> = requests3.iter().map(|r| r.url.as_str()).collect();
    assert_eq!(urls3, vec!["https://a.example/", "https://a.example/next"]);
    assert!(
        !urls3.iter().any(|u| u.ends_with("/next2")),
        "the request after the budget ran out is never sent"
    );

    // --- Run 4: repeating the same run in the same session still completes ---
    env.active_transport.clear_requests();
    env.active_transport.set_responder(|request| {
        if request.method == HttpMethod::Options {
            return Ok(resp(200, &[("allow", "GET, POST")], ""));
        }
        Ok(resp(
            200,
            &[("content-type", "text/html"), ("server", "Test/1.2.3")],
            "<html>repeat</html>",
        ))
    });
    let (_a4, run4) = prepare_and_approve(&env, &auth_id, 10, 10);
    let detail4 = wait_run(&env.engine, &run4);
    assert_eq!(detail4["run"]["status"], "completed", "repeated runs must not fail on duplicate findings");
    assert_eq!(detail4["run"]["requests_sent"], 4, "two targets x (GET + OPTIONS)");
    assert!(detail4["run"]["findings_count"].as_u64().unwrap() >= 8);

    let runs = ok(env.engine.call("run.list", json!({ "session_id": session_id })));
    let list = runs["runs"].as_array().unwrap();
    assert_eq!(list.len(), 4, "all four runs are recorded in the same session");
    assert!(list.iter().all(|r| r["status"] != "failed"), "no run failed: {list:?}");
    let statuses: Vec<&str> = list.iter().map(|r| r["status"].as_str().unwrap()).collect();
    assert!(statuses.contains(&"stopped_out_of_scope"));
    assert_eq!(statuses.iter().filter(|s| **s == "completed").count(), 3);

    // DB-level safety: only allowlisted methods were persisted; no raw payloads.
    let db = env.db();
    let methods: String = db
        .conn()
        .query_row(
            "SELECT group_concat(DISTINCT method) FROM active_test_requests",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let mut parts: Vec<&str> = methods.split(',').collect();
    parts.sort();
    assert_eq!(parts, vec!["GET", "OPTIONS"]);
    assert_eq!(count_rows(&env, "ai_calls"), 0);
    assert!(!data_dir_contains(&env.data_dir, "Authorization"));
}

#[test]
fn clean_target_zero_findings_report_omission_and_zero_finding_section() {
    let env = TestEnv::new("qa-r6-edges-clean", Some("sample-dotnet"));
    setup(&env);
    env.active_transport.set_responder(|request| {
        if request.method == HttpMethod::Options {
            return Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""));
        }
        Ok(resp(200, &clean_https_headers(), "<html><body>ok</body></html>"))
    });

    // Passive scan first: zero active requests, and a session without active
    // runs omits the "Aktif test" report section.
    let scan = ok(env.engine.call("scan.start", json!({ "kind": "passive" })));
    let passive_session = scan["session_id"].as_str().unwrap().to_string();
    assert_eq!(env.active_transport.count(), 0, "passive scan sends no active request");
    assert!(env.active_resolver.calls().is_empty());
    let before = ok(env.engine.call("reports.preview", json!({ "session_id": passive_session })));
    let before_included: Vec<&str> = before["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let before_omitted: Vec<&str> = before["content"]["summary"]["omitted_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(!before_included.contains(&"active_test"), "no active section before any run");
    assert!(before_omitted.contains(&"active_test"), "active_test is listed as omitted");

    // Clean target: hardened headers, safe OPTIONS -> zero findings.
    let auth = save_auth(&env.engine, json!([{ "origin": "https://a.example", "path_prefix": "/" }]));
    let (_approval, run_id) = prepare_and_approve(&env, auth["id"].as_str().unwrap(), 10, 10);
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    assert!(detail["run"]["stop_reason"].is_null());
    assert_eq!(detail["run"]["requests_sent"], 2);
    assert_eq!(detail["run"]["findings_count"], 0, "hardened target must yield zero findings");
    assert_eq!(detail["findings"], json!([]));
    assert_eq!(count_rows(&env, "active_test_evidence"), 0);
    let session_id = detail["run"]["session_id"].as_str().unwrap().to_string();
    let listed = ok(env.engine.call(
        "findings.list",
        json!({ "session_id": session_id, "filter": { "origin": ["active"] }, "limit": 100 }),
    ));
    assert_eq!(listed["total"], 0);

    // The session now carries a real active run: the section is present with
    // the authorization item, the run table and zero finding items.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let included: Vec<&str> = preview["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let omitted: Vec<&str> = preview["content"]["summary"]["omitted_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(included.contains(&"active_test"));
    assert!(!omitted.contains(&"active_test"));
    let section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "active_test")
        .expect("active_test section present");
    let items = section["items"].as_array().unwrap();
    assert!(
        items.iter().any(|i| i["title"] == "Yazılı yetki onayı"),
        "authorization record still shown for a clean run"
    );
    assert!(
        !items.iter().any(|i| i["title"].as_str().unwrap_or("").starts_with("Aktif bulgu")),
        "no active finding items for a zero-finding run"
    );
    let runs_table = section["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "Aktif test çalıştırmaları")
        .expect("runs table");
    let rows = runs_table["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][3], "2 / 10");
    assert!(rows[0][1].as_str().unwrap().contains("tamamlandı"));

    // HTML + Markdown exports: section present, no active finding rule ids.
    let html_path = env.root.join("qa-r6-clean.html");
    ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "html", "target_path": html_path.to_string_lossy() }),
    ));
    let html = fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("Aktif test"));
    assert!(html.contains("Yazılı yetki onayı"));
    assert!(!html.contains("DUY-ACT-"), "zero-finding report must not list active rule findings");
    let md_path = env.root.join("qa-r6-clean.md");
    ok(env.engine.call(
        "reports.export",
        json!({ "session_id": session_id, "format": "markdown", "target_path": md_path.to_string_lossy() }),
    ));
    let md = fs::read_to_string(&md_path).unwrap();
    assert!(md.contains("Aktif test"));
    assert!(!md.contains("DUY-ACT-"));
}

#[test]
fn stale_approval_after_scope_change_is_invalidated_and_unknown_ids_are_typed() {
    let env = TestEnv::new("qa-r6-edges-stale", None);
    setup(&env);
    env.active_transport.set_responder(|request| {
        if request.method == HttpMethod::Options {
            return Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""));
        }
        Ok(resp(200, &clean_https_headers(), "<html>ok</html>"))
    });

    // Scope A prepared, then the written authorization is changed to scope B.
    let auth_a = save_auth(&env.engine, json!([{ "origin": "https://a.example", "path_prefix": "/" }]));
    let auth_a_id = auth_a["id"].as_str().unwrap().to_string();
    let prepared_a = ok(env.engine.call(
        "run.prepare",
        json!({
            "authorization_id": auth_a_id,
            "check_classes": ["security_headers_config"],
            "budget_requests": 5,
            "rate_limit_per_sec": 10,
        }),
    ));
    let approval_a = prepared_a["approval_id"].as_str().unwrap().to_string();

    let auth_b = save_auth(&env.engine, json!([{ "origin": "https://b.example", "path_prefix": "/" }]));
    assert_eq!(
        auth_b["id"].as_str(),
        auth_a["id"].as_str(),
        "re-saving updates the same authorization row"
    );
    assert_ne!(auth_b["scope_hash"], auth_a["scope_hash"]);
    let prepared_b = ok(env.engine.call(
        "run.prepare",
        json!({
            "authorization_id": auth_b["id"],
            "check_classes": ["security_headers_config"],
            "budget_requests": 5,
            "rate_limit_per_sec": 10,
        }),
    ));
    let approval_b = prepared_b["approval_id"].as_str().unwrap().to_string();

    // Approving the stale approval is refused, invalidates it and sends nothing.
    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_a, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalContextChanged);
    assert_eq!(e.details.unwrap()["reason"], "scope_changed");
    let stale = ok(env.engine.call("approvals.get", json!({ "approval_id": approval_a })));
    assert_eq!(stale["approval_id"], approval_a.as_str());
    assert_eq!(stale["status"], "invalidated");
    assert_eq!(env.active_transport.count(), 0, "a stale approval must not send anything");
    assert_eq!(count_rows(&env, "active_runs"), 0);

    // The fresh approval runs only inside the new scope.
    let decided_b = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_b, "decision": "approve" }),
    ));
    let run_b = decided_b["active_run_id"].as_str().unwrap().to_string();
    let detail_b = wait_run(&env.engine, &run_b);
    assert_eq!(detail_b["run"]["status"], "completed");
    assert_eq!(detail_b["run"]["scope_hash"], auth_b["scope_hash"]);
    let requests = env.active_transport.requests();
    assert_eq!(requests.len(), 2);
    assert!(
        requests.iter().all(|r| r.url.starts_with("https://b.example/")),
        "only the new scope may be contacted"
    );
    assert!(
        env.active_resolver.calls().iter().all(|(h, _)| h == "b.example"),
        "the old scope host must never even be resolved"
    );

    // Cancelling an executed approval is refused.
    let e = err(env.engine.call("approvals.cancel", json!({ "approval_id": approval_b })));
    assert_eq!(e.code, ErrorCode::ApprovalAlreadyDecided);

    // Offline prepare creates no approval row.
    env.active_online.set(false);
    let approvals_before = count_rows(&env, "approvals");
    let e = err(env.engine.call(
        "run.prepare",
        json!({
            "authorization_id": auth_b["id"],
            "check_classes": ["security_headers_config"],
            "budget_requests": 5,
            "rate_limit_per_sec": 10,
        }),
    ));
    assert_eq!(e.code, ErrorCode::Offline);
    assert_eq!(e.details.unwrap()["reason"], "active_requires_connectivity");
    assert_eq!(count_rows(&env, "approvals"), approvals_before, "offline prepare creates no approval");
    env.active_online.set(true);

    // Unknown / malformed identifiers return their typed errors.
    let e = err(env.engine.call("run.get", json!({ "run_id": "no-such-run" })));
    assert_eq!(e.code, ErrorCode::ActiveRunNotFound);
    assert_eq!(e.details.unwrap()["run_id"], "no-such-run");
    let e = err(env.engine.call("run.stop", json!({ "run_id": "no-such-run" })));
    assert_eq!(e.code, ErrorCode::ActiveRunNotFound);
    let e = err(env.engine.call("run.get", json!({ "run_id": "   " })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.unwrap()["field"], "run_id");
    let e = err(env.engine.call("run.list", json!({ "session_id": "no-such-session" })));
    assert_eq!(e.code, ErrorCode::SessionNotFound);
    let e = err(env.engine.call("run.list", json!({ "session_id": "  " })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.unwrap()["field"], "session_id");
    let e = err(env.engine.call("run.stop", json!({ "run_id": "" })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let e = err(env.engine.call("authorization.get", json!({ "workspace_id": "  " })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.unwrap()["field"], "workspace_id");
}
