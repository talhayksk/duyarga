//! Core end-to-end tests of authorized active testing (#11/#12): written
//! authorization, per-run approval, scope/budget/rate/stop enforcement, the
//! closed catalog with evidenced findings, report section and startup recovery.
//! Every network/TLS boundary is a fake: no socket is opened, no real target
//! is contacted.

mod support;

use duyarga_active::transport::TransportError;
use duyarga_contract::error::ErrorCode;
use duyarga_store::repos::{active as active_repo, approvals as approvals_repo};
use duyarga_store::rows::NewActiveRunRow;
use duyarga_store::Database;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use support::*;

const STATEMENT: &str = "duyarga-active-terms-v1";
const ORIGIN: &str = "https://staging.example.com";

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

fn save_default_auth(env: &TestEnv) -> Value {
    save_auth(&env.engine, json!([{ "origin": ORIGIN, "path_prefix": "/" }]))
}

fn prepare_params(authorization_id: &str, classes: &[&str], budget: u32, rate: u32) -> Value {
    json!({
        "authorization_id": authorization_id,
        "check_classes": classes,
        "budget_requests": budget,
        "rate_limit_per_sec": rate,
    })
}

fn prepare(env: &TestEnv, params: Value) -> Value {
    ok(env.engine.call("run.prepare", params))
}

fn approve(engine: &duyarga_core::Engine, approval_id: &str) -> Value {
    ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ))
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

fn resp(status: u16, headers: &[(&str, &str)], body: &str) -> duyarga_active::transport::TransportResponse {
    duyarga_active::transport::TransportResponse {
        status,
        headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: body.as_bytes().to_vec(),
        truncated: false,
        duration_ms: 4,
    }
}

fn approval_rows(db: &Database) -> i64 {
    let conn = db.conn();
    conn.query_row("SELECT COUNT(*) FROM approvals", [], |r| r.get(0)).unwrap()
}

