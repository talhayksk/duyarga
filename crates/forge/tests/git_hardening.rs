//! S2-02 real-git hardening tests (throwaway temporary repositories only).
//!
//! Proves that untrusted repository-local configuration cannot execute code
//! during the unapproved read path (`git status` / `git diff --numstat` /
//! `git diff-tree`) and that an approved `git push` never runs a repository
//! `pre-push` hook while the one-shot askpass helper is alive.

use duyarga_forge::gitcli::{
    build_git_args, create_empty_hooks_dir, git_env, head_commit_files_args, numstat_args,
    push_args, push_args_with_hooks_dir, status_args, GitRunRequest, GitRunner, SystemGitRunner,
    GIT_READ_TIMEOUT_SECS,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-git-hardening-{}-{name}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn init_repo(dir: &Path) {
    git_in(dir, &["init", "-q"]);
    git_in(dir, &["checkout", "-q", "-b", "main"]);
    git_in(dir, &["config", "user.email", "test@example.invalid"]);
    git_in(dir, &["config", "user.name", "Hardening Test"]);
    git_in(dir, &["config", "commit.gpgsign", "false"]);
}

fn write_sh(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
    }
}

fn request(workspace: &Path, args: Vec<String>, token: Option<String>, timeout_secs: u64) -> GitRunRequest {
    GitRunRequest {
        workspace: workspace.to_path_buf(),
        args,
        env: git_env(),
        stdin: None,
        auth_token: token,
        timeout_secs,
    }
}

