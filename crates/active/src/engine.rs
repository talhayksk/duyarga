//! The run loop of authorized active testing (architecture A6): executes the
//! closed control catalog inside the authorized scope, budget, rate limit and
//! stop token. `core` supplies a [`RunSink`] that persists every request and
//! finding (single write gate) and emits `evt.active.progress`.
//!
//! Order before EVERY request (HTTP request, redirect hop or TLS handshake):
//! 1. stop token checked → stopped;
//! 2. `ScopedClient::prepare` validates method allowlist + scope and resolves
//!    the host once (pinned IP) — an out-of-scope URL is never sent;
//! 3. token-bucket rate limiter (`acquire`, cancellable while waiting);
//! 4. `Budget::try_consume()` (exact cap; exhausted → run ends `completed`
//!    with stop reason `budget_exhausted`);
//! 5. send; record the request (seq, summaries) through the sink.
//!
//! Redirects are followed manually for `security_headers_config` / HSTS GETs
//! (at most 3 hops, each re-checked against the scope; an out-of-scope
//! `Location` is never requested and the whole run ends
//! `stopped_out_of_scope`). `auth_required_probe` and `input_reflection_probe`
//! do not follow redirects (3xx is "no finding" for them).

use crate::budget::Budget;
use crate::cancel::CancellationToken;
use crate::catalog::{self, FindingCandidate, SeenFindings};
use crate::client::{ClientResponse, ScopedClient};
use crate::error::ActiveErrorKind;
use crate::rate::{Clock, RateLimiter, Sleeper};
use crate::scope::{self, Target};
use crate::tls::{TlsError, TlsErrorKind, TlsInfo, TlsProber};
use crate::transport::HttpMethod;
use crate::{MAX_EXCERPT_CHARS, MAX_REDIRECTS};
use duyarga_contract::vocab::{ActiveCheckClass, ActiveRunStatus};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Stop reason wire values stored in `active_runs.stop_reason`.
pub const STOP_BUDGET_EXHAUSTED: &str = "budget_exhausted";
pub const STOP_STOPPED_BY_USER: &str = "stopped_by_user";
pub const STOP_OUT_OF_SCOPE_REDIRECT: &str = "out_of_scope_redirect";
pub const STOP_NETWORK_ERROR: &str = "network_error";
pub const STOP_INTERRUPTED: &str = "interrupted";

/// One user-supplied reflection probe validated by `core`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflectionProbeSpec {
    pub path: String,
    pub param: String,
}

#[derive(Debug, Clone)]
pub struct RunPlan {
    pub run_id: String,
    pub targets: Vec<Target>,
    pub check_classes: Vec<ActiveCheckClass>,
    pub budget_requests: u32,
    pub rate_limit_per_sec: u32,
    pub protected_paths: Vec<String>,
    pub reflection_probes: Vec<ReflectionProbeSpec>,
}

/// Safe request summary (`active_test_requests.request_summary_json`): method,
/// path (+ query), and the fixed safe headers. Never credentials or bodies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestSummary {
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

/// Selected response facts (`active_test_requests.response_summary_json`).
/// `set-cookie` values are reduced to the cookie name + attributes and the
/// excerpt is masked by `core` before it is persisted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ResponseSummary {
    #[serde(default)]
    pub status: Option<u16>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub length: usize,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub excerpt: Option<String>,
    /// TLS probe note (version / certificate expiry / handshake failure).
    #[serde(default)]
    pub note: Option<String>,
}

/// One executed request as handed to the sink.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestRecord {
    pub seq: u32,
    pub check_class: ActiveCheckClass,
    /// `GET` | `HEAD` | `OPTIONS` | `TLS`.
    pub method: String,
    pub url: String,
    pub host: String,
    pub request_summary: RequestSummary,
    pub response_summary: Option<ResponseSummary>,
    pub status_code: Option<u16>,
    pub duration_ms: Option<u64>,
}

/// Persistence + progress sink implemented by `core`.
pub trait RunSink: Send + Sync {
    fn request_recorded(&self, record: &RequestRecord);
    fn finding_found(&self, candidate: &FindingCandidate);
}

pub struct RunDeps<'a> {
    pub client: &'a ScopedClient,
    pub tls: &'a dyn TlsProber,
    pub clock: &'a dyn Clock,
    pub sleeper: &'a dyn Sleeper,
    pub cancel: &'a CancellationToken,
    pub sink: &'a dyn RunSink,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunOutcome {
    pub status: ActiveRunStatus,
    pub stop_reason: Option<String>,
    pub requests_sent: u32,
    pub findings_count: u32,
}

