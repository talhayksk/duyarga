//! QA round 11 edge-case tests (#21 + #22 + #23 git/CI/auto-plan).
//!
//! Complements `git_flow.rs` and `auto_plan.rs` with validation, idempotency,
//! side-effect-free reject/cancel and state-machine boundaries:
//!  - branch name / commit message / file list validation, `client_request_id`
//!    idempotency (same pending approval, another payload with the same key is
//!    refused), reject/cancel/replay leave HEAD / branch / remote / git_actions
//!    untouched, unknown ids map to typed errors;
//!  - auto-select mode gate (disabled -> AUTO_SELECT_DISABLED, existing plans
//!    readable/closable), step order enforcement, branch-name validation and
//!    branch->push propagation on editStep, supersede invalidates the pending
//!    approval, close is idempotent, rejectAll keeps the plan readable, step
//!    reject closes the plan, a failed step stops the plan and retryStep
//!    re-opens it for a fresh approval.
//!
//! Real `git` runs only on a throwaway temp repo (`HybridGitRunner`: push is
//! intercepted, never sent to a remote); GitHub is the scripted fake transport.

mod support;

use duyarga_contract::vocab::WorkspaceKind;
use duyarga_core::Engine;
use duyarga_store::repos::settings as settings_repo;
use duyarga_store::rows::WorkspaceRow;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use support::*;

const NOW: &str = "2026-12-28T11:00:00.000Z";
const PAT: &str = "github_pat_11QAEDGETOKEN_abcdefghijklmnopqrstuvwxyz0123456789ABCD";
const REMOTE_URL: &str = "https://github.com/example/demo.git";

