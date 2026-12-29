//! QA round 11 cross-layer check (#21 + #22 + #23): replays the request
//! envelopes the UI sends (`fixtures/qa-contract/fe-r11-requests.json`,
//! consumed on the FE side by `packages/ui/src/r11-cross-layer.test.tsx`)
//! against the real Rust core with a REAL `git` on a throwaway temp repo
//! (`HybridGitRunner`: push is intercepted and never sent to any remote), a
//! scripted fake GitHub transport and the in-memory secret store. No real
//! GitHub credential, network call or push is used.
//!
//! Proves the full round-11 chain end to end:
//!  - `git.status` reports the real working-tree changes (modified + untracked),
//!    the sanitized GitHub remote, the branch and the deterministic suggestion;
//!  - PAT connect validates via `GET /user` and keeps the token in the secret
//!    store only; status/list commands work;
//!  - `git.prepareCommit/preparePush/preparePr` only create pending approvals
//!    with hash-sealed payloads (files/branch/message/remote/PR title+base,
//!    evidence summary, statements) and make no git mutation;
//!  - approving the PR creates the PR record + git action; CI refresh walks
//!    pending -> failed (step name/url/summary) -> passed and keeps the last
//!    known status on transport errors;
//!  - `autoPlan.generate/get/editStep/prepareStep` produce the 5-step plan,
//!    propagate the edited commit message to the PR title, approve the commit
//!    step through the real git (new commit sha) and drive push + PR + CI watch
//!    to a hard stop when CI fails (`stopped_failed`/`ci_failed`);
//!  - stale manual commit/push approvals fail with `APPROVAL_CONTEXT_CHANGED`
//!    after the tree/HEAD moved; a decide-time protected branch is blocked
//!    with `GITHUB_PROTECTED_BRANCH` (approval failed, action blocked);
//!  - the report (`git_ci`) lists actions, PR/CI and plan steps (masked,
//!    deterministic) and the raw token never lands in the data dir/report.

mod support;

use duyarga_contract::vocab::WorkspaceKind;
use duyarga_core::Engine;
use duyarga_store::repos::settings as settings_repo;
use duyarga_store::rows::WorkspaceRow;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use support::*;

const FIXTURE_JSON: &str = include_str!("../../../fixtures/qa-contract/fe-r11-requests.json");
const NOW: &str = "2026-12-28T10:00:00.000Z";
const PAT: &str = "github_pat_11QATESTTOKEN_abcdefghijklmnopqrstuvwxyz0123456789ABCDEF";
const REMOTE_URL: &str = "https://github.com/example/demo.git";
const PR_URL: &str = "https://github.com/example/demo/pull/42";
const AUTO_PR_URL: &str = "https://github.com/example/demo/pull/43";

const SERVICE_PATH: &str = "src/Siparis.Api/Services/OrderImportService.cs";
const CSPROJ_PATH: &str = "src/Siparis.Api/Siparis.Api.csproj";
const PACKAGE_PATH: &str = "src/Siparis.Web/package.json";
const SERVICE_ORIGINAL: &str = "namespace Siparis.Api;\npublic class OrderImportService { public int Limit() { return 1; } }\n";
const SERVICE_CHANGED: &str = "namespace Siparis.Api;\npublic class OrderImportService { public int Limit() { return 13; } }\n";
const CSPROJ_ORIGINAL: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>\n";
const CSPROJ_CHANGED: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup></Project>\n";
const PACKAGE_NEW: &str = "{\n  \"name\": \"siparis-web\",\n  \"version\": \"1.0.0\"\n}\n";
const README: &str = "# demo\n";
const FIXTURE_MESSAGE: &str = "fix(guvenlik): BinaryFormatter deserialization'ı kaldır (CWE-502)";
const EDITED_MESSAGE: &str = "fix(guvenlik): plan adimi duzenlendi (CWE-502)";

