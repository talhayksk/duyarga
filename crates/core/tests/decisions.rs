//! #06 end-to-end: per-finding decisions (file-non-changing), bulk decide,
//! reversal history, idempotency, persistence and consent gating.

mod support;

use duyarga_contract::ErrorCode;
use duyarga_core::Engine;
use serde_json::json;
use support::*;

fn first_two_findings(env: &TestEnv, session_id: &str) -> (String, String, String) {
    let items = findings_list(&env.engine, session_id);
    assert_eq!(items.len(), 6, "sample-dotnet produces six findings");
    (
        items[0]["finding_id"].as_str().unwrap().to_string(),
        items[1]["finding_id"].as_str().unwrap().to_string(),
        items[2]["finding_id"].as_str().unwrap().to_string(),
    )
}

#[test]
fn nothing_is_decided_before_privacy_consent() {
    let env = TestEnv::new("decision-gate", Some("sample-dotnet"));
    let gate = err(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": ["f"], "option": "leave" }),
    ));
    assert_eq!(gate.code, ErrorCode::ConsentRequired);
    let gate = err(env
        .engine
        .call("findings.clearDecision", json!({ "finding_id": "f" })));
    assert_eq!(gate.code, ErrorCode::ConsentRequired);
}

#[test]
fn leave_and_accept_risk_update_status_history_counts_and_events() {
    let env = TestEnv::new("decision-basic", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let (f1, f2, _) = first_two_findings(&env, &session_id);
    env.sink.clear();

    let result = ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f1], "option": "leave", "note": "  bilinçli tercih  " }),
    ));
    let item = &result["items"][0];
    assert_eq!(item["finding_id"], f1);
    assert_eq!(item["status"], "untouched_user_decision");
    assert_eq!(item["status_note"], serde_json::Value::Null);
    let history = item["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["option"], "leave");
    assert_eq!(history[0]["status_before"], "open");
    assert_eq!(history[0]["status_after"], "untouched_user_decision");
    assert_eq!(history[0]["user_note"], "bilinçli tercih");
    assert_eq!(history[0]["outcome"], "not_applicable");
    assert_eq!(history[0]["is_bulk"], false);
    assert_eq!(history[0]["decided_by"], "yerel kullanıcı");
    assert!(history[0]["decided_at"].as_str().unwrap().ends_with('Z'));

    let events = env.sink.payloads("evt.findings.updated");
    assert!(!events.is_empty());
    assert!(events.iter().all(|p| p["session_id"] == session_id.as_str()));

    let counts = ok(env
        .engine
        .call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["total"], 6);
    assert_eq!(counts["by_status"]["untouched_user_decision"], 1);
    assert_eq!(counts["by_status"]["open"], 5);
    assert_eq!(counts["by_status"].as_object().unwrap().len(), 5);

    // accept_risk on a second finding: status label value is `risk_accepted`.
    let result = ok(env
        .engine
        .call("findings.decide", json!({ "finding_ids": [f2], "option": "accept_risk" })));
    let item = &result["items"][0];
    assert_eq!(item["status"], "risk_accepted");
    assert_eq!(item["decision_history"].as_array().unwrap().len(), 1);
    assert_eq!(item["decision_history"][0]["option"], "accept_risk");
    let detail = ok(env.engine.call("findings.get", json!({ "finding_id": f2 })));
    assert_eq!(detail["status"], "risk_accepted");
    assert_eq!(detail["decision_history"].as_array().unwrap().len(), 1);

    let counts = ok(env
        .engine
        .call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["by_status"]["risk_accepted"], 1);
    assert_eq!(counts["by_status"]["untouched_user_decision"], 1);
    assert_eq!(counts["by_status"]["open"], 4);

    // findings.list carries the history too (oldest first) and the file is untouched.
    let listed = finding_by_rule(&env.engine, &session_id, "DUY-NET-001");
    assert_eq!(listed["finding_id"], f1);
    assert_eq!(listed["decision_history"].as_array().unwrap().len(), 1);
    let original = std::fs::read_to_string(fixture_path("sample-dotnet").join("src/Siparis.Api/Services/OrderImportService.cs")).unwrap();
    let current = std::fs::read_to_string(env.workspace.join("src/Siparis.Api/Services/OrderImportService.cs")).unwrap();
    assert_eq!(current, original, "decisions never modify workspace files");
}

#[test]
fn same_option_is_idempotent_and_option_change_appends_history() {
    let env = TestEnv::new("decision-idempotent", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let (f1, _, _) = first_two_findings(&env, &session_id);

    ok(env
        .engine
        .call("findings.decide", json!({ "finding_ids": [f1], "option": "leave" })));
    env.sink.clear();
    let again = ok(env
        .engine
        .call("findings.decide", json!({ "finding_ids": [f1], "option": "leave" })));
    assert_eq!(again["items"][0]["decision_history"].as_array().unwrap().len(), 1);
    assert!(env.sink.payloads("evt.findings.updated").is_empty(), "no change, no event");

    // Changing the option records a new row (status_before = previous status).
    let changed = ok(env
        .engine
        .call("findings.decide", json!({ "finding_ids": [f1], "option": "accept_risk" })));
    let history = changed["items"][0]["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0]["option"], "leave");
    assert_eq!(history[1]["option"], "accept_risk");
    assert_eq!(history[1]["status_before"], "untouched_user_decision");
    assert_eq!(history[1]["status_after"], "risk_accepted");
}

#[test]
fn bulk_decide_marks_is_bulk_and_is_all_or_nothing() {
    let env = TestEnv::new("decision-bulk", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let (f1, f2, f3) = first_two_findings(&env, &session_id);

    let result = ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f1, f2], "option": "leave" }),
    ));
    assert_eq!(result["items"].as_array().unwrap().len(), 2);
    for item in result["items"].as_array().unwrap() {
        assert_eq!(item["status"], "untouched_user_decision");
        assert_eq!(item["decision_history"][0]["is_bulk"], true);
    }

    // A missing id aborts the whole bulk call: nothing changes.
    let e = err(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f3, "00000000-0000-7000-8000-000000000000"], "option": "accept_risk" }),
    ));
    assert_eq!(e.code, ErrorCode::FindingNotFound);
    assert_eq!(e.details.unwrap()["finding_id"], "00000000-0000-7000-8000-000000000000");
    let f3_detail = ok(env.engine.call("findings.get", json!({ "finding_id": f3 })));
    assert_eq!(f3_detail["status"], "open");
    assert_eq!(f3_detail["decision_history"], json!([]));

    // Duplicate ids in one request are de-duplicated.
    let result = ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f3, f3], "option": "accept_risk" }),
    ));
    assert_eq!(result["items"].as_array().unwrap().len(), 1);
    assert_eq!(result["items"][0]["decision_history"][0]["is_bulk"], false);
}

