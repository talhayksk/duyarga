//! QA round 5 edge-case tests (#33 local AI discovery), added by the QA stage.
//!
//! Covers behaviour the build tests do not assert directly:
//!  - `ai.discover` is total (never errors when nothing is found), probes only
//!    the four fixed loopback candidates in fixed order, applies the model-list
//!    bounds (trim / dedup / 128-char cap / 50 items / empty list = unreachable)
//!    and runs/requests nothing;
//!  - a prepared call whose connection was switched or removed is not sent:
//!    `ai.decide(approve)` refuses with `AI_KEY_MISSING`, runs neither the CLI
//!    nor the HTTP transport; after disconnecting, new AI actions are closed;
//!    reconnecting the matching kind lets the still-awaiting call be approved;
//!  - every CLI runner failure kind (timeout, non-zero exit, empty stdout,
//!    invalid UTF-8, >2 MiB stdout) maps to its typed error, marks the call
//!    `failed`, never creates a fix, never touches the file, cleans the neutral
//!    cwd and never leaks stdout;
//!  - local call failure modes: `/`-containing model ids (documented limitation
//!    in 07-build.md §12.3), extra non-candidate URLs, malformed proposal text
//!    (`FIX_BAD_RESPONSE`) and HTTP 500 (`AI_BAD_RESPONSE`); every local
//!    request goes only to `/chat/completions` with Content-Type + User-Agent;
//!  - a tampered `ai_connections` row with a non-candidate `local:` address is
//!    stopped by the runtime `ProviderRef` check (no request, no ai_calls row);
//!  - production sources never reference foreign credential files or read any
//!    environment variable other than `PATH`.

mod support;

use duyarga_ai::cli::CliOutput;
use duyarga_contract::vocab::CliAgentId;
use duyarga_contract::ErrorCode;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use support::*;

const SERVICE_FILE: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const SERVICE_FIND: &str = "var formatter = new BinaryFormatter();\n        return formatter.Deserialize(stream);";
const SERVICE_REPLACE: &str = "return System.Text.Json.JsonSerializer.Deserialize<object>(stream) ?? new object();";
const OLLAMA: &str = "http://127.0.0.1:11434/v1";
const CANDIDATES: [&str; 4] = [
    "http://127.0.0.1:11434/v1",
    "http://127.0.0.1:1234/v1",
    "http://127.0.0.1:8080/v1",
    "http://127.0.0.1:8000/v1",
];

fn good_fix_text() -> String {
    openai_fix(
        "BinaryFormatter yerine System.Text.Json kullan",
        SERVICE_FILE,
        SERVICE_FIND,
        SERVICE_REPLACE,
    )
    .to_string()
}

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let guard = db.conn();
    guard
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn original_service() -> Vec<u8> {
    fs::read(fixture_path("sample-dotnet").join(SERVICE_FILE)).unwrap()
}

fn workspace_service(env: &TestEnv) -> Vec<u8> {
    fs::read(env.workspace.join(SERVICE_FILE)).unwrap()
}

fn prepare_solving(env: &TestEnv, finding_id: &str) -> Result<Value, duyarga_contract::ApiError> {
    match env.engine.call(
        "fix.prepareAi",
        json!({ "finding_id": finding_id, "mode": "solve" }),
    ) {
        duyarga_contract::Response::Success { result, .. } => Ok(result),
        duyarga_contract::Response::Failure { error, .. } => Err(error),
    }
}