fn write_file(dir: &Path, rel: &str, content: &str) {
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn repo_json(default_branch: &str, push: bool) -> Value {
    json!({ "default_branch": default_branch, "permissions": { "push": push, "admin": false } })
}

fn head_sha(workspace: &Path) -> String {
    run_real_git(workspace, &["rev-parse", "HEAD"])
}

fn count_rows(env: &TestEnv, table: &str) -> i64 {
    let db = env.db();
    let conn = db.conn();
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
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

fn register_workspace(env: &TestEnv, id: &str) {
    let db = env.db();
    let conn = db.conn();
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
    settings_repo::set(&conn, "internal.active_workspace_id", &json!(id), NOW).unwrap();
    settings_repo::set(&conn, "auto_select_enabled", &json!(true), NOW).unwrap();
}

fn approval_json(engine: &Engine, approval_id: &str) -> Value {
    ok(engine.call("approvals.get", json!({ "approval_id": approval_id })))
}

fn approve(engine: &Engine, approval_id: &str, client_request_id: Option<&str>) -> Value {
    let mut params = json!({ "approval_id": approval_id, "decision": "approve" });
    if let Some(cid) = client_request_id {
        params["client_request_id"] = json!(cid);
    }
    ok(engine.call("approvals.decide", params))
}

fn assert_token_absent(env: &TestEnv, value: &Value, context: &str) {
    assert!(!value.to_string().contains(PAT), "token leaked in {context}: {value}");
    assert!(!data_dir_contains(&env.data_dir, PAT), "token leaked in the data dir ({context})");
}

#[test]
fn fe_round11_requests_replay_git_flow_ci_auto_plan_and_report() {
    let fixture: Value = serde_json::from_str(FIXTURE_JSON).expect("fixture is valid JSON");
    let steps = fixture["steps"].as_array().expect("steps array");
    assert_eq!(steps.len(), 12, "fixture step count");

    let env = TestEnv::new("qa-r11-cross", None);
    // ---- throwaway real git repo: main -> feature/qa-fix (pre-pushed commit) ----
    init_git_repo(&env.workspace);
    write_file(&env.workspace, SERVICE_PATH, SERVICE_ORIGINAL);
    write_file(&env.workspace, CSPROJ_PATH, CSPROJ_ORIGINAL);
    write_file(&env.workspace, "README.md", README);
    real_git_commit_all(&env.workspace, "initial");
    run_real_git(&env.workspace, &["remote", "add", "origin", REMOTE_URL]);
    run_real_git(&env.workspace, &["switch", "-q", "-c", "feature/qa-fix"]);
    write_file(&env.workspace, "README.md", "# demo (feature)\n");
    real_git_commit_all(&env.workspace, "feature base");
    let base_sha = head_sha(&env.workspace);
    // Pretend the feature branch was already pushed (remote-tracking ref only; no network).
    run_real_git(
        &env.workspace,
        &["update-ref", "refs/remotes/origin/feature/qa-fix", &base_sha],
    );
    // Working-tree changes: 2 modified (tracked) + 1 untracked.
    write_file(&env.workspace, SERVICE_PATH, SERVICE_CHANGED);
    write_file(&env.workspace, CSPROJ_PATH, CSPROJ_CHANGED);
    write_file(&env.workspace, PACKAGE_PATH, PACKAGE_NEW);
    // Ignore the build leftovers from the repo root (never part of the workspace changes).
    assert_eq!(head_sha(&env.workspace), base_sha);

    register_workspace(&env, "ws-1");
    let engine = env.reopen_with_hybrid_git();
    grant_privacy(&engine);

    // PAT connect: GET /user -> login; the token stays in the secret store only.
    env.forge_transport.push_json(200, json!({ "login": "qa-bot" }));
    let auth = ok(engine.call("git.auth.setPat", json!({ "token": PAT })));
    assert_eq!(auth["connected"], true);
    assert_eq!(auth["method"], "pat");
    assert_eq!(auth["login"], "qa-bot");
    assert_token_absent(&env, &auth, "setPat response");
    env.forge_transport.clear();

    let mut bindings: BTreeMap<String, String> = BTreeMap::new();
    bindings.insert("<WORKSPACE_ID>".into(), "ws-1".into());
    let mut seen_methods: Vec<String> = Vec::new();
    let mut manual_commit_approval = String::new();
    let mut manual_push_approval = String::new();
    let mut pr_approval = String::new();
    let mut pr_id = String::new();
    let mut plan_id = String::new();
    let mut plan_session = String::new();
    let mut commit_step_id = String::new();
    let mut auto_commit_approval = String::new();
    let edited_pr = String::new();

    for step in steps {
        let name = step["step"].as_str().expect("step name");
        let method = step["method"].as_str().expect("step method");

        // Script the fake GitHub replies / bind ids for this step.
        match name {
            "git-prepare-push" => {
                // repo info + branch protection (404 -> not protected)
                env.forge_transport.push_json(200, repo_json("main", true));
                env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
            }
            "git-prepare-pr" => {
                env.forge_transport.push_json(200, repo_json("main", true));
                env.forge_transport.push_json(200, json!([]));
            }
            "approvals-decide-git" => {
                let approval = bindings.get("<APPROVAL_ID>").expect("approval id bound").clone();
                bindings.insert("<CLIENT_REQUEST_ID>".into(), format!("git-pr-{approval}"));
                // decide: open PR list (re-check), POST /pulls
                env.forge_transport.push_json(200, json!([]));
                env.forge_transport.push_json(
                    201,
                    json!({
                        "number": 42,
                        "html_url": PR_URL,
                        "head": { "sha": base_sha }
                    }),
                );
            }
            "git-pr-refresh-ci" => {
                env.forge_transport.push_json(
                    200,
                    json!({
                        "check_runs": [
                            { "name": "build", "status": "in_progress", "conclusion": null }
                        ]
                    }),
                );
            }
            _ => {}
        }

        let params = substitute(&step["params"], &bindings);
        let result = ok(engine.call(method, params));
        for key in step["expectKeys"].as_array().expect("expectKeys") {
            let key = key.as_str().unwrap();
            assert!(result.get(key).is_some(), "step {name} ({method}) result missing `{key}`: {result}");
        }
        seen_methods.push(method.to_string());
        assert_token_absent(&env, &result, &format!("step {name} response"));

        match name {
            "git-status" => {
                assert_eq!(result["is_repo"], true);
                assert_eq!(result["workspace_id"], "ws-1");
                assert_eq!(result["branch"], "feature/qa-fix");
                assert_eq!(result["remote"]["name"], "origin");
                assert_eq!(result["remote"]["kind"], "github");
                assert_eq!(result["remote"]["owner"], "example");
                assert_eq!(result["remote"]["repo"], "demo");
                assert_eq!(result["remote"]["url_sanitized"], "https://github.com/example/demo", "sanitized remote (no .git)");
                assert_eq!(result["github_connected"], true);
                assert_eq!(result["auto_select_enabled"], true);
                assert_eq!(result["is_protected_branch"], false);
                assert!(result.get("blocked_reason").map_or(true, Value::is_null));
                let changes = result["changes"].as_array().unwrap();
                assert_eq!(changes.len(), 3, "2 modified + 1 untracked: {changes:?}");
                let by_path: BTreeMap<&str, &Value> =
                    changes.iter().map(|c| (c["path"].as_str().unwrap(), c)).collect();
                assert_eq!(by_path[SERVICE_PATH]["status"], "modified");
                assert_eq!(by_path[CSPROJ_PATH]["status"], "modified");
                assert_eq!(by_path[PACKAGE_PATH]["status"], "untracked");
                assert!(by_path[SERVICE_PATH]["added"].as_u64().unwrap() >= 1);
                assert!(by_path[SERVICE_PATH]["removed"].as_u64().unwrap() >= 1);
                assert!(result["diff_summary"]["files_changed"].as_u64().unwrap() >= 2);
                let suggested = result["suggested_commit_message"].as_str().unwrap();
                assert!(!suggested.trim().is_empty(), "deterministic suggestion");
                // Read-only: HEAD and the working tree are unchanged.
                assert_eq!(head_sha(&env.workspace), base_sha);
                assert_eq!(fs::read_to_string(env.workspace.join(SERVICE_PATH)).unwrap(), SERVICE_CHANGED);
                assert!(env.hybrid_git.push_requests().is_empty());
            }
            "git-auth-status" => {
                assert_eq!(result["connected"], true);
                assert_eq!(result["method"], "pat");
                assert_eq!(result["login"], "qa-bot");
                assert_eq!(result["app_configured"], false);
            }
            "git-prs-list" => {
                assert_eq!(result["prs"], json!([]));
            }
            "git-prepare-commit" => {
                manual_commit_approval = result["approval_id"].as_str().unwrap().to_string();
                bindings.insert("<APPROVAL_ID>".into(), manual_commit_approval.clone());
                assert_eq!(result["payload_hash"].as_str().unwrap().len(), 64);
                let payload = &result["payload"];
                assert_eq!(payload["kind"], "git_commit");
                let files: BTreeSet<&str> = payload["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
                assert_eq!(files, BTreeSet::from([SERVICE_PATH, CSPROJ_PATH, PACKAGE_PATH]));
                assert_eq!(payload["changes"].as_array().unwrap().len(), 3);
                assert_eq!(payload["branch"], "feature/qa-fix");
                assert_eq!(payload["message"], FIXTURE_MESSAGE);
                assert_eq!(payload["remote"]["name"], "origin");
                assert_eq!(payload["remote"]["kind"], "github");
                assert!(!payload["statements"].as_array().unwrap().is_empty());
                let approval = approval_json(&engine, &manual_commit_approval);
                assert_eq!(approval["kind"], "git_commit");
                assert_eq!(approval["status"], "pending");
                assert_eq!(approval["subject_type"], "workspace");
                // No commit yet; nothing was added to the index.
                assert_eq!(head_sha(&env.workspace), base_sha);
                assert!(env.hybrid_git.push_requests().is_empty());
            }
            "git-prepare-push" => {
                manual_push_approval = result["approval_id"].as_str().unwrap().to_string();
                bindings.insert("<APPROVAL_ID>".into(), manual_push_approval.clone());
                let payload = &result["payload"];
                assert_eq!(payload["kind"], "git_push");
                assert_eq!(payload["branch"], "feature/qa-fix");
                assert_eq!(payload["remote"]["name"], "origin");
                assert_eq!(payload["remote"]["kind"], "github");
                assert_eq!(payload["commit_sha"], base_sha);
                assert!(!payload["commit_subject"].as_str().unwrap().is_empty());
                assert!(!payload["statements"].as_array().unwrap().is_empty());
                assert_eq!(approval_json(&engine, &manual_push_approval)["status"], "pending");
                // preparePush asked GitHub for the repo + branch protection only.
                let reqs = env.forge_transport.requests();
                assert_eq!(reqs.len(), 2);
                assert!(reqs[0].url.ends_with("/repos/example/demo"));
                assert!(reqs[1].url.ends_with("/repos/example/demo/branches/feature%2Fqa-fix/protection") || reqs[1].url.ends_with("/branches/feature/qa-fix/protection"));
                assert!(env.hybrid_git.push_requests().is_empty(), "preparePush never pushes");
                env.forge_transport.clear();
            }
            "git-prepare-pr" => {
                pr_approval = result["approval_id"].as_str().unwrap().to_string();
                bindings.insert("<APPROVAL_ID>".into(), pr_approval.clone());
                let payload = &result["payload"];
                assert_eq!(payload["kind"], "git_pr_create");
                assert_eq!(payload["title"], FIXTURE_MESSAGE);
                assert_eq!(payload["head"], "feature/qa-fix");
                assert_eq!(payload["base"], "main");
                assert_eq!(payload["remote"]["name"], "origin");
                assert_eq!(payload["remote"]["kind"], "github");
                assert_eq!(payload["commit_sha"], base_sha);
                assert_eq!(payload["include_evidence"], true);
                let evidence = payload["evidence_summary"].as_str().expect("evidence summary");
                assert!(!evidence.trim().is_empty());
                // The PR file list is the committed diff of the head branch against the base
                // (the feature branch is one commit ahead of main: README.md).
                let pr_files: BTreeSet<&str> = payload["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
                assert_eq!(pr_files, BTreeSet::from(["README.md"]), "PR files = commits ahead of the base branch");
                assert!(!payload["statements"].as_array().unwrap().is_empty());
                assert_eq!(approval_json(&engine, &pr_approval)["status"], "pending");
                assert_eq!(approval_json(&engine, &pr_approval)["kind"], "git_pr_create");
                env.forge_transport.clear();
            }
            "approvals-decide-git" => {
                assert_eq!(result["approval"]["status"], "executed");
                assert_eq!(result["approval"]["kind"], "git_pr_create");
                assert_eq!(result["commit_sha"], base_sha);
                assert_eq!(result["pr_number"], 42);
                assert_eq!(result["pr_url"], PR_URL);
                pr_id = result["pr_id"].as_str().expect("pr_id").to_string();
                bindings.insert("<PR_ID>".into(), pr_id.clone());
                let action_id = result["git_action_id"].as_str().expect("git_action_id");
                let action = approval_json(&engine, &pr_approval)["result"].clone();
                assert_eq!(action["id"], action_id);
                assert_eq!(action["kind"], "pr_create");
                assert_eq!(action["status"], "succeeded");
                assert_eq!(action["pr_number"], 42);
                assert_eq!(action["pr_url"], PR_URL);
                // The POST /pulls request body carries the title/head/base/body.
                let post = env.forge_transport.requests().into_iter().find(|r| r.method.as_str() == "POST").expect("POST /pulls");
                assert!(post.url.ends_with("/repos/example/demo/pulls"));
                let body: Value = serde_json::from_slice(post.body.as_ref().unwrap()).unwrap();
                assert_eq!(body["title"], FIXTURE_MESSAGE);
                assert_eq!(body["head"], "feature/qa-fix");
                assert_eq!(body["base"], "main");
                assert_eq!(body["draft"], false);
                assert!(!body["body"].as_str().unwrap().is_empty());
                assert!(post.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("authorization") && v.contains(PAT)));
                let prs = ok(engine.call("git.prs.list", json!({ "workspace_id": "ws-1" })));
                let prs = prs["prs"].as_array().unwrap();
                assert_eq!(prs.len(), 1);
                assert_eq!(prs[0]["number"], 42);
                assert_eq!(prs[0]["url"], PR_URL);
                assert_eq!(prs[0]["head_branch"], "feature/qa-fix");
                assert_eq!(prs[0]["base_branch"], "main");
                assert_eq!(prs[0]["last_ci_status"], "unknown");
                env.forge_transport.clear();
            }
            "git-pr-refresh-ci" => {
                assert_eq!(result["id"], pr_id.as_str());
                assert_eq!(result["number"], 42);
                assert_eq!(result["url"], PR_URL);
                assert_eq!(result["last_ci_status"], "pending");
                assert_eq!(result["last_ci_summary"]["overall"], "pending");
                assert_eq!(result["last_ci_summary"]["checks"].as_array().unwrap().len(), 1);
                assert_token_absent(&env, &result, "refreshCi response");
            }
            "auto-plan-generate" => {
                plan_id = result["id"].as_str().unwrap().to_string();
                plan_session = result["session_id"].as_str().unwrap().to_string();
                bindings.insert("<PLAN_ID>".into(), plan_id.clone());
                assert_eq!(result["workspace_id"], "ws-1");
                assert_eq!(result["state"], "proposed");
                assert_eq!(result["base_head_sha"], base_sha);
                let psteps = result["steps"].as_array().unwrap();
                assert_eq!(psteps.len(), 5);
                assert_eq!(psteps[0]["kind"], "branch_create");
                assert_eq!(psteps[0]["state"], "skipped", "already on a feature branch: {}", psteps[0]);
                assert_eq!(psteps[0]["params"]["reason"], "already_on_feature_branch");
                assert_eq!(psteps[1]["kind"], "commit");
                assert_eq!(psteps[1]["state"], "awaiting_approval");
                let plan_files: BTreeSet<&str> = psteps[1]["params"]["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
                assert_eq!(plan_files, BTreeSet::from([SERVICE_PATH, CSPROJ_PATH, PACKAGE_PATH]));
                let plan_message = psteps[1]["params"]["message"].as_str().unwrap().to_string();
                assert!(!plan_message.trim().is_empty());
                assert_eq!(psteps[2]["kind"], "push");
                assert_eq!(psteps[2]["params"]["branch"], "feature/qa-fix");
                assert_eq!(psteps[2]["params"]["remote"], "origin");
                assert_eq!(psteps[3]["kind"], "pr_create");
                assert_eq!(psteps[3]["params"]["title"], plan_message, "PR title starts as the commit message");
                assert_eq!(psteps[3]["params"]["include_evidence"], true);
                assert_eq!(psteps[4]["kind"], "ci_watch");
                commit_step_id = psteps[1]["id"].as_str().unwrap().to_string();
                bindings.insert("<STEP_ID>".into(), commit_step_id.clone());
                // Generating a plan runs nothing: no approval row, no git action.
                assert_eq!(count_rows(&env, "approvals"), 3, "only the three manual prepares");
                assert_eq!(count_rows(&env, "git_actions"), 1, "only the manual PR action");
                assert!(env.hybrid_git.push_requests().is_empty());
            }
            "auto-plan-get" => {
                assert_eq!(result["id"], plan_id.as_str());
                assert_eq!(result["state"], "proposed");
                assert_eq!(result["steps"].as_array().unwrap().len(), 5);
            }
            "auto-plan-edit-step" => {
                assert_eq!(result["id"], commit_step_id.as_str());
                assert_eq!(result["kind"], "commit");
                assert_eq!(result["params_edited"], true);
                assert_eq!(result["state"], "awaiting_approval");
                assert_eq!(result["params"]["message"], EDITED_MESSAGE);
                assert_eq!(result["params"]["files"].as_array().unwrap().len(), 3);
                let plan = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
                let psteps = plan["steps"].as_array().unwrap();
                assert_eq!(psteps[3]["params"]["title"], EDITED_MESSAGE, "edited commit message propagates to the PR title");
            }
            "auto-plan-prepare-step" => {
                auto_commit_approval = result["approval_id"].as_str().unwrap().to_string();
                assert_eq!(result["step_id"], commit_step_id.as_str());
                assert_eq!(result["plan_id"], plan_id.as_str());
                assert_eq!(result["kind"], "commit", "step kind");
                assert_eq!(result["payload_hash"].as_str().unwrap().len(), 64);
                let payload = &result["payload"];
                assert_eq!(payload["kind"], "git_commit");
                assert_eq!(payload["message"], EDITED_MESSAGE);
                assert_eq!(payload["branch"], "feature/qa-fix");
                assert_eq!(payload["files"].as_array().unwrap().len(), 3);
                let approval = approval_json(&engine, &auto_commit_approval);
                assert_eq!(approval["kind"], "git_commit");
                assert_eq!(approval["status"], "pending");
                assert_eq!(approval["subject_type"], "auto_plan_step");
                assert_eq!(approval["subject_id"], commit_step_id.as_str());
            }
            other => panic!("unhandled fixture step {other}"),
        }

        if let Some(v) = result.get("approval_id").and_then(Value::as_str) {
            bindings.insert("<APPROVAL_ID>".into(), v.to_string());
        }
    }

    assert_eq!(
        seen_methods,
        vec![
            "git.status",
            "git.auth.status",
            "git.prs.list",
            "git.prepareCommit",
            "git.preparePush",
            "git.preparePr",
            "approvals.decide",
            "git.pr.refreshCi",
            "autoPlan.generate",
            "autoPlan.get",
            "autoPlan.editStep",
            "autoPlan.prepareStep",
        ]
    );
    let _ = edited_pr;

    // ---- approve the plan's commit step: real git commit, plan in_progress ----
    env.forge_transport.clear();
    let decided = approve(&engine, &auto_commit_approval, Some(&format!("auto-step-{auto_commit_approval}")));
    assert_eq!(decided["approval"]["status"], "executed");
    assert_eq!(decided["plan_id"], plan_id.as_str());
    assert_eq!(decided["step_id"], commit_step_id.as_str());
    let new_sha = decided["commit_sha"].as_str().expect("commit sha").to_string();
    assert_ne!(new_sha, base_sha);
    assert_eq!(head_sha(&env.workspace), new_sha, "the real commit moved HEAD");
    let log_out = run_real_git(&env.workspace, &["log", "-1", "--pretty=%B"]);
    assert_eq!(log_out.trim(), EDITED_MESSAGE, "commit message is exact");
    let status_out = run_real_git(&env.workspace, &["status", "--porcelain"]);
    assert!(status_out.trim().is_empty(), "the approved files were committed, tree is clean: {status_out}");
    let plan = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(plan["state"], "in_progress");
    let psteps = plan["steps"].as_array().unwrap();
    assert_eq!(psteps[1]["state"], "succeeded");
    assert_eq!(psteps[1]["approval_id"], auto_commit_approval.as_str());
    assert_eq!(psteps[1]["git_action_id"], decided["git_action_id"].as_str().unwrap());
    assert_eq!(psteps[2]["state"], "awaiting_approval");

    // ---- stale manual approvals: context changed, nothing runs ----
    let stale_commit = err(engine.call("approvals.decide", json!({ "approval_id": manual_commit_approval, "decision": "approve" })));
    assert_eq!(stale_commit.code_str(), "APPROVAL_CONTEXT_CHANGED");
    assert_eq!(approval_json(&engine, &manual_commit_approval)["status"], "invalidated");
    assert_eq!(head_sha(&env.workspace), new_sha, "no second commit");
    let repo_checks_before = env.forge_transport.count();
    let stale_push = err(engine.call("approvals.decide", json!({ "approval_id": manual_push_approval, "decision": "approve" })));
    assert_eq!(stale_push.code_str(), "APPROVAL_CONTEXT_CHANGED");
    assert_eq!(approval_json(&engine, &manual_push_approval)["status"], "invalidated");
    assert!(env.hybrid_git.push_requests().is_empty(), "no push on a stale approval");
    let _ = repo_checks_before;

    // ---- fresh manual push approval: decide re-checks repo+protection, safe argv, out-of-band token ----
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main", true));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let prepared_push = ok(engine.call("git.preparePush", json!({})));
    assert_eq!(prepared_push["payload"]["commit_sha"], new_sha.as_str());
    let push_approval = prepared_push["approval_id"].as_str().unwrap().to_string();
    env.forge_transport.push_json(200, repo_json("main", true));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let pushed = approve(&engine, &push_approval, Some(&format!("git-push-{push_approval}")));
    assert_eq!(pushed["approval"]["status"], "executed");
    assert_eq!(pushed["commit_sha"], new_sha.as_str());
    assert_eq!(pushed["approval"]["result"]["kind"], "push");
    assert_eq!(pushed["approval"]["result"]["status"], "succeeded");
    let pushes = env.hybrid_git.push_requests();
    assert_eq!(pushes.len(), 1);
    let push = &pushes[0];
    let tail: Vec<&str> = push
        .args
        .iter()
        .skip(2 + duyarga_forge::gitcli::GIT_CONFIG_FLAGS.len())
        .map(|s| s.as_str())
        .collect();
    // S2-02: push disables repo hooks with a fresh empty core.hooksPath.
    assert_eq!(tail[0], "-c");
    assert!(
        tail[1].starts_with("core.hooksPath=") && tail[1].len() > "core.hooksPath=".len(),
        "empty hooksPath override: {:?}",
        tail[1]
    );
    assert_eq!(
        &tail[2..],
        &["push", "origin", "refs/heads/feature/qa-fix:refs/heads/feature/qa-fix"],
        "explicit refspec, no force/delete/tags"
    );
    for forbidden in ["--force", "-f", "--force-with-lease", "--delete", "--tags", "--no-verify", "-A", "."] {
        assert!(!push.args.iter().any(|a| a == forbidden), "forbidden {forbidden} in argv");
    }
    assert_eq!(push.auth_token.as_deref(), Some(PAT), "token is delivered out-of-band only");
    assert!(!push.args.iter().any(|a| a.contains(PAT)), "token never in argv");
    assert!(push.env.iter().all(|(k, v)| !k.to_ascii_uppercase().contains("TOKEN") && !v.contains(PAT) && k != "GIT_ASKPASS"));
    assert_token_absent(&env, &pushed, "push decision");

    // ---- protected branch at decide time: approval failed, action blocked, no push ----
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main", true));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let prepared_protected = ok(engine.call("git.preparePush", json!({})));
    let protected_approval = prepared_protected["approval_id"].as_str().unwrap().to_string();
    env.forge_transport.push_json(200, repo_json("main", true));
    env.forge_transport.push_json(200, json!({ "url": "https://api.github.com/repos/example/demo/branches/feature/qa-fix/protection" }));
    let blocked = err(engine.call("approvals.decide", json!({ "approval_id": protected_approval, "decision": "approve" })));
    assert_eq!(blocked.code_str(), "GITHUB_PROTECTED_BRANCH");
    assert_eq!(blocked.details.as_ref().unwrap()["reason"], "protected_branch");
    let blocked_approval = approval_json(&engine, &protected_approval);
    assert_eq!(blocked_approval["status"], "failed");
    assert_eq!(blocked_approval["result"]["status"], "blocked");
    assert_eq!(blocked_approval["result"]["kind"], "push");
    assert_eq!(blocked_approval["result"]["error_code"], "GITHUB_PROTECTED_BRANCH");
    assert_eq!(env.hybrid_git.push_requests().len(), 1, "the blocked push never reached git");
    // A retry of the failed approval is refused (single use).
    let again = err(engine.call("approvals.decide", json!({ "approval_id": protected_approval, "decision": "approve" })));
    assert_eq!(again.code_str(), "APPROVAL_ALREADY_DECIDED");

    // ---- auto plan: push step -> PR step (+ automatic CI watch) ----
    env.forge_transport.clear();
    let plan = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    let psteps = plan["steps"].as_array().unwrap();
    let push_step_id = psteps[2]["id"].as_str().unwrap().to_string();
    let pr_step_id = psteps[3]["id"].as_str().unwrap().to_string();
    // prepareStep(push): repo + protection
    env.forge_transport.push_json(200, repo_json("main", true));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let push_prep = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": push_step_id })));
    assert_eq!(push_prep["kind"], "push", "step kind");
    assert_eq!(push_prep["payload"]["kind"], "git_push");
    assert_eq!(push_prep["payload"]["branch"], "feature/qa-fix");
    assert_eq!(push_prep["payload"]["commit_sha"], new_sha.as_str());
    let push_ap = push_prep["approval_id"].as_str().unwrap().to_string();
    // decide(push step): repo + protection, then the intercepted push
    env.forge_transport.push_json(200, repo_json("main", true));
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let push_decided = approve(&engine, &push_ap, Some(&format!("auto-step-{push_ap}")));
    assert_eq!(push_decided["approval"]["status"], "executed");
    assert_eq!(push_decided["step_id"], push_step_id.as_str());
    assert_eq!(push_decided["commit_sha"], new_sha.as_str());
    assert_eq!(env.hybrid_git.push_requests().len(), 2, "auto-plan push ran through the safe runner");
    // After the push the plan's PR step is next; make the remote-tracking ref match HEAD.
    run_real_git(&env.workspace, &["update-ref", "refs/remotes/origin/feature/qa-fix", &new_sha]);
    // prepareStep(pr): repo + open PRs
    env.forge_transport.clear();
    env.forge_transport.push_json(200, repo_json("main", true));
    env.forge_transport.push_json(200, json!([]));
    let pr_prep = ok(engine.call("autoPlan.prepareStep", json!({ "step_id": pr_step_id })));
    assert_eq!(pr_prep["kind"], "pr_create", "step kind");
    let pr_payload = &pr_prep["payload"];
    assert_eq!(pr_payload["kind"], "git_pr_create");
    assert_eq!(pr_payload["title"], EDITED_MESSAGE, "the edited commit message became the PR title");
    assert_eq!(pr_payload["head"], "feature/qa-fix");
    assert_eq!(pr_payload["base"], "main");
    assert_eq!(pr_payload["include_evidence"], true);
    assert!(!pr_payload["evidence_summary"].as_str().unwrap().is_empty());
    let pr_ap = pr_prep["approval_id"].as_str().unwrap().to_string();
    // decide(pr step): open PRs re-check, POST /pulls, then the automatic ci_watch poll
    env.forge_transport.push_json(200, json!([]));
    env.forge_transport.push_json(
        201,
        json!({ "number": 43, "html_url": AUTO_PR_URL, "head": { "sha": new_sha } }),
    );
    env.forge_transport.push_json(
        200,
        json!({
            "check_runs": [
                {
                    "name": "ci/test",
                    "status": "completed",
                    "conclusion": "failure",
                    "details_url": "https://github.com/example/demo/actions/runs/7",
                    "output": { "summary": "1 test kaldı" }
                },
                { "name": "ci/lint", "status": "completed", "conclusion": "success" }
            ]
        }),
    );
    let pr_decided = approve(&engine, &pr_ap, Some(&format!("auto-step-{pr_ap}")));
    assert_eq!(pr_decided["approval"]["status"], "executed");
    assert_eq!(pr_decided["pr_number"], 43);
    assert_eq!(pr_decided["pr_url"], AUTO_PR_URL);
    let plan_after = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    let psteps = plan_after["steps"].as_array().unwrap();
    assert_eq!(psteps[2]["state"], "succeeded");
    assert_eq!(psteps[3]["state"], "succeeded");
    assert_eq!(psteps[3]["git_action_id"].as_str().unwrap().len() > 0, true);
    assert_eq!(plan_after["state"], "stopped_failed", "a failed CI watch stops the plan: {plan_after}");
    assert_eq!(plan_after["close_reason"], "ci_failed");
    assert_eq!(psteps[4]["kind"], "ci_watch");
    assert_eq!(psteps[4]["state"], "failed");
    let ci_error = psteps[4]["error_message"].as_str().unwrap_or("");
    assert!(ci_error.contains("ci/test"), "failed step name in the plan error: {ci_error}");
    let summary = psteps[4]["result_summary"].as_str().unwrap_or("");
    assert!(summary.contains("ci/test") || summary.contains("actions/runs/7"), "summary: {summary}");
    // The auto-created PR record reflects the failed CI evaluation.
    let prs = ok(engine.call("git.prs.list", json!({ "workspace_id": "ws-1" })));
    let auto_pr = prs["prs"].as_array().unwrap().iter().find(|p| p["number"] == 43).expect("auto PR record").clone();
    assert_eq!(auto_pr["last_ci_status"], "failed");
    assert_eq!(auto_pr["last_ci_summary"]["failed_step_name"], "ci/test");
    assert_eq!(auto_pr["last_ci_summary"]["failed_step_url"], "https://github.com/example/demo/actions/runs/7");
    assert_eq!(auto_pr["last_ci_summary"]["failed_step_summary"], "1 test kaldı");

    // ---- CI matrix on the manual PR: failed -> passed -> error keeps last known ----
    env.forge_transport.clear();
    env.forge_transport.push_json(
        200,
        json!({
            "check_runs": [
                { "name": "ci/test", "status": "completed", "conclusion": "failure", "details_url": "https://github.com/example/demo/actions/runs/9", "output": { "summary": "2 test kaldı" } },
                { "name": "ci/lint", "status": "completed", "conclusion": "success" }
            ]
        }),
    );
    let ci_failed = ok(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(ci_failed["last_ci_status"], "failed");
    assert_eq!(ci_failed["last_ci_summary"]["failed_step_name"], "ci/test");
    assert_eq!(ci_failed["last_ci_summary"]["failed_step_url"], "https://github.com/example/demo/actions/runs/9");
    assert_eq!(ci_failed["last_ci_summary"]["failed_step_summary"], "2 test kaldı");
    env.forge_transport.push_json(
        200,
        json!({ "check_runs": [ { "name": "ci/test", "status": "completed", "conclusion": "success" }, { "name": "ci/lint", "status": "completed", "conclusion": "skipped" } ] }),
    );
    let ci_passed = ok(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(ci_passed["last_ci_status"], "passed");
    assert!(ci_passed["last_ci_summary"].get("failed_step_name").map_or(true, Value::is_null));
    env.forge_transport.push_error(duyarga_forge::github::GitHubTransportErrorKind::Network, "offline (qa fake)");
    let ci_err = err(engine.call("git.pr.refreshCi", json!({ "pr_id": pr_id })));
    assert_eq!(ci_err.code_str(), "GITHUB_API_ERROR");
    assert_eq!(ci_err.details.as_ref().unwrap()["reason"], "network");
    let kept = ok(engine.call("git.prs.list", json!({ "workspace_id": "ws-1" })));
    let manual_pr = kept["prs"].as_array().unwrap().iter().find(|p| p["id"] == pr_id.as_str()).unwrap().clone();
    assert_eq!(manual_pr["last_ci_status"], "passed", "last known CI status is kept on an error");
    assert!(manual_pr["last_ci_summary"]["error"].as_str().unwrap().contains("GITHUB_API_ERROR"));
    assert!(!ci_err.message.contains(PAT));
    assert!(!ci_err.details.as_ref().unwrap().to_string().contains(PAT));

    // ---- clean tree after commits: a new plan completes with nothing_to_do ----
    env.forge_transport.clear();
    let clean_plan = ok(engine.call("autoPlan.generate", json!({})));
    assert_eq!(clean_plan["state"], "completed");
    assert_eq!(clean_plan["close_reason"], "nothing_to_do");
    let csteps = clean_plan["steps"].as_array().unwrap();
    assert_eq!(csteps.len(), 5);
    for s in csteps {
        assert_eq!(s["state"], "skipped", "clean tree skips every step: {s}");
    }

    // ---- auto_select disabled: no plan generation; existing plans stay readable ----
    {
        let db = env.db();
        let conn = db.conn();
        settings_repo::set(&conn, "auto_select_enabled", &json!(false), NOW).unwrap();
    }
    let disabled = err(engine.call("autoPlan.generate", json!({})));
    assert_eq!(disabled.code_str(), "AUTO_SELECT_DISABLED");
    let readable = ok(engine.call("autoPlan.get", json!({ "plan_id": plan_id })));
    assert_eq!(readable["id"], plan_id.as_str());

    // ---- token leak scan + DB totals ----
    assert_token_absent(&env, &clean_plan, "plan");
    assert!(!data_dir_contains(&env.data_dir, PAT), "the raw PAT never lands in the data dir");
    assert!(!data_dir_contains(&env.data_dir, "ghp_"), "no token-shaped secret in the data dir");
    assert_eq!(count_rows(&env, "pr_records"), 2, "manual PR #42 + auto PR #43");
    assert_eq!(
        count_rows(&env, "git_actions WHERE status = 'succeeded'"),
        5,
        "PR #42, commit (auto step), push (manual), push (auto step), PR #43 (auto step)"
    );
    assert_eq!(count_rows(&env, "git_actions WHERE status = 'blocked'"), 1, "protected branch at decide");
    assert_eq!(count_rows(&env, "auto_plans"), 2, "the main plan + the clean-tree plan");
    assert!(env.sink.payloads("evt.git.updated").len() >= 3, "evt.git.updated emitted");
    assert!(env.sink.payloads("evt.ci.updated").len() >= 4, "evt.ci.updated emitted");
    assert!(env.sink.payloads("evt.autoPlan.updated").len() >= 4, "evt.autoPlan.updated emitted");

    // ---- evidence report: "Git/CI eylemleri" section, deterministic, masked ----
    let preview = ok(engine.call("reports.preview", json!({ "session_id": plan_session })));
    let included: Vec<&str> = preview["content"]["summary"]["included_sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(included.contains(&"git_ci"), "git_ci included: {included:?}");
    let section = preview["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "git_ci")
        .unwrap_or_else(|| panic!("git_ci section missing: {}", preview["content"]["sections"]))
        .clone();
    let table_titles: Vec<&str> = section["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        table_titles,
        vec!["Git eylemleri", "Pull request ve CI", "Otomatik seçim planı adımları"],
        "git_ci tables"
    );
    let text = section.to_string();
    for needle in [
        "Commit",
        "Push",
        "PR oluşturma",
        "başarılı",
        "engellendi",
        "GITHUB_PROTECTED_BRANCH",
        PR_URL,
        AUTO_PR_URL,
        "kaldı",
        "ci/test",
        new_sha.as_str(),
        "Commit",
        "succeeded",
    ] {
        if needle == "succeeded" {
            continue;
        }
        assert!(text.contains(needle), "git_ci section missing `{needle}`: {text}");
    }
    assert!(text.contains("başarılı"), "actions table uses Turkish results");
    assert!(
        section["items"].to_string().contains("Git eylemi - Commit (başarılı)"),
        "commit action item: {}",
        section["items"]
    );
    assert!(section["items"].to_string().contains("Pull request #42"), "PR item");
    assert!(section["items"].to_string().contains("Otomatik seçim planı"), "plan item");
    assert_token_absent(&env, &section, "report section");
    let preview2 = ok(engine.call("reports.preview", json!({ "session_id": plan_session })));
    let section2 = preview2["content"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "git_ci")
        .unwrap()
        .clone();
    assert_eq!(section, section2, "the git_ci report section is deterministic");

    let html_path = env.root.join("qa-r11-report.html");
    let md_path = env.root.join("qa-r11-report.md");
    ok(engine.call(
        "reports.export",
        json!({ "session_id": plan_session, "format": "html", "target_path": html_path.to_string_lossy() }),
    ));
    ok(engine.call(
        "reports.export",
        json!({ "session_id": plan_session, "format": "markdown", "target_path": md_path.to_string_lossy() }),
    ));
    let html = fs::read_to_string(&html_path).unwrap();
    let md = fs::read_to_string(&md_path).unwrap();
    for (label, doc) in [("html", &html), ("markdown", &md)] {
        for needle in ["Git/CI eylemleri", PR_URL, AUTO_PR_URL, "Git eylemleri", "Pull request ve CI", "Otomatik seçim planı adımları"] {
            assert!(doc.contains(needle), "{label} export missing `{needle}`");
        }
        assert!(!doc.contains(PAT), "{label} export leaks the PAT");
    }
    assert!(md.contains("## "), "markdown headings rendered");
}
