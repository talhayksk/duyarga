//! #33 CLI transport invariants (architecture §12.8): fixed agent table,
//! prompt via stdin only (never in argv), neutral empty cwd removed after the
//! call, and typed error mapping without ever surfacing stderr. No real CLI
//! process runs here — a `FakeCliExecutor` records requests and returns canned
//! outputs.

use duyarga_ai::cli::{
    agent_spec, interpret_output, run_agent, run_with, CliExecutor, CliOutput, CliRequest,
    CLI_AGENTS, CLI_TIMEOUT_SECS, MAX_STDOUT_BYTES,
};
use duyarga_ai::context::{render_cli_prompt, RenderedContext};
use duyarga_ai::error::AiErrorKind;
use duyarga_contract::vocab::CliAgentId;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_data_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-ai-cli-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Default)]
struct FakeCliExecutor {
    located: Vec<CliAgentId>,
    outputs: Mutex<VecDeque<CliOutput>>,
    requests: Mutex<Vec<CliRequest>>,
    cwd_empty_at_call: Mutex<Vec<bool>>,
}

impl FakeCliExecutor {
    fn locate_only(&mut self, agents: &[CliAgentId]) {
        self.located = agents.to_vec();
    }

    fn push_output(&self, output: CliOutput) {
        self.outputs.lock().unwrap().push_back(output);
    }

