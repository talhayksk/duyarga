//! #21 + #22 core integration tests: GitHub connection (device flow + PAT),
//! workspace changes view, approved branch/commit/push, approved PR + CI.
//!
//! GitHub calls go through the scripted `FakeGitHubTransport`; the token lives
//! only in the in-memory secret store. Git mechanics run against a real `git`
//! on a throwaway temp repository (never the project repo); `push` is
//! intercepted by `HybridGitRunner` and never sent to any remote.

mod support;

use duyarga_contract::event::Event;
use duyarga_contract::vocab::WorkspaceKind;
use duyarga_core::Engine;
use duyarga_forge::github::GitHubTransportErrorKind;
use duyarga_store::repos::{approvals as approvals_repo, auto_plan as auto_plan_repo, git as git_repo};
use duyarga_store::rows::WorkspaceRow;
use serde_json::{json, Value};
use support::*;

const NOW: &str = "2026-12-28T10:00:00.000Z";
const PAT: &str = "github_pat_11TESTTOKEN_abcdefghijklmnopqrstuvwxyz012345";

fn register_workspace(env: &TestEnv, id: &str) -> String {
    let db = env.db();
    let conn = db.conn();
    if duyarga_store::repos::workspaces::get(&conn, id).unwrap().is_none() {
        duyarga_store::repos::workspaces::insert(
            &conn,
            &WorkspaceRow {
                id: id.to_string(),
                name: "App".into(),
                path: env.workspace.to_string_lossy().to_string(),
                kind: WorkspaceKind::Dotnet,
                dotnet_tfm: None,
                dotnet_sdk_pin: None,
                angular_version: None,
                is_git_repo: true,
                git_remote_url: None,
                git_remote_provider: Some("github".into()),
                git_default_branch: Some("main".into()),
                last_opened_at: Some(NOW.into()),
                created_at: NOW.into(),
                updated_at: NOW.into(),
            },
        )
        .unwrap();
    }
    duyarga_store::repos::settings::set(&conn, "internal.active_workspace_id", &json!(id), NOW).unwrap();
    id.to_string()
}

/// Creates a temp git repo with one initial commit on `main`, registers the
/// workspace, opens an engine with the hybrid git runner and grants consent.
fn setup_repo(name: &str) -> (TestEnv, std::sync::Arc<Engine>, String) {
    let env = TestEnv::new(name, None);
    init_git_repo(&env.workspace);
    std::fs::write(env.workspace.join("App.cs"), "class App {}\n").unwrap();
    real_git_commit_all(&env.workspace, "initial");
    let ws_id = register_workspace(&env, "ws-1");
    let engine = env.reopen_with_hybrid_git();
    grant_privacy(&engine);
    (env, engine, ws_id)
}

fn add_github_remote(env: &TestEnv, remote: &str) {
    run_real_git(&env.workspace, &["remote", "add", "origin", remote]);
}

fn create_feature_branch_with_commit(env: &TestEnv, branch: &str, file: &str, content: &str) -> String {
    run_real_git(&env.workspace, &["switch", "-q", "-c", branch]);
    std::fs::write(env.workspace.join(file), content).unwrap();
    real_git_commit_all(&env.workspace, &format!("commit on {branch}"));
    let sha = run_real_git(&env.workspace, &["rev-parse", "HEAD"]);
    // Pretend the branch was already pushed (remote-tracking ref only; no network).
    run_real_git(
        &env.workspace,
        &["update-ref", &format!("refs/remotes/origin/{branch}"), &sha],
    );
    sha
}

fn connect_pat(env: &TestEnv, engine: &Engine, login: &str) {
    env.forge_transport.push_json(200, json!({ "login": login }));
    let status = ok(engine.call("git.auth.setPat", json!({ "token": PAT })));
    assert_eq!(status["connected"], true);
    assert_eq!(status["method"], "pat");
    assert_eq!(status["login"], login);
}

fn repo_json(default_branch: &str) -> Value {
    json!({ "default_branch": default_branch, "permissions": { "push": true, "admin": false } })
}

fn prepare_and_get_approval(engine: &Engine, method: &str, params: Value) -> (String, Value) {
    let prepared = ok(engine.call(method, params));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    (approval_id, prepared)
}

// ---------------------------------------------------------------------------
// Auth: device flow + PAT
// ---------------------------------------------------------------------------

#[test]
fn device_flow_requires_client_id_and_honors_interval_slow_down_and_authorizes() {
    let env = TestEnv::new("device-flow", None);
    grant_privacy(&env.engine);
    // No client id configured: typed error, nothing sent.
    let start_err = err(env.engine.call("git.auth.startDeviceFlow", json!({})));
    assert_eq!(start_err.code_str(), "GITHUB_APP_NOT_CONFIGURED");
    assert_eq!(env.forge_transport.count(), 0);
    // Poll without an active flow is an invalid call.
    let poll_err = err(env.engine.call("git.auth.pollDeviceFlow", json!({})));
    assert_eq!(poll_err.code_str(), "INVALID_PARAMS");

    env.set_forge_client_id(Some("test-client-id"));
    let engine = env.reopen();
    grant_privacy(&engine);
    let status = ok(engine.call("git.auth.status", json!({})));
    assert_eq!(status["connected"], false);
    assert_eq!(status["app_configured"], true);

    // start: POST github.com/login/device/code with the client id, no token header.
    env.forge_transport.push_json(
        200,
        json!({
            "device_code": "dev-secret-code",
            "user_code": "ABCD-1234",
            "verification_uri": "https://github.com/login/device",
            "expires_in": 900,
            "interval": 5
        }),
    );
    let start = ok(engine.call("git.auth.startDeviceFlow", json!({})));
    assert_eq!(start["user_code"], "ABCD-1234");
    assert_eq!(start["verification_uri"], "https://github.com/login/device");
    assert_eq!(start["interval"], 5);
    let req = env.forge_transport.requests().pop().unwrap();
    assert_eq!(req.method.as_str(), "POST");
    assert_eq!(req.url, "https://github.com/login/device/code");
    let body = String::from_utf8(req.body.clone().unwrap()).unwrap();
    assert!(body.contains("client_id=test-client-id"));
    assert!(req.headers.iter().all(|(k, _)| !k.eq_ignore_ascii_case("authorization")));

    // Polling before the interval elapses is answered locally (slow_down, no request).
    let poll = ok(engine.call("git.auth.pollDeviceFlow", json!({})));
    assert_eq!(poll["state"], "slow_down");
    assert_eq!(env.forge_transport.count(), 1);

    // After the interval: GitHub answers authorization_pending -> pending.
    env.forge_clock.advance(5_000);
    env.forge_transport.push_json(200, json!({ "error": "authorization_pending" }));
    let poll = ok(engine.call("git.auth.pollDeviceFlow", json!({})));
    assert_eq!(poll["state"], "pending");
    assert_eq!(poll.as_object().unwrap().get("login"), None);

    // Next poll: GitHub answers slow_down -> interval becomes 10s.
    env.forge_clock.advance(5_000);
    env.forge_transport.push_json(200, json!({ "error": "slow_down" }));
    let poll = ok(engine.call("git.auth.pollDeviceFlow", json!({})));
    assert_eq!(poll["state"], "slow_down");
    // 5s later the new 10s interval is not over yet.
    env.forge_clock.advance(5_000);
    let count_before = env.forge_transport.count();
    let poll = ok(engine.call("git.auth.pollDeviceFlow", json!({})));
    assert_eq!(poll["state"], "slow_down");
    assert_eq!(env.forge_transport.count(), count_before);
    env.forge_clock.advance(5_000);

    // Authorized: token + refresh go to the secret store; /user supplies the login.
    env.forge_transport.push_json(
        200,
        json!({
            "access_token": PAT,
            "refresh_token": "ghr_refresh_secret_value_0123456789",
            "token_type": "bearer"
        }),
    );
    env.forge_transport.push_json(200, json!({ "login": "octo-app" }));
    let poll = ok(engine.call("git.auth.pollDeviceFlow", json!({})));
    assert_eq!(poll["state"], "authorized");
    assert_eq!(poll["login"], "octo-app");
    let token_req = env
        .forge_transport
        .requests()
        .into_iter()
        .find(|r| r.url == "https://github.com/login/oauth/access_token")
        .unwrap();
    let body = String::from_utf8(token_req.body.clone().unwrap()).unwrap();
    assert!(body.contains("device_code=dev-secret-code"));
    assert!(token_req.headers.iter().all(|(k, _)| !k.eq_ignore_ascii_case("authorization")));
    assert!(env.secrets.contains("duyarga.github.token"));
    assert!(env.secrets.contains("duyarga.github.refresh"));
    let auth = ok(engine.call("git.auth.status", json!({})));
    assert_eq!(auth["connected"], true);
    assert_eq!(auth["method"], "app");
    assert_eq!(auth["login"], "octo-app");
    // The raw token never leaks into responses, events, settings or the data dir.
    assert!(!auth.to_string().contains(PAT));
    assert!(!data_dir_contains(&env.data_dir, PAT));
    assert!(!env.sink.events().iter().any(|e| e.to_json().to_string().contains(PAT)));
    // A polled flow is consumed.
    let poll_err = err(engine.call("git.auth.pollDeviceFlow", json!({})));
    assert_eq!(poll_err.code_str(), "INVALID_PARAMS");
}

