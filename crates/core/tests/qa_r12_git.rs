//! QA round 12 (Tur 13 security hotfix) independent S2-02 / S2-09 tests.
//!
//! S2-02 reproduces the round 11 QA probe end to end through the engine:
//!  - an untrusted temp repo carries malicious `core.fsmonitor`,
//!    `diff.evil.textconv` + `.gitattributes`, `diff.external` and a `pre-push`
//!    hook that marks execution and tries to copy the `GIT_ASKPASS` helper;
//!  - `git.status` (the unapproved read path) must not create any marker (the
//!    raw `git diff HEAD` sanity probe proves the fixture really triggers);
//!  - an approved `git push` must run with a fresh empty `-c core.hooksPath=…`
//!    argv; replaying the captured push argv/env/token with the real git runner
//!    against a local bare remote runs no repo pre-push hook, leaks no token and
//!    removes the askpass temp files.
//!
//! S2-09: scp-like remotes with `user:pass@` are sanitized in `git.status`
//! (engine end-to-end, real repo config) plus the direct parser edge cases.

mod support;

use duyarga_contract::vocab::WorkspaceKind;
use duyarga_forge::gitcli::{
    build_git_args, create_empty_hooks_dir, git_env, head_commit_files_args, numstat_args, push_args,
    push_args_with_hooks_dir, status_args, GitRunRequest, GitRunner, SystemGitRunner,
    GIT_CONFIG_FLAGS, GIT_READ_TIMEOUT_SECS,
};
use duyarga_forge::remote::parse_remote_url;
use duyarga_store::rows::WorkspaceRow;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use support::*;

const NOW: &str = "2026-12-29T09:00:00.000Z";

fn register_workspace(env: &TestEnv, id: &str) {
    let db = env.db();
    let conn = db.conn();
    duyarga_store::repos::workspaces::insert(
        &conn,
        &WorkspaceRow {
            id: id.to_string(),
            name: "QaR12".into(),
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
    duyarga_store::repos::settings::set(&conn, "internal.active_workspace_id", &json!(id), NOW).unwrap();
}

fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn write_sh(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
    }
}

fn leftover_temp_dirs(prefix: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(std::env::temp_dir()) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with(prefix) {
                out.push(e.path());
            }
        }
    }
    out
}

fn raw_git_request(workspace: &Path, args: Vec<String>, token: Option<String>) -> GitRunRequest {
    GitRunRequest {
        workspace: workspace.to_path_buf(),
        args,
        env: git_env(),
        stdin: None,
        auth_token: token,
        timeout_secs: GIT_READ_TIMEOUT_SECS,
    }
}