#[test]
fn discovery_is_total_bounded_and_executes_nothing() {
    let env = TestEnv::new("qa-r5-discover", None);
    env.sink.clear();

    // Nothing installed, nothing listening: discovery still succeeds and lists
    // the four allowlisted agents as not found with no endpoints.
    let discovered = ok(env.engine.call("ai.discover", json!({})));
    let agents = discovered["cli_agents"].as_array().unwrap();
    assert_eq!(agents.len(), 4);
    let ids: Vec<&str> = agents.iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["opencode", "claude", "codex", "gemini"]);
    for agent in agents {
        assert_eq!(agent["found"], false);
        assert!(agent.get("binary_path").is_none(), "not-found agents carry no path");
    }
    assert_eq!(discovered["local_endpoints"], json!([]));
    assert_eq!(env.probe.probed(), CANDIDATES, "all four fixed candidates probed in order");
    assert_eq!(env.cli.run_count(), 0, "discovery never runs a binary");
    assert_eq!(env.transport.request_count(), 0, "discovery sends no AI request");
    for table in ["ai_connections", "ai_calls", "approvals", "consents", "fixes"] {
        assert_eq!(count_rows(&env, table), 0, "discovery must not write {table}");
    }
    assert!(env.sink.events().is_empty(), "discovery emits no event");

    // Bounded model lists: trim, drop empties, dedup preserving order, cap each
    // id at 128 chars and the list at 50; an endpoint whose list normalizes to
    // empty is treated as unreachable.
    let mut raw: Vec<String> = vec![
        "  spaced-model  ".into(),
        "".into(),
        "   ".into(),
        "dup".into(),
        "dup".into(),
        "x".repeat(140),
    ];
    for i in 0..60 {
        raw.push(format!("m{i:02}"));
    }
    let raw_refs: Vec<&str> = raw.iter().map(String::as_str).collect();
    env.probe.set_models(OLLAMA, &raw_refs);
    env.probe.set_models("http://127.0.0.1:1234/v1", &["", "   "]);
    env.probe
        .set_models("http://127.0.0.1:8000/v1", &["vllm-model"]);
    env.cli.set_available(CliAgentId::Opencode, true);
    env.cli.set_available(CliAgentId::Gemini, true);

    let discovered = ok(env.engine.call("ai.discover", json!({})));
    let agents = discovered["cli_agents"].as_array().unwrap();
    assert_eq!(agents[0]["found"], true);
    let opencode_bin = agents[0]["binary_path"].as_str().unwrap();
    assert!(Path::new(opencode_bin).is_absolute());
    assert!(opencode_bin.ends_with("opencode.exe"), "binary_path: {opencode_bin}");
    assert_eq!(agents[1]["found"], false);
    assert_eq!(agents[2]["found"], false);
    assert_eq!(agents[3]["found"], true);
    assert!(agents[3]["binary_path"].as_str().unwrap().ends_with("gemini.exe"));

    let endpoints = discovered["local_endpoints"].as_array().unwrap();
    let endpoint_ids: Vec<&str> = endpoints.iter().map(|e| e["id"].as_str().unwrap()).collect();
    assert_eq!(endpoint_ids, vec!["ollama", "vllm"], "empty list and failed probe are not listed");
    let models: Vec<&str> = endpoints[0]["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    assert_eq!(models.len(), 50, "model list capped at 50");
    assert_eq!(models[0], "spaced-model", "ids are trimmed");
    assert_eq!(models[1], "dup");
    assert_eq!(models.iter().filter(|m| **m == "dup").count(), 1, "duplicates removed");
    assert_eq!(models[2], "x".repeat(128), "ids capped at 128 chars");
    assert!(models.iter().all(|m| !m.is_empty() && m.len() <= 128));
    assert_eq!(endpoints[1]["models"], json!(["vllm-model"]));
    assert_eq!(
        env.probe.probed(),
        [CANDIDATES.as_slice(), CANDIDATES.as_slice()].concat(),
        "each discovery probes exactly the four fixed candidates"
    );
    assert_eq!(env.cli.run_count(), 0);
    assert_eq!(env.transport.request_count(), 0);
}