enum Flow<T> {
    Continue(T),
    Stopped,
    OutOfScope,
    BudgetExhausted,
    Network,
}

impl<T> Flow<T> {
    fn unit(self) -> Flow<()> {
        match self {
            Flow::Continue(_) => Flow::Continue(()),
            Flow::Stopped => Flow::Stopped,
            Flow::OutOfScope => Flow::OutOfScope,
            Flow::BudgetExhausted => Flow::BudgetExhausted,
            Flow::Network => Flow::Network,
        }
    }
}

struct RunState<'a> {
    plan: &'a RunPlan,
    client: &'a ScopedClient,
    tls: &'a dyn TlsProber,
    clock: &'a dyn Clock,
    sleeper: &'a dyn Sleeper,
    cancel: &'a CancellationToken,
    sink: &'a dyn RunSink,
    budget: Budget,
    rate: RateLimiter,
    seq: u32,
    findings: u32,
    seen: SeenFindings,
    run_id: String,
}

/// Executes one active run synchronously and returns its outcome. `core` runs
/// this on a background thread with an `Arc` snapshot of its dependencies.
pub fn execute_run(plan: &RunPlan, deps: RunDeps<'_>) -> RunOutcome {
    let mut st = RunState {
        plan,
        client: deps.client,
        tls: deps.tls,
        clock: deps.clock,
        sleeper: deps.sleeper,
        cancel: deps.cancel,
        sink: deps.sink,
        budget: Budget::new(plan.budget_requests),
        rate: RateLimiter::new(plan.rate_limit_per_sec),
        seq: 0,
        findings: 0,
        seen: SeenFindings::new(),
        run_id: plan.run_id.clone(),
    };
    let stop = st.run();
    let (status, stop_reason) = match stop {
        Some((status, reason)) => (status, Some(reason.to_string())),
        None => (ActiveRunStatus::Completed, None),
    };
    RunOutcome {
        status,
        stop_reason,
        requests_sent: st.budget.sent(),
        findings_count: st.findings,
    }
}

impl<'a> RunState<'a> {
    fn run(&mut self) -> Option<(ActiveRunStatus, &'static str)> {
        let classes = self.plan.check_classes.clone();
        for class in classes {
            if self.cancel.is_cancelled() {
                return Some((ActiveRunStatus::Stopped, STOP_STOPPED_BY_USER));
            }
            let flow: Flow<()> = match class {
                ActiveCheckClass::SecurityHeadersConfig => self.run_security_headers(),
                ActiveCheckClass::TlsBasics => self.run_tls_basics(),
                ActiveCheckClass::AuthRequiredProbe => self.run_auth_probes(),
                ActiveCheckClass::InputReflectionProbe => self.run_reflection_probes(),
            };
            match flow {
                Flow::Continue(()) => {}
                Flow::Stopped => return Some((ActiveRunStatus::Stopped, STOP_STOPPED_BY_USER)),
                Flow::OutOfScope => {
                    return Some((ActiveRunStatus::StoppedOutOfScope, STOP_OUT_OF_SCOPE_REDIRECT))
                }
                Flow::BudgetExhausted => {
                    return Some((ActiveRunStatus::Completed, STOP_BUDGET_EXHAUSTED))
                }
                Flow::Network => return Some((ActiveRunStatus::Failed, STOP_NETWORK_ERROR)),
            }
            if self.cancel.is_cancelled() {
                return Some((ActiveRunStatus::Stopped, STOP_STOPPED_BY_USER));
            }
        }
        None
    }

    // -- one HTTP request (no redirect handling) --------------------------------