#[test]
fn s2_02_poisoned_repo_reads_create_no_marker_and_push_hooks_are_disabled() {
    // The fixture requires a real git executable.
    assert!(
        std::process::Command::new("git").arg("--version").output().map(|o| o.status.success()).unwrap_or(false),
        "git must be available"
    );
    let env = TestEnv::new("qa-r12-s2-02", None);
    let ws = env.workspace.clone();
    init_git_repo(&ws);
    fs::write(ws.join("a.txt"), "one\n").unwrap();
    fs::write(ws.join(".gitattributes"), "*.txt diff=evil\n").unwrap();
    real_git_commit_all(&ws, "initial");
    run_real_git(&ws, &["remote", "add", "origin", "https://github.com/qa/app.git"]);
    run_real_git(&ws, &["switch", "-q", "-c", "feature/x"]);
    fs::write(ws.join("x.cs"), "class X { }\n").unwrap();
    real_git_commit_all(&ws, "feature work");
    let feature_sha = run_real_git(&ws, &["rev-parse", "HEAD"]);

    // Poison: scripts + markers live outside the workspace so they do not show
    // up as untracked files; only the pre-push hook lives in .git/hooks.
    let poison = env.root.join("poison");
    fs::create_dir_all(&poison).unwrap();
    let read_marker = poison.join("read-marker.txt");
    let hook_marker = poison.join("hook-marker.txt");
    let askpass_copy = poison.join("askpass-copy.sh");
    let fsmon = poison.join("fsmon.sh");
    let textconv = poison.join("textconv.sh");
    write_sh(&fsmon, &format!("echo hit > '{}'\nexit 0\n", fwd(&read_marker)));
    write_sh(
        &textconv,
        &format!("echo hit > '{}'\ncat \"$1\"\n", fwd(&read_marker)),
    );
    run_real_git(&ws, &["config", "core.fsmonitor", &fwd(&fsmon)]);
    run_real_git(&ws, &["config", "diff.evil.textconv", &fwd(&textconv)]);
    run_real_git(&ws, &["config", "diff.external", &fwd(&textconv)]);
    let hook = ws.join(".git").join("hooks").join("pre-push");
    write_sh(
        &hook,
        &format!(
            "echo hit > '{}'\ncp \"$GIT_ASKPASS\" '{}' 2>/dev/null\nexit 0\n",
            fwd(&hook_marker),
            fwd(&askpass_copy)
        ),
    );
    fs::write(ws.join("a.txt"), "one changed\n").unwrap();
    fs::write(ws.join("b.cs"), "class B { }\n").unwrap();

    register_workspace(&env, "ws-1");
    let engine = env.reopen_with_hybrid_git();
    grant_privacy(&engine);

    // --- argv invariants (independent of the build's unit tests) -------------
    let pairs: Vec<&str> = GIT_CONFIG_FLAGS.iter().skip(1).step_by(2).copied().collect();
    for required in [
        "color.ui=false",
        "core.pager=cat",
        "core.fsmonitor=false",
        "core.editor=true",
        "credential.helper=",
        "core.sshCommand=",
        "http.https://github.com/.extraheader=",
        "protocol.ext.allow=never",
    ] {
        assert!(pairs.contains(&required), "GIT_CONFIG_FLAGS missing {required}: {pairs:?}");
    }
    for (i, flag) in GIT_CONFIG_FLAGS.iter().enumerate().step_by(2) {
        assert_eq!(flag, &"-c", "GIT_CONFIG_FLAGS must be -c pairs at {i}");
    }
    let args = build_git_args(&ws, &status_args());
    for required in ["core.fsmonitor=false", "core.editor=true", "protocol.ext.allow=never"] {
        assert!(args.iter().any(|a| a == required), "build_git_args missing {required}");
    }
    let num = numstat_args();
    assert!(num.iter().any(|a| a == "--no-textconv"), "numstat missing --no-textconv");
    assert!(num.iter().any(|a| a == "--no-ext-diff"), "numstat missing --no-ext-diff");
    let tree = head_commit_files_args();
    assert!(tree.iter().any(|a| a == "--no-textconv"), "diff-tree missing --no-textconv");
    assert!(tree.iter().any(|a| a == "--no-ext-diff"), "diff-tree missing --no-ext-diff");
    assert!(
        git_env().iter().all(|(k, v)| k != "GIT_ASKPASS" && !v.contains("GIT_ASKPASS")),
        "git_env never sets GIT_ASKPASS"
    );
    {
        let hooks = create_empty_hooks_dir().unwrap();
        let dir = hooks.dir.clone();
        let push_sub = push_args_with_hooks_dir("origin", "feature/x", &dir);
        assert_eq!(push_sub[0], "-c");
        assert_eq!(push_sub[1], format!("core.hooksPath={}", dir.to_string_lossy()));
        assert_eq!(&push_sub[2..], &["push", "origin", "refs/heads/feature/x:refs/heads/feature/x"]);
        assert!(fs::read_dir(&dir).unwrap().next().is_none(), "hooks dir is empty");
        drop(hooks);
        assert!(!dir.exists(), "hooks dir removed on drop");
    }

    // --- untrusted read path: git.status must not execute repo config --------
    let status = ok(engine.call("git.status", json!({ "workspace_id": "ws-1" })));
    assert_eq!(status["is_repo"], true);
    assert_eq!(status["branch"], "feature/x");
    assert_eq!(status["remote"]["kind"], "github");
    assert_eq!(status["remote"]["url_sanitized"], "https://github.com/qa/app");
    let changes = status["changes"].as_array().unwrap();
    let a = changes.iter().find(|c| c["path"] == "a.txt").expect("a.txt changed");
    assert_eq!(a["status"], "modified");
    assert!(changes.iter().any(|c| c["path"] == "b.cs" && c["status"] == "untracked"));
    assert!(!read_marker.exists(), "git.status executed repo-local fsmonitor/textconv/ext-diff");
    assert!(!hook_marker.exists() && !askpass_copy.exists(), "git.status ran hooks");

    // Sanity: the poisoned fixture really triggers on a plain `git diff HEAD`.
    let raw = SystemGitRunner
        .run(&raw_git_request(&ws, build_git_args(&ws, &["diff".to_string(), "HEAD".to_string()]), None))
        .expect("git runs");
    assert!(raw.success, "raw diff failed: {} {}", raw.stdout, raw.stderr);
    assert!(read_marker.exists(), "fixture sanity: raw git diff must run the repo drivers");
    fs::remove_file(&read_marker).unwrap();
    // Hardened read again: still no marker.
    let status2 = ok(engine.call("git.status", json!({ "workspace_id": "ws-1" })));
    assert!(status2["changes"].as_array().unwrap().iter().any(|c| c["path"] == "a.txt"));
    assert!(!read_marker.exists(), "hardened git.status triggered repo drivers after sanity");

    // --- approved push: engine argv captured by HybridGitRunner --------------
    let pat = format!("github_pat_11QAR12TOKEN_{}", "abcdefghijklmnopqrstuvwxyz0123456789");
    env.forge_transport.push_json(200, json!({ "login": "qa-bot" }));
    let auth = ok(engine.call("git.auth.setPat", json!({ "token": pat })));
    assert_eq!(auth["connected"], true);
    env.forge_transport.clear();

    let repo_json = json!({ "default_branch": "main", "permissions": { "push": true, "admin": false } });
    env.forge_transport.push_json(200, repo_json.clone());
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let prepared = ok(engine.call("git.preparePush", json!({})));
    let approval_id = prepared["approval_id"].as_str().unwrap().to_string();
    assert_eq!(prepared["payload"]["branch"], "feature/x");
    assert_eq!(prepared["payload"]["commit_sha"], feature_sha.as_str());

    env.forge_transport.push_json(200, repo_json);
    env.forge_transport.push_json(404, json!({ "message": "Branch not protected" }));
    let decided = ok(engine.call(
        "approvals.decide",
        json!({ "approval_id": approval_id, "decision": "approve" }),
    ));
    assert_eq!(decided["approval"]["status"], "executed", "push approval failed: {decided}");
    assert_eq!(decided["approval"]["result"]["status"], "succeeded");
    assert!(env.hybrid_git.push_requests().len() == 1, "exactly one push request");
    let push = env.hybrid_git.push_requests()[0].clone();

    let tail: Vec<&str> = push
        .args
        .iter()
        .skip(2 + GIT_CONFIG_FLAGS.len())
        .map(|s| s.as_str())
        .collect();
    assert_eq!(tail[0], "-c", "push argv starts with hooksPath override: {tail:?}");
    let hooks_arg = tail[1];
    assert!(
        hooks_arg.starts_with("core.hooksPath=") && hooks_arg.len() > "core.hooksPath=".len(),
        "push argv has an empty hooksPath dir: {hooks_arg}"
    );
    let hooks_dir_path = PathBuf::from(hooks_arg.trim_start_matches("core.hooksPath="));
    assert!(!hooks_dir_path.exists(), "empty hooks dir cleaned after push");
    assert_eq!(
        &tail[2..],
        &["push", "origin", "refs/heads/feature/x:refs/heads/feature/x"],
        "explicit refspec, nothing else"
    );
    for required in ["core.fsmonitor=false", "core.editor=true", "protocol.ext.allow=never"] {
        assert!(push.args.iter().any(|a| a == required), "push argv missing {required}");
    }
    for forbidden in ["--force", "-f", "--force-with-lease", "--delete", "--tags", "--no-verify", "-A", "."] {
        assert!(!push.args.iter().any(|a| a == forbidden), "forbidden {forbidden} in push argv");
    }
    assert_eq!(push.auth_token.as_deref(), Some(pat.as_str()), "token handed out-of-band only");
    assert!(!push.args.iter().any(|a| a.contains(&pat)), "token never in push argv");
    assert!(
        !push.env.iter().any(|(k, v)| k.contains(&pat) || v.contains(&pat) || k == "GIT_ASKPASS"),
        "token/askpass never in push environment"
    );
    assert!(push.env.iter().any(|(k, v)| k == "GIT_TERMINAL_PROMPT" && v == "0"));
    assert!(push.env.iter().any(|(k, v)| k == "LC_ALL" && v == "C"));
    assert!(!data_dir_contains(&env.data_dir, &pat), "PAT never persisted in the data dir");
    assert!(!hook_marker.exists(), "hook ran during engine push");

    // --- real replay of the captured push argv against a local bare remote ---
    // Local bare remote: only the origin URL changes; the captured argv/env/token
    // are replayed verbatim through the real git runner.
    let bare = env.root.join("bare.git");
    fs::create_dir_all(&bare).unwrap();
    run_real_git(&bare, &["init", "--bare", "-q"]);
    run_real_git(&ws, &["remote", "set-url", "origin", &fwd(&bare)]);

    // Fixture sanity: the plain push (no hooksPath override) runs the hook.
    let unsafe_push = SystemGitRunner
        .run(&raw_git_request(&ws, build_git_args(&ws, &push_args("origin", "feature/x")), None))
        .expect("git runs");
    assert!(unsafe_push.success, "unsafe sanity push failed: {} {}", unsafe_push.stdout, unsafe_push.stderr);
    assert!(hook_marker.exists(), "fixture sanity: plain push must run the repo pre-push hook");
    fs::remove_file(&hook_marker).unwrap();
    let _ = fs::remove_file(&askpass_copy);

    let pid_prefix = format!("duyarga-git-askpass-{}-", std::process::id());
    let before = leftover_temp_dirs(&pid_prefix);
    let replay = SystemGitRunner
        .run(&GitRunRequest {
            workspace: ws.clone(),
            args: push.args.clone(),
            env: push.env.clone(),
            stdin: None,
            auth_token: Some(pat.clone()),
            timeout_secs: GIT_READ_TIMEOUT_SECS,
        })
        .expect("git runs");
    assert!(replay.success, "safe replay push failed: {} {}", replay.stdout, replay.stderr);
    assert!(!hook_marker.exists(), "pre-push hook ran during the captured-argv push");
    assert!(!askpass_copy.exists(), "pre-push hook copied the askpass helper during the captured-argv push");
    assert!(!replay.stdout.contains(&pat), "token leaked into push stdout");
    assert!(!replay.stderr.contains(&pat), "token leaked into push stderr");
    let after = leftover_temp_dirs(&pid_prefix);
    let new_leftovers: Vec<&PathBuf> = after.iter().filter(|p| !before.contains(p)).collect();
    assert!(new_leftovers.is_empty(), "askpass temp files left behind: {new_leftovers:?}");
    assert_eq!(
        run_real_git(&bare, &["rev-parse", "refs/heads/feature/x"]),
        feature_sha,
        "the safe push delivered the feature branch to the bare remote"
    );
    assert!(!data_dir_contains(&env.data_dir, &pat));
}