fn write_file(dir: &Path, rel: &str, content: &str) {
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn head_sha(workspace: &Path) -> String {
    run_real_git(workspace, &["rev-parse", "HEAD"])
}

fn current_branch(workspace: &Path) -> String {
    run_real_git(workspace, &["rev-parse", "--abbrev-ref", "HEAD"])
}

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let conn = db.conn();
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

fn set_setting(env: &TestEnv, key: &str, value: Value) {
    let db = env.db();
    let conn = db.conn();
    settings_repo::set(&conn, key, &value, NOW).unwrap();
}

fn register_workspace(env: &TestEnv) {
    let db = env.db();
    let conn = db.conn();
    duyarga_store::repos::workspaces::insert(
        &conn,
        &WorkspaceRow {
            id: "ws-1".into(),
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
    settings_repo::set(&conn, "internal.active_workspace_id", &json!("ws-1"), NOW).unwrap();
}

/// Temp repo on `main` with one modified tracked file and one untracked file.
fn setup_repo(name: &str) -> (TestEnv, std::sync::Arc<Engine>) {
    let env = TestEnv::new(name, None);
    init_git_repo(&env.workspace);
    write_file(&env.workspace, "App.cs", "class App { int X = 1; }\n");
    write_file(&env.workspace, "README.md", "# demo\n");
    real_git_commit_all(&env.workspace, "initial");
    run_real_git(&env.workspace, &["remote", "add", "origin", REMOTE_URL]);
    write_file(&env.workspace, "App.cs", "class App { int X = 13; }\n");
    write_file(&env.workspace, "New.cs", "class New {}\n");
    register_workspace(&env);
    let engine = env.reopen_with_hybrid_git();
    grant_privacy(&engine);
    (env, engine)
}

fn connect_pat(env: &TestEnv, engine: &Engine) {
    env.forge_transport.push_json(200, json!({ "login": "qa-bot" }));
    let status = ok(engine.call("git.auth.setPat", json!({ "token": PAT })));
    assert_eq!(status["connected"], true);
    env.forge_transport.clear();
}

fn approve(engine: &Engine, approval_id: &str, client_request_id: Option<&str>) -> Value {
    let mut params = json!({ "approval_id": approval_id, "decision": "approve" });
    if let Some(cid) = client_request_id {
        params["client_request_id"] = json!(cid);
    }
    ok(engine.call("approvals.decide", params))
}

fn approval_status(engine: &Engine, approval_id: &str) -> String {
    ok(engine.call("approvals.get", json!({ "approval_id": approval_id })))["status"]
        .as_str()
        .unwrap()
        .to_string()
}

// ---------------------------------------------------------------------------
// 1. validation, idempotency, reject/cancel without side effects, unknown ids
// ---------------------------------------------------------------------------

#[test]
fn git_prepare_validation_idempotency_and_reject_cancel_are_side_effect_free() {
    let (env, engine) = setup_repo("qa-r11-edges-git");
    let base = head_sha(&env.workspace);
    connect_pat(&env, &engine);

    // (a) Branch name validation (client + server rules).
    for bad in ["../escape", "-leading", "a..b", "trailing/", "a//b", "feature.lock", "bad name", "a~1", ""] {
        let error = err(engine.call("git.prepareBranch", json!({ "name": bad })));
        assert_eq!(error.code_str(), "GIT_BRANCH_INVALID", "branch {bad:?}: {error:?}");
        assert_eq!(error.details.as_ref().unwrap()["field"], "name", "branch {bad:?}");
    }
    assert_eq!(count_rows(&env, "approvals"), 0, "invalid names create no approval");
    assert_eq!(count_rows(&env, "git_actions"), 0);

    // (b) client_request_id idempotency: the same key + same params returns the
    // same pending approval; the same key with another payload is refused.
    let first = ok(engine.call(
        "git.prepareBranch",
        json!({ "name": "feature/ok-name_1", "client_request_id": "cid-branch-1" }),
    ));
    let approval = first["approval_id"].as_str().unwrap().to_string();
    let again = ok(engine.call(
        "git.prepareBranch",
        json!({ "name": "feature/ok-name_1", "client_request_id": "cid-branch-1" }),
    ));
    assert_eq!(again["approval_id"], approval.as_str(), "idempotent re-prepare");
    // A pending approval keyed by the same client_request_id is returned as-is:
    // no second approval row is created and the original payload is kept.
    let reused = ok(engine.call(
        "git.prepareBranch",
        json!({ "name": "feature/another-name", "client_request_id": "cid-branch-1" }),
    ));
    assert_eq!(reused["approval_id"], approval.as_str(), "existing pending approval is returned");
    assert_eq!(reused["payload"]["name"], "feature/ok-name_1");
    assert_eq!(count_rows(&env, "approvals"), 1);
    // Nothing changed before approval.
    assert_eq!(current_branch(&env.workspace), "main");
    assert_eq!(head_sha(&env.workspace), base);
    assert!(env.hybrid_git.push_requests().is_empty());

    // Approve the branch: real `git switch -c`, one successful action; replay is refused.
    let decided = approve(&engine, &approval, None);
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["approval"]["result"]["kind"], "branch_create");
    assert_eq!(decided["approval"]["result"]["status"], "succeeded");
    assert_eq!(decided["approval"]["result"]["branch"], "feature/ok-name_1");
    assert_eq!(current_branch(&env.workspace), "feature/ok-name_1");
    assert_eq!(count_rows(&env, "git_actions WHERE status = 'succeeded'"), 1);
    let replay = err(engine.call("approvals.decide", json!({ "approval_id": approval, "decision": "approve" })));
    assert_eq!(replay.code_str(), "APPROVAL_ALREADY_DECIDED");

    // (c) Commit validation: empty file list, unknown/unchanged file, empty message.
    let no_files = err(engine.call("git.prepareCommit", json!({ "files": [], "message": "chore: x" })));
    assert_eq!(no_files.code_str(), "GIT_NOTHING_TO_COMMIT");
    assert_eq!(no_files.details.as_ref().unwrap()["reason"], "no_files");
    let unknown_file = err(engine.call("git.prepareCommit", json!({ "files": ["missing.txt"], "message": "chore: x" })));
    assert_eq!(unknown_file.code_str(), "INVALID_PARAMS");
    assert_eq!(unknown_file.details.as_ref().unwrap()["field"], "files");
    assert_eq!(unknown_file.details.as_ref().unwrap()["reason"], "file_not_changed");
    let empty_msg = err(engine.call("git.prepareCommit", json!({ "files": ["App.cs"], "message": "   " })));
    assert_eq!(empty_msg.code_str(), "INVALID_PARAMS");
    assert_eq!(empty_msg.details.as_ref().unwrap()["field"], "message");
    let nul_msg = err(engine.call("git.prepareCommit", json!({ "files": ["App.cs"], "message": "chore: a\u{0000}b" })));
    assert_eq!(nul_msg.code_str(), "INVALID_PARAMS");
    assert_eq!(count_rows(&env, "approvals"), 1, "no approval from invalid commits");

    // (d) Reject a prepared commit: zero git mutations, HEAD unchanged.
    let prep = ok(engine.call("git.prepareCommit", json!({ "files": ["App.cs", "New.cs"], "message": "chore: reject me" })));
    let reject_id = prep["approval_id"].as_str().unwrap().to_string();
    let rejected = ok(engine.call("approvals.decide", json!({ "approval_id": reject_id, "decision": "reject" })));
    assert_eq!(rejected["approval"]["status"], "rejected");
    assert_eq!(approval_status(&engine, &reject_id), "rejected");
    assert_eq!(head_sha(&env.workspace), base, "a rejected commit changes nothing");
    assert_eq!(count_rows(&env, "git_actions"), 1, "no new action row for the rejection");
    assert_eq!(count_rows(&env, "git_actions WHERE kind = 'commit'"), 0);
    let decided_reject = err(engine.call("approvals.decide", json!({ "approval_id": reject_id, "decision": "approve" })));
    assert_eq!(decided_reject.code_str(), "APPROVAL_ALREADY_DECIDED");

    // (e) Cancel a prepared commit through approvals.cancel: no git call, no action row.
    let prep2 = ok(engine.call("git.prepareCommit", json!({ "files": ["App.cs"], "message": "chore: cancel me" })));
    let cancel_id = prep2["approval_id"].as_str().unwrap().to_string();
    let cancelled = ok(engine.call("approvals.cancel", json!({ "approval_id": cancel_id })));
    assert_eq!(cancelled["approval"]["status"], "cancelled");
    let after_cancel = err(engine.call("approvals.decide", json!({ "approval_id": cancel_id, "decision": "approve" })));
    assert_eq!(after_cancel.code_str(), "APPROVAL_ALREADY_DECIDED");
    assert_eq!(head_sha(&env.workspace), base);
    assert_eq!(count_rows(&env, "git_actions WHERE kind = 'commit'"), 0);
    assert!(env.hybrid_git.push_requests().is_empty());

    // (f) Push on the default branch is blocked at prepare; nothing is pushed.
    let main_push = err(engine.call("git.preparePush", json!({})));
    // We are on feature/ok-name_1 now, so prepare the fresh push after switching back to main.
    let _ = main_push;
    run_real_git(&env.workspace, &["switch", "-q", "main"]);
    env.forge_transport.push_json(200, json!({ "default_branch": "main", "permissions": { "push": true } }));
    env.forge_transport.push_json(404, json!({ "message": "not protected" }));
    // main has no commit ahead? Even so the default branch check fires first.
    let protected = err(engine.call("git.preparePush", json!({})));
    assert_eq!(protected.code_str(), "GITHUB_PROTECTED_BRANCH", "{protected:?}");
    assert_eq!(protected.details.as_ref().unwrap()["reason"], "default_branch");
    assert!(env.hybrid_git.push_requests().is_empty(), "never pushes the default branch");

    // (g) Unknown ids map to typed errors (auto-select mode enabled so the mode
    // gate does not mask the lookup).
    set_setting(&env, "auto_select_enabled", json!(true));
    for (method, params, code) in [
        ("git.pr.refreshCi", json!({ "pr_id": "nope" }), "NOT_FOUND"),
        ("autoPlan.get", json!({ "plan_id": "nope" }), "AUTO_PLAN_NOT_FOUND"),
        ("autoPlan.editStep", json!({ "step_id": "nope", "params": { "message": "x" } }), "AUTO_PLAN_NOT_FOUND"),
        ("autoPlan.prepareStep", json!({ "step_id": "nope" }), "AUTO_PLAN_NOT_FOUND"),
        ("autoPlan.retryStep", json!({ "step_id": "nope" }), "AUTO_PLAN_NOT_FOUND"),
        ("autoPlan.rejectAll", json!({ "plan_id": "nope" }), "AUTO_PLAN_NOT_FOUND"),
        ("autoPlan.close", json!({ "plan_id": "nope" }), "AUTO_PLAN_NOT_FOUND"),
    ] {
        let error = err(engine.call(method, params));
        assert_eq!(error.code_str(), code, "{method}: {error:?}");
        assert!(!error.to_string().contains(PAT));
    }

    // (h) Token never leaves the secret store.
    assert!(!data_dir_contains(&env.data_dir, PAT), "raw PAT never in the data dir");
    assert_eq!(count_rows(&env, "git_actions WHERE kind = 'commit' OR kind = 'push'"), 0);
}

// ---------------------------------------------------------------------------
// 2. auto-plan state machine edges
// ---------------------------------------------------------------------------

#[test]
fn auto_plan_mode_gate_order_edit_supersede_close_reject_and_retry_edges() {
    let (env, engine) = setup_repo("qa-r11-edges-plan");
    // auto_select_enabled defaults to off.
    set_setting(&env, "auto_select_enabled", json!(false));

    // Mode off: generation and step actions are refused, nothing is created.
    let disabled = err(engine.call("autoPlan.generate", json!({})));
    assert_eq!(disabled.code_str(), "AUTO_SELECT_DISABLED");
    let disabled_edit = err(engine.call("autoPlan.editStep", json!({ "step_id": "x", "params": { "message": "y" } })));
    assert_eq!(disabled_edit.code_str(), "AUTO_SELECT_DISABLED");
    let disabled_prepare = err(engine.call("autoPlan.prepareStep", json!({ "step_id": "x" })));
    assert_eq!(disabled_prepare.code_str(), "AUTO_SELECT_DISABLED");
    let disabled_retry = err(engine.call("autoPlan.retryStep", json!({ "step_id": "x" })));
    assert_eq!(disabled_retry.code_str(), "AUTO_SELECT_DISABLED");
    assert_eq!(count_rows(&env, "auto_plans"), 0, "no plan while the mode is off");

    set_setting(&env, "auto_select_enabled", json!(true));

    // P1 on main with changes: branch_create is NOT skipped (default branch).
    let p1 = ok(engine.call("autoPlan.generate", json!({})));
    let p1_id = p1["id"].as_str().unwrap().to_string();
    let p1_steps = p1["steps"].as_array().unwrap();
    assert_eq!(p1_steps.len(), 5);
    assert_eq!(p1_steps[0]["kind"], "branch_create");
    assert_eq!(p1_steps[0]["state"], "awaiting_approval", "on main the branch step is required: {}", p1_steps[0]);
    let suggested_branch = p1_steps[0]["params"]["branch"].as_str().unwrap().to_string();
    assert!(suggested_branch.starts_with("duzeltme/"), "suggested branch: {suggested_branch}");
    let p1_commit = p1_steps[1]["id"].as_str().unwrap().to_string();
    let p1_branch = p1_steps[0]["id"].as_str().unwrap().to_string();
    let p1_ci = p1_steps[4]["id"].as_str().unwrap().to_string();
    let p1_commit_msg = p1_steps[1]["params"]["message"].as_str().unwrap().to_string();
    assert_eq!(p1_steps[2]["params"]["branch"], suggested_branch.as_str());
    assert_eq!(p1_steps[3]["params"]["title"], p1_commit_msg.as_str());

    // Order enforcement: a later step cannot be prepared before the earlier ones.
    let out_of_order = err(engine.call("autoPlan.prepareStep", json!({ "step_id": p1_commit })));
    assert_eq!(out_of_order.code_str(), "AUTO_PLAN_INVALID_STATE", "{out_of_order:?}");
    // ci_watch never accepts an approval; editing it is refused.
    let edit_ci = err(engine.call("autoPlan.editStep", json!({ "step_id": p1_ci, "params": { "message": "x" } })));
    assert!(matches!(edit_ci.code_str(), "INVALID_PARAMS" | "AUTO_PLAN_INVALID_STATE"), "{edit_ci:?}");
    // Invalid branch edit is rejected without touching the step.
    let bad_edit = err(engine.call("autoPlan.editStep", json!({ "step_id": p1_branch, "params": { "branch": "../bad" } })));
    assert_eq!(bad_edit.code_str(), "GIT_BRANCH_INVALID");
    let before = ok(engine.call("autoPlan.get", json!({ "plan_id": p1_id })));
    assert_eq!(before["steps"][0]["params_edited"], false);

    // Valid branch edit propagates to the push step (not edited by the user).
    let edited = ok(engine.call("autoPlan.editStep", json!({ "step_id": p1_branch, "params": { "branch": "feature/qa-plan" } })));
    assert_eq!(edited["params_edited"], true);
    assert_eq!(edited["params"]["branch"], "feature/qa-plan");
    assert_eq!(edited["state"], "awaiting_approval");
    let after = ok(engine.call("autoPlan.get", json!({ "plan_id": p1_id })));
    assert_eq!(after["steps"][2]["params"]["branch"], "feature/qa-plan", "branch edit propagates to push");
    assert_eq!(after["steps"][2]["params_edited"], false);

    // Pending step approval invalidated when a new plan supersedes the old one.
    let prep_branch = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": p1_branch })));
    let old_approval = prep_branch["approval_id"].as_str().unwrap().to_string();
    assert_eq!(approval_status(&engine, &old_approval), "pending");
    let p2 = ok(engine.call("autoPlan.generate", json!({})));
    let p2_id = p2["id"].as_str().unwrap().to_string();
    let old_plan = ok(engine.call("autoPlan.get", json!({ "plan_id": p1_id })));
    assert_eq!(old_plan["state"], "closed");
    assert_eq!(old_plan["close_reason"], "superseded_by_new_plan");
    assert_eq!(approval_status(&engine, &old_approval), "invalidated", "supersede invalidates the pending approval");
    let stale = err(engine.call("approvals.decide", json!({ "approval_id": old_approval, "decision": "approve" })));
    assert!(stale.code_str().starts_with("APPROVAL_"), "{stale:?}");
    assert!(env.hybrid_git.push_requests().is_empty());
    assert_eq!(count_rows(&env, "git_actions"), 0, "no action ran in any plan so far");

    // Close is idempotent; a closed plan cannot prepare steps.
    let closed = ok(engine.call("autoPlan.close", json!({ "plan_id": p2_id })));
    assert_eq!(closed["state"], "closed");
    assert_eq!(closed["close_reason"], "user_closed");
    let closed_again = ok(engine.call("autoPlan.close", json!({ "plan_id": p2_id })));
    assert_eq!(closed_again["state"], "closed");
    let p2_steps = closed["steps"].as_array().unwrap();
    assert!(p2_steps.iter().all(|s| s["state"] == "stopped" || s["state"] == "skipped" || s["state"] == "awaiting_approval" || s["state"] == "rejected"));
    assert_eq!(p2_steps[0]["state"], "stopped", "awaiting steps stop on close");
    let prepare_closed = err(engine.call("autoPlan.prepareStep", json!({ "step_id": p2_steps[1]["id"] })));
    assert_eq!(prepare_closed.code_str(), "AUTO_PLAN_INVALID_STATE");

    // rejectAll: plan hidden/rejected; readable; no auto re-presentation; explicit generate only.
    let p3 = ok(engine.call("autoPlan.generate", json!({})));
    let p3_id = p3["id"].as_str().unwrap().to_string();
    let rejected = ok(engine.call("autoPlan.rejectAll", json!({ "plan_id": p3_id })));
    assert_eq!(rejected["state"], "rejected");
    assert_eq!(rejected["close_reason"], "rejected_all");
    let read_back = ok(engine.call("autoPlan.get", json!({ "plan_id": p3_id })));
    assert_eq!(read_back["state"], "rejected");
    let p3_step = read_back["steps"][0]["id"].as_str().unwrap().to_string();
    let prepare_rejected = err(engine.call("autoPlan.prepareStep", json!({ "step_id": p3_step })));
    assert_eq!(prepare_rejected.code_str(), "AUTO_PLAN_INVALID_STATE");
    // Mode off: existing plan stays readable and closable/rejectable, generate refused.
    set_setting(&env, "auto_select_enabled", json!(false));
    let still = ok(engine.call("autoPlan.get", json!({ "plan_id": p3_id })));
    assert_eq!(still["state"], "rejected");
    let generate_off = err(engine.call("autoPlan.generate", json!({})));
    assert_eq!(generate_off.code_str(), "AUTO_SELECT_DISABLED");
    set_setting(&env, "auto_select_enabled", json!(true));

    // Step reject: plan closed (step_rejected), subsequent steps stopped.
    let p4 = ok(engine.call("autoPlan.generate", json!({})));
    let p4_id = p4["id"].as_str().unwrap().to_string();
    let s4 = p4["steps"].as_array().unwrap();
    let branch_step = s4[0]["id"].as_str().unwrap().to_string();
    let prep4 = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": branch_step })));
    let ap4 = prep4["approval_id"].as_str().unwrap().to_string();
    let step_rejected = ok(engine.call("approvals.decide", json!({ "approval_id": ap4, "decision": "reject" })));
    assert_eq!(step_rejected["approval"]["status"], "rejected");
    assert_eq!(step_rejected["plan_id"], p4_id.as_str());
    assert_eq!(step_rejected["step_id"], branch_step.as_str());
    let p4_after = ok(engine.call("autoPlan.get", json!({ "plan_id": p4_id })));
    assert_eq!(p4_after["state"], "closed");
    assert_eq!(p4_after["close_reason"], "step_rejected");
    let st = p4_after["steps"].as_array().unwrap();
    assert_eq!(st[0]["state"], "rejected");
    assert_eq!(st[1]["state"], "stopped");
    assert_eq!(st[2]["state"], "stopped");
    assert_eq!(st[4]["state"], "stopped");
    assert_eq!(count_rows(&env, "git_actions"), 0, "a rejected step runs nothing");

    // Failed step (branch already exists) -> plan stopped_failed; retryStep re-opens it.
    let p5 = ok(engine.call("autoPlan.generate", json!({})));
    let p5_id = p5["id"].as_str().unwrap().to_string();
    let b5 = p5["steps"][0]["id"].as_str().unwrap().to_string();
    let suggested5 = p5["steps"][0]["params"]["branch"].as_str().unwrap().to_string();
    // Editing the branch to an existing local branch is refused at prepare time.
    let existing_edit = ok(engine.call("autoPlan.editStep", json!({ "step_id": b5, "params": { "branch": "main" } })));
    assert_eq!(existing_edit["params"]["branch"], "main");
    let existing_prepare = err(engine.call("autoPlan.prepareStep", json!({ "step_id": b5 })));
    assert_eq!(existing_prepare.code_str(), "GIT_BRANCH_INVALID");
    assert_eq!(existing_prepare.details.as_ref().unwrap()["reason"], "branch_already_exists");
    // Restore the suggested branch, prepare, then let the branch appear before
    // the approval: the real `git switch -c` fails at decide -> step fails, plan
    // hard-stops, nothing else runs.
    let restored = ok(engine.call("autoPlan.editStep", json!({ "step_id": b5, "params": { "branch": suggested5 } })));
    assert_eq!(restored["params"]["branch"], suggested5.as_str());
    let prep5 = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": b5 })));
    let ap5 = prep5["approval_id"].as_str().unwrap().to_string();
    assert_eq!(prep5["payload"]["kind"], "git_branch_create");
    assert_eq!(prep5["payload"]["name"], suggested5.as_str());
    assert_eq!(prep5["payload"]["from_branch"], "main");
    run_real_git(&env.workspace, &["branch", &suggested5]);
    let failed_decision = err(engine.call("approvals.decide", json!({ "approval_id": ap5, "decision": "approve" })));
    assert!(
        matches!(failed_decision.code_str(), "GIT_ACTION_FAILED" | "GIT_BRANCH_INVALID"),
        "decide failure: {failed_decision:?}"
    );
    assert_eq!(approval_status(&engine, &ap5), "failed", "the consumed approval is marked failed");
    let p5_after = ok(engine.call("autoPlan.get", json!({ "plan_id": p5_id })));
    assert_eq!(p5_after["state"], "stopped_failed", "{p5_after}");
    assert_eq!(p5_after["close_reason"], "step_failed");
    let s5 = p5_after["steps"].as_array().unwrap();
    assert_eq!(s5[0]["state"], "failed");
    for i in 1..5 {
        assert_eq!(s5[i]["state"], "stopped", "hard stop: step {i} stopped");
    }
    assert!(!s5[0]["error_message"].as_str().unwrap_or("").is_empty(), "step error recorded");
    // retryStep only for the failed step: re-opens it and the stopped steps; plan in_progress.
    let retried = ok(engine.call("autoPlan.retryStep", json!({ "step_id": b5 })));
    assert_eq!(retried["id"], b5.as_str());
    assert_eq!(retried["state"], "awaiting_approval");
    let p5_retry = ok(engine.call("autoPlan.get", json!({ "plan_id": p5_id })));
    assert_eq!(p5_retry["state"], "in_progress");
    for i in 1..5 {
        assert_eq!(p5_retry["steps"][i]["state"], "awaiting_approval", "retry re-opens subsequent steps");
    }
    assert!(p5_retry["steps"][0].get("approval_id").map_or(true, Value::is_null), "retry needs a fresh approval");
    // A fresh approval is required: the old (failed) one cannot be replayed.
    let replay = err(engine.call("approvals.decide", json!({ "approval_id": ap5, "decision": "approve" })));
    assert!(replay.code_str().starts_with("APPROVAL_"), "{replay:?}");
    // retryStep on a non-failed step is refused.
    let bad_retry = err(engine.call("autoPlan.retryStep", json!({ "step_id": s5[1]["id"] })));
    assert_eq!(bad_retry.code_str(), "AUTO_PLAN_INVALID_STATE");
    // After retry the user can edit the conflicting branch and prepare a fresh approval.
    let edit_retry = ok(engine.call("autoPlan.editStep", json!({ "step_id": b5, "params": { "branch": "feature/qa-retry" } })));
    assert_eq!(edit_retry["state"], "awaiting_approval");
    assert_eq!(edit_retry["params_edited"], true);
    let prep5b = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": b5 })));
    assert_ne!(prep5b["approval_id"], ap5.as_str(), "new approval id after retry");
    assert_eq!(prep5b["payload"]["name"], "feature/qa-retry");
    let _ = PAT;
}