#[test]
fn stale_awaiting_call_is_refused_after_connection_change_and_runs_after_reconnect() {
    let env = TestEnv::new("qa-r5-stale-call", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let finding_id = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();

    env.cli.set_available(CliAgentId::Opencode, true);
    env.probe.set_models(OLLAMA, &["llama3.2"]);
    ok(env.engine.call("ai.connectCli", json!({ "agent_id": "opencode" })));
    let prepared = prepare_solving(&env, &finding_id).expect("prepareAi succeeds");
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();

    // The user switches to a local endpoint while the CLI call awaits approval.
    let status = ok(env.engine.call(
        "ai.connectLocal",
        json!({ "base_url": OLLAMA, "model": "llama3.2" }),
    ));
    assert_eq!(status["connection_kind"], "local");
    env.sink.clear();

    // Approving the stale call is refused: no CLI process, no local request.
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiKeyMissing);
    assert_eq!(e.details.unwrap()["provider"], "cli:opencode");
    assert_eq!(env.cli.run_count(), 0, "stale CLI call must not spawn the CLI");
    assert_eq!(env.transport.request_count(), 0, "stale CLI call must not hit the local endpoint");
    assert_eq!(env.ai_call(&call_id).status, "awaiting_approval");
    assert!(env.sink.events().is_empty(), "a refused approval emits nothing");
    assert_eq!(workspace_service(&env), original);

    // Disconnected: new AI actions are closed.
    let removed = ok(env.engine.call("ai.keyRemove", json!({})));
    assert_eq!(removed, json!({ "removed": true, "connected": false }));
    assert_eq!(count_rows(&env, "ai_connections"), 0);
    let e = prepare_solving(&env, &finding_id).unwrap_err();
    assert_eq!(e.code, ErrorCode::AiKeyMissing);

    // Reconnecting the same agent lets the still-awaiting call proceed.
    env.cli.push_stdout(&good_fix_text());
    ok(env.engine.call("ai.connectCli", json!({ "agent_id": "opencode" })));
    let decided = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(decided["status"], "succeeded");
    assert_eq!(decided["guard_result"], "ok");
    assert_eq!(env.cli.run_count(), 1);
    assert_eq!(workspace_service(&env), original, "proposal only: no file change before apply");
}