fn scalar_i64(db: &Database, sql: &str) -> i64 {
    let conn = db.conn();
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

// ---------------------------------------------------------------------------
// authorization.save / authorization.get
// ---------------------------------------------------------------------------

#[test]
fn authorization_save_validates_normalizes_persists_and_get_returns_it() {
    let env = TestEnv::new("active-auth-save", None);

    // Privacy gate and active workspace are required.
    let e = err(env.engine.call(
        "authorization.save",
        json!({
            "targets": [{ "origin": ORIGIN, "path_prefix": "/" }],
            "statement_version": STATEMENT,
            "confirm_ownership": true,
            "confirm_terms": true,
        }),
    ));
    assert_eq!(e.code, ErrorCode::ConsentRequired);
    grant_privacy(&env.engine);
    let e = err(env.engine.call(
        "authorization.save",
        json!({
            "targets": [{ "origin": ORIGIN, "path_prefix": "/" }],
            "statement_version": STATEMENT,
            "confirm_ownership": true,
            "confirm_terms": true,
        }),
    ));
    assert_eq!(e.code, ErrorCode::NoActiveWorkspace);
    ok(env.engine.call("workspace.choose", json!({ "path": env.workspace.to_string_lossy() })));

    // Target validation.
    let with_targets = |targets: Value| {
        json!({
            "targets": targets,
            "statement_version": STATEMENT,
            "confirm_ownership": true,
            "confirm_terms": true,
        })
    };
    for bad in [
        json!([]),
        json!([{ "origin": "staging.example.com", "path_prefix": "/" }]),
        json!([{ "origin": "ftp://staging.example.com", "path_prefix": "/" }]),
        json!([{ "origin": "https://user:pass@staging.example.com", "path_prefix": "/" }]),
        json!([{ "origin": "https://staging.example.com/?x=1", "path_prefix": "/" }]),
        json!([{ "origin": "https://staging.example.com/#f", "path_prefix": "/" }]),
        json!([{ "origin": "https://staging.example.com/app", "path_prefix": "/" }]),
        json!([{ "origin": ORIGIN, "path_prefix": "app" }]),
        json!([{ "origin": ORIGIN, "path_prefix": "/../etc" }]),
        json!([{ "origin": ORIGIN, "path_prefix": "/a?b=1" }]),
    ] {
        let e = err(env.engine.call("authorization.save", with_targets(bad.clone())));
        assert_eq!(e.code, ErrorCode::InvalidParams, "{bad}");
        assert_eq!(e.details.as_ref().unwrap()["field"], "targets", "{bad}");
    }
    let many: Vec<Value> = (0..21)
        .map(|i| json!({ "origin": format!("https://h{i}.example"), "path_prefix": "/" }))
        .collect();
    let e = err(env.engine.call("authorization.save", with_targets(json!(many))));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.as_ref().unwrap()["field"], "targets");

    // Confirmation flags and statement version.
    let e = err(env.engine.call(
        "authorization.save",
        json!({
            "targets": [{ "origin": ORIGIN, "path_prefix": "/" }],
            "statement_version": STATEMENT,
            "confirm_ownership": false,
            "confirm_terms": true,
        }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.as_ref().unwrap()["field"], "confirm_ownership");
    let e = err(env.engine.call(
        "authorization.save",
        json!({
            "targets": [{ "origin": ORIGIN, "path_prefix": "/" }],
            "statement_version": STATEMENT,
            "confirm_ownership": true,
            "confirm_terms": false,
        }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.as_ref().unwrap()["field"], "confirm_terms");
    let e = err(env.engine.call(
        "authorization.save",
        json!({
            "targets": [{ "origin": ORIGIN, "path_prefix": "/" }],
            "statement_version": "duyarga-active-terms-v0",
            "confirm_ownership": true,
            "confirm_terms": true,
        }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.as_ref().unwrap()["field"], "statement_version");
    // Unknown field rejected by deny_unknown_fields.
    let e = err(env.engine.call(
        "authorization.save",
        json!({
            "targets": [{ "origin": ORIGIN, "path_prefix": "/" }],
            "statement_version": STATEMENT,
            "confirm_ownership": true,
            "confirm_terms": true,
            "extra": 1,
        }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);

    // Success: origins normalized (lowercase, default port dropped, path_prefix default "/").
    let saved = save_auth(
        &env.engine,
        json!([
            { "origin": "HTTPS://Staging.Example.COM:443", "path_prefix": "" },
            { "origin": "http://api.example.com:8080", "path_prefix": "/api" },
        ]),
    );
    let ws = ok(env.engine.call("workspace.getActive", json!({})))["workspace"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(saved["workspace_id"], ws.as_str());
    assert_eq!(
        saved["targets"],
        json!([
            { "origin": "http://api.example.com:8080", "path_prefix": "/api" },
            { "origin": "https://staging.example.com", "path_prefix": "/" },
        ])
    );
    assert_eq!(saved["statement_version"], STATEMENT);
    assert_eq!(saved["accepted_by"], "yerel kullanıcı");
    let accepted_at = saved["accepted_at"].as_str().unwrap();
    assert!(accepted_at.ends_with('Z') && accepted_at.contains('T'));
    let scope_hash = saved["scope_hash"].as_str().unwrap().to_string();
    assert_eq!(scope_hash.len(), 64);
    assert!(scope_hash.chars().all(|c| c.is_ascii_hexdigit()));
    let auth_id = saved["id"].as_str().unwrap().to_string();

    // authorization.get returns the record and the statement version constant.
    let got = ok(env.engine.call("authorization.get", json!({ "workspace_id": ws })));
    assert_eq!(got["authorization"], saved);
    assert_eq!(got["statement_version"], STATEMENT);
    // Unknown workspace → no authorization, same constant.
    let none = ok(env.engine.call("authorization.get", json!({ "workspace_id": "no-such-ws" })));
    assert!(none["authorization"].is_null());
    assert_eq!(none["statement_version"], STATEMENT);
    let e = err(env.engine.call("authorization.get", json!({ "workspace_id": "  " })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.as_ref().unwrap()["field"], "workspace_id");

    // Re-saving with a changed scope keeps the same row id but changes scope_hash.
    let changed = save_auth(&env.engine, json!([{ "origin": ORIGIN, "path_prefix": "/app" }]));
    assert_eq!(changed["id"], auth_id.as_str(), "one row per workspace, updated in place");
    assert_ne!(changed["scope_hash"], saved["scope_hash"]);
    assert_ne!(changed["targets"], saved["targets"]);

    // Same normalized targets always give the same hash.
    let again = save_auth(&env.engine, json!([{ "origin": "https://staging.example.com:443", "path_prefix": "/app" }]));
    assert_eq!(again["scope_hash"], changed["scope_hash"]);
}

// ---------------------------------------------------------------------------
// run.prepare validation
// ---------------------------------------------------------------------------

#[test]
fn run_prepare_validates_authorization_classes_limits_paths_probes_and_offline() {
    let env = TestEnv::new("active-prepare", None);
    setup(&env);

    // No authorization → AUTHORIZATION_REQUIRED.
    let e = err(env.engine.call(
        "run.prepare",
        prepare_params("missing", &["security_headers_config"], 10, 5),
    ));
    assert_eq!(e.code, ErrorCode::AuthorizationRequired);

    let auth = save_auth(&env.engine, json!([{ "origin": ORIGIN, "path_prefix": "/app" }]));
    let auth_id = auth["id"].as_str().unwrap();

    // Wrong authorization id → AUTHORIZATION_SCOPE_MISMATCH.
    let e = err(env.engine.call(
        "run.prepare",
        prepare_params("some-other-id", &["security_headers_config"], 10, 5),
    ));
    assert_eq!(e.code, ErrorCode::AuthorizationScopeMismatch);

    // check_classes: empty / unknown.
    let e = err(env.engine.call("run.prepare", prepare_params(&auth_id, &[], 10, 5)));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.as_ref().unwrap()["field"], "check_classes");
    let e = err(env.engine.call("run.prepare", prepare_params(&auth_id, &["port_scan"], 10, 5)));
    assert_eq!(e.code, ErrorCode::InvalidParams);

    // Budget / rate bounds.
    for (budget, rate, field) in [
        (0u32, 5u32, "budget_requests"),
        (1001, 5, "budget_requests"),
        (10, 0, "rate_limit_per_sec"),
        (10, 21, "rate_limit_per_sec"),
    ] {
        let e = err(env.engine.call(
            "run.prepare",
            prepare_params(&auth_id, &["security_headers_config"], budget, rate),
        ));
        assert_eq!(e.code, ErrorCode::InvalidParams, "{budget}/{rate}");
        assert_eq!(e.details.as_ref().unwrap()["field"], field, "{budget}/{rate}");
    }

    // auth_required_probe requires protected_paths inside some target prefix.
    let e = err(env.engine.call(
        "run.prepare",
        prepare_params(&auth_id, &["auth_required_probe"], 10, 5),
    ));
    assert_eq!(e.details.as_ref().unwrap()["field"], "protected_paths");
    for bad in [
        json!(["/other/admin"]),
        json!(["/application"]),
        json!(["/app/../secret"]),
        json!(["app/admin"]),
        json!([]),
    ] {
        let mut p = prepare_params(&auth_id, &["auth_required_probe"], 10, 5);
        p["protected_paths"] = bad.clone();
        let e = err(env.engine.call("run.prepare", p));
        assert_eq!(e.code, ErrorCode::InvalidParams, "{bad}");
        assert_eq!(e.details.as_ref().unwrap()["field"], "protected_paths", "{bad}");
    }

    // input_reflection_probe requires probes with a strict param alphabet.
    let e = err(env.engine.call(
        "run.prepare",
        prepare_params(&auth_id, &["input_reflection_probe"], 10, 5),
    ));
    assert_eq!(e.details.as_ref().unwrap()["field"], "reflection_probes");
    for bad in [
        json!([{ "path": "/other", "param": "q" }]),
        json!([{ "path": "/app/search", "param": "a b" }]),
        json!([{ "path": "/app/search", "param": "q=1" }]),
        json!([{ "path": "/app/search", "param": "a;drop" }]),
        json!([{ "path": "/app/search", "param": "this_param_name_is_longer_than_thirty_two_chars" }]),
        json!([{ "path": "/app/../x", "param": "q" }]),
        json!([]),
    ] {
        let mut p = prepare_params(&auth_id, &["input_reflection_probe"], 10, 5);
        p["reflection_probes"] = bad.clone();
        let e = err(env.engine.call("run.prepare", p));
        assert_eq!(e.code, ErrorCode::InvalidParams, "{bad}");
        assert_eq!(e.details.as_ref().unwrap()["field"], "reflection_probes", "{bad}");
    }

    // Offline → OFFLINE and no approval row created.
    env.active_online.set(false);
    let mut valid = prepare_params(&auth_id, &["security_headers_config", "tls_basics"], 25, 4);
    valid["protected_paths"] = json!(["/app/admin"]);
    let e = err(env.engine.call("run.prepare", valid.clone()));
    assert_eq!(e.code, ErrorCode::Offline);
    assert_eq!(e.details.as_ref().unwrap()["reason"], "active_requires_connectivity");
    assert_eq!(approval_rows(&env.db()), 0);
    env.active_online.set(true);

    // Also: stray protected_paths/reflection_probes when their class is not
    // selected are validated the same way (and kept in the payload).
    let mut stray = prepare_params(&auth_id, &["security_headers_config"], 10, 5);
    stray["protected_paths"] = json!(["/elsewhere"]);
    let e = err(env.engine.call("run.prepare", stray));
    assert_eq!(e.details.as_ref().unwrap()["field"], "protected_paths");

    // Success: canonical payload + pending `active_run` approval bound by hash.
    let mut params = prepare_params(
        auth_id,
        &[
            "input_reflection_probe",
            "security_headers_config",
            "auth_required_probe",
            "tls_basics",
            "security_headers_config",
        ],
        40,
        5,
    );
    params["protected_paths"] = json!(["/app/admin", "/app/admin"]);
    params["reflection_probes"] = json!([{ "path": "/app/search", "param": "q" }]);
    params["client_request_id"] = json!("cid-prepare-1");
    let result = prepare(&env, params.clone());
    let approval_id = result["approval_id"].as_str().unwrap().to_string();
    let payload = &result["payload"];
    assert_eq!(payload["authorization_id"], auth_id);
    assert_eq!(payload["scope_hash"], auth["scope_hash"]);
    assert_eq!(
        payload["targets"],
        json!([{ "origin": ORIGIN, "path_prefix": "/app" }])
    );
    assert_eq!(
        payload["check_classes"],
        json!([
            "security_headers_config",
            "tls_basics",
            "auth_required_probe",
            "input_reflection_probe"
        ]),
        "deduplicated + canonical order"
    );
    assert_eq!(payload["budget_requests"], 40);
    assert_eq!(payload["rate_limit_per_sec"], 5);
    assert_eq!(payload["protected_paths"], json!(["/app/admin"]));
    assert_eq!(payload["reflection_probes"], json!([{ "path": "/app/search", "param": "q" }]));
    assert_eq!(payload["statement_version"], STATEMENT);
    assert_eq!(payload["accepted_by"], "yerel kullanıcı");
    assert_eq!(payload["destructive_payloads"], false);
    assert_eq!(payload["out_of_scope_requests"], false);
    assert_eq!(payload["includes_plain_http_targets"], false);
    assert!(payload["statement"].as_str().unwrap().contains("Yıkıcı"));

    // Approval row: kind active_run, bound by the canonical payload hash.
    let db = env.db();
    let row = approvals_repo::get(&db.conn(), &approval_id).unwrap().expect("approval row");
    assert_eq!(row.kind, "active_run");
    assert_eq!(row.subject_type, "active_run");
    assert_eq!(row.status, "pending");
    let stored_payload: Value = serde_json::from_str(&row.payload_json).unwrap();
    assert_eq!(stored_payload, *payload);
    let expected_hash = duyarga_ai::canonical::hash_canonical(&stored_payload).unwrap();
    assert_eq!(row.payload_hash, expected_hash);
    let session_id = row.session_id.clone().expect("approval attached to a session");

    // Listed and readable through the generic approvals commands.
    let list = ok(env.engine.call("approvals.list", json!({ "session_id": session_id })));
    assert!(list["items"].as_array().unwrap().iter().any(|a| a["approval_id"] == approval_id.as_str()
        && a["kind"] == "active_run"));

    // Idempotent replay with the same client_request_id returns the same approval.
    let replay = prepare(&env, params);
    assert_eq!(replay["approval_id"], approval_id.as_str());
    assert_eq!(replay["payload"], *payload);
    assert_eq!(approval_rows(&env.db()), 1);

    // Same client_request_id on a different run → already decided/other-approval error.
    let mut other = prepare_params(&auth_id, &["security_headers_config"], 10, 5);
    other["client_request_id"] = json!("cid-prepare-1");
    let replay_other = prepare(&env, other);
    assert_eq!(replay_other["approval_id"], approval_id.as_str(), "idempotency key wins while pending");
}

// ---------------------------------------------------------------------------
// deny / cancel: zero requests
// ---------------------------------------------------------------------------

#[test]
fn deny_and_cancel_of_active_run_approvals_send_zero_requests_and_create_no_run() {
    let env = TestEnv::new("active-deny", None);
    setup(&env);
    env.active_transport.set_responder(|_| panic!("no request may be sent for a denied/cancelled approval"));
    let auth = save_default_auth(&env);
    let auth_id = auth["id"].as_str().unwrap();

    // Deny.
    let prepared = prepare(
        &env,
        prepare_params(&auth_id, &["security_headers_config"], 10, 5),
    );
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let decided = ok(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "reject" }),
    ));
    assert_eq!(decided["approval"]["status"], "rejected");
    assert!(decided.get("active_run_id").is_none(), "reject returns no active_run_id");
    assert!(decided["approval"].get("result").is_none() || decided["approval"]["result"].is_null());
    // Second decide → APPROVAL_ALREADY_DECIDED.
    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalAlreadyDecided);
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM active_runs"), 0);
    assert_eq!(env.active_transport.count(), 0);
    // No run in any session.
    let session_id = env
        .db()
        .conn()
        .query_row("SELECT session_id FROM approvals WHERE id = ?1", [&approval_id], |r| {
            r.get::<_, String>(0)
        })
        .unwrap();
    let runs = ok(env.engine.call("run.list", json!({ "session_id": session_id })));
    assert_eq!(runs["runs"], json!([]));

    // Cancel a pending approval → works, no run.
    let prepared = prepare(
        &env,
        prepare_params(&auth_id, &["security_headers_config"], 10, 5),
    );
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let cancelled = ok(env.engine.call(
        "approvals.cancel",
        json!({ "approval_id": approval_id }),
    ));
    assert_eq!(cancelled["approval"]["status"], "cancelled");
    assert_eq!(cancelled["approval"]["kind"], "active_run");
    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalAlreadyDecided);
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM active_runs"), 0);
    assert_eq!(env.active_transport.count(), 0);

    // Unknown approval / unknown run.
    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": "missing", "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalNotFound);
    let e = err(env.engine.call("run.get", json!({ "run_id": "missing" })));
    assert_eq!(e.code, ErrorCode::ActiveRunNotFound);
    let e = err(env.engine.call("run.stop", json!({ "run_id": "missing" })));
    assert_eq!(e.code, ErrorCode::ActiveRunNotFound);
    let e = err(env.engine.call("run.list", json!({ "session_id": "missing" })));
    assert_eq!(e.code, ErrorCode::SessionNotFound);
    let e = err(env.engine.call("run.get", json!({ "run_id": " " })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
}

// ---------------------------------------------------------------------------
// approve → run → findings + evidence + events + report
// ---------------------------------------------------------------------------

#[test]
fn approve_runs_all_four_classes_persists_evidenced_findings_and_feeds_report() {
    let env = TestEnv::new("active-run-e2e", None);
    setup(&env);
    env.active_transport.set_responder(|request| {
        let url = request.url.clone();
        if request.method == duyarga_active::transport::HttpMethod::Options {
            return Ok(resp(200, &[("allow", "GET, POST")], ""));
        }
        if url.ends_with("/app/admin") {
            return Ok(resp(200, &[("content-type", "text/html")], "<html>admin panel</html>"));
        }
        if url.contains("/app/search?") {
            let marker = url.split_once("q=").unwrap().1.to_string();
            return Ok(resp(
                200,
                &[("content-type", "text/html; charset=utf-8")],
                &format!("<html>Sonuç: <span>{marker}</span></html>"),
            ));
        }
        Ok(resp(
            200,
            &[
                ("content-type", "text/html"),
                ("server", "nginx/1.18.0"),
                ("set-cookie", "session=SUPERSECRETVALUE; Path=/"),
            ],
            "<html>AKIAIOSFODNN7EXAMPLE</html>",
        ))
    });
    let auth = save_default_auth(&env);
    let auth_id = auth["id"].as_str().unwrap();
    let mut params = prepare_params(
        auth_id,
        &[
            "security_headers_config",
            "tls_basics",
            "auth_required_probe",
            "input_reflection_probe",
        ],
        40,
        20,
    );
    params["protected_paths"] = json!(["/app/admin"]);
    params["reflection_probes"] = json!([{ "path": "/app/search", "param": "q" }]);
    let prepared = prepare(&env, params);
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();

    env.sink.clear();
    let decided = approve(&env.engine, &approval_id);
    let run_id = decided["active_run_id"].as_str().expect("active_run_id in approve result").to_string();
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["approval"]["kind"], "active_run");
    assert_eq!(
        decided["approval"]["result"],
        json!({ "active_run_id": run_id }),
        "approval result records the created run"
    );

    let detail = wait_run(&env.engine, &run_id);
    let run = &detail["run"];
    assert_eq!(run["id"], run_id.as_str());
    assert_eq!(run["status"], "completed");
    assert!(run.get("stop_reason").is_none() || run["stop_reason"].is_null());
    assert_eq!(run["budget_requests"], 40);
    assert_eq!(run["rate_limit_per_sec"], 20);
    assert_eq!(run["requests_sent"], 6, "GET+OPTIONS, TLS+HSTS GET, auth GET, reflection GET");
    assert_eq!(run["findings_count"], 11);
    assert_eq!(run["authorization_id"], auth_id);
    assert_eq!(run["scope_hash"], auth["scope_hash"]);
    assert_eq!(run["workspace_id"], auth["workspace_id"]);
    assert!(run["started_at"].is_string() && run["finished_at"].is_string());
    let last = run["last_request_summary"].as_str().unwrap_or("");
    assert!(!last.is_empty());
    assert_eq!(detail["authorization"]["id"], auth_id);
    assert_eq!(detail["authorization"]["accepted_by"], "yerel kullanıcı");

    // Findings: 11 unique rules with evidence.
    let findings = detail["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 11);
    let mut rules: Vec<String> = findings
        .iter()
        .map(|f| f["rule_id"].as_str().unwrap().to_string())
        .collect();
    rules.sort();
    assert_eq!(
        rules,
        vec![
            "DUY-ACT-001", "DUY-ACT-002", "DUY-ACT-003", "DUY-ACT-004", "DUY-ACT-005", "DUY-ACT-006",
            "DUY-ACT-007", "DUY-ACT-008", "DUY-ACT-009", "DUY-ACT-020", "DUY-ACT-021",
        ],
        "tls_basics adds no finding on a valid TLS/HSTS target; HSTS stays deduplicated"
    );
    for f in findings {
        assert_eq!(f["origin"], "active");
        assert_eq!(f["status"], "open");
        assert!(f["finding_id"].as_str().unwrap().len() > 10);
        assert!(!f["title"].as_str().unwrap().is_empty());
        let evidence = &f["evidence"];
        assert!(matches!(
            evidence["check_class"].as_str().unwrap(),
            "security_headers_config" | "tls_basics" | "auth_required_probe" | "input_reflection_probe"
        ));
        assert!(!evidence["method"].as_str().unwrap().is_empty());
        assert!(evidence["url"].as_str().unwrap().starts_with(ORIGIN));
        assert!(!evidence["request_summary"].as_str().unwrap().is_empty());
        assert!(!evidence["response_summary"].as_str().unwrap().is_empty());
        let steps = evidence["reproduction_steps"].as_array().unwrap();
        assert!(!steps.is_empty(), "{}", f["rule_id"]);
        assert!(steps.iter().all(|s| !s.as_str().unwrap().trim().is_empty()));
        assert!(
            steps[0].as_str().unwrap().contains(ORIGIN),
            "first reproduction step names the tested address: {}",
            steps[0]
        );
        // Raw secrets never appear in evidence.
        let text = f.to_string();
        assert!(!text.contains("AKIAIOSFODNN7EXAMPLE"), "unmasked secret in {text}");
        assert!(!text.contains("SUPERSECRETVALUE"), "cookie value leaked in {text}");
    }
    let csp = findings.iter().find(|f| f["rule_id"] == "DUY-ACT-001").unwrap();
    assert_eq!(csp["url"], format!("{ORIGIN}/"));
    assert!(csp["evidence"]["request_summary"].as_str().unwrap().contains("GET /"));
    assert!(csp["evidence"]["request_summary"]
        .as_str()
        .unwrap()
        .contains("Duyarga-ActiveTest/1.0"));
    assert!(csp["evidence"]["response_summary"].as_str().unwrap().contains("HTTP 200"));
    let cookie = findings.iter().find(|f| f["rule_id"] == "DUY-ACT-007").unwrap();
    assert!(cookie["title"].as_str().unwrap().contains("session"));
    let reflection = findings.iter().find(|f| f["rule_id"] == "DUY-ACT-021").unwrap();
    assert_eq!(reflection["evidence"]["check_class"], "input_reflection_probe");
    let auth_bypass = findings.iter().find(|f| f["rule_id"] == "DUY-ACT-020").unwrap();
    assert_eq!(auth_bypass["evidence"]["url"], format!("{ORIGIN}/app/admin"));

    // Transport invariants: only GET/OPTIONS, safe headers, pinned IP, no body.
    let requests = env.active_transport.requests();
    assert_eq!(requests.len(), 5, "TLS probe is not an HTTP request");
    for r in &requests {
        assert!(matches!(
            r.method,
            duyarga_active::transport::HttpMethod::Get | duyarga_active::transport::HttpMethod::Options
        ));
        assert_eq!(r.host, "staging.example.com");
        assert_eq!(r.pinned_ip, "203.0.113.30".parse::<std::net::IpAddr>().unwrap());
        for (name, _) in &r.headers {
            let lower = name.to_ascii_lowercase();
            assert!(!matches!(lower.as_str(), "authorization" | "cookie"));
        }
    }
    assert_eq!(env.active_tls.calls().len(), 1);
    assert_eq!(env.active_tls.calls()[0].0, "staging.example.com");
    assert_eq!(
        env.active_tls.calls()[0].2,
        "203.0.113.30".parse::<std::net::IpAddr>().unwrap(),
        "TLS probe uses the pinned resolved IP"
    );

    // Events: progress per request, updated running/completed, findings updated.
    let names = env.sink.names();
    assert!(names.iter().any(|n| n == "evt.active.updated"));
    let progress = env.sink.payloads("evt.active.progress");
    assert_eq!(progress.len(), 6);
    let sent: Vec<u64> = progress.iter().map(|p| p["requests_sent"].as_u64().unwrap()).collect();
    assert_eq!(sent, vec![1, 2, 3, 4, 5, 6]);
    assert!(progress.iter().all(|p| p["run_id"] == run_id.as_str() && p["budget_requests"] == 40));
    assert!(progress.iter().all(|p| !p["last_request_summary"].as_str().unwrap().is_empty()));
    let updated: Vec<Value> = env
        .sink
        .payloads("evt.active.updated")
        .into_iter()
        .filter(|p| p["run_id"] == run_id.as_str())
        .collect();
    assert_eq!(updated[0]["status"], "running");
    assert_eq!(updated.last().unwrap()["status"], "completed");
    assert!(env
        .sink
        .payloads("evt.findings.updated")
        .iter()
        .any(|p| p["session_id"] == run["session_id"]));

    // DB rows: 6 requests, 11 evidence rows, no secrets anywhere on disk.
    let db = env.db();
    assert_eq!(scalar_i64(&db, "SELECT COUNT(*) FROM active_test_requests"), 6);
    assert_eq!(scalar_i64(&db, "SELECT COUNT(*) FROM active_test_requests WHERE method = 'TLS'"), 1);
    assert_eq!(scalar_i64(&db, "SELECT COUNT(*) FROM active_test_evidence"), 11);
    let methods: String = db
        .conn()
        .query_row(
            "SELECT group_concat(DISTINCT method) FROM active_test_requests",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let mut method_parts: Vec<&str> = methods.split(',').collect();
    method_parts.sort();
    assert_eq!(method_parts, vec!["GET", "OPTIONS", "TLS"], "only GET/OPTIONS/TLS rows are recorded");
    drop(db);
    assert!(!data_dir_contains(&env.data_dir, "AKIAIOSFODNN7EXAMPLE"), "raw secret leaked to disk");
    assert!(!data_dir_contains(&env.data_dir, "SUPERSECRETVALUE"), "cookie value leaked to disk");

    // findings.* integration: list/get show active origin + evidence; decisions work.
    let session_id = run["session_id"].as_str().unwrap();
    let listed = ok(env.engine.call(
        "findings.list",
        json!({ "session_id": session_id, "filter": { "origin": ["active"] }, "limit": 100 }),
    ));
    assert_eq!(listed["total"], 11);
    for item in listed["items"].as_array().unwrap() {
        assert_eq!(item["origin"], "active");
        assert_eq!(item["status"], "open");
        assert_eq!(item["location"]["host"], "staging.example.com");
        assert!(item["location"]["url"].as_str().unwrap().starts_with(ORIGIN));
        assert!(item["rule_id"].as_str().unwrap().starts_with("DUY-ACT-"));
        assert_eq!(item["category"], "active");
    }
    let counts = ok(env.engine.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["by_origin"]["active"], 11);
    assert_eq!(counts["total"], 11);

    let finding_id = auth_bypass["finding_id"].as_str().unwrap().to_string();
    let got = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    assert_eq!(got["origin"], "active");
    assert_eq!(got["active_evidence"]["check_class"], "auth_required_probe");
    assert_eq!(got["active_evidence"]["url"], format!("{ORIGIN}/app/admin"));
    assert!(!got["active_evidence"]["reproduction_steps"].as_array().unwrap().is_empty());
    assert_eq!(got["active_evidence"], auth_bypass["evidence"]);

    // Decision flow on an active finding: leave → untouched, clearDecision → open, accept_risk.
    let decided_leave = ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [finding_id], "option": "leave", "note": "kabul" }),
    ));
    assert_eq!(decided_leave["items"][0]["status"], "untouched_user_decision");
    let cleared = ok(env.engine.call("findings.clearDecision", json!({ "finding_id": finding_id })));
    assert_eq!(cleared["status"], "open");
    let other_id = reflection["finding_id"].as_str().unwrap().to_string();
    let risk = ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [other_id], "option": "accept_risk" }),
    ));
    assert_eq!(risk["items"][0]["status"], "risk_accepted");

    // AI independence: the active run never needed (or created) an AI call.
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM ai_calls"), 0);
    let e = err(env.engine.call("fix.prepareAi", json!({ "finding_id": finding_id, "mode": "solve" })));
    assert_eq!(e.code, ErrorCode::AiKeyMissing, "no AI is required for active testing; AI fix needs a key");
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM ai_calls"), 0);
    // With a (fake) BYOK key connected the AI fix gate refuses an active finding
    // before any AI call is opened: there is no file to patch.
    connect_openai(&env);
    let calls_before = scalar_i64(&env.db(), "SELECT COUNT(*) FROM ai_calls");
    let e = err(env.engine.call("fix.prepareAi", json!({ "finding_id": finding_id, "mode": "solve" })));
    assert_eq!(e.code, ErrorCode::FixNotApplicable, "active finding has no file to patch");
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM ai_calls"), calls_before);
    let e = err(env.engine.call("fix.getUserEditBase", json!({ "finding_id": finding_id })));
    assert_eq!(e.code, ErrorCode::FixNoFileLocation);

    // Report preview carries the active-test section with authorization + evidence.
    let preview = ok(env.engine.call("reports.preview", json!({ "session_id": session_id })));
    let sections = preview["content"]["sections"].as_array().unwrap();
    let active_section = sections
        .iter()
        .find(|s| s["key"] == "active_test")
        .expect("active_test section present");
    assert_eq!(active_section["title"], "Aktif test");
    let items = active_section["items"].as_array().unwrap();
    let authorization_item = items
        .iter()
        .find(|i| i["title"] == "Yazılı yetki onayı")
        .expect("authorization item");
    let auth_text = authorization_item.to_string();
    assert!(auth_text.contains("yerel kullanıcı"));
    assert!(auth_text.contains(ORIGIN));
    assert!(auth_text.contains(STATEMENT));
    assert_eq!(items.len(), 1, "only the authorization item is section-level");
    let groups = active_section["groups"].as_array().unwrap();
    assert!(!groups.is_empty(), "active findings are grouped");
    assert!(groups.iter().all(|g| g["tables"].as_array().unwrap().is_empty()));
    for group in groups {
        let group_items = group["items"].as_array().unwrap();
        assert_eq!(group_items.len() as u64, group["count"].as_u64().unwrap());
        assert!(group_items
            .iter()
            .all(|i| i["title"].as_str().unwrap().starts_with("Aktif bulgu")));
    }
    let finding_items: Vec<&Value> = groups
        .iter()
        .flat_map(|g| g["items"].as_array().unwrap().iter())
        .filter(|i| i["title"].as_str().unwrap().starts_with("Aktif bulgu"))
        .collect();
    assert_eq!(finding_items.len(), 11);
    assert!(finding_items
        .iter()
        .any(|i| i["body"].as_str().unwrap_or("").contains("kimlik bilgisi olmadan GET gönderin")));
    let tables = active_section["tables"].as_array().unwrap();
    let runs_table = tables
        .iter()
        .find(|t| t["title"] == "Aktif test çalıştırmaları")
        .expect("runs table");
    assert_eq!(runs_table["rows"].as_array().unwrap().len(), 1);
    assert!(runs_table["rows"][0][1].as_str().unwrap().contains("tamamlandı"));
    assert_eq!(runs_table["rows"][0][3], "6 / 40");
    assert!(preview["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s == "active_test"));
    assert!(!preview["content"]["summary"]["omitted_sections"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s == "active_test"));
    let preview_text = preview.to_string();
    assert!(!preview_text.contains("AKIAIOSFODNN7EXAMPLE"));
    assert!(!preview_text.contains("SUPERSECRETVALUE"));

    // HTML + Markdown export include the section and are masked.
    let html_path = env.root.join("rapor.html");
    let exported = ok(env.engine.call(
        "reports.export",
        json!({
            "session_id": session_id,
            "format": "html",
            "target_path": html_path.to_string_lossy(),
        }),
    ));
    assert!(exported["bytes"].as_u64().unwrap() > 0);
    let html = std::fs::read_to_string(&html_path).unwrap();
    for needle in [
        "Aktif test",
        "Yazılı yetki onayı",
        "Yeniden üretim adımları",
        "kimlik bilgisi olmadan GET gönderin",
        "staging.example.com",
        "DUY-ACT-020",
        "yerel kullanıcı",
    ] {
        assert!(html.contains(needle), "HTML report missing {needle}");
    }
    assert!(!html.contains("AKIAIOSFODNN7EXAMPLE"));
    assert!(!html.contains("SUPERSECRETVALUE"));

    let md_path = env.root.join("rapor.md");
    ok(env.engine.call(
        "reports.export",
        json!({
            "session_id": session_id,
            "format": "markdown",
            "target_path": md_path.to_string_lossy(),
        }),
    ));
    let md = std::fs::read_to_string(&md_path).unwrap();
    for needle in ["Aktif test", "Yazılı yetki onayı", "Yeniden üretim adımları", "staging.example.com"] {
        assert!(md.contains(needle), "Markdown report missing {needle}");
    }
    assert!(!md.contains("AKIAIOSFODNN7EXAMPLE"));
    assert!(!md.contains("SUPERSECRETVALUE"));

    // A session without active runs omits the section (not an empty heading).
    let other_session = "0193b7c4-0000-7000-8000-000000000001";
    {
        let db = env.db();
        let conn = db.conn();
        let workspace_id: String = conn
            .query_row("SELECT workspace_id FROM sessions WHERE id = ?1", [session_id], |r| r.get(0))
            .unwrap();
        duyarga_store::repos::sessions::insert(
            &conn,
            &duyarga_store::repos::sessions::NewSession {
                id: other_session,
                workspace_id: &workspace_id,
                title: "Boş oturum",
                started_at: "2026-12-23T10:00:00.000Z",
                app_version: "0.1.0",
                kb_snapshot_version: None,
                rule_pack_versions_json: None,
            },
        )
        .unwrap();
    }
    let empty_preview = ok(env.engine.call("reports.preview", json!({ "session_id": other_session })));
    assert!(!empty_preview["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s == "active_test"));
    assert!(empty_preview["content"]["summary"]["omitted_sections"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s == "active_test"));
    assert!(!empty_preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["key"] == "active_test"));
}

// ---------------------------------------------------------------------------
// authorization change invalidates a prepared approval
// ---------------------------------------------------------------------------

#[test]
fn changing_the_authorization_scope_invalidates_the_prepared_approval() {
    let env = TestEnv::new("active-scope-change", None);
    setup(&env);
    env.active_transport
        .set_responder(|_| panic!("no request may be sent for an invalidated approval"));
    let auth = save_default_auth(&env);
    let auth_id = auth["id"].as_str().unwrap();
    let prepared = prepare(
        &env,
        prepare_params(&auth_id, &["security_headers_config"], 10, 5),
    );
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();

    // Scope changes after the run was prepared (same row id, new scope_hash).
    let new_auth = save_auth(&env.engine, json!([{ "origin": ORIGIN, "path_prefix": "/app" }]));
    assert_eq!(new_auth["id"], auth_id);
    assert_ne!(new_auth["scope_hash"], auth["scope_hash"]);

    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::ApprovalContextChanged);
    let details = e.details.unwrap();
    assert_eq!(details["approval_id"], approval_id.as_str());
    assert_eq!(details["reason"], "scope_changed");
    assert_eq!(details["retryable"], true);
    let row = approvals_repo::get(&env.db().conn(), &approval_id).unwrap().unwrap();
    assert_eq!(row.status, "invalidated");
    assert_eq!(row.invalidated_reason.as_deref(), Some("scope_changed"));
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM active_runs"), 0);
    assert_eq!(env.active_transport.count(), 0);
    assert!(!env.sink.names().iter().any(|n| n == "evt.active.updated"));

    // The new scope allows preparing a fresh approval (new scope_hash bound).
    let fresh = prepare(
        &env,
        prepare_params(&auth_id, &["security_headers_config"], 10, 5),
    );
    assert_eq!(fresh["payload"]["scope_hash"], new_auth["scope_hash"]);
    assert_eq!(fresh["payload"]["targets"], json!([{ "origin": ORIGIN, "path_prefix": "/app" }]));
}

// ---------------------------------------------------------------------------
// offline
// ---------------------------------------------------------------------------

#[test]
fn offline_blocks_approve_until_back_online() {
    let env = TestEnv::new("active-offline", None);
    setup(&env);
    env.active_transport.set_responder(|req| {
        if req.method == duyarga_active::transport::HttpMethod::Options {
            Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""))
        } else {
            Ok(resp(
                200,
                &[
                    ("content-type", "text/html"),
                    ("content-security-policy", "default-src 'self'; frame-ancestors 'none'"),
                    ("strict-transport-security", "max-age=1"),
                    ("x-content-type-options", "nosniff"),
                    ("x-frame-options", "DENY"),
                    ("referrer-policy", "no-referrer"),
                    ("permissions-policy", "camera=()"),
                ],
                "<html>ok</html>",
            ))
        }
    });
    let auth = save_default_auth(&env);
    let auth_id = auth["id"].as_str().unwrap();
    let prepared = prepare(
        &env,
        prepare_params(&auth_id, &["security_headers_config"], 10, 5),
    );
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();

    env.active_online.set(false);
    let e = err(env.engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::Offline);
    let row = approvals_repo::get(&env.db().conn(), &approval_id).unwrap().unwrap();
    assert_eq!(row.status, "pending", "offline does not consume the approval");
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM active_runs"), 0);
    assert_eq!(env.active_transport.count(), 0);

    env.active_online.set(true);
    let decided = approve(&env.engine, &approval_id);
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["run"]["findings_count"], 0);
    assert_eq!(detail["run"]["requests_sent"], 2);
}