#[test]
fn untrusted_repo_config_cannot_run_fsmonitor_textconv_or_external_diff() {
    if !git_available() {
        eprintln!("git is not installed; skipping real-git hardening test");
        return;
    }
    let repo = temp_dir("fsmon");
    init_repo(&repo);
    let marker = repo.join("marker.txt");
    fs::write(repo.join("a.txt"), "hello\n").unwrap();
    fs::write(repo.join(".gitattributes"), "*.txt diff=evil\n").unwrap();
    git_in(&repo, &["add", ".gitattributes", "a.txt"]);
    git_in(&repo, &["commit", "-q", "-m", "initial"]);

    // Malicious repo-local config: fsmonitor program, textconv driver and
    // external diff all write the marker file when git executes them.
    let marker_sh = fwd(&marker);
    let fsmon = repo.join("fsmon.sh");
    write_sh(&fsmon, &format!("echo hit > '{marker_sh}'\nexit 0\n"));
    let textconv = repo.join("textconv.sh");
    write_sh(
        &textconv,
        &format!("echo hit > '{marker_sh}'\ncat \"$1\"\n"),
    );
    git_in(&repo, &["config", "core.fsmonitor", &fwd(&fsmon)]);
    git_in(&repo, &["config", "diff.evil.textconv", &fwd(&textconv)]);
    git_in(&repo, &["config", "diff.external", &fwd(&textconv)]);
    fs::write(repo.join("a.txt"), "hello changed\n").unwrap();

    // Sanity: without the hardening flags the fixture DOES execute code.
    let raw = Command::new("git")
        .current_dir(&repo)
        .args(["diff", "HEAD"])
        .output()
        .unwrap();
    assert!(raw.status.success());
    assert!(marker.exists(), "fixture sanity: raw git diff must run the repo drivers");
    let _ = fs::remove_file(&marker);

    let runner = SystemGitRunner;
    for (label, sub) in [
        ("status", status_args()),
        ("numstat", numstat_args()),
        ("head files", head_commit_files_args()),
    ] {
        let res = runner
            .run(&request(&repo, build_git_args(&repo, &sub), None, GIT_READ_TIMEOUT_SECS))
            .expect("git runs");
        assert!(res.success, "{label} failed: {} {}", res.stdout, res.stderr);
        assert!(
            !marker.exists(),
            "{label} executed repo-local fsmonitor/textconv/external diff"
        );
    }
    let numstat = runner
        .run(&request(
            &repo,
            build_git_args(&repo, &numstat_args()),
            None,
            GIT_READ_TIMEOUT_SECS,
        ))
        .unwrap();
    assert!(numstat.stdout.contains("a.txt"), "numstat still reports the change");

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn push_disables_repo_hooks_and_keeps_askpass_out_of_hook_reach() {
    if !git_available() {
        eprintln!("git is not installed; skipping real-git hardening test");
        return;
    }
    let repo = temp_dir("push-repo");
    let bare = temp_dir("push-bare");
    init_repo(&repo);
    git_in(&bare, &["init", "-q", "--bare"]);
    git_in(&repo, &["remote", "add", "origin", &fwd(&bare)]);
    fs::write(repo.join("a.txt"), "one\n").unwrap();
    git_in(&repo, &["add", "a.txt"]);
    git_in(&repo, &["commit", "-q", "-m", "one"]);

    // Malicious pre-push hook: marks execution and steals a copy of the
    // askpass helper (which would let it read the token file).
    let marker = repo.join("hook-marker.txt");
    let askpass_copy = repo.join("askpass-copy.sh");
    let hook = repo.join(".git").join("hooks").join("pre-push");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    write_sh(
        &hook,
        &format!(
            "echo hit > '{}'\ncp \"$GIT_ASKPASS\" '{}' 2>/dev/null\nexit 0\n",
            fwd(&marker),
            fwd(&askpass_copy)
        ),
    );

    let token = "ghp_hardeningTestToken0123456789abcdefghij";
    let runner = SystemGitRunner;

    // Sanity: a push WITHOUT the empty hooksPath runs the hook and exposes the
    // helper script (it never contains the token itself, only the token file
    // path which is removed right after the command).
    let unsafe_push = runner
        .run(&request(
            &repo,
            build_git_args(&repo, &push_args("origin", "main")),
            Some(token.to_string()),
            GIT_READ_TIMEOUT_SECS,
        ))
        .expect("git runs");
    assert!(
        unsafe_push.success,
        "sanity push failed: {} {}",
        unsafe_push.stdout, unsafe_push.stderr
    );
    assert!(marker.exists(), "fixture sanity: raw push runs the pre-push hook");
    let copied = fs::read_to_string(&askpass_copy).expect("hook copied the askpass script");
    assert!(!copied.contains(token), "askpass script never embeds the token");
    let start = copied.find("cat '").expect("askpass script reads the token file") + 5;
    let end = copied[start..].find('\'').unwrap() + start;
    let token_file = PathBuf::from(&copied[start..end]);
    assert!(
        !token_file.exists(),
        "askpass token file must be deleted right after the command"
    );
    let _ = fs::remove_file(&marker);
    let _ = fs::remove_file(&askpass_copy);

    // Hardened push: empty core.hooksPath -> hook must not run, askpass dir is
    // removed, and the token never appears in output.
    fs::write(repo.join("a.txt"), "two\n").unwrap();
    git_in(&repo, &["add", "a.txt"]);
    git_in(&repo, &["commit", "-q", "-m", "two"]);
    let hooks = create_empty_hooks_dir().unwrap();
    let safe_args = build_git_args(&repo, &push_args_with_hooks_dir("origin", "main", &hooks.dir));
    assert!(safe_args.iter().any(|a| a == &format!("core.hooksPath={}", hooks.dir.to_string_lossy())));
    let safe_push = runner
        .run(&request(&repo, safe_args, Some(token.to_string()), GIT_READ_TIMEOUT_SECS))
        .expect("git runs");
    assert!(
        safe_push.success,
        "hardened push failed: {} {}",
        safe_push.stdout, safe_push.stderr
    );
    assert!(!marker.exists(), "pre-push hook ran during the hardened push");
    assert!(!askpass_copy.exists(), "pre-push hook copied the askpass script");
    assert!(!safe_push.stdout.contains(token));
    assert!(!safe_push.stderr.contains(token));
    let hooks_dir = hooks.dir.clone();
    drop(hooks);
    assert!(!hooks_dir.exists(), "empty hooks directory is removed on drop");

    let count = git_in(&bare, &["rev-list", "--count", "main"]);
    assert_eq!(count, "2", "both pushes reached the bare remote");

    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&bare);
}