#[test]
fn cli_runner_failure_kinds_map_to_typed_errors_without_leaking_stdout() {
    let env = TestEnv::new("qa-r5-cli-failures", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let finding_id = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();
    env.cli.set_available(CliAgentId::Claude, true);
    ok(env.engine.call("ai.connectCli", json!({ "agent_id": "claude" })));

    let marker = "QA-R5-CLI-STDOUT-MARKER-5f3a";
    let cases: Vec<(CliOutput, ErrorCode, &str, bool, Option<i64>)> = vec![
        (
            CliOutput {
                exit_code: None,
                stdout: b"partial output".to_vec(),
                stderr_bytes: 4,
                timed_out: true,
            },
            ErrorCode::AiTimeout,
            "AI_TIMEOUT",
            true,
            None,
        ),
        (
            CliOutput {
                exit_code: Some(3),
                stdout: format!("{marker} failed run").into_bytes(),
                stderr_bytes: 512,
                timed_out: false,
            },
            ErrorCode::AiCliFailed,
            "AI_CLI_FAILED",
            false,
            Some(3),
        ),
        (
            CliOutput {
                exit_code: Some(0),
                stdout: Vec::new(),
                stderr_bytes: 0,
                timed_out: false,
            },
            ErrorCode::AiCliFailed,
            "AI_CLI_FAILED",
            false,
            None,
        ),
        (
            CliOutput {
                exit_code: Some(0),
                stdout: vec![0xff, 0xfe, 0x80, b'a'],
                stderr_bytes: 0,
                timed_out: false,
            },
            ErrorCode::AiCliFailed,
            "AI_CLI_FAILED",
            false,
            None,
        ),
        (
            CliOutput {
                exit_code: Some(0),
                stdout: vec![b'a'; 2 * 1024 * 1024 + 1],
                stderr_bytes: 0,
                timed_out: false,
            },
            ErrorCode::AiBadResponse,
            "AI_BAD_RESPONSE",
            false,
            None,
        ),
    ];

    for (output, code, wire, retryable, exit_code) in cases {
        let prepared = prepare_solving(&env, &finding_id).expect("prepareAi succeeds");
        let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
        env.cli.push_output(output);
        let e = err(env.engine.call(
            "ai.decide",
            json!({ "ai_call_id": call_id, "decision": "approve" }),
        ));
        assert_eq!(e.code, code, "case {wire}");
        let details = e.details.unwrap();
        assert_eq!(details["retryable"], retryable, "case {wire}");
        if code == ErrorCode::AiBadResponse {
            // §12.5: AI_BAD_RESPONSE details are { retryable: false } only.
            assert!(details.get("agent_id").is_none(), "case {wire}: {details}");
        } else {
            assert_eq!(details["agent_id"], "claude", "case {wire}");
        }
        if let Some(expected_exit) = exit_code {
            assert_eq!(details["exit_code"], expected_exit, "case {wire}");
        }
        assert!(!e.message.contains(marker), "error message leaked stdout: {}", e.message);
        assert!(!details.to_string().contains(marker), "error details leaked stdout");

        let call = env.ai_call(&call_id);
        assert_eq!(call.status, "failed", "case {wire}");
        assert_eq!(call.error_code.as_deref(), Some(wire), "case {wire}");
        assert_eq!(call.http_status, None, "CLI calls never carry an HTTP status");
        assert_eq!(call.provider, "cli:claude");
        assert_eq!(count_rows(&env, "fixes"), 0, "case {wire}: no fix is created");
        assert_eq!(workspace_service(&env), original, "case {wire}: file untouched");
        let cwd = env.data_dir.join("ai_cli_cwd").join(&call_id);
        assert!(!cwd.exists(), "case {wire}: neutral cwd is cleaned up");
    }

    assert_eq!(env.cli.run_count(), 5, "each approval ran the fake runner once");
    assert_eq!(env.transport.request_count(), 0, "no HTTP transport in the CLI flow");
    assert!(!data_dir_contains(&env.data_dir, marker), "raw CLI stdout leaked to disk");
    assert!(!data_dir_contains(&env.data_dir, OPENAI_KEY));
    // The connection row stayed in place; the user can retry or disconnect.
    let status = ok(env.engine.call("ai.keyStatus", json!({})));
    assert_eq!(status["connection_kind"], "cli");
    assert_eq!(status["provider_label"], "CLI: claude (kendi oturumu)");
}

#[test]
fn local_call_failure_modes_are_typed_and_requests_stay_minimal() {
    let env = TestEnv::new("qa-r5-local-edges", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let finding_id = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();

    // (1) QA-R5-02 fixed (07-build.md §12.4): a `/models` id containing `/`
    // (typical for LM Studio / vLLM) is accepted by `connectLocal`, can be
    // prepared and, after approval, called; nothing is sent before or on deny.
    // (The previous boundary — prepareAi rejecting INVALID_PARAMS — is the
    // behaviour this block used to characterise; it now checks the fix.)
    env.probe.set_models(
        OLLAMA,
        &[
            "org/model-v1:latest",
            "llama3.2",
            "bad model",
            "bad\"quote",
            "bad\\slash",
            "bad\u{0007}ctrl",
            "bad\nnewline",
        ],
    );
    let status = ok(env.engine.call(
        "ai.connectLocal",
        json!({ "base_url": OLLAMA, "model": "org/model-v1:latest" }),
    ));
    assert_eq!(status["connected"], true, "connectLocal accepts a listed model id");
    assert_eq!(status["model"], "org/model-v1:latest");
    let prepared = prepare_solving(&env, &finding_id).expect("slash model now prepares");
    assert_eq!(prepared["status"], "awaiting_approval");
    assert_eq!(prepared["connection_kind"], "local");
    assert_eq!(prepared["provider_label"], "Yerel model — Ollama (veri cihazdan çıkmaz)");
    assert_eq!(prepared["model"], "org/model-v1:latest");
    let slash_call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let call = env.ai_call(&slash_call_id);
    assert_eq!(call.provider, "local:http://127.0.0.1:11434/v1");
    assert_eq!(call.model, "org/model-v1:latest");
    assert_eq!(call.base_url.as_deref(), Some(OLLAMA));
    assert_eq!(env.transport.request_count(), 0, "prepareAi never sends");
    let denied = ok(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": slash_call_id, "decision": "deny" }),
    ));
    assert_eq!(denied["status"], "denied");
    assert_eq!(env.transport.request_count(), 0, "deny sends nothing");
    assert_eq!(env.cli.run_count(), 0);
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(workspace_service(&env), original);
    assert_eq!(count_rows(&env, "ai_calls"), 1, "the denied call row exists");

    // Characters outside the local allowlist (space, quote, backslash, control
    // character, newline) are still refused at prepare time: INVALID_PARAMS,
    // no call row, no request, no fix, file untouched.
    for bad_model in ["bad model", "bad\"quote", "bad\\slash", "bad\u{0007}ctrl", "bad\nnewline"] {
        let status = ok(env.engine.call(
            "ai.connectLocal",
            json!({ "base_url": OLLAMA, "model": bad_model }),
        ));
        assert_eq!(status["connected"], true, "case {bad_model:?}");
        assert_eq!(status["model"], bad_model, "case {bad_model:?}");
        let e = prepare_solving(&env, &finding_id).unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidParams, "case {bad_model:?}");
        assert_eq!(count_rows(&env, "ai_calls"), 1, "case {bad_model:?}: no call row created");
        assert_eq!(count_rows(&env, "fixes"), 0, "case {bad_model:?}");
        assert_eq!(env.transport.request_count(), 0, "case {bad_model:?}");
        assert_eq!(env.cli.run_count(), 0, "case {bad_model:?}");
        assert_eq!(workspace_service(&env), original, "case {bad_model:?}");
    }
    // connectLocal model bounds unchanged: empty and >128 chars are not found.
    for bad_model in ["", &"m".repeat(129)] {
        let e = err(env.engine.call(
            "ai.connectLocal",
            json!({ "base_url": OLLAMA, "model": bad_model }),
        ));
        assert_eq!(e.code, ErrorCode::AiModelNotFound, "model {bad_model:?}");
    }

    // Reconnect with a compatible model id.
    let status = ok(env.engine.call(
        "ai.connectLocal",
        json!({ "base_url": OLLAMA, "model": "llama3.2" }),
    ));
    assert_eq!(status["model"], "llama3.2");
    assert_eq!(status["connection_kind"], "local");

    // (2) Extra non-candidate URLs are rejected before any probe happens.
    let probes_before = env.probe.probe_count();
    for bad_url in [
        "http://127.0.0.1:11434/v1//x",
        "http://127.0.0.1:11434/v1/../v1",
        "HTTP://127.0.0.1:11434/v1",
        "http://127.0.0.1:11434/v1#frag",
        "http://127.0.0.1:11434",
        "http://[::1]:11434/v1",
        "http://0.0.0.0:11434/v1",
        "http://127.0.0.1:11434/v1/ ",
    ] {
        let e = err(env.engine.call(
            "ai.connectLocal",
            json!({ "base_url": bad_url, "model": "llama3.2" }),
        ));
        assert_eq!(e.code, ErrorCode::InvalidParams, "url {bad_url:?}");
        assert_eq!(e.details.unwrap()["field"], "base_url");
    }
    assert_eq!(env.probe.probe_count(), probes_before, "rejected URLs are never probed");
    assert_eq!(count_rows(&env, "ai_calls"), 1, "still only the denied slash call");

    // (3) Malformed proposal text from the local endpoint: FIX_BAD_RESPONSE.
    env.transport.push_text("this is not a proposal");
    let prepared = prepare_solving(&env, &finding_id).expect("prepareAi succeeds");
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::FixBadResponse);
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "failed");
    assert_eq!(call.error_code.as_deref(), Some("FIX_BAD_RESPONSE"));
    assert_eq!(call.http_status, Some(200), "the HTTP status of the received response is kept");
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(workspace_service(&env), original, "malformed proposal never touches the file");
    assert_eq!(env.transport.request_count(), 1);
    assert_eq!(count_rows(&env, "ai_calls"), 2, "the malformed-proposal call was recorded");

    // (4) HTTP 500 from the local endpoint: AI_BAD_RESPONSE, call failed with status.
    env.transport.push(Reply::Status(500));
    let prepared = prepare_solving(&env, &finding_id).expect("prepareAi succeeds");
    let call_id = prepared["ai_call_id"].as_str().unwrap().to_string();
    let e = err(env.engine.call(
        "ai.decide",
        json!({ "ai_call_id": call_id, "decision": "approve" }),
    ));
    assert_eq!(e.code, ErrorCode::AiBadResponse);
    let call = env.ai_call(&call_id);
    assert_eq!(call.status, "failed");
    assert_eq!(call.error_code.as_deref(), Some("AI_BAD_RESPONSE"));
    assert_eq!(call.http_status, Some(500));
    assert_eq!(call.provider, "local:http://127.0.0.1:11434/v1");
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(workspace_service(&env), original);
    assert_eq!(env.transport.request_count(), 2);
    assert_eq!(count_rows(&env, "ai_calls"), 3, "the HTTP-500 call was recorded");

    // Both local requests went only to the fixed chat-completions URL, carried
    // only Content-Type + User-Agent (never an auth header) and only manifest
    // content.
    for req in env.transport.requests() {
        assert_eq!(req.url, "http://127.0.0.1:11434/v1/chat/completions");
        let names: Vec<&str> = req.headers.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["Content-Type", "User-Agent"], "headers: {names:?}");
        let body = String::from_utf8(req.body.clone()).unwrap();
        assert!(body.contains("BinaryFormatter"), "body comes from the approved manifest");
        for foreign in ["JwtSecret", "Authorization", OPENAI_KEY] {
            assert!(!body.contains(foreign), "body must not contain {foreign}");
        }
    }
    assert_eq!(env.cli.run_count(), 0, "the CLI is never involved in the local flow");
    assert!(!data_dir_contains(&env.data_dir, OPENAI_KEY));
    assert!(!data_dir_contains(&env.data_dir, "Authorization"));
}