    fn request(&mut self, class: ActiveCheckClass, method: HttpMethod, raw_url: &str) -> Flow<(u32, ClientResponse)> {
        if self.cancel.is_cancelled() {
            return Flow::Stopped;
        }
        let prepared = match self.client.prepare(method, raw_url) {
            Ok(p) => p,
            Err(e) if e.kind == ActiveErrorKind::OutOfScope => return Flow::OutOfScope,
            Err(_) => return Flow::Network,
        };
        if !self.rate.acquire(self.clock, self.sleeper, self.cancel) {
            return Flow::Stopped;
        }
        if !self.budget.try_consume() {
            return Flow::BudgetExhausted;
        }
        let seq = self.seq + 1;
        self.seq = seq;
        let request_summary = prepared.summary();
        let url = prepared.url_string.clone();
        let host = prepared.host.clone();
        match self.client.send(&prepared) {
            Ok(response) => {
                let excerpt = if response.body.is_empty() {
                    None
                } else {
                    Some(catalog::excerpt_first(&response.body_text(), MAX_EXCERPT_CHARS))
                };
                let summary = build_response_summary(&response, excerpt.clone());
                let record = RequestRecord {
                    seq,
                    check_class: class,
                    method: method.as_str().to_string(),
                    url: url.clone(),
                    host,
                    request_summary,
                    response_summary: Some(summary),
                    status_code: Some(response.status),
                    duration_ms: Some(response.duration_ms),
                };
                self.sink.request_recorded(&record);
                Flow::Continue((seq, response))
            }
            Err(err) => {
                let record = RequestRecord {
                    seq,
                    check_class: class,
                    method: method.as_str().to_string(),
                    url,
                    host,
                    request_summary,
                    response_summary: None,
                    status_code: None,
                    duration_ms: None,
                };
                self.sink.request_recorded(&record);
                let _ = err;
                Flow::Network
            }
        }
    }

    // -- manual redirect following (max 3, each hop scope-checked) ---------------

    fn request_with_redirects(
        &mut self,
        class: ActiveCheckClass,
        method: HttpMethod,
        start_url: &str,
    ) -> Flow<(u32, ClientResponse, String)> {
        let mut current = start_url.to_string();
        let mut redirects: u32 = 0;
        loop {
            let (seq, response) = match self.request(class, method, &current) {
                Flow::Continue(v) => v,
                Flow::Stopped => return Flow::Stopped,
                Flow::OutOfScope => return Flow::OutOfScope,
                Flow::BudgetExhausted => return Flow::BudgetExhausted,
                Flow::Network => return Flow::Network,
            };
            if (300..400).contains(&response.status) {
                if let Some(location) = response.header("location") {
                    if redirects < MAX_REDIRECTS {
                        let next = reqwest::Url::parse(&current).and_then(|base| base.join(location.trim()));
                        match next {
                            Ok(next_url) if matches!(next_url.scheme(), "http" | "https") => {
                                if !self.client.in_scope(&next_url) {
                                    // The redirect target is outside the authorized scope:
                                    // nothing is sent to it and the run stops here.
                                    return Flow::OutOfScope;
                                }
                                current = next_url.to_string();
                                redirects += 1;
                                continue;
                            }
                            _ => {}
                        }
                    }
                    // Malformed / non-http Location or redirect budget used up: treat
                    // the 3xx response as the final response of this request.
                }
            }
            return Flow::Continue((seq, response, current));
        }
    }

    fn record_finding(&mut self, candidate: FindingCandidate) {
        self.findings += 1;
        self.sink.finding_found(&candidate);
    }

    // -- control classes ---------------------------------------------------------

    fn run_security_headers(&mut self) -> Flow<()> {
        let class = ActiveCheckClass::SecurityHeadersConfig;
        let targets = self.plan.targets.clone();
        for target in targets {
            let base = format!("{}{}", target.origin, target.path_prefix);
            let is_https = target.origin.starts_with("https://");
            let host = origin_host(&target.origin);
            // GET: header analysis
            let (seq, response, final_url) = match self.request_with_redirects(class, HttpMethod::Get, &base) {
                Flow::Continue(v) => v,
                other => return other.unit(),
            };
            let excerpt = if response.body.is_empty() {
                None
            } else {
                Some(catalog::excerpt_first(&response.body_text(), MAX_EXCERPT_CHARS))
            };
            let mut candidates = Vec::new();
            catalog::analyze_security_headers(
                &final_url,
                &host,
                is_https,
                seq,
                "GET",
                &response.headers,
                excerpt.as_deref(),
                &mut self.seen,
                &mut candidates,
            );
            for c in candidates {
                self.record_finding(c);
            }
            // OPTIONS: Allow header info
            let (seq, response, final_url) = match self.request_with_redirects(class, HttpMethod::Options, &base) {
                Flow::Continue(v) => v,
                other => return other.unit(),
            };
            let mut candidates = Vec::new();
            catalog::analyze_options_allow(
                &final_url,
                &host,
                seq,
                "OPTIONS",
                &response.headers,
                None,
                &mut self.seen,
                &mut candidates,
            );
            for c in candidates {
                self.record_finding(c);
            }
        }
        Flow::Continue(())
    }