    fn requests(&self) -> Vec<CliRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl CliExecutor for FakeCliExecutor {
    fn locate(&self, agent: CliAgentId) -> Option<PathBuf> {
        if self.located.contains(&agent) {
            Some(std::env::temp_dir().join("duyarga-fake-bin").join(agent.as_str()))
        } else {
            None
        }
    }

    fn run(&self, request: &CliRequest) -> Result<CliOutput, duyarga_ai::AiError> {
        self.requests.lock().unwrap().push(request.clone());
        let empty = fs::read_dir(&request.cwd)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        self.cwd_empty_at_call.lock().unwrap().push(empty);
        Ok(self
            .outputs
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(CliOutput {
                exit_code: Some(0),
                stdout: b"{}".to_vec(),
                stderr_bytes: 0,
                timed_out: false,
            }))
    }
}

fn ok_output(text: &str) -> CliOutput {
    CliOutput {
        exit_code: Some(0),
        stdout: text.as_bytes().to_vec(),
        stderr_bytes: 0,
        timed_out: false,
    }
}

#[test]
fn agent_table_arguments_are_fixed_and_never_contain_the_prompt() {
    // Exact fixed invocations (documented in cli.rs with verification status).
    assert_eq!(
        agent_spec(CliAgentId::Opencode).args,
        &["run", "--format", "default"]
    );
    assert_eq!(
        agent_spec(CliAgentId::Claude).args,
        &["-p", "--output-format", "text", "--no-session-persistence"]
    );
    assert!(!agent_spec(CliAgentId::Codex).args.is_empty());
    assert!(!agent_spec(CliAgentId::Gemini).args.is_empty());
    assert_eq!(CLI_AGENTS.len(), 4);
    for spec in &CLI_AGENTS {
        assert_eq!(spec.id.as_str(), spec.binary_name);
        assert!(!spec.args.iter().any(|a| a.contains('{') || a.contains("{{prompt}}")));
    }
}

#[test]
fn cli_run_passes_the_prompt_on_stdin_with_fixed_args_neutral_cwd_and_cleans_up() {
    let data_dir = temp_data_dir("stdin");
    let prompt = "SYSTEM-PROMPT-MARKER\n\n[Bulgu bilgisi]\nPROMPT-BODY-MARKER";
    let stdout_text = r#"{"summary":"ok","edits":[]}"#;
    let mut fake = FakeCliExecutor::default();
    fake.locate_only(&[CliAgentId::Opencode]);
    fake.push_output(ok_output(stdout_text));

    let call_id = "0193b7c4-1111-7000-8000-000000000001";
    let text = run_agent(&fake, CliAgentId::Opencode, prompt, call_id, &data_dir).unwrap();
    assert_eq!(text, stdout_text);

    let requests = fake.requests();
    assert_eq!(requests.len(), 1);
    let req = &requests[0];
    assert_eq!(req.agent, CliAgentId::Opencode);
    assert_eq!(req.args, vec!["run", "--format", "default"]);
    assert_eq!(req.stdin.as_deref(), Some(prompt.as_bytes()));
    // The prompt/body never appears in any process argument.
    for arg in &req.args {
        assert!(!arg.contains("PROMPT-BODY-MARKER"));
        assert!(!arg.contains("SYSTEM-PROMPT-MARKER"));
    }
    assert_eq!(req.timeout_secs, CLI_TIMEOUT_SECS);
    assert_eq!(req.timeout_secs, 120);
    assert_eq!(req.max_stdout_bytes, MAX_STDOUT_BYTES);
    assert_eq!(req.max_stdout_bytes, 2 * 1024 * 1024);
    // Neutral empty working directory under the app data dir.
    assert_eq!(req.cwd, data_dir.join("ai_cli_cwd").join(call_id));
    assert!(fake.cwd_empty_at_call.lock().unwrap()[0], "cwd must be empty when the CLI runs");
    // The working directory is removed after the call.
    assert!(!data_dir.join("ai_cli_cwd").join(call_id).exists());

    // render_cli_prompt: `<system>\n\n<user>`, or user only when system is empty.
    let full = RenderedContext {
        system: "SYS".into(),
        user: "USR".into(),
    };
    assert_eq!(render_cli_prompt(&full), "SYS\n\nUSR");
    let user_only = RenderedContext {
        system: String::new(),
        user: "USR".into(),
    };
    assert_eq!(render_cli_prompt(&user_only), "USR");
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn missing_binary_is_cli_not_found_and_never_runs() {
    let data_dir = temp_data_dir("missing");
    let fake = FakeCliExecutor::default(); // nothing located
    let err = run_agent(&fake, CliAgentId::Claude, "prompt", "call-1", &data_dir).unwrap_err();
    assert_eq!(err.kind, AiErrorKind::CliNotFound);
    assert_eq!(err.error_code().code_str(), "AI_CLI_NOT_FOUND");
    let details = err.details();
    assert_eq!(details["agent_id"], "claude");
    assert_eq!(details["retryable"], false);
    assert!(fake.requests().is_empty(), "a missing binary must not start a process");
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn cli_failures_map_to_typed_errors_without_leaking_stderr() {
    let data_dir = temp_data_dir("failures");
    let stderr_marker = "STDERR-SECRET-TOKEN-MARKER";
    let mut fake = FakeCliExecutor::default();
    fake.locate_only(&[CliAgentId::Opencode, CliAgentId::Claude]);
    fake.push_output(CliOutput {
        exit_code: Some(2),
        stdout: b"partial".to_vec(),
        stderr_bytes: stderr_marker.len(),
        timed_out: false,
    });
    fake.push_output(CliOutput {
        exit_code: Some(0),
        stdout: vec![b'x'; MAX_STDOUT_BYTES + 1],
        stderr_bytes: 0,
        timed_out: false,
    });
    fake.push_output(CliOutput {
        exit_code: None,
        stdout: Vec::new(),
        stderr_bytes: 0,
        timed_out: true,
    });
    fake.push_output(CliOutput {
        exit_code: Some(0),
        stdout: vec![0xff, 0xfe, 0xfd],
        stderr_bytes: 0,
        timed_out: false,
    });
    fake.push_output(CliOutput {
        exit_code: Some(0),
        stdout: b"   \n".to_vec(),
        stderr_bytes: 0,
        timed_out: false,
    });
    fake.push_output(CliOutput {
        exit_code: None,
        stdout: b"partial".to_vec(),
        stderr_bytes: 5,
        timed_out: false,
    });

    let assert_no_stderr = |err: &duyarga_ai::AiError| {
        let rendered = format!("{} {:?}", err.message, err.details());
        assert!(!rendered.contains(stderr_marker), "stderr content must never be surfaced");
        let byte_count = stderr_marker.len().to_string();
        assert!(!rendered.contains(&byte_count));
    };

    // Non-zero exit -> AI_CLI_FAILED with agent_id + exit_code.
    let err = run_with(
        &fake,
        CliAgentId::Opencode,
        PathBuf::from("C:/fake/opencode.exe"),
        "prompt",
        "call-exit",
        &data_dir,
    )
    .unwrap_err();
    assert_eq!(err.error_code().code_str(), "AI_CLI_FAILED");
    assert_eq!(err.details()["agent_id"], "opencode");
    assert_eq!(err.details()["exit_code"], 2);
    assert_eq!(err.details()["retryable"], false);
    assert_no_stderr(&err);
    assert!(!data_dir.join("ai_cli_cwd").join("call-exit").exists());

    // stdout > 2 MiB -> AI_BAD_RESPONSE.
    let err = run_with(
        &fake,
        CliAgentId::Opencode,
        PathBuf::from("C:/fake/opencode.exe"),
        "prompt",
        "call-big",
        &data_dir,
    )
    .unwrap_err();
    assert_eq!(err.kind, AiErrorKind::BadResponse);
    assert_eq!(err.error_code().code_str(), "AI_BAD_RESPONSE");
    assert_eq!(err.details()["retryable"], false);
    assert!(!err.details().as_object().unwrap().contains_key("agent_id"));

    // timed_out -> AI_TIMEOUT.
    let err = run_with(
        &fake,
        CliAgentId::Opencode,
        PathBuf::from("C:/fake/opencode.exe"),
        "prompt",
        "call-timeout",
        &data_dir,
    )
    .unwrap_err();
    assert_eq!(err.kind, AiErrorKind::Timeout);
    assert_eq!(err.error_code().code_str(), "AI_TIMEOUT");
    assert_eq!(err.details()["agent_id"], "opencode");
    assert_eq!(err.details()["retryable"], true);

    // Invalid UTF-8 stdout -> AI_CLI_FAILED.
    let err = run_with(
        &fake,
        CliAgentId::Claude,
        PathBuf::from("C:/fake/claude.cmd"),
        "prompt",
        "call-utf8",
        &data_dir,
    )
    .unwrap_err();
    assert_eq!(err.kind, AiErrorKind::CliFailed);
    assert_eq!(err.details()["agent_id"], "claude");

    // Empty/whitespace stdout -> AI_CLI_FAILED.
    let err = run_with(
        &fake,
        CliAgentId::Claude,
        PathBuf::from("C:/fake/claude.cmd"),
        "prompt",
        "call-empty",
        &data_dir,
    )
    .unwrap_err();
    assert_eq!(err.kind, AiErrorKind::CliFailed);
    assert_eq!(err.details()["agent_id"], "claude");

    // Killed without an exit code -> AI_CLI_FAILED without an exit_code detail.
    let err = run_with(
        &fake,
        CliAgentId::Opencode,
        PathBuf::from("C:/fake/opencode.exe"),
        "prompt",
        "call-killed",
        &data_dir,
    )
    .unwrap_err();
    assert_eq!(err.kind, AiErrorKind::CliFailed);
    assert!(!err.details().as_object().unwrap().contains_key("exit_code"));

    // All arguments passed to the fake are the fixed table (never prompt content).
    for req in fake.requests() {
        assert_eq!(req.args, agent_spec(req.agent).args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(req.stdin.as_deref(), Some(b"prompt".as_slice()));
    }

    // Direct interpret_output checks: success returns exact text, trailing newline kept.
    let ok = ok_output("line1\nline2\n");
    assert_eq!(interpret_output(CliAgentId::Opencode, &ok, 1024).unwrap(), "line1\nline2\n");
    let err = interpret_output(CliAgentId::Opencode, &ok, 4).unwrap_err();
    assert_eq!(err.kind, AiErrorKind::BadResponse);
    let _ = fs::remove_dir_all(&data_dir);
}

// ---------------------------------------------------------------------------
// S2-07: real process (ProcessCliExecutor) - large stdin must not deadlock and
// the timeout covers the whole exchange (spawn + stdin + pipe drain).
// ---------------------------------------------------------------------------

fn process_request(
    binary: &str,
    args: &[&str],
    prompt: Vec<u8>,
    timeout_secs: u64,
    max_stdout_bytes: usize,
) -> CliRequest {
    CliRequest {
        agent: CliAgentId::Opencode,
        binary: PathBuf::from(binary),
        args: args.iter().map(|s| s.to_string()).collect(),
        stdin: Some(prompt),
        cwd: std::env::temp_dir(),
        timeout_secs,
        max_stdout_bytes,
    }
}

#[cfg(windows)]
#[test]
fn large_stdin_does_not_deadlock_against_a_streaming_filter() {
    use duyarga_ai::cli::ProcessCliExecutor;
    // `findstr /N .` echoes every line while still reading stdin: a prompt
    // larger than the pipe buffer deadlocked the old synchronous stdin write
    // (readers started only after write_all returned).
    let lines = 100_000usize;
    let prompt = "x\n".repeat(lines);
    let req = process_request(
        "cmd.exe",
        &["/C", "findstr", "/N", "."],
        prompt.into_bytes(),
        30,
        8 * 1024 * 1024,
    );
    let out = ProcessCliExecutor.run(&req).expect("process runs");
    assert!(!out.timed_out, "large stdin deadlocked the CLI exchange");
    assert_eq!(out.exit_code, Some(0));
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text.lines().count(), lines, "all echoed lines were drained");
}

#[cfg(unix)]
#[test]
fn large_stdin_does_not_deadlock_against_a_streaming_filter() {
    use duyarga_ai::cli::ProcessCliExecutor;
    let lines = 200_000usize;
    let prompt = "x\n".repeat(lines);
    let req = process_request(
        "/bin/cat",
        &[],
        prompt.clone().into_bytes(),
        30,
        8 * 1024 * 1024,
    );
    let out = ProcessCliExecutor.run(&req).expect("process runs");
    assert!(!out.timed_out, "large stdin deadlocked the CLI exchange");
    assert_eq!(out.exit_code, Some(0));
    assert_eq!(out.stdout, prompt.as_bytes());
}

#[cfg(windows)]
#[test]
fn timeout_applies_to_the_whole_exchange_even_with_blocked_stdin() {
    use duyarga_ai::cli::ProcessCliExecutor;
    use std::time::{Duration, Instant};
    let prompt = "y\n".repeat(200_000);
    let req = process_request(
        "cmd.exe",
        &["/C", "ping", "-n", "4", "127.0.0.1"],
        prompt.into_bytes(),
        1,
        1024 * 1024,
    );
    let started = Instant::now();
    let out = ProcessCliExecutor.run(&req).expect("process runs");
    assert!(out.timed_out, "timed out as expected");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "timeout must not wait for the blocked stdin writer"
    );
}

#[cfg(unix)]
#[test]
fn timeout_applies_to_the_whole_exchange_even_with_blocked_stdin() {
    use duyarga_ai::cli::ProcessCliExecutor;
    use std::time::{Duration, Instant};
    let prompt = "y\n".repeat(200_000);
    let req = process_request("/bin/sleep", &["10"], prompt.into_bytes(), 1, 1024 * 1024);
    let started = Instant::now();
    let out = ProcessCliExecutor.run(&req).expect("process runs");
    assert!(out.timed_out, "timed out as expected");
    assert!(started.elapsed() < Duration::from_secs(5));
}