#[test]
fn tampered_non_candidate_local_provider_is_stopped_by_the_runtime_check() {
    let env = TestEnv::new("qa-r5-tampered-provider", Some("sample-dotnet"));
    let (session_id, _) = setup_scanned(&env);
    let finding_id = finding_by_rule(&env.engine, &session_id, "DUY-NET-001")["finding_id"]
        .as_str()
        .unwrap()
        .to_string();
    let original = original_service();

    env.probe.set_models(OLLAMA, &["llama3.2"]);
    ok(env.engine.call(
        "ai.connectLocal",
        json!({ "base_url": OLLAMA, "model": "llama3.2" }),
    ));

    // Simulate a corrupted/tampered row that still satisfies the coarse DB
    // CHECK (`local:http://127.0.0.1:*` glob): a non-candidate port.
    let tampered = "local:http://127.0.0.1:9999/v1";
    {
        let db = env.db();
        let conn = db.conn();
        let changed = conn
            .execute(
                "UPDATE ai_connections SET provider = ?1, base_url = ?2 WHERE id = 1",
                [tampered, "http://127.0.0.1:9999/v1"],
            )
            .unwrap();
        assert_eq!(changed, 1, "tampered row stored (CHECK is coarse by design)");
    }

    let e = prepare_solving(&env, &finding_id).unwrap_err();
    assert!(
        matches!(e.code, ErrorCode::InternalError | ErrorCode::AiBadResponse),
        "unexpected error code: {:?}",
        e.code
    );
    assert_eq!(count_rows(&env, "ai_calls"), 0, "no call is prepared from a bad provider row");
    assert_eq!(count_rows(&env, "fixes"), 0);
    assert_eq!(env.transport.request_count(), 0, "no request to the non-candidate port");
    assert_eq!(env.probe.probe_count(), 1, "no probe is issued for the tampered row");
    assert_eq!(env.cli.run_count(), 0);
    assert_eq!(workspace_service(&env), original);
}