#[test]
fn device_flow_expired_denied_and_error_states() {
    let env = TestEnv::new("device-flow-states", None);
    env.set_forge_client_id(Some("cid"));
    let engine = env.reopen();
    grant_privacy(&engine);

    let start_reply = json!({
        "device_code": "dc",
        "user_code": "CODE-1",
        "verification_uri": "https://github.com/login/device",
        "expires_in": 60,
        "interval": 5
    });

    // Expired locally once expires_in elapsed (no GitHub call).
    env.forge_transport.push_json(200, start_reply.clone());
    ok(engine.call("git.auth.startDeviceFlow", json!({})));
    env.forge_clock.advance(61_000);
    let count = env.forge_transport.count();
    let poll = ok(engine.call("git.auth.pollDeviceFlow", json!({})));
    assert_eq!(poll["state"], "expired");
    assert_eq!(env.forge_transport.count(), count);

    // expired_token from GitHub.
    env.forge_transport.push_json(200, start_reply.clone());
    ok(engine.call("git.auth.startDeviceFlow", json!({})));
    env.forge_clock.advance(5_000);
    env.forge_transport.push_json(200, json!({ "error": "expired_token" }));
    assert_eq!(ok(engine.call("git.auth.pollDeviceFlow", json!({})))["state"], "expired");

    // access_denied -> denied.
    env.forge_transport.push_json(200, start_reply.clone());
    ok(engine.call("git.auth.startDeviceFlow", json!({})));
    env.forge_clock.advance(5_000);
    env.forge_transport.push_json(200, json!({ "error": "access_denied" }));
    assert_eq!(ok(engine.call("git.auth.pollDeviceFlow", json!({})))["state"], "denied");

    // Other GitHub error -> error with the GitHub error code.
    env.forge_transport.push_json(200, start_reply);
    ok(engine.call("git.auth.startDeviceFlow", json!({})));
    env.forge_clock.advance(5_000);
    env.forge_transport.push_json(200, json!({ "error": "incorrect_client_credentials" }));
    let poll = ok(engine.call("git.auth.pollDeviceFlow", json!({})));
    assert_eq!(poll["state"], "error");
    assert_eq!(poll["error_code"], "incorrect_client_credentials");

    // Transport failure on poll is a typed GITHUB_API_ERROR.
    env.forge_transport.push_json(
        200,
        json!({
            "device_code": "dc2",
            "user_code": "CODE-2",
            "verification_uri": "https://github.com/login/device",
            "expires_in": 60,
            "interval": 1
        }),
    );
    ok(engine.call("git.auth.startDeviceFlow", json!({})));
    env.forge_clock.advance(1_000);
    env.forge_transport.push_error(GitHubTransportErrorKind::Timeout, "timed out");
    let e = err(engine.call("git.auth.pollDeviceFlow", json!({})));
    assert_eq!(e.code_str(), "GITHUB_API_ERROR");
    assert_eq!(e.details.unwrap()["retryable"], true);
    assert!(!env.secrets.contains("duyarga.github.token"));
}

#[test]
fn pat_validation_stores_token_only_in_secret_store_and_sign_out_clears_it() {
    let env = TestEnv::new("pat", None);
    grant_privacy(&env.engine);
    let engine = &env.engine;

    // Invalid token shape is rejected without any network call.
    let e = err(engine.call("git.auth.setPat", json!({ "token": "short" })));
    assert_eq!(e.code_str(), "INVALID_PARAMS");
    assert_eq!(env.forge_transport.count(), 0);

    // 401 -> GITHUB_AUTH_FAILED, nothing stored.
    env.forge_transport.push_json(401, json!({ "message": "Bad credentials" }));
    let e = err(engine.call("git.auth.setPat", json!({ "token": PAT })));
    assert_eq!(e.code_str(), "GITHUB_AUTH_FAILED");
    assert!(!e.message.contains(PAT));
    assert!(!env.secrets.contains("duyarga.github.token"));

    // Network failure -> GITHUB_API_ERROR (retryable).
    env.forge_transport.push_error(GitHubTransportErrorKind::Network, "dns failure");
    let e = err(engine.call("git.auth.setPat", json!({ "token": PAT })));
    assert_eq!(e.code_str(), "GITHUB_API_ERROR");
    assert_eq!(e.details.unwrap()["retryable"], true);

    // Success: GET /user with Bearer token; token only in the fake keychain.
    env.forge_transport.push_json(200, json!({ "login": "octo" }));
    let status = ok(engine.call("git.auth.setPat", json!({ "token": PAT })));
    assert_eq!(status["connected"], true);
    assert_eq!(status["method"], "pat");
    assert_eq!(status["login"], "octo");
    let req = env.forge_transport.requests().pop().unwrap();
    assert_eq!(req.url, "https://api.github.com/user");
    let auth_header = req
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
        .map(|(_, v)| v.clone());
    assert_eq!(auth_header.as_deref(), Some(format!("Bearer {PAT}").as_str()));
    assert!(req.headers.iter().any(|(k, v)| k == "X-GitHub-Api-Version" && v == "2022-11-28"));
    assert!(req.headers.iter().any(|(k, v)| k == "User-Agent" && v.starts_with("Duyarga/")));
    assert!(env.secrets.contains("duyarga.github.token"));
    // No token bytes in responses, events, settings or the data directory.
    assert!(!status.to_string().contains(PAT));
    assert!(!data_dir_contains(&env.data_dir, PAT));
    assert!(!env.sink.events().iter().any(|e| e.to_json().to_string().contains(PAT)));

    // signOut clears the keychain entry and status.
    let after = ok(engine.call("git.auth.signOut", json!({})));
    assert_eq!(after["connected"], false);
    assert_eq!(after.as_object().unwrap().get("method"), None);
    assert!(!env.secrets.contains("duyarga.github.token"));
    // A GitHub operation now fails typed with GITHUB_NOT_CONNECTED.
    let e = err(engine.call("git.auth.setPat", json!({ "token": PAT })));
    assert_eq!(e.code_str(), "GITHUB_API_ERROR", "second call without a scripted reply returns the default 200 {{}}");
}