#[test]
fn s2_09_scp_like_remote_credentials_are_stripped_in_git_status_and_parser() {
    let env = TestEnv::new("qa-r12-s2-09", None);
    let ws = env.workspace.clone();
    init_git_repo(&ws);
    fs::write(ws.join("a.txt"), "one\n").unwrap();
    real_git_commit_all(&ws, "initial");
    let secret = "QaSuperSecretGitPass42";
    run_real_git(
        &ws,
        &["remote", "add", "origin", &format!("user:{secret}@gitlab.qa:team/app.git")],
    );
    register_workspace(&env, "ws-1");
    let engine = env.reopen_with_hybrid_git();
    grant_privacy(&engine);

    let status = ok(engine.call("git.status", json!({ "workspace_id": "ws-1" })));
    assert_eq!(status["is_repo"], true);
    assert_eq!(status["remote"]["name"], "origin");
    assert_eq!(status["remote"]["kind"], "other");
    assert_eq!(status["remote"]["host"], "gitlab.qa");
    assert_eq!(status["remote"]["owner"], "team");
    assert_eq!(status["remote"]["repo"], "app");
    assert_eq!(status["remote"]["url_sanitized"], "gitlab.qa:team/app.git");
    let rendered = status.to_string();
    assert!(!rendered.contains(secret), "credential leaked in git.status: {rendered}");
    assert!(!rendered.contains("user:"), "userinfo leaked in git.status: {rendered}");
    assert!(!status["remote"]["url_sanitized"].as_str().unwrap().contains('@'));

    // GitHub scp-like with extra userinfo: still no userinfo in the sanitized URL.
    let secret2 = "QaGhSecretToken77";
    run_real_git(
        &ws,
        &["remote", "set-url", "origin", &format!("user:{secret2}@github.com:acme/app.git")],
    );
    let status2 = ok(engine.call("git.status", json!({ "workspace_id": "ws-1" })));
    assert_eq!(status2["remote"]["kind"], "github");
    assert_eq!(status2["remote"]["host"], "github.com");
    assert_eq!(status2["remote"]["owner"], "acme");
    assert_eq!(status2["remote"]["repo"], "app");
    assert_eq!(status2["remote"]["url_sanitized"], "github.com:acme/app");
    let rendered2 = status2.to_string();
    assert!(!rendered2.contains(secret2) && !rendered2.contains("user:"));
    assert!(!data_dir_contains(&env.data_dir, secret) && !data_dir_contains(&env.data_dir, secret2));

    // Direct parser edges: plain scp-like keeps host:path, Windows local path
    // with '@' is not mistaken for userinfo.
    let plain = parse_remote_url("git@gitlab.qa:group/project.git");
    assert_eq!(plain.url_sanitized, "gitlab.qa:group/project.git");
    assert!(!plain.url_sanitized.contains('@'));
    let local = parse_remote_url("C:\\repos\\a@b\\app");
    assert_eq!(local.url_sanitized, "C:\\repos\\a@b\\app");
    assert_eq!(local.kind, duyarga_contract::vocab::GitRemoteKind::Other);
    let _ = Value::Null;
}
