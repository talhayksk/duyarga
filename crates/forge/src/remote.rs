//! Remote URL parsing and sanitization (architecture §6.5: v1.0 accepts only
//! `https://github.com/...` and `git@github.com:...`; every other host is
//! `other` and module C stays off for that workspace). Sanitized URLs never
//! contain userinfo, query or fragment.

use duyarga_contract::vocab::GitRemoteKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRemote {
    pub kind: GitRemoteKind,
    pub host: Option<String>,
    pub owner: Option<String>,
    pub repo: Option<String>,
    pub url_sanitized: String,
}

const GITHUB_HOST: &str = "github.com";

fn valid_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg.len() <= 100
        && seg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && seg != "."
        && seg != ".."
}

fn split_owner_repo(path: &str) -> Option<(String, String)> {
    let trimmed = path.trim_matches('/');
    let trimmed = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    let mut parts = trimmed.split('/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if !valid_segment(owner) || !valid_segment(repo) {
        return None;
    }
    Some((owner.to_string(), repo.to_string()))
}

fn strip_userinfo(authority: &str) -> String {
    match authority.rsplit_once('@') {
        Some((_, host)) => host.to_string(),
        None => authority.to_string(),
    }
}

/// Parses a git remote URL (`git remote get-url` output).
pub fn parse_remote_url(raw: &str) -> ParsedRemote {
    let url = raw.trim();
    let empty = |sanitized: &str| ParsedRemote {
        kind: GitRemoteKind::Other,
        host: None,
        owner: None,
        repo: None,
        url_sanitized: sanitized.to_string(),
    };
    if url.is_empty() {
        return empty("");
    }

    // scp-like syntax: [user@]host:path (no scheme).
    if !url.contains("://") {
        if let Some((left, path)) = url.split_once(':') {
            let drive_like = left.len() == 1 && left.chars().all(|c| c.is_ascii_alphabetic());
            if !left.contains('/') && !drive_like && !path.starts_with('\\') {
                let host = left.rsplit_once('@').map(|(_, h)| h).unwrap_or(left).to_ascii_lowercase();
                let path = path.trim_start_matches('/');
                if host == GITHUB_HOST {
                    if let Some((owner, repo)) = split_owner_repo(path) {
                        let sanitized = format!("{GITHUB_HOST}:{owner}/{repo}");
                        return ParsedRemote {
                            kind: GitRemoteKind::Github,
                            host: Some(host),
                            owner: Some(owner),
                            repo: Some(repo),
                            url_sanitized: sanitized,
                        };
                    }
                }
                let (owner, repo) = match split_owner_repo(path) {
                    Some((o, r)) => (Some(o), Some(r)),
                    None => (None, None),
                };
                return ParsedRemote {
                    kind: GitRemoteKind::Other,
                    host: Some(host),
                    owner,
                    repo,
                    url_sanitized: url.to_string(),
                };
            }
        }
        // Local path or unparseable remote.
        return empty(url);
    }

    // scheme://[userinfo@]host[:port]/path[?query][#fragment]
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let rest_no_frag = rest.split(['?', '#']).next().unwrap_or(rest);
    let (authority, path) = match rest_no_frag.find('/') {
        Some(idx) => (&rest_no_frag[..idx], &rest_no_frag[idx..]),
        None => (rest_no_frag, ""),
    };
    let authority_clean = strip_userinfo(authority);
    let host_port = authority_clean.to_ascii_lowercase();
    let (host_only, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (h.to_string(), Some(p.to_string())),
        _ => (host_port.clone(), None),
    };
    let sanitized = match &port {
        Some(p) => format!("{scheme}://{host_only}:{p}{path}"),
        None => format!("{scheme}://{host_only}{path}"),
    };
    let scheme_lower = scheme.to_ascii_lowercase();
    let path_no_git = {
        let t = path.trim_matches('/');
        let stripped = t.strip_suffix(".git").unwrap_or(t);
        stripped.to_string()
    };

    if scheme_lower == "https" && host_only == GITHUB_HOST && port.is_none() {
        if let Some((owner, repo)) = split_owner_repo(path) {
            let sanitized = format!("https://{GITHUB_HOST}/{owner}/{repo}");
            return ParsedRemote {
                kind: GitRemoteKind::Github,
                host: Some(host_only),
                owner: Some(owner),
                repo: Some(repo),
                url_sanitized: sanitized,
            };
        }
    }
    let (owner, repo) = match split_owner_repo(path_no_git.as_str()) {
        Some((o, r)) => (Some(o), Some(r)),
        None => (None, None),
    };
    ParsedRemote {
        kind: GitRemoteKind::Other,
        host: Some(host_only),
        owner,
        repo,
        url_sanitized: sanitized,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_https_and_ssh_remotes_are_recognized_and_sanitized() {
        let https = parse_remote_url("https://github.com/talhayksk/duyarga.git");
        assert_eq!(https.kind, GitRemoteKind::Github);
        assert_eq!(https.owner.as_deref(), Some("talhayksk"));
        assert_eq!(https.repo.as_deref(), Some("duyarga"));
        assert_eq!(https.url_sanitized, "https://github.com/talhayksk/duyarga");

        let with_creds = parse_remote_url("https://user:ghp_secret@github.com/acme/app.git?x=1#f");
        assert_eq!(with_creds.kind, GitRemoteKind::Github);
        assert_eq!(with_creds.url_sanitized, "https://github.com/acme/app");
        assert!(!with_creds.url_sanitized.contains("user"));
        assert!(!with_creds.url_sanitized.contains("secret"));

        let ssh = parse_remote_url("git@github.com:acme/app.git");
        assert_eq!(ssh.kind, GitRemoteKind::Github);
        assert_eq!(ssh.owner.as_deref(), Some("acme"));
        assert_eq!(ssh.repo.as_deref(), Some("app"));
        assert_eq!(ssh.url_sanitized, "github.com:acme/app");

        let ssh_url = parse_remote_url("ssh://git@github.com/acme/app.git");
        assert_eq!(ssh_url.kind, GitRemoteKind::Other, "only https and scp-like github are accepted");
    }

    #[test]
    fn other_hosts_and_invalid_github_paths_are_other() {
        let gitlab = parse_remote_url("https://gitlab.com/group/project.git");
        assert_eq!(gitlab.kind, GitRemoteKind::Other);
        assert_eq!(gitlab.host.as_deref(), Some("gitlab.com"));
        assert_eq!(gitlab.owner.as_deref(), Some("group"));
        assert_eq!(gitlab.repo.as_deref(), Some("project"));

        let http = parse_remote_url("http://github.com/acme/app");
        assert_eq!(http.kind, GitRemoteKind::Other);

        let missing_repo = parse_remote_url("https://github.com/acme");
        assert_eq!(missing_repo.kind, GitRemoteKind::Other);

        let local = parse_remote_url("C:\\repos\\local");
        assert_eq!(local.kind, GitRemoteKind::Other);
        assert_eq!(local.host, None);

        let empty = parse_remote_url("   ");
        assert_eq!(empty.kind, GitRemoteKind::Other);
        assert_eq!(empty.url_sanitized, "");
    }
}