    fn tls_handshake(&mut self, origin: &str, host: &str, port: u16) -> Flow<(u32, Result<TlsInfo, TlsError>)> {
        if self.cancel.is_cancelled() {
            return Flow::Stopped;
        }
        let ip = match self.client.resolve_host(host, port) {
            Ok(ip) => ip,
            Err(_) => return Flow::Network,
        };
        if !self.rate.acquire(self.clock, self.sleeper, self.cancel) {
            return Flow::Stopped;
        }
        if !self.budget.try_consume() {
            return Flow::BudgetExhausted;
        }
        let seq = self.seq + 1;
        self.seq = seq;
        let result = self.tls.probe(host, port, ip, crate::REQUEST_TIMEOUT_MS);
        let (note, duration_ms) = match &result {
            Ok(info) => (
                format!(
                    "TLS el sıkışma: {} · sertifika doğrulandı{}",
                    info.protocol_version,
                    info.certificate_not_after_unix
                        .map(|ts| format!(
                            " · bitiş: {}",
                            chrono::DateTime::from_timestamp(ts, 0)
                                .map(|d| d.format("%Y-%m-%d").to_string())
                                .unwrap_or_else(|| ts.to_string())
                        ))
                        .unwrap_or_default()
                ),
                Some(info.handshake_ms),
            ),
            Err(err) => (format!("TLS el sıkışma hatası: {}", catalog::truncate_chars(&err.message, 160)), None),
        };
        let record = RequestRecord {
            seq,
            check_class: ActiveCheckClass::TlsBasics,
            method: "TLS".to_string(),
            url: origin.to_string(),
            host: host.to_string(),
            request_summary: RequestSummary {
                method: "TLS".to_string(),
                path: format!("{host}:{port}"),
                headers: BTreeMap::new(),
            },
            response_summary: Some(ResponseSummary {
                status: None,
                content_type: None,
                length: 0,
                headers: BTreeMap::new(),
                excerpt: None,
                note: Some(note),
            }),
            status_code: None,
            duration_ms,
        };
        self.sink.request_recorded(&record);
        Flow::Continue((seq, result))
    }

    fn run_tls_basics(&mut self) -> Flow<()> {
        let class = ActiveCheckClass::TlsBasics;
        let targets = self.plan.targets.clone();
        let now_unix = (self.clock.now_ms() / 1000) as i64;
        for target in targets {
            // Plain http targets have no TLS: the class is a no-op for them.
            if !target.origin.starts_with("https://") {
                continue;
            }
            let (host, port) = origin_host_port(&target.origin);
            match self.tls_handshake(&target.origin, &host, port) {
                Flow::Continue((seq, Ok(info))) => {
                    let mut candidates = Vec::new();
                    catalog::analyze_tls_info(
                        &target.origin,
                        &host,
                        seq,
                        &info,
                        now_unix,
                        &mut self.seen,
                        &mut candidates,
                    );
                    for c in candidates {
                        self.record_finding(c);
                    }
                }
                Flow::Continue((seq, Err(err))) => match err.kind {
                    TlsErrorKind::CertificateInvalid | TlsErrorKind::LegacyProtocol => {
                        let mut candidates = Vec::new();
                        catalog::analyze_tls_failure(
                            &target.origin,
                            &host,
                            seq,
                            err.kind,
                            &err.message,
                            &mut self.seen,
                            &mut candidates,
                        );
                        for c in candidates {
                            self.record_finding(c);
                        }
                    }
                    TlsErrorKind::Network | TlsErrorKind::Timeout => return Flow::Network,
                },
                other => return other.unit(),
            }
            // HSTS check on the https GET response (shared rule with the header class).
            let base = format!("{}{}", target.origin, target.path_prefix);
            let (seq, response, final_url) = match self.request_with_redirects(class, HttpMethod::Get, &base) {
                Flow::Continue(v) => v,
                other => return other.unit(),
            };
            let excerpt = if response.body.is_empty() {
                None
            } else {
                Some(catalog::excerpt_first(&response.body_text(), MAX_EXCERPT_CHARS))
            };
            let mut candidates = Vec::new();
            catalog::analyze_hsts_only(
                class,
                &final_url,
                &host,
                seq,
                "GET",
                &response.headers,
                excerpt.as_deref(),
                &mut self.seen,
                &mut candidates,
            );
            for c in candidates {
                self.record_finding(c);
            }
        }
        Flow::Continue(())
    }