fn rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(rs_files(&path));
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    out
}

#[test]
fn production_sources_touch_no_foreign_credentials_and_read_only_path() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let members = [
        "contract", "store", "wsops", "knowledge", "scan", "ai", "fix", "report", "core", "kbgen",
        "app",
    ];
    let forbidden = [
        "auth.json",
        ".claude",
        ".codex",
        ".gemini",
        "opencode.json",
        "APPDATA",
        "LOCALAPPDATA",
        "USERPROFILE",
        "HOMEDRIVE",
        "home_dir",
        ".bun",
        "~/.config",
    ];
    let mut offenders: Vec<String> = Vec::new();
    let mut env_reads: Vec<String> = Vec::new();
    let mut scanned = 0usize;
    for member in members {
        for file in rs_files(&root.join("crates").join(member).join("src")) {
            let text = fs::read_to_string(&file).unwrap();
            let rel = file
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            scanned += 1;
            for token in forbidden {
                if text.contains(token) {
                    offenders.push(format!("{rel}: contains `{token}`"));
                }
            }
            for line in text.lines() {
                if line.contains("env::var") || line.contains("env::vars") {
                    env_reads.push(format!("{rel}: {}", line.trim()));
                }
            }
        }
    }
    assert!(scanned > 30, "source scan covered the workspace crates (scanned {scanned})");
    assert!(
        offenders.is_empty(),
        "production sources must never reference foreign credential files/environments: {offenders:?}"
    );
    assert_eq!(env_reads.len(), 1, "only one runtime environment read expected: {env_reads:?}");
    assert!(
        env_reads[0].contains("PATH") && env_reads[0].contains("crates/ai/src/discover.rs"),
        "the only runtime env read must be PATH in discover.rs: {env_reads:?}"
    );
}