// ---------------------------------------------------------------------------
// budget / out-of-scope redirect / network failure end states
// ---------------------------------------------------------------------------

#[test]
fn budget_exhaustion_completes_and_out_of_scope_redirect_stops_without_requesting_it() {
    let env = TestEnv::new("active-endstates", None);
    setup(&env);
    let auth = save_default_auth(&env);
    let auth_id = auth["id"].as_str().unwrap().to_string();

    // (A) Budget exhausted: 4 protected paths, budget 2 → exactly 2 requests, completed.
    env.active_transport.set_responder(|_| Ok(resp(401, &[], "no")));
    let mut params = prepare_params(&auth_id, &["auth_required_probe"], 2, 20);
    params["protected_paths"] = json!(["/p1", "/p2", "/p3", "/p4"]);
    let prepared = prepare(&env, params);
    let decided = approve(&env.engine, prepared["approval_id"].as_str().unwrap());
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed", "budget exhaustion is not an error");
    assert_eq!(detail["run"]["stop_reason"], "budget_exhausted");
    assert_eq!(detail["run"]["requests_sent"], 2);
    assert_eq!(env.active_transport.count(), 2, "the 3rd request is never sent");
    let updated: Vec<Value> = env.sink.payloads("evt.active.updated");
    assert!(updated.iter().any(|p| p["run_id"] == run_id.as_str() && p["status"] == "completed"));

    // (B) Out-of-scope redirect: nothing is sent to the redirect target, run stops.
    env.active_transport.clear_requests();
    env.active_transport.set_responder(|req| {
        if req.url == format!("{ORIGIN}/") {
            Ok(resp(302, &[("location", "https://evil.example/steal")], ""))
        } else {
            panic!("request sent to a non-authorized host: {}", req.url);
        }
    });
    let prepared = prepare(
        &env,
        prepare_params(&auth_id, &["security_headers_config"], 10, 5),
    );
    let decided = approve(&env.engine, prepared["approval_id"].as_str().unwrap());
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "stopped_out_of_scope");
    assert_eq!(detail["run"]["stop_reason"], "out_of_scope_redirect");
    assert_eq!(detail["run"]["requests_sent"], 1);
    let requests = env.active_transport.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, format!("{ORIGIN}/"));
    assert!(requests.iter().all(|r| r.host == "staging.example.com"));

    // (C) Network failure: run fails with stop_reason network_error.
    env.active_transport.clear_requests();
    env.active_transport.set_responder(|_| {
        Err(TransportError::new(
            duyarga_active::transport::TransportErrorKind::Network,
            "connect refused",
        ))
    });
    let prepared = prepare(
        &env,
        prepare_params(&auth_id, &["security_headers_config"], 10, 5),
    );
    let decided = approve(&env.engine, prepared["approval_id"].as_str().unwrap());
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "failed");
    assert_eq!(detail["run"]["stop_reason"], "network_error");
    assert_eq!(detail["run"]["requests_sent"], 1);
    assert_eq!(detail["findings"], json!([]));
}

