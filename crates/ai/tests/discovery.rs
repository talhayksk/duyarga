//! #33 discovery invariants (architecture §12.8): fixed CLI agent allowlist,
//! PATH lookup is filesystem-only (binaries are never executed), fixed local
//! candidates and bounded model lists. No real process runs, no socket opens.

use duyarga_ai::cli::{CliExecutor, CliOutput, CliRequest, CLI_AGENTS};
use duyarga_ai::discover::{discover, discover_cli_agents_with};
use duyarga_ai::error::{AiError, AiErrorKind};
use duyarga_ai::local::{EndpointProbe, LOCAL_ENDPOINTS};
use duyarga_contract::vocab::CliAgentId;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-ai-discovery-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn agent_table_is_fixed_and_ordered() {
    let ids: Vec<CliAgentId> = CLI_AGENTS.iter().map(|s| s.id).collect();
    assert_eq!(
        ids,
        vec![
            CliAgentId::Opencode,
            CliAgentId::Claude,
            CliAgentId::Codex,
            CliAgentId::Gemini
        ]
    );
    let binaries: Vec<&str> = CLI_AGENTS.iter().map(|s| s.binary_name).collect();
    assert_eq!(binaries, vec!["opencode", "claude", "codex", "gemini"]);
    // The discovery order and the spec table are the same closed allowlist.
    let endpoint_ids: Vec<&str> = LOCAL_ENDPOINTS.iter().map(|e| e.id).collect();
    assert_eq!(endpoint_ids, vec!["ollama", "lmstudio", "llamacpp", "vllm"]);
}