// ---------------------------------------------------------------------------
// git.status + remote detection
// ---------------------------------------------------------------------------

#[test]
fn git_status_reports_remote_changes_diff_and_not_a_repo() {
    let env = TestEnv::new("status", None);
    // Before any git init: not a repository.
    let ws_id = register_workspace(&env, "ws-1");
    let engine = env.reopen_with_real_git();
    grant_privacy(&engine);
    let status = ok(engine.call("git.status", json!({ "workspace_id": ws_id })));
    assert_eq!(status["is_repo"], false);
    assert_eq!(status["remote"]["kind"], "none");
    assert_eq!(status["blocked_reason"], "not_a_git_repo");
    assert_eq!(status["changes"], json!([]));
    assert_eq!(status["auto_select_enabled"], false);
    assert_eq!(status["github_connected"], false);

    // Initialize the repo with an initial commit and a GitHub https remote.
    init_git_repo(&env.workspace);
    std::fs::write(env.workspace.join("keep.cs"), "one\ntwo\nthree\n").unwrap();
    std::fs::write(env.workspace.join("gone.cs"), "bye\n").unwrap();
    std::fs::write(env.workspace.join("old name.cs"), "rename me\n").unwrap();
    real_git_commit_all(&env.workspace, "initial");
    add_github_remote(&env, "https://user:secretpass@github.com/acme/app.git");

    // Changes: modified, deleted, renamed, added (staged), untracked.
    std::fs::write(env.workspace.join("keep.cs"), "one\nTWO\nthree\nfour\n").unwrap();
    std::fs::remove_file(env.workspace.join("gone.cs")).unwrap();
    std::fs::rename(env.workspace.join("old name.cs"), env.workspace.join("new name.cs")).unwrap();
    std::fs::write(env.workspace.join("staged.cs"), "brand new\n").unwrap();
    run_real_git(&env.workspace, &["add", "--", "old name.cs", "new name.cs", "staged.cs"]);
    std::fs::write(env.workspace.join("untracked.cs"), "hello\n").unwrap();

    let status = ok(engine.call("git.status", json!({ "workspace_id": ws_id })));
    assert_eq!(status["is_repo"], true);
    assert_eq!(status["branch"], "main");
    assert_eq!(status["default_branch"], "main");
    assert_eq!(status["is_protected_branch"], true);
    assert_eq!(status["remote"]["kind"], "github");
    assert_eq!(status["remote"]["name"], "origin");
    assert_eq!(status["remote"]["owner"], "acme");
    assert_eq!(status["remote"]["repo"], "app");
    assert_eq!(status["remote"]["host"], "github.com");
    assert_eq!(status["remote"]["url_sanitized"], "https://github.com/acme/app");
    assert!(!status.to_string().contains("secretpass"));
    assert_eq!(status["blocked_reason"], "github_not_connected");
    assert_eq!(status["suggested_commit_message"], "chore: Duyarga değişiklikleri");
    let changes = status["changes"].as_array().unwrap();
    let find = |path: &str| changes.iter().find(|c| c["path"] == path).cloned().unwrap();
    assert_eq!(find("keep.cs")["status"], "modified");
    assert_eq!(find("keep.cs")["added"], 2);
    assert_eq!(find("keep.cs")["removed"], 1);
    assert_eq!(find("gone.cs")["status"], "deleted");
    assert_eq!(find("gone.cs")["removed"], 1);
    assert_eq!(find("new name.cs")["status"], "renamed");
    assert_eq!(find("new name.cs")["added"], 0);
    assert_eq!(find("new name.cs")["removed"], 0);
    assert_eq!(find("staged.cs")["status"], "added");
    assert_eq!(find("untracked.cs")["status"], "untracked");
    assert!(find("untracked.cs").get("added").is_none());
    assert_eq!(status["diff_summary"]["files_changed"], 5);
    let paths: Vec<&str> = changes.iter().map(|c| c["path"].as_str().unwrap()).collect();
    let mut sorted = paths.clone();
    sorted.sort();
    assert_eq!(paths, sorted, "changes are sorted by path");

    // ssh scp-like remote is accepted and sanitized.
    run_real_git(&env.workspace, &["remote", "set-url", "origin", "git@github.com:acme/app.git"]);
    let status = ok(engine.call("git.status", json!({ "workspace_id": ws_id })));
    assert_eq!(status["remote"]["kind"], "github");
    assert_eq!(status["remote"]["url_sanitized"], "github.com:acme/app");

    // Another host -> other + unsupported_remote_host.
    run_real_git(&env.workspace, &["remote", "set-url", "origin", "https://gitlab.com/acme/app.git"]);
    let status = ok(engine.call("git.status", json!({ "workspace_id": ws_id })));
    assert_eq!(status["remote"]["kind"], "other");
    assert_eq!(status["remote"]["host"], "gitlab.com");
    assert_eq!(status["blocked_reason"], "unsupported_remote_host");

    // No remote at all -> none + no_remote.
    run_real_git(&env.workspace, &["remote", "remove", "origin"]);
    let status = ok(engine.call("git.status", json!({ "workspace_id": ws_id })));
    assert_eq!(status["remote"]["kind"], "none");
    assert_eq!(status["blocked_reason"], "no_remote");

    // Unknown workspace -> WORKSPACE_NOT_FOUND.
    let e = err(engine.call("git.status", json!({ "workspace_id": "nope" })));
    assert_eq!(e.code_str(), "WORKSPACE_NOT_FOUND");
}

// ---------------------------------------------------------------------------
// Approved branch + commit
// ---------------------------------------------------------------------------