// ---------------------------------------------------------------------------
// stop: run.stop + runtime.stopAll mid-run
// ---------------------------------------------------------------------------

#[test]
fn run_stop_mid_run_halts_requests_and_is_idempotent() {
    let env = TestEnv::new("active-stop", None);
    setup(&env);
    env.active_transport.set_responder(|_| Ok(resp(401, &[], "no")));
    let auth = save_default_auth(&env);
    let auth_id = auth["id"].as_str().unwrap().to_string();
    let mut params = prepare_params(&auth_id, &["auth_required_probe"], 10, 20);
    params["protected_paths"] = json!(["/a", "/b", "/c", "/d"]);
    let prepared = prepare(&env, params);
    env.sink.clear();
    env.sink.arm_stop_active(env.engine.clone(), 2);
    let decided = approve(&env.engine, prepared["approval_id"].as_str().unwrap());
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "stopped");
    assert_eq!(detail["run"]["stop_reason"], "stopped_by_user");
    assert_eq!(detail["run"]["requests_sent"], 2);
    assert_eq!(env.active_transport.count(), 2, "no requests after the stop");
    let updated: Vec<Value> = env
        .sink
        .payloads("evt.active.updated")
        .into_iter()
        .filter(|p| p["run_id"] == run_id.as_str())
        .collect();
    assert!(updated.iter().any(|p| p["status"] == "running"));
    assert_eq!(updated.last().unwrap()["status"], "stopped");

    // Idempotent stop on an already terminal run returns the same detail.
    let before = env.active_transport.count();
    let stopped_again = ok(env.engine.call("run.stop", json!({ "run_id": run_id })));
    assert_eq!(stopped_again["run"]["status"], "stopped");
    assert_eq!(stopped_again["run"]["stop_reason"], "stopped_by_user");
    assert_eq!(stopped_again["run"]["requests_sent"], 2);
    assert_eq!(env.active_transport.count(), before);

    // Top-bar Durdur: runtime.stopAll stops a running active run too.
    let mut params = prepare_params(&auth_id, &["auth_required_probe"], 10, 20);
    params["protected_paths"] = json!(["/a", "/b", "/c", "/d"]);
    let prepared = prepare(&env, params);
    env.sink.arm_stop_all_active(env.engine.clone(), 1);
    let decided = approve(&env.engine, prepared["approval_id"].as_str().unwrap());
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "stopped");
    assert_eq!(detail["run"]["stop_reason"], "stopped_by_user");
    assert_eq!(detail["run"]["requests_sent"], 1);
    assert_eq!(env.active_transport.count(), before + 1);
    let stop_all_events = env.sink.payloads("evt.active.updated");
    assert!(stop_all_events
        .iter()
        .any(|p| p["run_id"] == run_id.as_str() && p["status"] == "stopped"));

    // run.stop / run.list / runtime.stopAll on an idle engine is safe.
    let idle = ok(env.engine.call("runtime.stopAll", json!({})));
    assert_eq!(idle["stopped_active_run_ids"], json!([]));
    let listed = ok(env.engine.call(
        "run.list",
        json!({ "session_id": detail["run"]["session_id"] }),
    ));
    assert_eq!(listed["runs"].as_array().unwrap().len(), 2);
    assert_eq!(listed["runs"][0]["id"], run_id.as_str(), "newest run first");
}