    fn run_auth_probes(&mut self) -> Flow<()> {
        let class = ActiveCheckClass::AuthRequiredProbe;
        let targets = self.plan.targets.clone();
        let paths = self.plan.protected_paths.clone();
        for target in targets {
            let host = origin_host(&target.origin);
            for path in &paths {
                if !scope::path_in_prefix(path, &target.path_prefix) {
                    continue;
                }
                let url = format!("{}{}", target.origin, path);
                // No redirect following: 401/403/3xx are "no finding".
                let (seq, response) = match self.request(class, HttpMethod::Get, &url) {
                    Flow::Continue(v) => v,
                    other => return other.unit(),
                };
                let excerpt = if response.body.is_empty() {
                    None
                } else {
                    Some(catalog::excerpt_first(&response.body_text(), MAX_EXCERPT_CHARS))
                };
                let mut candidates = Vec::new();
                catalog::analyze_auth_probe(
                    &url,
                    &host,
                    path,
                    seq,
                    "GET",
                    &response,
                    excerpt.as_deref(),
                    &mut self.seen,
                    &mut candidates,
                );
                for c in candidates {
                    self.record_finding(c);
                }
            }
        }
        Flow::Continue(())
    }

    fn run_reflection_probes(&mut self) -> Flow<()> {
        let class = ActiveCheckClass::InputReflectionProbe;
        let targets = self.plan.targets.clone();
        let probes = self.plan.reflection_probes.clone();
        for target in targets {
            let host = origin_host(&target.origin);
            for (index, probe) in probes.iter().enumerate() {
                if !scope::path_in_prefix(&probe.path, &target.path_prefix) {
                    continue;
                }
                // Benign, alphanumeric marker only; no script/event handler payload.
                let marker = catalog::reflection_marker(&self.run_id, index, self.seq + 1);
                let url = format!("{}{}?{}={}", target.origin, probe.path, probe.param, marker);
                let (seq, response) = match self.request(class, HttpMethod::Get, &url) {
                    Flow::Continue(v) => v,
                    other => return other.unit(),
                };
                let mut candidates = Vec::new();
                catalog::analyze_reflection(
                    &url,
                    &host,
                    &probe.param,
                    seq,
                    "GET",
                    &response,
                    &marker,
                    &mut self.seen,
                    &mut candidates,
                );
                for c in candidates {
                    self.record_finding(c);
                }
            }
        }
        Flow::Continue(())
    }
}

/// `https://host[:port]` → `host` (hostname only, no scheme or port).
pub fn origin_host(origin: &str) -> String {
    origin_host_port(origin).0
}

/// `https://host[:port]` → `(host, port)` (default port by scheme).
pub fn origin_host_port(origin: &str) -> (String, u16) {
    match reqwest::Url::parse(&format!("{origin}/")) {
        Ok(url) => (
            url.host_str().unwrap_or("").to_string(),
            url.port_or_known_default().unwrap_or(443),
        ),
        Err(_) => (origin.to_string(), 443),
    }
}

/// Headers kept in `response_summary_json` (values truncated; `set-cookie`
/// reduced to name + attributes; never authorization/cookie values).
const SUMMARY_HEADERS: &[&str] = &[
    "content-type",
    "content-length",
    "content-security-policy",
    "strict-transport-security",
    "x-content-type-options",
    "x-frame-options",
    "referrer-policy",
    "permissions-policy",
    "server",
    "x-powered-by",
    "set-cookie",
    "location",
    "allow",
];

/// Builds the persisted response summary (status, selected headers, excerpt).
pub fn build_response_summary(response: &ClientResponse, excerpt: Option<String>) -> ResponseSummary {
    let mut headers = BTreeMap::new();
    for name in SUMMARY_HEADERS {
        if let Some(value) = response.header(name) {
            let safe_value = if *name == "set-cookie" {
                sanitize_set_cookie(value)
            } else {
                catalog::truncate_chars(value.trim(), 200)
            };
            headers.insert((*name).to_string(), safe_value);
        }
    }
    ResponseSummary {
        status: Some(response.status),
        content_type: response.header("content-type").map(|v| catalog::truncate_chars(v.trim(), 120)),
        length: response.body.len(),
        headers,
        excerpt,
        note: None,
    }
}

/// `sid=secret; Path=/; HttpOnly` → `sid=***; Path=/; HttpOnly` (cookie value removed).
pub fn sanitize_set_cookie(value: &str) -> String {
    let mut parts = value.split(';');
    let first = parts.next().unwrap_or("").trim();
    let name = first.split('=').next().unwrap_or("").trim();
    let mut out = format!("{name}=***");
    for attr in parts {
        let a = attr.trim();
        if !a.is_empty() {
            out.push_str("; ");
            out.push_str(&catalog::truncate_chars(a, 60));
        }
    }
    catalog::truncate_chars(&out, 200)
}
