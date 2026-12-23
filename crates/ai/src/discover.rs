//! Discovery of AI already installed on this machine (#33, architecture §12.4):
//! the closed CLI agent allowlist (PATH filesystem lookup only — binaries are
//! never executed, not even `--version`) and the four fixed loopback
//! OpenAI-compatible endpoints (`GET /models`, reachable ones only).
//!
//! No project data is sent and no approval/consent gate applies.

use crate::cli::{CliExecutor, CLI_AGENTS};
use crate::local::{probe_endpoint, EndpointProbe, LOCAL_ENDPOINTS};
use duyarga_contract::commands::{AiDiscoveryResult, CliAgentInfo, LocalEndpointInfo};
use duyarga_contract::vocab::CliAgentId;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Windows PATH resolution: `<name>.exe` first, then `<name>.cmd`. `.bat` and
/// `.ps1` shims are never accepted.
#[cfg(windows)]
fn find_in_dir(dir: &Path, binary_name: &str) -> Option<PathBuf> {
    for suffix in [".exe", ".cmd"] {
        let candidate = dir.join(format!("{binary_name}{suffix}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Unix PATH resolution: a regular file with the executable bit set.
#[cfg(unix)]
fn find_in_dir(dir: &Path, binary_name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let candidate = dir.join(binary_name);
    match std::fs::metadata(&candidate) {
        Ok(meta) if meta.is_file() && (meta.permissions().mode() & 0o111) != 0 => Some(candidate),
        _ => None,
    }
}

#[cfg(not(any(windows, unix)))]
fn find_in_dir(dir: &Path, binary_name: &str) -> Option<PathBuf> {
    let candidate = dir.join(binary_name);
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

fn absolute_path(path: PathBuf) -> Option<PathBuf> {
    if path.is_absolute() {
        Some(path)
    } else {
        std::env::current_dir().ok().map(|cwd| cwd.join(path))
    }
}

/// Searches an explicit PATH value (split with the platform separator) for the
/// allowlisted binary of `agent`. Filesystem only: nothing is executed.
pub fn locate_agent_in(agent: CliAgentId, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let path_var = path_var?;
    let binary_name = crate::cli::agent_spec(agent).binary_name;
    for dir in std::env::split_paths(path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        if let Some(found) = find_in_dir(&dir, binary_name) {
            return absolute_path(found);
        }
    }
    None
}

/// Searches the process PATH for the allowlisted binary of `agent`.
pub fn locate_agent(agent: CliAgentId) -> Option<PathBuf> {
    let path = std::env::var_os("PATH");
    locate_agent_in(agent, path.as_deref())
}

/// Discovers all four allowlisted agents against an explicit PATH value (used
/// by the PATH-filesystem tests; nothing is executed).
pub fn discover_cli_agents_with(path_var: Option<&OsStr>) -> Vec<CliAgentInfo> {
    CLI_AGENTS
        .iter()
        .map(|spec| {
            let located = locate_agent_in(spec.id, path_var);
            CliAgentInfo {
                id: spec.id,
                display_name: spec.display_name.to_string(),
                found: located.is_some(),
                binary_path: located.map(|p| p.to_string_lossy().to_string()),
            }
        })
        .collect()
}

/// `ai.discover`: all four allowlisted CLI agents (found or not, in fixed
/// order) and only the reachable fixed local endpoints with their models.
/// Path lookup goes through the injected `CliExecutor`; local endpoints go
/// through the injected `EndpointProbe` (no real process or socket in tests).
pub fn discover(cli: &dyn CliExecutor, probe: &dyn EndpointProbe) -> AiDiscoveryResult {
    let cli_agents: Vec<CliAgentInfo> = CLI_AGENTS
        .iter()
        .map(|spec| {
            let located = cli.locate(spec.id);
            CliAgentInfo {
                id: spec.id,
                display_name: spec.display_name.to_string(),
                found: located.is_some(),
                binary_path: located.map(|p| p.to_string_lossy().to_string()),
            }
        })
        .collect();
    let mut local_endpoints = Vec::new();
    for endpoint in LOCAL_ENDPOINTS {
        if let Ok((found, models)) = probe_endpoint(probe, endpoint.base_url) {
            local_endpoints.push(LocalEndpointInfo {
                id: found.id.to_string(),
                display_name: found.display_name.to_string(),
                base_url: found.base_url.to_string(),
                models,
            });
        }
    }
    AiDiscoveryResult {
        cli_agents,
        local_endpoints,
    }
}