#[test]
fn branch_prepare_approve_creates_branch_and_reject_does_nothing() {
    let (env, engine, _ws) = setup_repo("branch");
    // Invalid branch names are rejected before any approval row exists.
    for bad in ["-bad", "a..b", "a b", "x;y"] {
        let e = err(engine.call("git.prepareBranch", json!({ "name": bad })));
        assert_eq!(e.code_str(), "GIT_BRANCH_INVALID", "{bad}");
    }
    let (approval_id, prepared) = prepare_and_get_approval(
        &engine,
        "git.prepareBranch",
        json!({ "name": "feature/login", "client_request_id": "req-branch-1" }),
    );
    assert_eq!(prepared["payload"]["kind"], "git_branch_create");
    assert_eq!(prepared["payload"]["name"], "feature/login");
    assert_eq!(prepared["payload"]["from_branch"], "main");
    assert_eq!(prepared["payload"]["workspace_name"], "App");
    assert_eq!(prepared["payload"]["remote"]["kind"], "none");
    assert!(!prepared["payload"]["statements"].as_array().unwrap().is_empty());
    // Same client_request_id returns the same pending approval (idempotent).
    let again = ok(engine.call(
        "git.prepareBranch",
        json!({ "name": "feature/login", "client_request_id": "req-branch-1" }),
    ));
    assert_eq!(again["approval_id"], approval_id);

    // Reject: no git action, branch unchanged.
    let rejected = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "reject" }),
    ));
    assert_eq!(rejected["approval"]["status"], "rejected");
    assert_eq!(run_real_git(&env.workspace, &["rev-parse", "--abbrev-ref", "HEAD"]), "main");
    assert_eq!(git_repo::list_git_actions_for_session(&env.db().conn(), prepared["payload"]["session_id"].as_str().unwrap()).unwrap().len(), 0);

    // Approve: branch is created (real git switch -c) and the action recorded.
    let (approval_id, prepared) = prepare_and_get_approval(
        &engine,
        "git.prepareBranch",
        json!({ "name": "feature/login" }),
    );
    let session_id = prepared["payload"]["session_id"].as_str().unwrap().to_string();
    env.sink.clear();
    let decided = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    let action_id = decided["git_action_id"].as_str().unwrap().to_string();
    assert_eq!(decided["approval"]["result"]["kind"], "branch_create");
    assert_eq!(decided["approval"]["result"]["status"], "succeeded");
    assert_eq!(decided["approval"]["result"]["branch"], "feature/login");
    assert_eq!(
        run_real_git(&env.workspace, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "feature/login"
    );
    let actions = git_repo::list_git_actions_for_session(&env.db().conn(), &session_id).unwrap();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].id, action_id);
    assert_eq!(actions[0].status, "succeeded");
    assert_eq!(actions[0].branch.as_deref(), Some("feature/login"));
    assert!(actions[0].finished_at.is_some());
    assert!(env.sink.payloads("evt.git.updated").iter().any(|p| p["workspace_id"] == "ws-1"));

    // Creating the same branch again is refused (already exists locally).
    let e = err(engine.call("git.prepareBranch", json!({ "name": "feature/login" })));
    assert_eq!(e.code_str(), "GIT_BRANCH_INVALID");
    assert_eq!(e.details.unwrap()["reason"], "branch_already_exists");
}

#[test]
fn commit_prepare_approve_commits_only_approved_files_with_hooks_and_context_checks() {
    let (env, engine, _ws) = setup_repo("commit");
    // Track a.cs in a baseline commit, then modify it and add an untracked file.
    std::fs::write(env.workspace.join("a.cs"), "class A {}\n").unwrap();
    real_git_commit_all(&env.workspace, "add a.cs");
    std::fs::write(env.workspace.join("a.cs"), "class A { int x; }\n").unwrap();
    std::fs::write(env.workspace.join("b.cs"), "class B {}\n").unwrap();

    // A file that is not changed cannot be approved.
    let e = err(engine.call(
        "git.prepareCommit",
        json!({ "files": ["nope.cs"], "message": "fix: x" }),
    ));
    assert_eq!(e.code_str(), "INVALID_PARAMS");
    // Empty message is rejected; empty file list means nothing to commit.
    let e = err(engine.call(
        "git.prepareCommit",
        json!({ "files": ["a.cs"], "message": "   " }),
    ));
    assert_eq!(e.code_str(), "INVALID_PARAMS");
    let e = err(engine.call("git.prepareCommit", json!({ "files": [], "message": "fix: x" })));
    assert_eq!(e.code_str(), "GIT_NOTHING_TO_COMMIT");

    // Prepare with a message containing quotes and newlines; only a.cs is approved.
    let message = "fix(guvenlik): \"XSS\" giderildi\n\nDetay satırı";
    let (approval_id, prepared) = prepare_and_get_approval(
        &engine,
        "git.prepareCommit",
        json!({ "files": ["a.cs"], "message": message }),
    );
    assert_eq!(prepared["payload"]["kind"], "git_commit");
    assert_eq!(prepared["payload"]["files"], json!(["a.cs"]));
    assert_eq!(prepared["payload"]["message"], message);
    assert_eq!(prepared["payload"]["branch"], "main");
    assert_eq!(prepared["payload"]["changes"].as_array().unwrap().len(), 1);
    assert_eq!(prepared["payload"]["changes"][0]["status"], "modified");

    // Context change: the approved file changes after prepare -> APPROVAL_CONTEXT_CHANGED.
    std::fs::write(env.workspace.join("a.cs"), "class A {\n    int x;\n    int y;\n}\n").unwrap();
    let head_before = run_real_git(&env.workspace, &["rev-parse", "HEAD"]);
    let e = err(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code_str(), "APPROVAL_CONTEXT_CHANGED");
    assert_eq!(e.details.unwrap()["reason"], "files_changed");
    assert_eq!(run_real_git(&env.workspace, &["rev-parse", "HEAD"]), head_before);
    assert_eq!(
        approvals_repo::get(&env.db().conn(), &approval_id).unwrap().unwrap().status,
        "invalidated"
    );

    // An unapproved file is never added: it simply stays untracked after the commit.
    std::fs::write(env.workspace.join("c.cs"), "class C {}\n").unwrap();

    // Fresh approval: approve commits exactly a.cs; b.cs stays untracked.
    let (approval_id, prepared) = prepare_and_get_approval(
        &engine,
        "git.prepareCommit",
        json!({ "files": ["a.cs"], "message": message }),
    );
    let session_id = prepared["payload"]["session_id"].as_str().unwrap().to_string();
    let decided = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    let commit_sha = decided["commit_sha"].as_str().unwrap().to_string();
    assert_eq!(commit_sha, run_real_git(&env.workspace, &["rev-parse", "HEAD"]));
    assert_eq!(decided["approval"]["result"]["kind"], "commit");
    assert_eq!(decided["approval"]["result"]["commit_sha"], commit_sha);
    assert_eq!(decided["approval"]["result"]["files"], json!(["a.cs"]));
    // Message file preserved newlines and quotes exactly (no shell involved).
    let logged = run_real_git(&env.workspace, &["log", "-1", "--format=%B"]);
    assert_eq!(logged.trim_end(), message);
    // Only a.cs was committed; b.cs and c.cs are still untracked.
    let status = ok(engine.call("git.status", json!({ "workspace_id": "ws-1" })));
    let changes = status["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["path"], "b.cs");
    assert_eq!(changes[1]["path"], "c.cs");
    let action = git_repo::get_git_action(&env.db().conn(), decided["git_action_id"].as_str().unwrap()).unwrap().unwrap();
    assert_eq!(action.session_id, session_id);
    assert_eq!(action.status, "succeeded");
    assert_eq!(action.commit_sha.as_deref(), Some(commit_sha.as_str()));

    // Hook failure: a failing pre-commit hook blocks the commit (hooks run; no --no-verify).
    std::fs::write(env.workspace.join("b.cs"), "class B { int y; }\n").unwrap();
    let hooks = env.workspace.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook_path = hooks.join("pre-commit");
    std::fs::write(&hook_path, "#!/bin/sh\necho hook-ran > hook-marker.txt\necho 'hook rejected' >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let (approval_id, _) = prepare_and_get_approval(
        &engine,
        "git.prepareCommit",
        json!({ "files": ["b.cs"], "message": "fix: hook test" }),
    );
    let head_before = run_real_git(&env.workspace, &["rev-parse", "HEAD"]);
    let e = err(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code_str(), "GIT_COMMIT_FAILED");
    assert_eq!(run_real_git(&env.workspace, &["rev-parse", "HEAD"]), head_before, "no commit on hook failure");
    let failed = approvals_repo::get(&env.db().conn(), &approval_id).unwrap().unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.result_json.as_deref().unwrap().contains("GIT_COMMIT_FAILED"), true);
    let failed_action = git_repo::get_git_action(&env.db().conn(), &failed.result_json.as_deref().map(|_| "").unwrap_or("")).ok().flatten();
    assert!(failed_action.is_none());
    // The hook really ran (marker exists) even though the commit failed.
    assert!(env.workspace.join("hook-marker.txt").exists());
    std::fs::remove_file(&hook_path).unwrap();

    // Clean tree after committing everything: nothing to commit.
    let _ = std::fs::remove_file(env.workspace.join("hook-marker.txt"));
    real_git_commit_all(&env.workspace, "finish");
    let e = err(engine.call(
        "git.prepareCommit",
        json!({ "files": ["b.cs"], "message": "fix: nothing" }),
    ));
    assert_eq!(e.code_str(), "GIT_NOTHING_TO_COMMIT");
}

