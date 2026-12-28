//! #23 core integration tests: deterministic "auto select" plan
//! (`autoPlan.*`) - generation, edits, step approvals, hard stop, retry,
//! reject/close/supersede, `ci_watch` and the report section.
//!
//! Git mechanics run against a real `git` on a throwaway temp repository;
//! `push` is intercepted by `HybridGitRunner`; GitHub calls go through the
//! scripted `FakeGitHubTransport`.

mod support;

use duyarga_contract::vocab::{Confidence, Origin, Severity, WorkspaceKind};
use duyarga_core::Engine;
use duyarga_store::repos::{
    approvals as approvals_repo, auto_plan as auto_plan_repo, findings as findings_repo,
    fixes as fixes_repo, git as git_repo, sessions as sessions_repo,
};
use duyarga_store::rows::{NewFindingRow, NewFixRow, WorkspaceRow};
use serde_json::{json, Value};
use std::sync::Arc;
use support::*;

const NOW: &str = "2026-12-28T10:00:00.000Z";
const PAT: &str = "github_pat_11TESTTOKEN_abcdefghijklmnopqrstuvwxyz012345";

fn register_workspace(env: &TestEnv) -> String {
    let db = env.db();
    let conn = db.conn();
    if duyarga_store::repos::workspaces::get(&conn, "ws-1").unwrap().is_none() {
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
    }
    duyarga_store::repos::settings::set(&conn, "internal.active_workspace_id", &json!("ws-1"), NOW).unwrap();
    "ws-1".to_string()
}

fn setup_repo(name: &str) -> (TestEnv, Arc<Engine>) {
    let env = TestEnv::new(name, None);
    init_git_repo(&env.workspace);
    std::fs::write(env.workspace.join("App.cs"), "class App {}\n").unwrap();
    real_git_commit_all(&env.workspace, "initial");
    register_workspace(&env);
    let engine = env.reopen_with_hybrid_git();
    grant_privacy(&engine);
    ok(engine.call(
        "settings.set",
        json!({ "key": "auto_select_enabled", "value": true }),
    ));
    (env, engine)
}

fn dirty_tree(env: &TestEnv) {
    std::fs::write(env.workspace.join("App.cs"), "class App { int x; }\n").unwrap();
    std::fs::write(env.workspace.join("Yeni.cs"), "class Yeni {}\n").unwrap();
}

fn add_github_remote(env: &TestEnv) {
    run_real_git(&env.workspace, &["remote", "add", "origin", "https://github.com/acme/app.git"]);
}

fn connect_pat(env: &TestEnv, engine: &Engine) {
    env.forge_transport.push_json(200, json!({ "login": "octo" }));
    ok(engine.call("git.auth.setPat", json!({ "token": PAT })));
}

/// Simulates the remote-tracking ref that a real push would create (the push
/// itself is intercepted by HybridGitRunner).
fn simulate_remote_branch(env: &TestEnv, branch: &str) {
    let head = run_real_git(&env.workspace, &["rev-parse", "HEAD"]);
    run_real_git(&env.workspace, &["update-ref", &format!("refs/remotes/origin/{branch}"), &head]);
}

fn repo_json(default_branch: &str) -> Value {
    json!({ "default_branch": default_branch, "permissions": { "push": true } })
}

fn step<'a>(plan: &'a Value, kind: &str) -> &'a Value {
    plan["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == kind)
        .unwrap_or_else(|| panic!("step {kind} missing"))
}

fn approve_step(_env: &TestEnv, engine: &Engine, step_id: &str) -> Value {
    let prepared = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": step_id })));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ))
}

// ---------------------------------------------------------------------------
// Generation
// ---------------------------------------------------------------------------