#[test]
fn clear_decision_returns_to_open_and_appends_history() {
    let env = TestEnv::new("decision-clear", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let (f1, _, f3) = first_two_findings(&env, &session_id);

    ok(env
        .engine
        .call("findings.decide", json!({ "finding_ids": [f1], "option": "accept_risk" })));
    let cleared = ok(env
        .engine
        .call("findings.clearDecision", json!({ "finding_id": f1 })));
    assert_eq!(cleared["status"], "open");
    assert_eq!(cleared["status_note"], serde_json::Value::Null);
    let history = cleared["decision_history"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1]["option"], "clear_decision");
    assert_eq!(history[1]["status_before"], "risk_accepted");
    assert_eq!(history[1]["status_after"], "open");
    assert_eq!(history[1]["outcome"], "not_applicable");

    env.sink.clear();
    // Clearing again is idempotent: no new history row and no event.
    let again = ok(env
        .engine
        .call("findings.clearDecision", json!({ "finding_id": f1 })));
    assert_eq!(again["decision_history"].as_array().unwrap().len(), 2);
    assert!(env.sink.payloads("evt.findings.updated").is_empty());

    // Clearing an untouched finding records no row either.
    let open_clear = ok(env
        .engine
        .call("findings.clearDecision", json!({ "finding_id": f3 })));
    assert_eq!(open_clear["status"], "open");
    assert_eq!(open_clear["decision_history"], json!([]));

    let e = err(env.engine.call(
        "findings.clearDecision",
        json!({ "finding_id": "00000000-0000-7000-8000-000000000000" }),
    ));
    assert_eq!(e.code, ErrorCode::FindingNotFound);
    let e = err(env.engine.call(
        "findings.clearDecision",
        json!({ "finding_id": f1, "extra": true }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);

    let counts = ok(env
        .engine
        .call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["by_status"]["open"], 6);
    assert_eq!(counts["by_status"]["risk_accepted"], 0);
}

#[test]
fn decide_validates_params_replays_client_requests_and_persists_across_reopen() {
    let env = TestEnv::new("decision-persist", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let (f1, f2, _) = first_two_findings(&env, &session_id);

    // Param validation.
    let e = err(env
        .engine
        .call("findings.decide", json!({ "finding_ids": [], "option": "leave" })));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.unwrap()["field"], "finding_ids");
    let e = err(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f1], "option": "solve" }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    let e = err(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f1], "option": "leave", "note": "x".repeat(1001) }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(e.details.unwrap()["field"], "note");
    let e = err(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f1], "option": "leave", "unknown": 1 }),
    ));
    assert_eq!(e.code, ErrorCode::InvalidParams);

    // client_request_id replay does not append duplicate history rows.
    let first = ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f2], "option": "accept_risk", "client_request_id": "decide-req-1" }),
    ));
    assert_eq!(first["items"][0]["decision_history"].as_array().unwrap().len(), 1);
    let replay = ok(env.engine.call(
        "findings.decide",
        json!({ "finding_ids": [f2], "option": "accept_risk", "client_request_id": "decide-req-1" }),
    ));
    assert_eq!(replay["items"][0]["decision_history"].as_array().unwrap().len(), 1);
    assert_eq!(replay["items"][0]["status"], "risk_accepted");

    // Persistence across reopen: a fresh engine on the same data dir sees everything.
    ok(env
        .engine
        .call("findings.decide", json!({ "finding_ids": [f1], "option": "leave", "note": "kalıcı" })));
    let reopened = Engine::open(
        &env.data_dir,
        std::sync::Arc::new(TestSink::default()),
    )
    .expect("reopen");
    let detail = ok(reopened.call("findings.get", json!({ "finding_id": f1 })));
    assert_eq!(detail["status"], "untouched_user_decision");
    assert_eq!(detail["decision_history"].as_array().unwrap().len(), 1);
    assert_eq!(detail["decision_history"][0]["user_note"], "kalıcı");
    let other = ok(reopened.call("findings.get", json!({ "finding_id": f2 })));
    assert_eq!(other["status"], "risk_accepted");
    let counts = ok(reopened.call("findings.counts", json!({ "session_id": session_id })));
    assert_eq!(counts["by_status"]["untouched_user_decision"], 1);
    assert_eq!(counts["by_status"]["risk_accepted"], 1);
    assert_eq!(counts["by_status"]["open"], 4);
}