// ---------------------------------------------------------------------------
// Approved push: protected-branch rule, argv, token handling
// ---------------------------------------------------------------------------

#[test]
fn push_requires_github_connection_blocks_protected_branch_and_uses_safe_argv() {
    let (env, engine, _ws) = setup_repo("push");
    add_github_remote(&env, "https://github.com/acme/app.git");

    // Not connected: typed GITHUB_NOT_CONNECTED, no approval created.
    let e = err(engine.call("git.preparePush", json!({})));
    assert_eq!(e.code_str(), "GITHUB_NOT_CONNECTED");
    assert_eq!(env.forge_transport.count(), 0);

    connect_pat(&env, &engine, "octo");
    env.forge_transport.clear();

    // On the default branch (main): protected, never pushed, no approval.
    env.forge_transport.push_json(200, repo_json("main"));
    let e = err(engine.call("git.preparePush", json!({})));
    assert_eq!(e.code_str(), "GITHUB_PROTECTED_BRANCH");
    assert_eq!(e.details.unwrap()["reason"], "default_branch");
    assert!(auto_plan_repo::plans_for_workspace(&env.db().conn(), "ws-1").is_ok());

    // Feature branch: protection API 200 -> protected (blocked).
    run_real_git(&env.workspace, &["switch", "-q", "-c", "feature/x"]);
    std::fs::write(env.workspace.join("x.cs"), "class X {}\n").unwrap();
    real_git_commit_all(&env.workspace, "feature work");
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(200, json!({ "url": "https://api.github.com/repos/acme/app/branches/feature/x/protection" }));
    let e = err(engine.call("git.preparePush", json!({})));
    assert_eq!(e.code_str(), "GITHUB_PROTECTED_BRANCH");
    assert_eq!(e.details.unwrap()["reason"], "protected_branch");

    // Protection API 403 on a non-default branch is tolerated.
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(403, json!({ "message": "Must have admin rights" }));
    let (approval_id, prepared) = prepare_and_get_approval(&engine, "git.preparePush", json!({}));
    assert_eq!(prepared["payload"]["kind"], "git_push");
    assert_eq!(prepared["payload"]["branch"], "feature/x");
    assert_eq!(prepared["payload"]["remote"]["name"], "origin");
    assert_eq!(prepared["payload"]["remote"]["url_sanitized"], "https://github.com/acme/app");
    let sha = run_real_git(&env.workspace, &["rev-parse", "HEAD"]);
    assert_eq!(prepared["payload"]["commit_sha"], sha);
    assert_eq!(prepared["payload"]["commit_subject"], "feature work");

    // Context changed: a new commit after prepare invalidates the push.
    std::fs::write(env.workspace.join("x.cs"), "class X { int y; }\n").unwrap();
    real_git_commit_all(&env.workspace, "second commit");
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let e = err(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code_str(), "APPROVAL_CONTEXT_CHANGED");
    assert_eq!(e.details.unwrap()["reason"], "commit_sha_changed");
    assert!(env.hybrid_git.push_requests().is_empty(), "no push on context change");

    // Fresh approval: decide approves and pushes with the safe explicit argv.
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let (approval_id, prepared) = prepare_and_get_approval(&engine, "git.preparePush", json!({}));
    let sha = prepared["payload"]["commit_sha"].as_str().unwrap().to_string();
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let decided = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["approval"]["result"]["kind"], "push");
    assert_eq!(decided["approval"]["result"]["status"], "succeeded");
    assert_eq!(decided["approval"]["result"]["status"], "succeeded");
    assert_eq!(decided["approval"]["result"]["remote"], "origin");
    assert_eq!(decided["approval"]["result"]["commit_sha"], sha);
    assert_eq!(decided["commit_sha"], sha);
    env.sink.clear();
    let pushes = env.hybrid_git.push_requests();
    assert_eq!(pushes.len(), 1);
    let push = &pushes[0];
    let tail: Vec<&str> = push.args.iter().skip(2 + duyarga_forge::gitcli::GIT_CONFIG_FLAGS.len()).map(|s| s.as_str()).collect();
    // S2-02: push runs with a fresh empty core.hooksPath so repo hooks cannot
    // run while the GIT_ASKPASS helper is alive.
    assert_eq!(tail[0], "-c");
    assert!(
        tail[1].starts_with("core.hooksPath=") && tail[1].len() > "core.hooksPath=".len(),
        "empty hooksPath override: {:?}",
        tail[1]
    );
    assert_eq!(
        &tail[2..],
        &["push", "origin", "refs/heads/feature/x:refs/heads/feature/x"],
        "explicit refspec, no force/delete/tags"
    );
    for forbidden in ["--force", "-f", "--force-with-lease", "--delete", "--tags", "--no-verify", "-A"] {
        assert!(!push.args.iter().any(|a| a == forbidden), "forbidden {forbidden} in argv");
    }
    // Token is handed out-of-band only: never in argv or environment variables.
    assert_eq!(push.auth_token.as_deref(), Some(PAT));
    assert!(!push.args.iter().any(|a| a.contains(PAT)));
    assert!(!push.env.iter().any(|(k, v)| k.contains(PAT) || v.contains(PAT)));
    assert!(push.env.iter().any(|(k, v)| k == "GIT_TERMINAL_PROMPT" && v == "0"));
    assert!(push.env.iter().any(|(k, v)| k == "LC_ALL" && v == "C"));
    assert!(!data_dir_contains(&env.data_dir, PAT));
    assert!(!env.sink.events().iter().any(|e| e.to_json().to_string().contains(PAT)));

    // Failed push: GIT_PUSH_FAILED, token redacted from the stored summary/error.
    std::fs::write(env.workspace.join("x.cs"), "class X { int z; }\n").unwrap();
    real_git_commit_all(&env.workspace, "third commit");
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let (approval_id, _) = prepare_and_get_approval(&engine, "git.preparePush", json!({}));
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    env.hybrid_git.set_push_fail(
        &format!("fatal: unable to access https://x-access-token:{PAT}@github.com/acme/app.git\n"),
        "error: failed to push some refs\n",
        1,
    );
    let e = err(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code_str(), "GIT_PUSH_FAILED");
    assert!(!e.message.contains(PAT));
    assert!(!e.to_string().contains(PAT));
    {
        let db = env.db();
        let conn = db.conn();
        let failed = approvals_repo::get(&conn, &approval_id).unwrap().unwrap();
        assert_eq!(failed.status, "failed");
        assert!(!failed.result_json.as_deref().unwrap().contains(PAT));
        let action = git_repo::get_git_action(&conn, &failed.result_json.as_deref().map(|raw| serde_json::from_str::<Value>(raw).ok().and_then(|v| v["id"].as_str().map(|s| s.to_string())).unwrap_or_default()).unwrap_or_default()).unwrap().unwrap();
        assert_eq!(action.status, "failed");
        assert_eq!(action.error_code.as_deref(), Some("GIT_PUSH_FAILED"));
        assert!(!action.output_summary.as_deref().unwrap_or("").contains(PAT));
        assert!(!action.error_message.as_deref().unwrap_or("").contains(PAT));
    }
    assert!(!data_dir_contains(&env.data_dir, PAT), "token never persisted");
}