#[test]
fn path_lookup_is_filesystem_only_and_never_executes_anything() {
    let root = temp_dir("path-scan");
    let bin1 = root.join("bin1");
    let bin2 = root.join("bin2");
    fs::create_dir_all(&bin1).unwrap();
    fs::create_dir_all(&bin2).unwrap();

    // Poison markers: if any binary were executed these files would appear.
    let marker = root.join("POISON_EXECUTED");
    let poison_script = format!(
        "@echo off\r\necho executed > \"{}\"\r\n",
        marker.to_string_lossy()
    );

    #[cfg(windows)]
    {
        // opencode.exe in bin1 (a plain file: never run by discovery).
        fs::write(bin1.join("opencode.exe"), &poison_script).unwrap();
        // claude: only a .ps1 in bin1 (must be ignored), a .cmd in bin2 (found).
        fs::write(bin1.join("claude.ps1"), &poison_script).unwrap();
        fs::write(bin2.join("claude.cmd"), &poison_script).unwrap();
        // codex: a directory named codex.exe is not a file -> not found.
        fs::create_dir_all(bin1.join("codex.exe")).unwrap();
        // gemini: .exe in bin1.
        fs::write(bin1.join("gemini.exe"), &poison_script).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let write_exec = |path: &std::path::Path, mode: u32| {
            fs::write(path, &poison_script).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        write_exec(&bin1.join("opencode"), 0o755);
        // claude: .ps1 ignored; a non-executable file in bin1 is ignored; an
        // executable file in bin2 is found.
        fs::write(bin1.join("claude.ps1"), &poison_script).unwrap();
        fs::write(bin1.join("claude"), &poison_script).unwrap();
        fs::set_permissions(bin1.join("claude"), fs::Permissions::from_mode(0o644)).unwrap();
        write_exec(&bin2.join("claude"), 0o755);
        // codex: directory is not a file -> not found.
        fs::create_dir_all(bin1.join("codex")).unwrap();
        write_exec(&bin1.join("gemini"), 0o755);
    }
    #[cfg(not(any(windows, unix)))]
    {
        fs::write(bin1.join("opencode"), &poison_script).unwrap();
        fs::write(bin1.join("claude.ps1"), &poison_script).unwrap();
        fs::write(bin2.join("claude.cmd"), &poison_script).unwrap();
        fs::create_dir_all(bin1.join("codex")).unwrap();
        fs::write(bin1.join("gemini"), &poison_script).unwrap();
    }

    let path_var = std::env::join_paths([&bin1, &bin2]).unwrap();
    let agents = discover_cli_agents_with(Some(path_var.as_os_str()));
    assert_eq!(agents.len(), 4);
    let ids: Vec<CliAgentId> = agents.iter().map(|a| a.id).collect();
    assert_eq!(
        ids,
        vec![
            CliAgentId::Opencode,
            CliAgentId::Claude,
            CliAgentId::Codex,
            CliAgentId::Gemini
        ]
    );

    let by = |id: CliAgentId| agents.iter().find(|a| a.id == id).unwrap();
    #[cfg(windows)]
    {
        let opencode = by(CliAgentId::Opencode);
        assert!(opencode.found);
        let opencode_path = PathBuf::from(opencode.binary_path.as_deref().unwrap());
        assert!(opencode_path.is_absolute(), "binary_path must be absolute");
        assert!(opencode_path.ends_with("opencode.exe"));

        // .ps1 is never accepted; the .cmd shim in bin2 is found instead.
        let claude = by(CliAgentId::Claude);
        assert!(claude.found);
        let claude_path = PathBuf::from(claude.binary_path.as_deref().unwrap());
        assert!(claude_path.is_absolute());
        assert!(claude_path.ends_with("claude.cmd"), "found {:?}", claude_path);
        assert!(claude_path.starts_with(fs::canonicalize(&bin2).unwrap_or_else(|_| bin2.clone()))
            || claude_path.starts_with(&bin2));

        let codex = by(CliAgentId::Codex);
        assert!(!codex.found, "a directory named codex.exe is not a binary");
        assert!(codex.binary_path.is_none());

        let gemini = by(CliAgentId::Gemini);
        assert!(gemini.found);
        assert!(PathBuf::from(gemini.binary_path.as_deref().unwrap()).ends_with("gemini.exe"));
    }
    #[cfg(unix)]
    {
        let opencode = by(CliAgentId::Opencode);
        assert!(opencode.found);
        assert!(PathBuf::from(opencode.binary_path.as_deref().unwrap()).is_absolute());
        let claude = by(CliAgentId::Claude);
        assert!(claude.found);
        let claude_path = PathBuf::from(claude.binary_path.as_deref().unwrap());
        assert!(claude_path.starts_with(&bin2), "found {:?}", claude_path);
        assert!(!by(CliAgentId::Codex).found);
        assert!(by(CliAgentId::Gemini).found);
    }

    // A PATH that only holds a .ps1 shim for claude never reports it as found.
    let only_ps1 = root.join("only-ps1");
    fs::create_dir_all(&only_ps1).unwrap();
    fs::write(only_ps1.join("claude.ps1"), &poison_script).unwrap();
    let agents = discover_cli_agents_with(Some(only_ps1.as_os_str()));
    assert!(agents.iter().all(|a| !a.found));

    // Nothing was executed: the poison marker was never created.
    assert!(!marker.exists(), "discovery must never execute a binary");
    let _ = fs::remove_dir_all(&root);
}

#[derive(Default)]
struct FakeProbe {
    models: HashMap<String, Result<Vec<String>, ()>>,
    probed: Mutex<Vec<String>>,
}

impl EndpointProbe for FakeProbe {
    fn probe(&self, base_url: &str) -> Result<Vec<String>, AiError> {
        self.probed.lock().unwrap().push(base_url.to_string());
        match self.models.get(base_url) {
            Some(Ok(models)) => Ok(models.clone()),
            _ => Err(AiError::new(AiErrorKind::LocalUnavailable, "unreachable")),
        }
    }
}

struct FakeCli {
    available: Vec<CliAgentId>,
}

impl CliExecutor for FakeCli {
    fn locate(&self, agent: CliAgentId) -> Option<PathBuf> {
        if self.available.contains(&agent) {
            Some(std::env::temp_dir().join("duyarga-fake-bin").join(format!("{}.exe", agent.as_str())))
        } else {
            None
        }
    }
    fn run(&self, _request: &CliRequest) -> Result<CliOutput, AiError> {
        panic!("discovery must never run a CLI agent");
    }
}

#[test]
fn discovery_returns_only_reachable_endpoints_with_bounded_model_lists() {
    let mut probe = FakeProbe::default();
    // ollama: 60 models, a duplicate, an empty id, a whitespace id and a long id.
    let mut ollama: Vec<String> = vec!["  ".into(), "".into()];
    ollama.push("llama3.2".into());
    ollama.push("llama3.2".into()); // duplicate
    ollama.push(format!("long-{}", "x".repeat(300)));
    for i in 0..60 {
        ollama.push(format!("model-{i}"));
    }
    probe.models.insert("http://127.0.0.1:11434/v1".into(), Ok(ollama));
    // lmstudio: unreachable.
    probe.models.insert("http://127.0.0.1:1234/v1".into(), Err(()));
    // llamacpp: reachable but empty list -> treated as unreachable, omitted.
    probe.models.insert("http://127.0.0.1:8080/v1".into(), Ok(vec![" ".into()]));
    // vllm: reachable with two models.
    probe
        .models
        .insert("http://127.0.0.1:8000/v1".into(), Ok(vec!["qwen2.5-coder".into(), "mistral".into()]));

    let cli = FakeCli {
        available: vec![CliAgentId::Opencode, CliAgentId::Gemini],
    };
    let result = discover(&cli, &probe);

    // All four agents are returned in fixed order with found/binary_path.
    let agent_ids: Vec<&str> = result.cli_agents.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(agent_ids, vec!["opencode", "claude", "codex", "gemini"]);
    assert!(result.cli_agents[0].found);
    assert!(result.cli_agents[0].binary_path.is_some());
    assert!(!result.cli_agents[1].found);
    assert!(result.cli_agents[1].binary_path.is_none());
    assert!(!result.cli_agents[2].found);
    assert!(result.cli_agents[3].found);

    // Only reachable endpoints with a non-empty model list (fixed candidate order).
    let endpoints: Vec<(&str, &str, &str)> = result
        .local_endpoints
        .iter()
        .map(|e| (e.id.as_str(), e.display_name.as_str(), e.base_url.as_str()))
        .collect();
    assert_eq!(
        endpoints,
        vec![
            ("ollama", "Ollama", "http://127.0.0.1:11434/v1"),
            ("vllm", "vLLM", "http://127.0.0.1:8000/v1"),
        ]
    );
    let ollama_models = &result.local_endpoints[0].models;
    assert_eq!(ollama_models.len(), 50, "at most 50 models");
    assert_eq!(ollama_models[0], "llama3.2");
    assert_eq!(
        ollama_models.iter().filter(|m| m.as_str() == "llama3.2").count(),
        1,
        "duplicates removed"
    );
    assert!(ollama_models.iter().all(|m| !m.trim().is_empty()));
    assert!(ollama_models.iter().all(|m| m.chars().count() <= 128));
    assert!(
        ollama_models.iter().any(|m| m.starts_with("long-") && m.chars().count() == 128),
        "long model ids are capped at 128 characters"
    );
    assert!(!ollama_models.iter().any(|m| m == "model-49" || m == "model-59"));
    assert_eq!(result.local_endpoints[1].models, vec!["qwen2.5-coder", "mistral"]);
    let ids: Vec<&str> = result.local_endpoints.iter().map(|e| e.id.as_str()).collect();
    assert!(!ids.contains(&"lmstudio"), "unreachable endpoint is omitted");
    assert!(!ids.contains(&"llamacpp"), "an empty model list means not reachable");

    // Only the four fixed candidates were ever probed.
    let probed = probe.probed.lock().unwrap().clone();
    assert_eq!(
        probed,
        vec![
            "http://127.0.0.1:11434/v1",
            "http://127.0.0.1:1234/v1",
            "http://127.0.0.1:8080/v1",
            "http://127.0.0.1:8000/v1",
        ]
    );
}