#[test]
fn runtime_stop_all_mid_run_reports_stopped_active_run_ids() {
    let env = TestEnv::new("active-stopall", None);
    setup(&env);
    let auth = save_default_auth(&env);
    let auth_id = auth["id"].as_str().unwrap().to_string();
    // A responder that stops the run via runtime.stopAll from inside the first
    // request would re-enter the engine on the run thread; instead arm the sink.
    env.active_transport.set_responder(|_| Ok(resp(401, &[], "no")));
    let mut params = prepare_params(&auth_id, &["auth_required_probe"], 10, 20);
    params["protected_paths"] = json!(["/a", "/b", "/c"]);
    let prepared = prepare(&env, params);
    env.sink.arm_stop_all_active(env.engine.clone(), 1);
    let decided = approve(&env.engine, prepared["approval_id"].as_str().unwrap());
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "stopped");
    assert_eq!(detail["run"]["requests_sent"], 1);
    assert_eq!(env.active_transport.count(), 1);
}

// ---------------------------------------------------------------------------
// tls_basics through core + http target skipped
// ---------------------------------------------------------------------------

#[test]
fn tls_basics_end_to_end_reports_expiring_certificate_and_skips_http_targets() {
    let env = TestEnv::new("active-tls", None);
    setup(&env);
    let now_unix = (env.active_clock.now() / 1000) as i64;
    env.active_tls.set(
        "staging.example.com",
        FakeTlsScript::Info(duyarga_active::tls::TlsInfo {
            protocol_version: "TLSv1.2".into(),
            certificate_valid: true,
            certificate_not_after_unix: Some(now_unix + 3 * 86_400),
            handshake_ms: 8,
        }),
    );
    env.active_transport.set_responder(|req| {
        // HSTS present, otherwise clean.
        let _ = req;
        Ok(resp(
            200,
            &[
                ("content-type", "text/html"),
                ("strict-transport-security", "max-age=31536000"),
            ],
            "<html>ok</html>",
        ))
    });
    let auth = save_default_auth(&env);
    let prepared = prepare(
        &env,
        prepare_params(auth["id"].as_str().unwrap(), &["tls_basics"], 10, 5),
    );
    let decided = approve(&env.engine, prepared["approval_id"].as_str().unwrap());
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["run"]["requests_sent"], 2, "TLS probe + HSTS GET");
    let findings = detail["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["rule_id"], "DUY-ACT-010");
    assert_eq!(findings[0]["evidence"]["method"], "TLS");
    assert_eq!(findings[0]["evidence"]["check_class"], "tls_basics");
    assert_eq!(findings[0]["evidence"]["url"], ORIGIN);
    assert!(findings[0]["evidence"]["request_summary"]
        .as_str()
        .unwrap()
        .contains("TLS el sıkışma: staging.example.com:443"));
    assert!(findings[0]["evidence"]["response_summary"]
        .as_str()
        .unwrap()
        .contains("TLSv1.2"));
    assert_eq!(env.active_transport.requests().len(), 1);
    assert_eq!(env.active_tls.calls().len(), 1);
    // TLS findings are located by URL, no file path (AI fix refuses cleanly).
    let finding_id = findings[0]["finding_id"].as_str().unwrap();
    let got = ok(env.engine.call("findings.get", json!({ "finding_id": finding_id })));
    assert_eq!(got["location"]["url"], ORIGIN);
    assert_eq!(got["location"]["host"], "staging.example.com");
    assert_eq!(got["active_evidence"]["method"], "TLS");

    // Plain http target: tls_basics is a no-op (zero requests, zero findings).
    env.active_transport.clear_requests();
    let http_auth = save_auth(&env.engine, json!([{ "origin": "http://plain.example.com", "path_prefix": "/" }]));
    assert_eq!(http_auth["id"], auth["id"], "same workspace authorization row");
    let prepared = prepare(
        &env,
        prepare_params(http_auth["id"].as_str().unwrap(), &["tls_basics"], 10, 5),
    );
    assert_eq!(prepared["payload"]["includes_plain_http_targets"], true);
    let decided = approve(&env.engine, prepared["approval_id"].as_str().unwrap());
    let run_id = decided["active_run_id"].as_str().unwrap().to_string();
    let detail = wait_run(&env.engine, &run_id);
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["run"]["requests_sent"], 0);
    assert_eq!(env.active_transport.count(), 0);
    assert_eq!(detail["findings"], json!([]));
}