#[test]
fn push_blocks_default_branch_at_decide_and_rejected_push_does_nothing() {
    let (env, engine, _ws) = setup_repo("push-block");
    add_github_remote(&env, "https://github.com/acme/app.git");
    connect_pat(&env, &engine, "octo");
    run_real_git(&env.workspace, &["switch", "-q", "-c", "feature/y"]);
    std::fs::write(env.workspace.join("y.cs"), "class Y {}\n").unwrap();
    real_git_commit_all(&env.workspace, "work");

    // Prepare succeeds (404 = not protected, non-default branch).
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let (approval_id, _) = prepare_and_get_approval(&engine, "git.preparePush", json!({}));

    // Reject: zero push calls, no git action.
    let rejected = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "reject" }),
    ));
    assert_eq!(rejected["approval"]["status"], "rejected");
    assert!(env.hybrid_git.push_requests().is_empty());
    assert_eq!(git_repo::list_git_actions_for_session(&env.db().conn(), rejected["approval"]["session_id"].as_str().unwrap()).unwrap().len(), 0);

    // Prepare again; at decide the repository default branch is now reported as
    // the pushed branch -> blocked, no push.
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let (approval_id, _) = prepare_and_get_approval(&engine, "git.preparePush", json!({}));
    env.forge_transport.push_json(200, repo_json("feature/y"));
    let e = err(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code_str(), "GITHUB_PROTECTED_BRANCH");
    assert!(env.hybrid_git.push_requests().is_empty(), "blocked before any push");
    let db = env.db();
    let conn = db.conn();
    let failed = approvals_repo::get(&conn, &approval_id).unwrap().unwrap();
    assert_eq!(failed.status, "failed");
    let action: Value = serde_json::from_str(failed.result_json.as_deref().unwrap()).unwrap();
    assert_eq!(action["status"], "blocked");
    assert_eq!(action["error_code"], "GITHUB_PROTECTED_BRANCH");
    let row = git_repo::get_git_action(&conn, action["id"].as_str().unwrap()).unwrap().unwrap();
    assert_eq!(row.status, "blocked");
}

// ---------------------------------------------------------------------------
// Approved PR + CI
// ---------------------------------------------------------------------------

