//! QA round 12 (Tur 13 security hotfix) independent S2-07 tests: the AI CLI
//! transport must write a prompt larger than the OS pipe buffer to a child that
//! streams stdout while reading stdin without deadlocking, and the timeout must
//! cover the whole exchange even when the child never drains stdin.

use duyarga_ai::cli::{CliExecutor, CliRequest, ProcessCliExecutor};
use duyarga_contract::vocab::CliAgentId;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn request(binary: &str, args: &[&str], prompt: Vec<u8>, timeout_secs: u64, max_stdout: usize) -> CliRequest {
    CliRequest {
        agent: CliAgentId::Opencode,
        binary: PathBuf::from(binary),
        args: args.iter().map(|s| s.to_string()).collect(),
        stdin: Some(prompt),
        cwd: std::env::temp_dir(),
        timeout_secs,
        max_stdout_bytes: max_stdout,
    }
}

#[cfg(windows)]
#[test]
fn large_stdin_to_a_streaming_child_is_not_deadlocked() {
    let lines = 60_000usize;
    let prompt = "qa-r12-line\n".repeat(lines);
    assert!(prompt.len() > 512 * 1024, "prompt must exceed the Windows pipe buffer");
    let req = request(
        "cmd.exe",
        &["/C", "findstr", "/N", "."],
        prompt.into_bytes(),
        25,
        8 * 1024 * 1024,
    );
    let started = Instant::now();
    let out = ProcessCliExecutor.run(&req).expect("process runs");
    let elapsed = started.elapsed();
    assert!(!out.timed_out, "large stdin deadlocked the CLI exchange ({elapsed:?})");
    assert_eq!(out.exit_code, Some(0));
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text.lines().count(), lines, "every echoed line was drained");
    assert!(text.lines().next().unwrap().starts_with("1:qa-r12-line"));
    assert!(elapsed < Duration::from_secs(20), "exchange took too long: {elapsed:?}");
}

#[cfg(unix)]
#[test]
fn large_stdin_to_a_streaming_child_is_not_deadlocked() {
    let lines = 150_000usize;
    let prompt = "qa-r12-line\n".repeat(lines);
    let req = request("/bin/cat", &[], prompt.clone().into_bytes(), 25, 8 * 1024 * 1024);
    let started = Instant::now();
    let out = ProcessCliExecutor.run(&req).expect("process runs");
    let elapsed = started.elapsed();
    assert!(!out.timed_out, "large stdin deadlocked the CLI exchange ({elapsed:?})");
    assert_eq!(out.exit_code, Some(0));
    assert_eq!(out.stdout, prompt.as_bytes());
    assert!(elapsed < Duration::from_secs(20), "exchange took too long: {elapsed:?}");
}

#[cfg(windows)]
#[test]
fn timeout_covers_the_exchange_while_stdin_is_blocked() {
    // `ping` never reads stdin: a 300 KB prompt cannot be written until the child
    // exits (~15 s). The 1 s timeout must fire while the stdin writer is blocked
    // (the old synchronous write waited for the child to exit first). The upper
    // bound is generous so parallel workspace test load cannot cause a flake.
    // QA Tur 14: spawn `ping` directly (the product spawns the CLI binary without
    // a shell); wrapping it in `cmd.exe /C` left a grandchild holding the stdin
    // pipe after `kill()` of cmd, so the writer join waited ~15 s for ping to exit.
    let prompt = "z\n".repeat(150_000);
    let req = request(
        "ping",
        &["-n", "16", "127.0.0.1"],
        prompt.into_bytes(),
        1,
        1024 * 1024,
    );
    let started = Instant::now();
    let out = ProcessCliExecutor.run(&req).expect("process runs");
    let elapsed = started.elapsed();
    assert!(out.timed_out, "child that ignores stdin must still time out ({elapsed:?})");
    assert!(
        elapsed < Duration::from_secs(9),
        "timeout waited for the blocked stdin writer instead of covering the whole exchange: {elapsed:?}"
    );
}

#[cfg(unix)]
#[test]
fn timeout_covers_the_exchange_while_stdin_is_blocked() {
    let prompt = "z\n".repeat(150_000);
    let req = request("/bin/sleep", &["12"], prompt.into_bytes(), 1, 1024 * 1024);
    let started = Instant::now();
    let out = ProcessCliExecutor.run(&req).expect("process runs");
    let elapsed = started.elapsed();
    assert!(out.timed_out, "child that ignores stdin must still time out ({elapsed:?})");
    assert!(
        elapsed < Duration::from_secs(7),
        "timeout waited for the blocked stdin writer: {elapsed:?}"
    );
}