#[test]
fn generate_requires_auto_select_and_clean_tree_skips_all_steps() {
    let (env, engine) = setup_repo("plan-modes");
    ok(engine.call(
        "settings.set",
        json!({ "key": "auto_select_enabled", "value": false }),
    ));
    let e = err(engine.call("autoPlan.generate", json!({})));
    assert_eq!(e.code_str(), "AUTO_SELECT_DISABLED");
    assert_eq!(e.details.unwrap()["setting"], "auto_select_enabled");
    assert_eq!(auto_plan_repo::plans_for_workspace(&env.db().conn(), "ws-1").unwrap().len(), 0);

    // Turn the mode on with a clean tree on main: every step is skipped.
    ok(engine.call(
        "settings.set",
        json!({ "key": "auto_select_enabled", "value": true }),
    ));
    let plan = ok(engine.call("autoPlan.generate", json!({})));
    assert_eq!(plan["state"], "completed");
    assert_eq!(plan["close_reason"], "nothing_to_do");
    assert_eq!(plan["workspace_id"], "ws-1");
    assert_eq!(plan["base_head_sha"], run_real_git(&env.workspace, &["rev-parse", "HEAD"]));
    let steps = plan["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 5);
    let kinds: Vec<&str> = steps.iter().map(|s| s["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, vec!["branch_create", "commit", "push", "pr_create", "ci_watch"]);
    for s in steps {
        assert_eq!(s["state"], "skipped", "{s}");
        assert_eq!(s["params"]["reason"], "working_tree_clean");
    }
    assert!(step(&plan, "branch_create").get("approval_id").is_none());
    // Nothing created as an approval or approval-pending.
    let listed = ok(engine.call(
        "approvals.list",
        json!({ "session_id": plan["session_id"] }),
    ));
    assert_eq!(listed["total"], 0);
}

#[test]
fn generate_with_changes_suggests_branch_message_and_uses_verified_fix() {
    let (env, engine) = setup_repo("plan-suggest");
    dirty_tree(&env);
    // Seed an active session with a verified fix (finding + applied/verified fix).
    let session_id = "sess-fix";
    {
        let db = env.db();
        let conn = db.conn();
        sessions_repo::insert(
            &conn,
            &sessions_repo::NewSession {
                id: session_id,
                workspace_id: "ws-1",
                title: "Test oturumu",
                started_at: NOW,
                app_version: "0.1.0",
                kb_snapshot_version: None,
                rule_pack_versions_json: None,
            },
        )
        .unwrap();
        findings_repo::insert_active(
            &conn,
            &[NewFindingRow {
                id: "f-1".into(),
                session_id: session_id.into(),
                workspace_id: "ws-1".into(),
                origin: Origin::Code,
                rule_id: Some("DUY-CS-001".into()),
                rule_pack_version: None,
                title: "Zararlı HTML çıktısı".into(),
                description: "d".into(),
                why: None,
                fix_guidance_json: None,
                cwe_id: Some("CWE-79".into()),
                cwe_title: None,
                category: None,
                severity: Severity::High,
                severity_source: None,
                confidence: Some(Confidence::High),
                file_path: Some("App.cs".into()),
                start_line: Some(1),
                end_line: Some(1),
                location_json: json!({ "file_path": "App.cs", "start_line": 1 }).to_string(),
                snippet_masked: None,
                snippet_sha256: None,
                dependency_json: None,
                fingerprint: "fp-1".into(),
                scan_id: String::new(),
                supersedes_finding_id: None,
            }],
            NOW,
        )
        .unwrap();
        fixes_repo::insert(
            &conn,
            &NewFixRow {
                id: "fix-1",
                session_id,
                finding_id: Some("f-1"),
                test_result_id: None,
                update_id: None,
                origin: "ai_solve",
                ai_call_id: None,
                state: "applied",
                base_manifest_json: "[]",
                files_json: "[]",
                diff_json: "{}",
                summary_added: 1,
                summary_removed: 1,
                guard_result: "ok",
                touches_tests: false,
                test_expectation_changed: false,
                created_at: NOW,
                root_cause: None,
            },
        )
        .unwrap();
        fixes_repo::set_rescan_outcome(&conn, "fix-1", "verified").unwrap();
    }
    let plan = ok(engine.call("autoPlan.generate", json!({})));
    assert_eq!(plan["state"], "proposed");
    assert_eq!(plan["session_id"], session_id, "latest active session is used");
    assert_eq!(plan["base_head_sha"], run_real_git(&env.workspace, &["rev-parse", "HEAD"]));

    let branch = step(&plan, "branch_create");
    assert_eq!(branch["state"], "awaiting_approval");
    assert_eq!(branch["params"]["branch"], "duzeltme/duy-cs-001-zararli-html-ciktisi");

    let commit = step(&plan, "commit");
    assert_eq!(commit["state"], "awaiting_approval");
    assert_eq!(commit["params"]["message"], "fix(guvenlik): Zararlı HTML çıktısı (CWE-79)");
    assert_eq!(commit["params"]["files"], json!(["App.cs", "Yeni.cs"]));

    let push = step(&plan, "push");
    assert_eq!(push["state"], "awaiting_approval");
    assert_eq!(push["params"]["branch"], "duzeltme/duy-cs-001-zararli-html-ciktisi");
    assert_eq!(push["params"]["remote"], "origin");

    let pr = step(&plan, "pr_create");
    assert_eq!(pr["state"], "awaiting_approval");
    assert_eq!(pr["params"]["title"], "fix(guvenlik): Zararlı HTML çıktısı (CWE-79)");
    assert_eq!(pr["params"]["include_evidence"], true);
    assert_eq!(pr["params"]["base"], "main");
    assert!(pr["params"]["body"].as_str().unwrap().contains("## Değişiklikler"));
    assert!(pr["params"]["body"].as_str().unwrap().contains("`App.cs`"));

    let watch = step(&plan, "ci_watch");
    assert_eq!(watch["state"], "awaiting_approval");
    assert!(watch.get("approval_id").is_none());

    // git.status suggests the same message from the verified fix.
    let status = ok(engine.call("git.status", json!({ "workspace_id": "ws-1" })));
    assert_eq!(status["suggested_commit_message"], "fix(guvenlik): Zararlı HTML çıktısı (CWE-79)");
    assert_eq!(status["auto_select_enabled"], true);
}

#[test]
fn generate_with_changes_on_feature_branch_skips_branch_create() {
    let (env, engine) = setup_repo("plan-feature");
    run_real_git(&env.workspace, &["switch", "-q", "-c", "feature/mevcut"]);
    dirty_tree(&env);
    let plan = ok(engine.call("autoPlan.generate", json!({})));
    assert_eq!(plan["state"], "proposed");
    let branch = step(&plan, "branch_create");
    assert_eq!(branch["state"], "skipped");
    assert_eq!(branch["params"]["reason"], "already_on_feature_branch");
    let commit = step(&plan, "commit");
    assert_eq!(commit["state"], "awaiting_approval");
    assert_eq!(commit["params"]["message"], "chore: Duyarga değişiklikleri");
    let push = step(&plan, "push");
    assert_eq!(push["state"], "awaiting_approval");
    assert_eq!(push["params"]["branch"], "feature/mevcut");
    assert_eq!(step(&plan, "pr_create")["state"], "awaiting_approval");
    assert_eq!(step(&plan, "ci_watch")["state"], "awaiting_approval");
}

// ---------------------------------------------------------------------------
// Happy path: edit -> prepare -> approve each step -> PR -> ci_watch -> report
// ---------------------------------------------------------------------------

#[test]
fn edit_prepare_decide_flow_runs_steps_auto_ci_watch_and_writes_the_report() {
    let (env, engine) = setup_repo("plan-flow");
    add_github_remote(&env);
    connect_pat(&env, &engine);
    dirty_tree(&env);
    env.sink.clear();

    let plan = ok(engine.call("autoPlan.generate", json!({})));
    let plan_id = plan["id"].as_str().unwrap().to_string();
    let session_id = plan["session_id"].as_str().unwrap().to_string();
    // No step runs without approval: zero git actions and no approvals yet.
    assert_eq!(
        git_repo::list_git_actions_for_session(&env.db().conn(), &session_id).unwrap().len(),
        0
    );
    let branch_step = step(&plan, "branch_create")["id"].as_str().unwrap().to_string();
    let commit_step = step(&plan, "commit")["id"].as_str().unwrap().to_string();
    let push_step = step(&plan, "push")["id"].as_str().unwrap().to_string();
    let pr_step = step(&plan, "pr_create")["id"].as_str().unwrap().to_string();
    let watch_step = step(&plan, "ci_watch")["id"].as_str().unwrap().to_string();

    // editStep(commit): change the message; state stays awaiting_approval, params_edited=1.
    let edited = ok(engine.call(
        "autoPlan.editStep",
        json!({ "step_id": commit_step, "params": { "message": "fix: düzenlenmiş mesaj" } }),
    ));
    assert_eq!(edited["params_edited"], true);
    assert_eq!(edited["state"], "awaiting_approval");
    assert_eq!(edited["params"]["message"], "fix: düzenlenmiş mesaj");
    // Editing a field that does not belong to the step kind is rejected.
    let e = err(engine.call(
        "autoPlan.editStep",
        json!({ "step_id": commit_step, "params": { "branch": "x/y" } }),
    ));
    assert_eq!(e.code_str(), "INVALID_PARAMS");
    let e = err(engine.call(
        "autoPlan.editStep",
        json!({ "step_id": commit_step, "params": {} }),
    ));
    assert_eq!(e.code_str(), "INVALID_PARAMS");
    // editStep(push) branch name is validated.
    let e = err(engine.call(
        "autoPlan.editStep",
        json!({ "step_id": push_step, "params": { "branch": "-bad" } }),
    ));
    assert_eq!(e.code_str(), "GIT_BRANCH_INVALID");

    // Steps cannot be prepared out of order.
    let e = err(engine.call("autoPlan.prepareStep", json!({ "step_id": commit_step })));
    assert_eq!(e.code_str(), "AUTO_PLAN_INVALID_STATE");
    assert_eq!(e.details.unwrap()["reason"], "previous_step_not_succeeded");
    // ci_watch never needs (or accepts) an approval.
    let e = err(engine.call("autoPlan.prepareStep", json!({ "step_id": watch_step })));
    assert_eq!(e.code_str(), "AUTO_PLAN_INVALID_STATE");
    assert_eq!(e.details.unwrap()["reason"], "ci_watch_needs_no_approval");

    // --- Step 1: branch_create -------------------------------------------
    let prepared = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": branch_step })));
    assert_eq!(prepared["kind"], "branch_create");
    assert_eq!(prepared["plan_id"], plan_id);
    assert_eq!(prepared["step_id"], branch_step);
    let first_approval = prepared["approval_id"].as_str().unwrap().to_string();
    // prepareStep created a pending approval with the full E-36 payload.
    let approval = ok(engine.call("approvals.get", json!({ "approval_id": first_approval })));
    assert_eq!(approval["kind"], "git_branch_create");
    assert_eq!(approval["subject_type"], "auto_plan_step");
    assert_eq!(approval["subject_id"], branch_step);
    assert_eq!(approval["payload"]["name"], prepared["payload"]["name"]);
    assert!(approval["payload"]["statements"].as_array().unwrap().len() >= 2);

    // editStep after prepareStep invalidates the pending approval and clears approval_id.
    let edited = ok(engine.call(
        "autoPlan.editStep",
        json!({ "step_id": branch_step, "params": { "branch": "feature/planlanan" } }),
    ));
    assert_eq!(edited["params"]["branch"], "feature/planlanan");
    assert!(edited.get("approval_id").is_none());
    assert_eq!(
        approvals_repo::get(&env.db().conn(), &first_approval).unwrap().unwrap().status,
        "invalidated"
    );
    let e = err(engine.call(
        "approvals.decide",
        json!({ "approval_id": first_approval, "decision": "approve" }),
    ));
    assert_eq!(e.code_str(), "APPROVAL_ALREADY_DECIDED");

    env.sink.clear();
    let decided = approve_step(&env, &engine, &branch_step);
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["plan_id"], plan_id);
    assert_eq!(decided["step_id"], branch_step);
    let branch_action = decided["git_action_id"].as_str().unwrap().to_string();
    assert_eq!(
        run_real_git(&env.workspace, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "feature/planlanan"
    );
    let after_branch = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(after_branch["state"], "in_progress");
    assert_eq!(step(&after_branch, "branch_create")["state"], "succeeded");
    assert_eq!(step(&after_branch, "branch_create")["git_action_id"], branch_action);
    assert!(env.sink.payloads("evt.autoPlan.updated").iter().any(|p| p["plan_id"] == plan_id));

    // --- Step 2: commit ---------------------------------------------------
    let decided = approve_step(&env, &engine, &commit_step);
    let commit_sha = decided["commit_sha"].as_str().unwrap().to_string();
    assert_eq!(commit_sha, run_real_git(&env.workspace, &["rev-parse", "HEAD"]));
    let after_commit = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(step(&after_commit, "commit")["state"], "succeeded");
    assert!(!step(&after_commit, "commit")["result_summary"].as_str().unwrap().is_empty());
    // The edited message was used (not the generated one).
    assert_eq!(
        run_real_git(&env.workspace, &["log", "-1", "--format=%s"]),
        "fix: düzenlenmiş mesaj"
    );

    // --- Step 3: push -----------------------------------------------------
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let prepared = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": push_step })));
    assert_eq!(prepared["kind"], "push");
    assert_eq!(prepared["payload"]["branch"], "feature/planlanan");
    assert_eq!(prepared["payload"]["commit_sha"], commit_sha);
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let decided = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["step_id"], push_step);
    assert_eq!(decided["commit_sha"], commit_sha);
    assert_eq!(env.hybrid_git.push_requests().len(), 1);
    let pushes = env.hybrid_git.push_requests();
    let pushed_branch = pushes[0].args.iter().find(|a| a.starts_with("refs/heads/")).cloned().unwrap();
    assert!(pushed_branch.contains("feature/planlanan"), "push follows the edited branch_create step: {pushed_branch}");
    simulate_remote_branch(&env, "feature/planlanan");
    let after_push = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(step(&after_push, "push")["state"], "succeeded");

    // --- Step 4: pr_create (+ automatic ci_watch) -------------------------
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(200, json!([]));
    let prepared = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": pr_step })));
    assert_eq!(prepared["kind"], "pr_create");
    assert_eq!(prepared["payload"]["title"], "fix: düzenlenmiş mesaj");
    assert_eq!(prepared["payload"]["head"], "feature/planlanan");
    assert_eq!(prepared["payload"]["base"], "main");
    assert!(prepared["payload"]["body"].as_str().unwrap().contains("## Kanıt Raporu (Markdown)"));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    // decide: existing-PR check -> create -> ci_watch poll (pending).
    env.forge_transport.push_json(200, json!([]));
    env.forge_transport.push_json(
        201,
        json!({ "number": 11, "html_url": "https://github.com/acme/app/pull/11", "head": { "sha": commit_sha } }),
    );
    env.forge_transport.push_json(
        200,
        json!({ "total_count": 1, "check_runs": [
            { "name": "build", "status": "in_progress", "conclusion": null, "details_url": "u1", "output": { "summary": "" } }
        ] }),
    );
    env.sink.clear();
    let decided = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["pr_number"], 11);
    assert_eq!(decided["pr_url"], "https://github.com/acme/app/pull/11");
    let pr_id = decided["pr_id"].as_str().unwrap().to_string();
    let after_pr = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(step(&after_pr, "pr_create")["state"], "succeeded");
    // ci_watch started automatically without an approval: running while CI is pending.
    let watch = step(&after_pr, "ci_watch");
    assert_eq!(watch["state"], "running");
    assert_eq!(watch["params"]["pr_id"], pr_id);
    assert!(watch.get("approval_id").is_none());
    assert_eq!(after_pr["state"], "in_progress");
    assert!(env.sink.payloads("evt.ci.updated").iter().any(|p| p["pr_id"] == pr_id && p["last_ci_status"] == "pending"));
    assert!(env.sink.payloads("evt.git.updated").iter().any(|p| p["workspace_id"] == "ws-1"));

    // refreshCi: CI passes -> ci_watch succeeded -> plan completed.
    env.forge_transport.push_json(
        200,
        json!({ "total_count": 1, "check_runs": [
            { "name": "build", "status": "completed", "conclusion": "success", "details_url": "u1", "output": { "summary": "ok" } }
        ] }),
    );
    let pr = ok(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(pr["last_ci_status"], "passed");
    let done = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(done["state"], "completed");
    assert_eq!(step(&done, "ci_watch")["state"], "succeeded");
    assert_eq!(step(&done, "branch_create")["params_edited"], true);
    assert_eq!(step(&done, "commit")["state"], "succeeded");

    // All four actions are recorded in order and shown in the report section.
    let db = env.db();
    let actions = git_repo::list_git_actions_for_session(&db.conn(), &session_id).unwrap();
    let kinds: Vec<&str> = actions.iter().map(|a| a.kind.as_str()).collect();
    assert_eq!(kinds, vec!["branch_create", "commit", "push", "pr_create"]);
    assert!(actions.iter().all(|a| a.status == "succeeded"));
    let preview = ok(engine.call("reports.preview", json!({ "session_id": session_id })));
    let content = &preview["content"];
    let included: Vec<&str> = content["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(included.contains(&"git_ci"));
    let section = content["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "git_ci")
        .unwrap();
    assert_eq!(section["title"], "Git/CI eylemleri");
    let tables = section["tables"].as_array().unwrap();
    let action_table = tables.iter().find(|t| t["title"] == "Git eylemleri").unwrap();
    assert_eq!(action_table["rows"].as_array().unwrap().len(), 4);
    assert!(action_table.to_string().contains(&commit_sha));
    let pr_table = tables.iter().find(|t| t["title"] == "Pull request ve CI").unwrap();
    assert!(pr_table.to_string().contains("https://github.com/acme/app/pull/11"));
    assert!(pr_table.to_string().contains("geçti"));
    let plan_table = tables
        .iter()
        .find(|t| t["title"] == "Otomatik seçim planı adımları")
        .unwrap();
    assert_eq!(plan_table["rows"].as_array().unwrap().len(), 5);
    let markdown = ok(engine.call(
        "reports.export",
        json!({
            "session_id": session_id,
            "format": "markdown",
            "target_path": env.root.join("report.md").to_string_lossy(),
            "overwrite": true
        }),
    ));
    assert!(markdown["bytes"].as_u64().unwrap() > 0);
    let text = std::fs::read_to_string(env.root.join("report.md")).unwrap();
    assert!(text.contains("Git/CI eylemleri"));
    assert!(text.contains("Pull request ve CI"));
    assert!(text.contains(&commit_sha));
    assert!(!data_dir_contains(&env.data_dir, PAT));
}

// ---------------------------------------------------------------------------
// Hard stop + retry
// ---------------------------------------------------------------------------

#[test]
fn failed_step_stops_plan_and_retry_requires_new_approval() {
    let (env, engine) = setup_repo("plan-fail");
    dirty_tree(&env);
    let plan = ok(engine.call("autoPlan.generate", json!({})));
    let plan_id = plan["id"].as_str().unwrap().to_string();
    let branch_step = step(&plan, "branch_create")["id"].as_str().unwrap().to_string();
    let commit_step = step(&plan, "commit")["id"].as_str().unwrap().to_string();
    let push_step = step(&plan, "push")["id"].as_str().unwrap().to_string();

    // Branch step succeeds.
    let decided = approve_step(&env, &engine, &branch_step);
    assert_eq!(decided["approval"]["status"], "executed");

    // Failing pre-commit hook: the commit step fails.
    let hooks = env.workspace.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook_path = hooks.join("pre-commit");
    std::fs::write(&hook_path, "#!/bin/sh\necho 'hook reddetti' >&2\nexit 1\n").unwrap();
    let prepared = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": commit_step })));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let e = err(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(e.code_str(), "GIT_COMMIT_FAILED");

    let stopped = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(stopped["state"], "stopped_failed");
    assert_eq!(stopped["close_reason"], "step_failed");
    let commit = step(&stopped, "commit");
    assert_eq!(commit["state"], "failed");
    assert!(commit["error_message"].as_str().unwrap().contains("GIT_COMMIT_FAILED"));
    assert!(commit.get("git_action_id").is_some());
    for kind in ["push", "pr_create", "ci_watch"] {
        assert_eq!(step(&stopped, kind)["state"], "stopped", "{kind}");
        assert!(step(&stopped, kind).get("approval_id").is_none());
    }
    assert_eq!(
        approvals_repo::get(&env.db().conn(), &approval_id).unwrap().unwrap().status,
        "failed"
    );

    // Stopped steps cannot be prepared; retry only applies to the failed step.
    let e = err(engine.call("autoPlan.prepareStep", json!({ "step_id": push_step })));
    assert_eq!(e.code_str(), "AUTO_PLAN_INVALID_STATE");
    let e = err(engine.call("autoPlan.retryStep", json!({ "step_id": push_step })));
    assert_eq!(e.code_str(), "AUTO_PLAN_INVALID_STATE");

    let retried = ok(engine.call("autoPlan.retryStep", json!({ "step_id": commit_step })));
    assert_eq!(retried["state"], "awaiting_approval");
    assert!(retried.get("error_message").is_none());
    assert!(retried.get("git_action_id").is_none());
    let rearmed = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(rearmed["state"], "in_progress");
    for kind in ["push", "pr_create", "ci_watch"] {
        assert_eq!(step(&rearmed, kind)["state"], "awaiting_approval", "{kind}");
    }
    // Retrying again is invalid: the step is no longer failed.
    let e = err(engine.call("autoPlan.retryStep", json!({ "step_id": commit_step })));
    assert_eq!(e.code_str(), "AUTO_PLAN_INVALID_STATE");

    // Fix the hook and retry through a fresh approval: commit succeeds now.
    std::fs::remove_file(&hook_path).unwrap();
    let decided = approve_step(&env, &engine, &commit_step);
    assert_eq!(decided["approval"]["status"], "executed");
    let after = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(step(&after, "commit")["state"], "succeeded");
    assert_eq!(after["state"], "in_progress");
    // Two git actions for the commit step: one failed, one succeeded.
    let actions = git_repo::list_git_actions_for_session(&env.db().conn(), after["session_id"].as_str().unwrap()).unwrap();
    let commit_actions: Vec<&str> = actions
        .iter()
        .filter(|a| a.kind == "commit")
        .map(|a| a.status.as_str())
        .collect();
    assert_eq!(commit_actions, vec!["failed", "succeeded"]);
}

// ---------------------------------------------------------------------------
// Reject / rejectAll / close / cancel / supersede
// ---------------------------------------------------------------------------

#[test]
fn reject_step_reject_all_close_cancel_and_supersede() {
    let (env, engine) = setup_repo("plan-reject");
    dirty_tree(&env);

    // 1) Rejecting a step's approval: step rejected, later steps stopped, plan closed.
    let plan = ok(engine.call("autoPlan.generate", json!({})));
    let plan_id = plan["id"].as_str().unwrap().to_string();
    let branch_step = step(&plan, "branch_create")["id"].as_str().unwrap().to_string();
    let prepared = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": branch_step })));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    let rejected = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "reject" }),
    ));
    assert_eq!(rejected["approval"]["status"], "rejected");
    assert_eq!(rejected["plan_id"], plan_id);
    assert_eq!(rejected["step_id"], branch_step);
    let closed = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(closed["state"], "closed");
    assert_eq!(closed["close_reason"], "step_rejected");
    assert_eq!(step(&closed, "branch_create")["state"], "rejected");
    for kind in ["commit", "push", "pr_create", "ci_watch"] {
        assert_eq!(step(&closed, kind)["state"], "stopped", "{kind}");
    }
    // A closed plan cannot be prepared or edited.
    let e = err(engine.call("autoPlan.prepareStep", json!({ "step_id": branch_step })));
    assert_eq!(e.code_str(), "AUTO_PLAN_INVALID_STATE");
    assert_eq!(run_real_git(&env.workspace, &["rev-parse", "--abbrev-ref", "HEAD"]), "main");
    assert!(env.hybrid_git.push_requests().is_empty());

    // 2) rejectAll: awaiting steps rejected, pending approval invalidated, plan rejected.
    let plan2 = ok(engine.call("autoPlan.generate", json!({})));
    assert_ne!(plan2["id"], plan_id);
    let plan2_id = plan2["id"].as_str().unwrap().to_string();
    let b2 = step(&plan2, "branch_create")["id"].as_str().unwrap().to_string();
    let pending = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": b2 })));
    let pending_id = pending["approval_id"].as_str().unwrap().to_string();
    let rejected_all = ok(engine.call("autoPlan.rejectAll", json!({ "plan_id": plan2_id })));
    assert_eq!(rejected_all["state"], "rejected");
    assert_eq!(rejected_all["close_reason"], "rejected_all");
    for s in rejected_all["steps"].as_array().unwrap() {
        assert_eq!(s["state"], "rejected", "{s}");
    }
    assert_eq!(
        approvals_repo::get(&env.db().conn(), &pending_id).unwrap().unwrap().status,
        "invalidated"
    );
    // get still returns the rejected plan; a rejected plan never runs again.
    let fetched = ok(engine.call("autoPlan.get", json!({ "plan_id": plan2_id })));
    assert_eq!(fetched["state"], "rejected");
    let e = err(engine.call(
        "approvals.decide",
        json!({ "approval_id": pending_id, "decision": "approve" }),
    ));
    assert_eq!(e.code_str(), "APPROVAL_ALREADY_DECIDED");
    let e = err(engine.call("autoPlan.prepareStep", json!({ "step_id": b2 })));
    assert_eq!(e.code_str(), "AUTO_PLAN_INVALID_STATE");
    let e = err(engine.call("autoPlan.rejectAll", json!({ "plan_id": plan2_id })));
    assert_eq!(e.code_str(), "AUTO_PLAN_INVALID_STATE");

    // 3) Explicit generate after a rejection creates a new plan only on request.
    let plan3 = ok(engine.call("autoPlan.generate", json!({})));
    assert_eq!(plan3["state"], "proposed");
    let plan3_id = plan3["id"].as_str().unwrap().to_string();
    let b3 = step(&plan3, "branch_create")["id"].as_str().unwrap().to_string();
    let pending3 = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": b3 })));
    let pending3_id = pending3["approval_id"].as_str().unwrap().to_string();

    // 4) close: plan closed, awaiting steps stopped, pending approval invalidated.
    let closed3 = ok(engine.call("autoPlan.close", json!({ "plan_id": plan3_id })));
    assert_eq!(closed3["state"], "closed");
    assert_eq!(closed3["close_reason"], "user_closed");
    assert_eq!(step(&closed3, "branch_create")["state"], "stopped");
    assert_eq!(step(&closed3, "commit")["state"], "stopped");
    assert_eq!(
        approvals_repo::get(&env.db().conn(), &pending3_id).unwrap().unwrap().status,
        "invalidated"
    );
    let e = err(engine.call(
        "approvals.decide",
        json!({ "approval_id": pending3_id, "decision": "approve" }),
    ));
    assert_eq!(e.code_str(), "APPROVAL_ALREADY_DECIDED");
    // close is idempotent on an already closed plan.
    let closed_again = ok(engine.call("autoPlan.close", json!({ "plan_id": plan3_id })));
    assert_eq!(closed_again["state"], "closed");

    // 5) cancel on a pending step approval returns the step to awaiting_approval.
    let plan4 = ok(engine.call("autoPlan.generate", json!({})));
    let plan4_id = plan4["id"].as_str().unwrap().to_string();
    let b4 = step(&plan4, "branch_create")["id"].as_str().unwrap().to_string();
    let pending4 = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": b4 })));
    let pending4_id = pending4["approval_id"].as_str().unwrap().to_string();
    ok(engine.call("approvals.cancel", json!({ "approval_id": pending4_id })));
    let after_cancel = ok(engine.call("autoPlan.get", json!({ "plan_id": plan4_id })));
    let b4_state = step(&after_cancel, "branch_create");
    assert_eq!(b4_state["state"], "awaiting_approval");
    assert!(b4_state.get("approval_id").is_none());
    // It can be prepared again.
    let again = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": b4 })));
    assert_ne!(again["approval_id"], pending4_id);

    // 6) generate supersedes an active plan of the same session.
    let plan5 = ok(engine.call("autoPlan.generate", json!({})));
    let plan5_id = plan5["id"].as_str().unwrap().to_string();
    assert_ne!(plan5_id, plan4_id);
    let old = ok(engine.call("autoPlan.get", json!({ "plan_id": plan4_id })));
    assert_eq!(old["state"], "closed");
    assert_eq!(old["close_reason"], "superseded_by_new_plan");
    let b5 = step(&plan5, "branch_create")["id"].as_str().unwrap().to_string();
    let pending5 = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": b5 })));
    let pending5_id = pending5["approval_id"].as_str().unwrap().to_string();
    let plan6 = ok(engine.call("autoPlan.generate", json!({})));
    assert_ne!(plan6["id"], plan5_id);
    assert_eq!(
        approvals_repo::get(&env.db().conn(), &pending5_id).unwrap().unwrap().status,
        "invalidated"
    );
    assert_eq!(ok(engine.call("autoPlan.get", json!({ "plan_id": plan5_id })))["state"], "closed");

    // Unknown ids are typed.
    let e = err(engine.call("autoPlan.get", json!({ "plan_id": "nope" })));
    assert_eq!(e.code_str(), "AUTO_PLAN_NOT_FOUND");
    let e = err(engine.call("autoPlan.prepareStep", json!({ "step_id": "nope" })));
    assert_eq!(e.code_str(), "AUTO_PLAN_NOT_FOUND");
}

#[test]
fn disabling_auto_select_blocks_plan_actions_but_keeps_existing_plan_readable() {
    let (env, engine) = setup_repo("plan-disabled");
    dirty_tree(&env);
    let plan = ok(engine.call("autoPlan.generate", json!({})));
    let plan_id = plan["id"].as_str().unwrap().to_string();
    let branch_step = step(&plan, "branch_create")["id"].as_str().unwrap().to_string();
    ok(engine.call(
        "settings.set",
        json!({ "key": "auto_select_enabled", "value": false }),
    ));
    // generate / editStep / prepareStep / retryStep require the mode.
    let e = err(engine.call("autoPlan.generate", json!({})));
    assert_eq!(e.code_str(), "AUTO_SELECT_DISABLED");
    let e = err(engine.call(
        "autoPlan.editStep",
        json!({ "step_id": branch_step, "params": { "branch": "feature/x" } }),
    ));
    assert_eq!(e.code_str(), "AUTO_SELECT_DISABLED");
    let e = err(engine.call("autoPlan.prepareStep", json!({ "step_id": branch_step })));
    assert_eq!(e.code_str(), "AUTO_SELECT_DISABLED");
    // The existing plan is still readable and can be dismissed without the mode.
    let fetched = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(fetched["state"], "proposed");
    let rejected = ok(engine.call("autoPlan.rejectAll", json!({ "plan_id": plan_id })));
    assert_eq!(rejected["state"], "rejected");
    // No new plan was generated while the mode is off.
    assert_eq!(auto_plan_repo::plans_for_workspace(&env.db().conn(), "ws-1").unwrap().len(), 1);
}

#[test]
fn ci_failed_on_ci_watch_stops_the_plan_with_the_failed_step() {
    let (env, engine) = setup_repo("plan-ci-fail");
    add_github_remote(&env);
    connect_pat(&env, &engine);
    dirty_tree(&env);
    let plan = ok(engine.call("autoPlan.generate", json!({})));
    let plan_id = plan["id"].as_str().unwrap().to_string();
    let branch_step = step(&plan, "branch_create")["id"].as_str().unwrap().to_string();
    let commit_step = step(&plan, "commit")["id"].as_str().unwrap().to_string();
    let push_step = step(&plan, "push")["id"].as_str().unwrap().to_string();
    let pr_step = step(&plan, "pr_create")["id"].as_str().unwrap().to_string();
    let push_branch = step(&plan, "push")["params"]["branch"].as_str().unwrap().to_string();
    approve_step(&env, &engine, &branch_step);
    approve_step(&env, &engine, &commit_step);
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    approve_step(&env, &engine, &push_step);
    simulate_remote_branch(&env, &push_branch);
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main"));
    env.forge_transport.push_json(200, json!([]));
    env.forge_transport.push_json(200, json!([]));
    env.forge_transport.push_json(201, json!({ "number": 12, "html_url": "https://github.com/acme/app/pull/12", "head": { "sha": "x" } }));
    // Initial ci_watch poll: failed check.
    env.forge_transport.push_json(
        200,
        json!({ "total_count": 1, "check_runs": [
            { "name": "test", "status": "completed", "conclusion": "failure", "details_url": "https://github.com/acme/app/runs/9", "output": { "summary": "2 test kaldı" } }
        ] }),
    );
    let decided = approve_step(&env, &engine, &pr_step);
    assert_eq!(decided["approval"]["status"], "executed");
    let after = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(after["state"], "stopped_failed");
    assert_eq!(after["close_reason"], "ci_failed");
    let watch = step(&after, "ci_watch");
    assert_eq!(watch["state"], "failed");
    assert!(watch["error_message"].as_str().unwrap().contains("CI kaldı: test"));
    assert!(watch["result_summary"].as_str().unwrap().contains("https://github.com/acme/app/runs/9"));
    assert_eq!(step(&after, "pr_create")["state"], "succeeded");
}