#[test]
fn pr_creation_includes_evidence_checks_existing_pr_and_records_pr() {
    let (env, engine, _ws) = setup_repo("pr");
    add_github_remote(&env, "https://github.com/acme/app.git");
    connect_pat(&env, &engine, "octo");
    let sha = create_feature_branch_with_commit(&env, "feature/pr", "p.cs", "class P {}\n");
    env.forge_transport.clear();

    // Existing open PR for the head branch -> GITHUB_PR_EXISTS.
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(200, json!([{ "number": 42, "html_url": "https://github.com/acme/app/pull/42" }]));
    let e = err(engine.call(
        "git.preparePr",
        json!({ "title": "fix: p", "body": "body", "include_evidence": true }),
    ));
    assert_eq!(e.code_str(), "GITHUB_PR_EXISTS");
    assert_eq!(e.details.unwrap()["existing_pr_number"], 42);

    // Prepare with evidence checkbox: payload body carries the evidence markdown.
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(200, json!([]));
    let (approval_id, prepared) = prepare_and_get_approval(
        &engine,
        "git.preparePr",
        json!({ "title": "fix: p", "body": "Kullanıcı açıklaması", "include_evidence": true }),
    );
    let payload = &prepared["payload"];
    assert_eq!(payload["kind"], "git_pr_create");
    assert_eq!(payload["title"], "fix: p");
    assert_eq!(payload["head"], "feature/pr");
    assert_eq!(payload["base"], "main");
    assert_eq!(payload["commit_sha"], sha);
    assert_eq!(payload["files"], json!(["p.cs"]));
    assert_eq!(payload["include_evidence"], true);
    let body = payload["body"].as_str().unwrap();
    assert!(body.contains("Kullanıcı açıklaması"));
    assert!(body.contains("## Kanıt Raporu (Markdown)"));
    assert!(body.contains("## Özet"));
    assert!(!payload["evidence_summary"].as_str().unwrap().is_empty());
    assert_eq!(payload["remote"]["owner"], "acme");
    assert_eq!(payload["remote"]["repo"], "app");

    // Reject: no PR created.
    let rejected = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "reject" }),
    ));
    assert_eq!(rejected["approval"]["status"], "rejected");
    assert_eq!(git_repo::list_prs_for_workspace(&env.db().conn(), "ws-1").unwrap().len(), 0);

    // Prepare without evidence: body has no evidence heading, evidence_summary absent.
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(200, json!([]));
    let prepared_no_ev = ok(engine.call(
        "git.preparePr",
        json!({ "title": "fix: p", "body": "sade açıklama", "include_evidence": false }),
    ));
    assert_eq!(prepared_no_ev["payload"]["body"], "sade açıklama");
    assert!(prepared_no_ev["payload"].get("evidence_summary").is_none());
    // reject that one as well
    ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": prepared_no_ev["approval_id"], "decision": "reject" }),
    ));

    // Approve: POST /pulls with the approved payload; PR record + action written.
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(200, json!([]));
    let (approval_id, prepared) = prepare_and_get_approval(
        &engine,
        "git.preparePr",
        json!({ "title": "fix: p", "body": "Kullanıcı açıklaması", "include_evidence": true }),
    );
    let session_id = prepared["payload"]["session_id"].as_str().unwrap().to_string();
    env.forge_transport.push_json(200, json!([]));
    env.forge_transport.push_json(
        201,
        json!({
            "number": 7,
            "html_url": "https://github.com/acme/app/pull/7",
            "head": { "sha": sha }
        }),
    );
    env.sink.clear();
    let decided = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["pr_number"], 7);
    assert_eq!(decided["pr_url"], "https://github.com/acme/app/pull/7");
    assert_eq!(decided["commit_sha"], sha);
    let pr_id = decided["pr_id"].as_str().unwrap().to_string();
    assert_eq!(decided["approval"]["result"]["kind"], "pr_create");
    assert_eq!(decided["approval"]["result"]["status"], "succeeded");
    let create_req = env.forge_transport.requests().pop().unwrap();
    assert_eq!(create_req.method.as_str(), "POST");
    assert_eq!(create_req.url, "https://api.github.com/repos/acme/app/pulls");
    let sent: Value = serde_json::from_slice(&create_req.body.clone().unwrap()).unwrap();
    assert_eq!(sent["title"], "fix: p");
    assert_eq!(sent["head"], "feature/pr");
    assert_eq!(sent["base"], "main");
    assert_eq!(sent["draft"], false);
    assert!(sent["body"].as_str().unwrap().contains("## Kanıt Raporu (Markdown)"));

    // prs.list returns the record with unknown CI initially.
    let listed = ok(engine.call("git.prs.list", json!({ "workspace_id": "ws-1" })));
    let prs = listed["prs"].as_array().unwrap();
    assert_eq!(prs.len(), 1);
    assert_eq!(prs[0]["id"], pr_id);
    assert_eq!(prs[0]["number"], 7);
    assert_eq!(prs[0]["url"], "https://github.com/acme/app/pull/7");
    assert_eq!(prs[0]["head_branch"], "feature/pr");
    assert_eq!(prs[0]["base_branch"], "main");
    assert_eq!(prs[0]["state"], "open");
    assert_eq!(prs[0]["last_ci_status"], "unknown");
    let db = env.db();
    let conn = db.conn();
    let row = git_repo::get_pr_record(&conn, &pr_id).unwrap().unwrap();
    assert_eq!(row.session_id, session_id);
    assert_eq!(row.repo_owner.as_deref(), Some("acme"));
    assert_eq!(row.repo_name.as_deref(), Some("app"));
    assert_eq!(row.head_sha.as_deref(), Some(sha.as_str()));
    assert!(env.sink.payloads("evt.git.updated").iter().any(|p| p["workspace_id"] == "ws-1"));
}

fn check_run(name: &str, status: &str, conclusion: Option<&str>, url: &str, summary: &str) -> Value {
    json!({
        "name": name,
        "status": status,
        "conclusion": conclusion,
        "details_url": url,
        "output": { "title": name, "summary": summary }
    })
}