// ---------------------------------------------------------------------------
// startup recovery: stale running run never resumes
// ---------------------------------------------------------------------------

#[test]
fn startup_recovery_marks_stale_running_runs_failed_and_sends_no_requests() {
    let env = TestEnv::new("active-recovery", None);
    setup(&env);
    env.active_transport
        .set_responder(|_| panic!("startup recovery must never send requests"));
    let auth = save_default_auth(&env);
    let auth_id = auth["id"].as_str().unwrap().to_string();
    // prepare creates the session + pending approval the run would attach to.
    let prepared = prepare(
        &env,
        prepare_params(&auth_id, &["security_headers_config"], 20, 5),
    );
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let db = env.db();
    let (session_id, workspace_id) = {
        let conn = db.conn();
        let row = approvals_repo::get(&conn, &approval_id).unwrap().unwrap();
        let session_id = row.session_id.clone().unwrap();
        let workspace_id: String = conn
            .query_row("SELECT workspace_id FROM sessions WHERE id = ?1", [&session_id], |r| r.get(0))
            .unwrap();
        (session_id, workspace_id)
    };
    // Simulate a crash mid-run: a `running` row with 3 requests already sent.
    {
        let conn = db.conn();
        active_repo::insert_run(
            &conn,
            &NewActiveRunRow {
                id: "run-crashed",
                session_id: &session_id,
                workspace_id: &workspace_id,
                authorization_id: &auth_id,
                approval_id: &approval_id,
                scope_hash: auth["scope_hash"].as_str().unwrap(),
                check_classes_json: r#"["security_headers_config"]"#,
                budget_requests: 20,
                rate_limit_per_sec: 5,
                protected_paths_json: "[]",
                reflection_probes_json: "[]",
                started_at: "2026-12-23T10:00:00.000Z",
            },
        )
        .unwrap();
        active_repo::update_progress(&conn, "run-crashed", 3, "GET / → 200").unwrap();
    }
    drop(db);

    // Reopen the engine: startup recovery runs, nothing is sent, nothing restarts.
    let reopened = env.reopen();
    let detail = ok(reopened.call("run.get", json!({ "run_id": "run-crashed" })));
    assert_eq!(detail["run"]["status"], "failed");
    assert_eq!(detail["run"]["stop_reason"], "interrupted");
    assert!(detail["run"]["finished_at"].is_string());
    assert_eq!(detail["run"]["requests_sent"], 3, "sent count and scope record are preserved");
    assert_eq!(env.active_transport.count(), 0, "recovery never resends requests");
    assert!(!env.sink.names().iter().any(|n| n == "evt.active.progress"));

    // The pending approval stayed pending (pending approvals never time out).
    let row = approvals_repo::get(&env.db().conn(), &approval_id).unwrap().unwrap();
    assert_eq!(row.status, "pending");
    // The written authorization record survives a restart.
    let got = ok(reopened.call("authorization.get", json!({ "workspace_id": workspace_id })));
    assert_eq!(got["authorization"]["id"], auth_id.as_str());
    assert_eq!(got["authorization"]["scope_hash"], auth["scope_hash"]);
    // A recovered (failed) run cannot be stopped again into "stopped".
    let stopped = ok(reopened.call("run.stop", json!({ "run_id": "run-crashed" })));
    assert_eq!(stopped["run"]["status"], "failed");
    assert_eq!(stopped["run"]["stop_reason"], "interrupted");
}