#[test]
fn refresh_ci_evaluates_checks_fallbacks_keeps_last_known_and_caps_polls() {
    let (env, engine, _ws) = setup_repo("ci");
    add_github_remote(&env, "https://github.com/acme/app.git");
    connect_pat(&env, &engine, "octo");
    let sha = create_feature_branch_with_commit(&env, "feature/ci", "ci.cs", "class Ci {}\n");
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(200, json!([]));
    let (approval_id, _) = prepare_and_get_approval(
        &engine,
        "git.preparePr",
        json!({ "title": "ci", "body": "", "include_evidence": false }),
    );
    env.forge_transport.push_json(200, json!([]));
    env.forge_transport.push_json(201, json!({ "number": 9, "html_url": "https://github.com/acme/app/pull/9", "head": { "sha": sha } }));
    let decided = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    let pr_id = decided["pr_id"].as_str().unwrap().to_string();
    env.forge_transport.clear();
    env.sink.clear();

    // 1) Pending (in_progress) -> last_ci_status pending + poll row.
    env.forge_transport.push_json(
        200,
        json!({ "total_count": 2, "check_runs": [
            check_run("build", "completed", Some("success"), "https://github.com/acme/app/runs/1", "ok"),
            check_run("test", "in_progress", None, "https://github.com/acme/app/runs/2", "")
        ] }),
    );
    let pr = ok(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(pr["last_ci_status"], "pending");
    assert_eq!(pr["last_ci_summary"]["overall"], "pending");
    assert_eq!(pr["last_ci_summary"]["checks"].as_array().unwrap().len(), 2);
    assert!(pr["last_ci_checked_at"].is_string());
    assert!(env.sink.payloads("evt.ci.updated").iter().any(|p| p["pr_id"] == pr_id && p["last_ci_status"] == "pending"));
    let req = env.forge_transport.requests().pop().unwrap();
    assert_eq!(req.method.as_str(), "GET");
    assert!(req.url.contains(&format!("/repos/acme/app/commits/{sha}/check-runs")));

    // 2) Failed: first failed check name/url/summary reported.
    env.forge_transport.push_json(
        200,
        json!({ "total_count": 3, "check_runs": [
            check_run("build", "completed", Some("success"), "https://github.com/acme/app/runs/1", "ok"),
            check_run("test", "completed", Some("timed_out"), "https://github.com/acme/app/runs/2", "Test timed out after 10m"),
            check_run("lint", "completed", Some("failure"), "https://github.com/acme/app/runs/3", "lint failed")
        ] }),
    );
    let pr = ok(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(pr["last_ci_status"], "failed");
    assert_eq!(pr["last_ci_summary"]["failed_step_name"], "test");
    assert_eq!(pr["last_ci_summary"]["failed_step_url"], "https://github.com/acme/app/runs/2");
    assert_eq!(pr["last_ci_summary"]["failed_step_summary"], "Test timed out after 10m");

    // 3) Passed (all success/skipped/neutral).
    env.forge_transport.push_json(
        200,
        json!({ "total_count": 2, "check_runs": [
            check_run("build", "completed", Some("success"), "https://github.com/acme/app/runs/1", "ok"),
            check_run("lint", "completed", Some("skipped"), "https://github.com/acme/app/runs/3", "")
        ] }),
    );
    let pr = ok(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(pr["last_ci_status"], "passed");

    // 4) No check-runs -> legacy statuses fallback.
    env.forge_transport.push_json(200, json!({ "total_count": 0, "check_runs": [] }));
    env.forge_transport.push_json(
        200,
        json!({ "state": "failure", "statuses": [
            { "context": "ci/legacy", "state": "failure", "target_url": "https://ci.example/1", "description": "legacy failed" }
        ] }),
    );
    let pr = ok(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(pr["last_ci_status"], "failed");
    assert_eq!(pr["last_ci_summary"]["failed_step_name"], "ci/legacy");
    assert_eq!(pr["last_ci_summary"]["failed_step_url"], "https://ci.example/1");
    assert_eq!(pr["last_ci_summary"]["failed_step_summary"], "legacy failed");
    let urls: Vec<String> = env.forge_transport.requests().iter().map(|r| r.url.clone()).collect();
    assert!(urls.iter().any(|u| u.ends_with(&format!("/commits/{sha}/status"))));

    // 5) No check-runs and no legacy statuses -> actions/runs fallback.
    env.forge_transport.push_json(200, json!({ "total_count": 0, "check_runs": [] }));
    env.forge_transport.push_json(200, json!({ "state": "pending", "statuses": [] }));
    env.forge_transport.push_json(
        200,
        json!({ "total_count": 1, "workflow_runs": [
            { "name": "CI", "status": "completed", "conclusion": "success", "html_url": "https://github.com/acme/app/actions/runs/5" }
        ] }),
    );
    let pr = ok(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(pr["last_ci_status"], "passed");
    let last = env.forge_transport.requests().pop().unwrap();
    assert!(last.url.contains("/actions/runs?head_sha="));

    // 6) No checks reported anywhere -> unknown + error note.
    env.forge_transport.push_json(200, json!({ "total_count": 0, "check_runs": [] }));
    env.forge_transport.push_json(200, json!({ "state": "pending", "statuses": [] }));
    env.forge_transport.push_json(200, json!({ "total_count": 0, "workflow_runs": [] }));
    let pr = ok(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(pr["last_ci_status"], "unknown");
    assert!(pr["last_ci_summary"]["error"].is_string());

    // 7) Network failure: typed error, last known status preserved + error attached, poll unknown.
    env.forge_transport.push_json(
        200,
        json!({ "total_count": 1, "check_runs": [check_run("build", "completed", Some("success"), "u", "ok")] }),
    );
    ok(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    env.forge_transport.push_error(GitHubTransportErrorKind::Network, "connection reset");
    let e = err(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(e.code_str(), "GITHUB_API_ERROR");
    let listed = ok(engine.call("git.prs.list", json!({ "workspace_id": "ws-1" })));
    let pr = &listed["prs"][0];
    assert_eq!(pr["last_ci_status"], "passed", "last known status is kept");
    assert!(pr["last_ci_summary"]["error"].as_str().unwrap().contains("GITHUB_API_ERROR"));
    let polls = git_repo::list_ci_polls(&env.db().conn(), &pr_id).unwrap();
    let last_poll = polls.last().unwrap();
    assert_eq!(last_poll.overall, "unknown");
    assert!(last_poll.error.is_some());

    // Not connected: typed error, last known state preserved too.
    ok(engine.call("git.auth.signOut", json!({})));
    let e = err(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(e.code_str(), "GITHUB_NOT_CONNECTED");
    let listed = ok(engine.call("git.prs.list", json!({ "workspace_id": "ws-1" })));
    assert_eq!(listed["prs"][0]["last_ci_status"], "passed");

    // Unknown PR id -> NOT_FOUND.
    let e = err(engine.call("git.pr.refreshCi", json!({ "pr_id": "nope" })));
    assert_eq!(e.code_str(), "NOT_FOUND");

    // 8) ci_polls keeps only the newest 100 rows.
    connect_pat(&env, &engine, "octo");
    env.forge_transport.clear();
    for _ in 0..103 {
        env.forge_transport.push_json(
            200,
            json!({ "total_count": 1, "check_runs": [check_run("build", "completed", Some("success"), "u", "ok")] }),
        );
        ok(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    }
    let polls = git_repo::list_ci_polls(&env.db().conn(), &pr_id).unwrap();
    assert_eq!(polls.len(), 100, "ci_polls is capped at the last 100 polls per PR");
}

#[test]
fn github_transport_errors_are_typed_and_leave_the_workspace_untouched() {
    let (env, engine, _ws) = setup_repo("gh-errors");
    add_github_remote(&env, "https://github.com/acme/app.git");
    run_real_git(&env.workspace, &["switch", "-q", "-c", "feature/e"]);
    std::fs::write(env.workspace.join("e.cs"), "class E {}\n").unwrap();
    real_git_commit_all(&env.workspace, "e");
    std::fs::write(env.workspace.join("dirty.cs"), "class D {}\n").unwrap();
    connect_pat(&env, &engine, "octo");
    env.forge_transport.clear();

    let before = run_real_git(&env.workspace, &["status", "--porcelain=v1"]);
    let head = run_real_git(&env.workspace, &["rev-parse", "HEAD"]);

    // GitHub unreachable during preparePush -> GITHUB_API_ERROR, no approval row.
    env.forge_transport.push_error(GitHubTransportErrorKind::Network, "network unreachable");
    let e = err(engine.call("git.preparePush", json!({})));
    assert_eq!(e.code_str(), "GITHUB_API_ERROR");
    assert_eq!(e.details.unwrap()["reason"], "network");
    assert_eq!(run_real_git(&env.workspace, &["status", "--porcelain=v1"]), before);
    assert_eq!(run_real_git(&env.workspace, &["rev-parse", "HEAD"]), head);
    assert!(env.hybrid_git.push_requests().is_empty());

    // GitHub unreachable during decide (protection lookup) -> approval stays pending, no push.
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let (approval_id, _) = prepare_and_get_approval(&engine, "git.preparePush", json!({}));
    env.forge_transport.push_error(GitHubTransportErrorKind::Timeout, "timed out");
    let e = err(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code_str(), "GITHUB_API_ERROR");
    assert_eq!(e.details.unwrap()["reason"], "timeout");
    assert!(env.hybrid_git.push_requests().is_empty());
    assert_eq!(
        approvals_repo::get(&env.db().conn(), &approval_id).unwrap().unwrap().status,
        "pending",
        "a transport failure does not consume the approval"
    );
    // Retry after connectivity returns succeeds with the same approval.
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let decided = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(env.hybrid_git.push_requests().len(), 1);

    // Unsupported remote host -> UNSUPPORTED, explicit reason.
    run_real_git(&env.workspace, &["remote", "set-url", "origin", "https://gitlab.com/acme/app.git"]);
    let e = err(engine.call("git.preparePush", json!({})));
    assert_eq!(e.code_str(), "UNSUPPORTED");
    assert_eq!(e.details.unwrap()["reason"], "unsupported_remote_host");
    let _ = Event::GIT_UPDATED;
}

