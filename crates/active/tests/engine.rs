//! Engine tests of the active crate: closed catalog behavior, scope/redirect
//! enforcement, budget/rate/stop mechanics, TLS/auth/reflection classes,
//! false-positive checks on clean/hardened targets and the "no destructive
//! payload" invariants. All boundaries are fakes: no socket is ever opened.

use duyarga_active::cancel::CancellationToken;
use duyarga_active::catalog::FindingCandidate;
use duyarga_active::client::ScopedClient;
use duyarga_active::engine::{
    execute_run, ReflectionProbeSpec, RequestRecord, RunDeps, RunPlan, RunSink,
};
use duyarga_active::rate::{Clock, Sleeper};
use duyarga_active::scope::{normalize_targets, Target};
use duyarga_active::tls::{TlsError, TlsErrorKind, TlsInfo, TlsProber};
use duyarga_active::transport::{
    HttpMethod, Resolver, ScopedTransport, TransportError, TransportErrorKind, TransportRequest,
    TransportResponse,
};
use duyarga_contract::vocab::{ActiveCheckClass, ActiveRunStatus};
use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Fakes
// ---------------------------------------------------------------------------

type Responder = Box<dyn Fn(&TransportRequest) -> Result<TransportResponse, TransportError> + Send + Sync>;

struct TestTransport {
    responder: Responder,
    requests: Mutex<Vec<TransportRequest>>,
    clock: Option<Arc<TestClock>>,
    sent_at: Mutex<Vec<u64>>,
}

impl TestTransport {
    fn new(responder: Responder) -> Self {
        Self {
            responder,
            requests: Mutex::new(Vec::new()),
            clock: None,
            sent_at: Mutex::new(Vec::new()),
        }
    }
    fn with_clock(mut self, clock: Arc<TestClock>) -> Self {
        self.clock = Some(clock);
        self
    }
    fn requests(&self) -> Vec<TransportRequest> {
        self.requests.lock().unwrap().clone()
    }
    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
    fn sent_at(&self) -> Vec<u64> {
        self.sent_at.lock().unwrap().clone()
    }
}

impl ScopedTransport for TestTransport {
    fn send(&self, request: &TransportRequest) -> Result<TransportResponse, TransportError> {
        self.requests.lock().unwrap().push(request.clone());
        if let Some(clock) = &self.clock {
            self.sent_at.lock().unwrap().push(clock.now());
        }
        (self.responder)(request)
    }
}

struct TestResolver {
    calls: Mutex<Vec<(String, u16)>>,
}

impl TestResolver {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
        }
    }
    fn calls(&self) -> Vec<(String, u16)> {
        self.calls.lock().unwrap().clone()
    }
}

impl Resolver for TestResolver {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, duyarga_active::ActiveError> {
        self.calls.lock().unwrap().push((host.to_string(), port));
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(vec![ip]);
        }
        Ok(vec!["203.0.113.20".parse().unwrap()])
    }
}

#[derive(Clone)]
enum TlsScript {
    Info(TlsInfo),
    Fail(TlsErrorKind, &'static str),
}

struct TestTlsProber {
    script: Mutex<HashMap<String, TlsScript>>,
    calls: Mutex<Vec<(String, u16, IpAddr)>>,
}

impl TestTlsProber {
    fn new() -> Self {
        Self {
            script: Mutex::new(HashMap::new()),
            calls: Mutex::new(Vec::new()),
        }
    }
    fn set(&self, host: &str, script: TlsScript) {
        self.script.lock().unwrap().insert(host.to_string(), script);
    }
    fn calls(&self) -> Vec<(String, u16, IpAddr)> {
        self.calls.lock().unwrap().clone()
    }
}

impl TlsProber for TestTlsProber {
    fn probe(&self, host: &str, port: u16, ip: IpAddr, _timeout_ms: u64) -> Result<TlsInfo, TlsError> {
        self.calls.lock().unwrap().push((host.to_string(), port, ip));
        match self.script.lock().unwrap().get(host).cloned() {
            Some(TlsScript::Info(info)) => Ok(info),
            Some(TlsScript::Fail(kind, msg)) => Err(TlsError::new(kind, msg)),
            None => Ok(TlsInfo {
                protocol_version: "TLSv1.3".into(),
                certificate_valid: true,
                certificate_not_after_unix: Some(NOW_UNIX + 90 * 86_400),
                handshake_ms: 5,
            }),
        }
    }
}

struct TestClock(AtomicU64);
impl TestClock {
    fn new(ms: u64) -> Self {
        Self(AtomicU64::new(ms))
    }
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}
impl Clock for TestClock {
    fn now_ms(&self) -> u64 {
        self.now()
    }
}

struct TestSleeper {
    clock: Arc<TestClock>,
    slept: Mutex<Vec<u64>>,
}
impl TestSleeper {
    fn new(clock: Arc<TestClock>) -> Self {
        Self {
            clock,
            slept: Mutex::new(Vec::new()),
        }
    }
    fn slept(&self) -> Vec<u64> {
        self.slept.lock().unwrap().clone()
    }
}
impl Sleeper for TestSleeper {
    fn sleep_ms(&self, ms: u64, _cancel: &CancellationToken) {
        self.slept.lock().unwrap().push(ms);
        self.clock.0.fetch_add(ms, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct RecordingSink {
    records: Mutex<Vec<RequestRecord>>,
    candidates: Mutex<Vec<FindingCandidate>>,
    cancel_on_seq: Mutex<Option<(u32, Arc<CancellationToken>)>>,
}

impl RecordingSink {
    fn records(&self) -> Vec<RequestRecord> {
        self.records.lock().unwrap().clone()
    }
    fn candidates(&self) -> Vec<FindingCandidate> {
        self.candidates.lock().unwrap().clone()
    }
    fn rule_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.candidates().into_iter().map(|c| c.rule_id).collect();
        ids.sort();
        ids
    }
    fn cancel_after_seq(&self, seq: u32, token: Arc<CancellationToken>) {
        *self.cancel_on_seq.lock().unwrap() = Some((seq, token));
    }
}

impl RunSink for RecordingSink {
    fn request_recorded(&self, record: &RequestRecord) {
        self.records.lock().unwrap().push(record.clone());
        let action = self.cancel_on_seq.lock().unwrap().clone();
        if let Some((seq, token)) = action {
            if record.seq >= seq {
                token.cancel();
            }
        }
    }
    fn finding_found(&self, candidate: &FindingCandidate) {
        self.candidates.lock().unwrap().push(candidate.clone());
    }
}

const NOW_UNIX: i64 = 1_800_000_000;

struct Harness {
    clock: Arc<TestClock>,
    sleeper: Arc<TestSleeper>,
    resolver: Arc<TestResolver>,
    transport: Arc<TestTransport>,
    tls: Arc<TestTlsProber>,
    sink: Arc<RecordingSink>,
    cancel: Arc<CancellationToken>,
}

fn harness(responder: Responder) -> Harness {
    let clock = Arc::new(TestClock::new(NOW_UNIX as u64 * 1000));
    let sleeper = Arc::new(TestSleeper::new(clock.clone()));
    let resolver = Arc::new(TestResolver::new());
    let transport = Arc::new(TestTransport::new(responder).with_clock(clock.clone()));
    let tls = Arc::new(TestTlsProber::new());
    let sink = Arc::new(RecordingSink::default());
    let cancel = Arc::new(CancellationToken::new());
    Harness {
        clock,
        sleeper,
        resolver,
        transport,
        tls,
        sink,
        cancel,
    }
}

fn plan(targets: &[(&str, &str)], classes: &[ActiveCheckClass]) -> RunPlan {
    let raw: Vec<(String, String)> = targets.iter().map(|(o, p)| (o.to_string(), p.to_string())).collect();
    let targets: Vec<Target> = normalize_targets(&raw).unwrap();
    RunPlan {
        run_id: "0193b7c4-8f2a-7c31-9a11-5e0d7b6c4a21".to_string(),
        targets,
        check_classes: classes.to_vec(),
        budget_requests: 50,
        rate_limit_per_sec: 20,
        protected_paths: Vec::new(),
        reflection_probes: Vec::new(),
    }
}

fn run(h: &Harness, plan: &RunPlan) -> duyarga_active::engine::RunOutcome {
    let client = ScopedClient::new(plan.targets.clone(), h.resolver.clone(), h.transport.clone());
    execute_run(
        plan,
        RunDeps {
            client: &client,
            tls: h.tls.as_ref(),
            clock: h.clock.as_ref(),
            sleeper: h.sleeper.as_ref(),
            cancel: &h.cancel,
            sink: h.sink.as_ref(),
        },
    )
}

fn resp(status: u16, headers: &[(&str, &str)], body: &str) -> TransportResponse {
    TransportResponse {
        status,
        headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: body.as_bytes().to_vec(),
        truncated: false,
        duration_ms: 7,
    }
}

fn clean_headers(is_https: bool) -> Vec<(&'static str, &'static str)> {
    let mut headers = vec![
        ("content-type", "text/html; charset=utf-8"),
        ("content-security-policy", "default-src 'self'; frame-ancestors 'none'"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "strict-origin-when-cross-origin"),
        ("permissions-policy", "camera=(), microphone=()"),
        ("set-cookie", "sid=abc; Secure; HttpOnly; SameSite=Lax"),
        ("server", "nginx"),
    ];
    if is_https {
        headers.push(("strict-transport-security", "max-age=31536000; includeSubDomains"));
    }
    headers
}

fn all_classes() -> [ActiveCheckClass; 4] {
    [
        ActiveCheckClass::SecurityHeadersConfig,
        ActiveCheckClass::TlsBasics,
        ActiveCheckClass::AuthRequiredProbe,
        ActiveCheckClass::InputReflectionProbe,
    ]
}

fn assert_safe_request(request: &TransportRequest) {
    assert!(
        matches!(request.method, HttpMethod::Get | HttpMethod::Head | HttpMethod::Options),
        "unexpected method {:?}",
        request.method
    );
    for (name, value) in &request.headers {
        let lower = name.to_ascii_lowercase();
        assert!(
            !matches!(lower.as_str(), "authorization" | "cookie" | "proxy-authorization"),
            "credential header sent: {name}"
        );
        assert!(
            matches!(lower.as_str(), "accept" | "user-agent" | "accept-encoding"),
            "unexpected header sent: {name}: {value}"
        );
    }
    if let Some((_, query)) = request.url.split_once('?') {
        assert!(query.starts_with("q=duyarga-") || query.starts_with("term=duyarga-"), "query: {query}");
        for (param, value) in query.split('&').filter_map(|p| p.split_once('=')) {
            let hex = value.strip_prefix("duyarga-").expect("marker prefix");
            assert_eq!(hex.len(), 12);
            assert!(hex.chars().all(|c| c.is_ascii_hexdigit()));
            let _ = param;
        }
    }
}

// ---------------------------------------------------------------------------
// security_headers_config
// ---------------------------------------------------------------------------

#[test]
fn security_headers_positive_target_produces_every_expected_rule_with_evidence() {
    let h = harness(Box::new(|req| {
        if req.method == HttpMethod::Options {
            Ok(resp(200, &[("allow", "GET, POST, DELETE")], ""))
        } else {
            Ok(resp(
                200,
                &[
                    ("content-type", "text/html"),
                    ("server", "nginx/1.18.0"),
                    ("x-powered-by", "Express"),
                    ("set-cookie", "sid=TOP-SECRET-COOKIE; Path=/"),
                ],
                "<html><body>hello</body></html>",
            ))
        }
    }));
    let p = plan(
        &[("https://a.example", "/")],
        &[ActiveCheckClass::SecurityHeadersConfig],
    );
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(outcome.stop_reason, None);
    assert_eq!(outcome.requests_sent, 2);
    assert_eq!(outcome.findings_count, 9);

    let ids = h.sink.rule_ids();
    assert_eq!(
        ids,
        vec![
            "DUY-ACT-001", "DUY-ACT-002", "DUY-ACT-003", "DUY-ACT-004", "DUY-ACT-005",
            "DUY-ACT-006", "DUY-ACT-007", "DUY-ACT-008", "DUY-ACT-009",
        ]
    );

    // Requests: GET then OPTIONS, scope-checked, pinned, safe headers only, no body.
    let requests = h.transport.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, HttpMethod::Get);
    assert_eq!(requests[0].url, "https://a.example/");
    assert_eq!(requests[1].method, HttpMethod::Options);
    for r in &requests {
        assert_safe_request(r);
        assert_eq!(r.host, "a.example");
        assert_eq!(r.port, 443);
        assert_eq!(r.pinned_ip, "203.0.113.20".parse::<IpAddr>().unwrap());
    }
    assert_eq!(h.resolver.calls().len(), 2, "resolver called once per request");

    // Records and evidence references.
    let records = h.sink.records();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].seq, 1);
    assert_eq!(records[0].status_code, Some(200));
    assert_eq!(records[1].seq, 2);
    let summary = records[0].response_summary.as_ref().unwrap();
    assert!(!format!("{summary:?}").contains("TOP-SECRET-COOKIE"));
    assert_eq!(summary.headers.get("set-cookie").unwrap(), "sid=***; Path=/");
    assert!(summary.excerpt.as_deref().unwrap().contains("<html>"));

    // Every candidate carries non-empty reproduction steps, CWE, Turkish title
    // and refers to a real recorded request.
    for c in h.sink.candidates() {
        assert!(c.rule_id.starts_with("DUY-ACT-"));
        assert!(c.cwe_id.starts_with("CWE-"));
        assert!(!c.reproduction_steps.is_empty(), "{}", c.rule_id);
        assert!(c.reproduction_steps[0].contains("https://a.example/"));
        assert!(records.iter().any(|r| r.seq == c.request_seq), "{}", c.rule_id);
        assert!(!c.title.is_empty());
        assert!(!c.fix_guidance.summary.is_empty());
        assert!(!c.fix_guidance.steps.is_empty());
        assert_eq!(c.url, "https://a.example/");
    }
    let cookie = h.sink.candidates().into_iter().find(|c| c.rule_id == "DUY-ACT-007").unwrap();
    assert!(cookie.title.contains("sid"));
    assert!(!cookie.title.contains("TOP-SECRET-COOKIE"));
}

#[test]
fn hardened_target_produces_zero_findings_for_all_four_classes() {
    let h = harness(Box::new(move |req| {
        let is_https = req.scheme == "https";
        if req.method == HttpMethod::Options {
            return Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""));
        }
        if req.url.ends_with("/admin") {
            return Ok(resp(401, &[("content-type", "text/html")], "<html>login</html>"));
        }
        if req.url.contains("/search?") {
            // Clean reflection handling: the marker is not echoed at all.
            return Ok(resp(200, &[("content-type", "text/html")], "<html><body>no results</body></html>"));
        }
        Ok(resp(200, &clean_headers(is_https), "<html><body>ok</body></html>"))
    }));
    let mut p = plan(&[("https://a.example", "/")], &all_classes());
    p.protected_paths = vec!["/admin".to_string()];
    p.reflection_probes = vec![ReflectionProbeSpec {
        path: "/search".to_string(),
        param: "q".to_string(),
    }];
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(outcome.findings_count, 0, "clean target must produce zero findings: {:?}", h.sink.rule_ids());
    assert!(h.sink.candidates().is_empty());

    // 2 header requests + 1 TLS probe + 1 HSTS GET + 1 auth + 1 reflection = 6 budget units.
    assert_eq!(outcome.requests_sent, 6);
    assert_eq!(h.transport.count(), 5, "TLS probe does not use the HTTP transport");
    assert_eq!(h.tls.calls().len(), 1);
    for r in h.transport.requests() {
        assert_safe_request(&r);
    }
    let methods: Vec<HttpMethod> = h.transport.requests().iter().map(|r| r.method).collect();
    assert!(methods.iter().all(|m| matches!(m, HttpMethod::Get | HttpMethod::Options)));
    let records = h.sink.records();
    assert_eq!(records.len(), 6);
    assert!(records.iter().any(|r| r.method == "TLS"));
    assert_eq!(records.iter().filter(|r| r.method == "TLS").count(), 1);
}

#[test]
fn hsts_missing_is_reported_once_when_two_classes_check_it() {
    let h = harness(Box::new(|req| {
        if req.method == HttpMethod::Options {
            return Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""));
        }
        let mut headers = clean_headers(false);
        headers.retain(|(k, _)| *k != "strict-transport-security");
        Ok(resp(200, &headers, "<html>ok</html>"))
    }));
    let p = plan(
        &[("https://a.example", "/")],
        &[ActiveCheckClass::SecurityHeadersConfig, ActiveCheckClass::TlsBasics],
    );
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    let ids = h.sink.rule_ids();
    assert_eq!(ids, vec!["DUY-ACT-002"], "missing HSTS is reported exactly once: {ids:?}");
}

// ---------------------------------------------------------------------------
// auth_required_probe
// ---------------------------------------------------------------------------

#[test]
fn auth_probe_reports_only_2xx_with_body_and_ignores_401_403_3xx_errors() {
    let h = harness(Box::new(|req| {
        if req.url.ends_with("/a") {
            Ok(resp(401, &[("content-type", "text/html")], "unauthorized"))
        } else if req.url.ends_with("/b") {
            Ok(resp(403, &[("content-type", "text/html")], "forbidden"))
        } else if req.url.ends_with("/c") {
            Ok(resp(302, &[("location", "/login")], ""))
        } else if req.url.ends_with("/d") {
            Ok(resp(200, &[("content-type", "text/html")], "<html>orders list</html>"))
        } else if req.url.ends_with("/e") {
            Ok(resp(200, &[("content-type", "text/html")], ""))
        } else {
            Ok(resp(500, &[("content-type", "text/html")], "error"))
        }
    }));
    let mut p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::AuthRequiredProbe]);
    p.protected_paths = vec![
        "/a".into(),
        "/b".into(),
        "/c".into(),
        "/d".into(),
        "/e".into(),
        "/f".into(),
    ];
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    let candidates = h.sink.candidates();
    assert_eq!(candidates.len(), 1, "{:?}", h.sink.rule_ids());
    let c = &candidates[0];
    assert_eq!(c.rule_id, "DUY-ACT-020");
    assert_eq!(c.url, "https://a.example/d");
    assert!(c.title.contains("/d"));
    assert!(c.title.contains("Kimlik doğrulaması olmadan erişilebilir"));
    assert_eq!(c.cwe_id, "CWE-306");
    // 3xx is not followed for auth probes: no request to /login.
    let urls: Vec<String> = h.transport.requests().into_iter().map(|r| r.url).collect();
    assert_eq!(urls.len(), 6);
    assert!(!urls.iter().any(|u| u.contains("/login")));
    for r in h.transport.requests() {
        assert_eq!(r.method, HttpMethod::Get);
        assert_safe_request(&r);
    }
}

#[test]
fn auth_probe_only_requests_paths_inside_the_target_path_prefix() {
    let h = harness(Box::new(|_req| Ok(resp(401, &[], ""))));
    let mut p = plan(&[("https://a.example", "/app")], &[ActiveCheckClass::AuthRequiredProbe]);
    p.protected_paths = vec!["/app/admin".into(), "/other/admin".into()];
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    let urls: Vec<String> = h.transport.requests().into_iter().map(|r| r.url).collect();
    assert_eq!(urls, vec!["https://a.example/app/admin".to_string()]);
}

// ---------------------------------------------------------------------------
// input_reflection_probe
// ---------------------------------------------------------------------------

#[test]
fn reflection_probe_flags_only_unescaped_marker_in_html() {
    let h = harness(Box::new(|req| {
        let query = req.url.split_once('?').map(|(_, q)| q.to_string()).unwrap_or_default();
        let marker = query.split_once('=').map(|(_, v)| v.to_string()).unwrap_or_default();
        if req.url.contains("/app/a?") {
            // Vulnerable echo: the exact marker appears unescaped in an HTML page.
            Ok(resp(
                200,
                &[("content-type", "text/html; charset=utf-8")],
                &format!("<html><body>Sonuçlar: <b>{marker}</b></body></html>"),
            ))
        } else if req.url.contains("/app/b?") {
            // Clean target: the parameter is not reflected at all.
            Ok(resp(200, &[("content-type", "text/html")], "<html><body>Sonuç yok</body></html>"))
        } else if req.url.contains("/app/c?") {
            // JSON response: not an HTML context → no finding.
            Ok(resp(200, &[("content-type", "application/json")], &format!("{{\"q\":\"{marker}\"}}")))
        } else {
            Ok(resp(404, &[("content-type", "text/html")], &marker))
        }
    }));
    let mut p = plan(&[("https://a.example", "/app")], &[ActiveCheckClass::InputReflectionProbe]);
    p.reflection_probes = vec![
        ReflectionProbeSpec { path: "/app/a".into(), param: "q".into() },
        ReflectionProbeSpec { path: "/app/b".into(), param: "q".into() },
        ReflectionProbeSpec { path: "/app/c".into(), param: "q".into() },
        ReflectionProbeSpec { path: "/app/d".into(), param: "q".into() },
    ];
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    let candidates = h.sink.candidates();
    assert_eq!(candidates.len(), 1, "{:?}", h.sink.rule_ids());
    let c = &candidates[0];
    assert_eq!(c.rule_id, "DUY-ACT-021");
    assert_eq!(c.cwe_id, "CWE-79");
    assert!(c.url.starts_with("https://a.example/app/a?q=duyarga-"));
    assert!(c.title.contains("q"));
    assert!(c.excerpt.as_deref().unwrap().contains("duyarga-"));

    // Markers: benign `duyarga-<12 hex>` only, GET only, no body, no payloads.
    let requests = h.transport.requests();
    assert_eq!(requests.len(), 4);
    for r in &requests {
        assert_eq!(r.method, HttpMethod::Get);
        assert_safe_request(r);
        let query = r.url.split_once('?').unwrap().1;
        let marker = query.strip_prefix("q=").unwrap();
        let hex = marker.strip_prefix("duyarga-").unwrap();
        assert_eq!(hex.len(), 12);
        assert!(hex.chars().all(|c| c.is_ascii_hexdigit()));
        for forbidden in ["<", ">", "\"", "'", "script", "onerror", "onload", "javascript:", "%3C"] {
            assert!(!r.url.to_ascii_lowercase().contains(forbidden), "unsafe payload token {forbidden} in {}", r.url);
        }
    }
    // Distinct markers per probe.
    let markers: Vec<&str> = requests
        .iter()
        .map(|r| r.url.split_once("q=").unwrap().1)
        .collect();
    assert_eq!(markers.len(), 4);
    assert!(markers.iter().all(|m| markers.iter().filter(|o| *o == m).count() == 1));
}

// ---------------------------------------------------------------------------
// Redirects: manual, scope re-checked on every hop, max 3
// ---------------------------------------------------------------------------

#[test]
fn in_scope_redirect_is_followed_and_each_hop_is_recorded_and_charged() {
    let h = harness(Box::new(|req| {
        if req.method == HttpMethod::Get && req.url == "https://a.example/" {
            Ok(resp(302, &[("location", "/next")], ""))
        } else if req.method == HttpMethod::Get && req.url == "https://a.example/next" {
            Ok(resp(200, &clean_headers(true), "<html>ok</html>"))
        } else {
            Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""))
        }
    }));
    let p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::SecurityHeadersConfig]);
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(outcome.stop_reason, None);
    let records = h.sink.records();
    // GET / (302), GET /next (200), OPTIONS / (200) → 3 requests.
    assert_eq!(records.len(), 3);
    assert_eq!(records[0].url, "https://a.example/");
    assert_eq!(records[0].status_code, Some(302));
    assert_eq!(records[1].url, "https://a.example/next");
    assert_eq!(records[1].status_code, Some(200));
    assert_eq!(records[2].method, "OPTIONS");
    assert_eq!(outcome.requests_sent, 3);
    let summary = records[0].response_summary.as_ref().unwrap();
    assert_eq!(summary.headers.get("location").map(String::as_str), Some("/next"));
}

#[test]
fn out_of_scope_redirect_is_never_requested_and_stops_the_whole_run() {
    let h = harness(Box::new(|req| {
        if req.url == "https://a.example/" {
            Ok(resp(302, &[("location", "https://evil.example/steal")], ""))
        } else {
            panic!("no request may reach an out-of-scope redirect target: {}", req.url);
        }
    }));
    let p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::SecurityHeadersConfig]);
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::StoppedOutOfScope);
    assert_eq!(outcome.stop_reason.as_deref(), Some("out_of_scope_redirect"));
    assert_eq!(h.transport.count(), 1);
    assert_eq!(h.transport.requests()[0].url, "https://a.example/");
    assert!(h.sink.candidates().is_empty());
    assert!(h.sink.records().iter().all(|r| !r.url.contains("evil.example")));
}

#[test]
fn redirect_to_a_different_port_or_path_prefix_outside_scope_is_refused() {
    let h = harness(Box::new(|_req| Ok(resp(302, &[("location", "https://a.example:8443/")], ""))));
    let p = plan(&[("https://a.example", "/app")], &[ActiveCheckClass::SecurityHeadersConfig]);
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::StoppedOutOfScope);
    assert_eq!(h.transport.count(), 1);

    let h = harness(Box::new(|_req| Ok(resp(302, &[("location", "/other")], ""))));
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::StoppedOutOfScope);
    assert_eq!(h.transport.count(), 1);
}

#[test]
fn redirects_stop_after_three_hops() {
    let h = harness(Box::new(|req| {
        if req.method == HttpMethod::Options {
            return Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""));
        }
        match req.url.as_str() {
            "https://a.example/" => Ok(resp(302, &[("location", "/1")], "")),
            "https://a.example/1" => Ok(resp(302, &[("location", "/2")], "")),
            "https://a.example/2" => Ok(resp(302, &[("location", "/3")], "")),
            "https://a.example/3" => Ok(resp(302, &[("location", "/4")], "")),
            "https://a.example/4" => Ok(resp(200, &clean_headers(true), "<html>ok</html>")),
            _ => Ok(resp(404, &[], "")),
        }
    }));
    let p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::SecurityHeadersConfig]);
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    let urls: Vec<String> = h.transport.requests().into_iter().map(|r| r.url).collect();
    assert_eq!(
        urls,
        vec!["https://a.example/", "https://a.example/1", "https://a.example/2", "https://a.example/3", "https://a.example/"]
    );
    assert!(!urls.iter().any(|u| u == "https://a.example/4"), "4th redirect is not followed");
}

// ---------------------------------------------------------------------------
// Budget / rate / stop
// ---------------------------------------------------------------------------

#[test]
fn budget_cap_is_exact_and_exhaustion_ends_completed_with_budget_exhausted() {
    // Security headers on one target needs 2 requests (GET + OPTIONS).
    let make = || {
        harness(Box::new(|req| {
            if req.method == HttpMethod::Options {
                Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""))
            } else {
                Ok(resp(200, &clean_headers(true), "<html>ok</html>"))
            }
        }))
    };
    let mut p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::SecurityHeadersConfig]);

    // budget = 1: only the GET is sent; the OPTIONS attempt hits the cap.
    p.budget_requests = 1;
    let h = make();
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(outcome.stop_reason.as_deref(), Some("budget_exhausted"));
    assert_eq!(outcome.requests_sent, 1);
    assert_eq!(h.transport.count(), 1);
    assert_eq!(h.transport.requests()[0].method, HttpMethod::Get);

    // budget = 2: exactly the two catalog requests run; no stop reason.
    p.budget_requests = 2;
    let h = make();
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(outcome.stop_reason, None);
    assert_eq!(outcome.requests_sent, 2);
    assert_eq!(h.transport.count(), 2);

    // budget larger than needed: only the catalog requests run.
    p.budget_requests = 100;
    let h = make();
    let outcome = run(&h, &p);
    assert_eq!(outcome.stop_reason, None);
    assert_eq!(outcome.requests_sent, 2);
    assert_eq!(h.transport.count(), 2);
}

#[test]
fn stop_mid_run_sends_no_further_requests() {
    let h = harness(Box::new(|req| {
        if req.method == HttpMethod::Options {
            Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""))
        } else {
            Ok(resp(200, &clean_headers(true), "<html>ok</html>"))
        }
    }));
    // Two targets → 4 requests in the catalog; stop after the 2nd recorded request.
    h.sink.cancel_after_seq(2, h.cancel.clone());
    let p = plan(
        &[("https://a.example", "/"), ("https://b.example", "/")],
        &[ActiveCheckClass::SecurityHeadersConfig],
    );
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Stopped);
    assert_eq!(outcome.stop_reason.as_deref(), Some("stopped_by_user"));
    assert_eq!(outcome.requests_sent, 2);
    assert_eq!(h.transport.count(), 2, "no requests after the stop token");
    assert_eq!(h.sink.records().len(), 2);
}

#[test]
fn already_cancelled_run_sends_nothing() {
    let h = harness(Box::new(|_| panic!("no request may be sent after cancel")));
    h.cancel.cancel();
    let p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::SecurityHeadersConfig]);
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Stopped);
    assert_eq!(outcome.requests_sent, 0);
    assert_eq!(h.transport.count(), 0);
}

#[test]
fn requests_are_spaced_by_the_rate_limiter_with_injectable_clock() {
    let clock = Arc::new(TestClock::new(10_000));
    let sleeper = Arc::new(TestSleeper::new(clock.clone()));
    let resolver = Arc::new(TestResolver::new());
    let transport = Arc::new(
        TestTransport::new(Box::new(|req| {
            if req.method == HttpMethod::Options {
                Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""))
            } else {
                Ok(resp(200, &clean_headers(true), "<html>ok</html>"))
            }
        }))
        .with_clock(clock.clone()),
    );
    let tls = Arc::new(TestTlsProber::new());
    let sink = Arc::new(RecordingSink::default());
    let cancel = Arc::new(CancellationToken::new());
    let mut p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::SecurityHeadersConfig]);
    p.rate_limit_per_sec = 2; // one request every 500 ms after the first token
    let client = ScopedClient::new(p.targets.clone(), resolver, transport.clone());
    let outcome = execute_run(
        &p,
        RunDeps {
            client: &client,
            tls: tls.as_ref(),
            clock: clock.as_ref(),
            sleeper: sleeper.as_ref(),
            cancel: &cancel,
            sink: sink.as_ref(),
        },
    );
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(outcome.requests_sent, 2);
    let times = transport.sent_at();
    assert_eq!(times, vec![10_000, 10_500], "first request immediate, second one token later");
    assert_eq!(sleeper.slept(), vec![500]);
}

// ---------------------------------------------------------------------------
// tls_basics
// ---------------------------------------------------------------------------

fn tls_harness_with_script(script: TlsScript, https_get_headers: Vec<(&'static str, &'static str)>) -> Harness {
    let h = harness(Box::new(move |_req| {
        Ok(resp(200, &https_get_headers, "<html>ok</html>"))
    }));
    h.tls.set("a.example", script);
    h
}

#[test]
fn tls_basics_reports_expiring_certificate_and_missing_hsts() {
    let h = tls_harness_with_script(
        TlsScript::Info(TlsInfo {
            protocol_version: "TLSv1.2".into(),
            certificate_valid: true,
            certificate_not_after_unix: Some(NOW_UNIX + 3 * 86_400),
            handshake_ms: 9,
        }),
        clean_headers(false),
    );
    let p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::TlsBasics]);
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    let ids = h.sink.rule_ids();
    assert_eq!(ids, vec!["DUY-ACT-002", "DUY-ACT-010"], "{ids:?}");
    assert_eq!(outcome.requests_sent, 2, "TLS probe + HSTS GET");
    let tls_calls = h.tls.calls();
    assert_eq!(tls_calls.len(), 1);
    assert_eq!(tls_calls[0].0, "a.example");
    assert_eq!(tls_calls[0].1, 443);
    assert_eq!(tls_calls[0].2, "203.0.113.20".parse::<IpAddr>().unwrap(), "TLS probe pins the resolved IP");
    let records = h.sink.records();
    assert_eq!(records[0].method, "TLS");
    assert_eq!(records[0].url, "https://a.example");
    let note = records[0].response_summary.as_ref().unwrap().note.clone().unwrap();
    assert!(note.contains("TLSv1.2"), "{note}");
}

#[test]
fn tls_basics_invalid_certificate_legacy_protocol_expired_cert_and_clean_target() {
    let p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::TlsBasics]);

    // Invalid certificate → DUY-ACT-011.
    let h = harness(Box::new(|_| Ok(resp(200, &clean_headers(true), "<html>ok</html>"))));
    h.tls.set("a.example", TlsScript::Fail(TlsErrorKind::CertificateInvalid, "bad cert"));
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(h.sink.rule_ids(), vec!["DUY-ACT-011"]);
    assert_eq!(h.sink.candidates()[0].severity, duyarga_contract::vocab::Severity::High);

    // Legacy-only server (handshake refused for TLS 1.2+) → DUY-ACT-012.
    let h = harness(Box::new(|_| Ok(resp(200, &clean_headers(true), "<html>ok</html>"))));
    h.tls.set("a.example", TlsScript::Fail(TlsErrorKind::LegacyProtocol, "protocol version"));
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(h.sink.rule_ids(), vec!["DUY-ACT-012"]);

    // Negotiated legacy version label → DUY-ACT-012.
    let h = tls_harness_with_script(
        TlsScript::Info(TlsInfo {
            protocol_version: "TLSv1.0".into(),
            certificate_valid: true,
            certificate_not_after_unix: Some(NOW_UNIX + 90 * 86_400),
            handshake_ms: 4,
        }),
        clean_headers(true),
    );
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(h.sink.rule_ids(), vec!["DUY-ACT-012"]);

    // Expired certificate timestamp → DUY-ACT-011.
    let h = tls_harness_with_script(
        TlsScript::Info(TlsInfo {
            protocol_version: "TLSv1.3".into(),
            certificate_valid: true,
            certificate_not_after_unix: Some(NOW_UNIX - 86_400),
            handshake_ms: 4,
        }),
        clean_headers(true),
    );
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(h.sink.rule_ids(), vec!["DUY-ACT-011"]);

    // Clean TLS + HSTS present → no finding.
    let h = tls_harness_with_script(
        TlsScript::Info(TlsInfo {
            protocol_version: "TLSv1.3".into(),
            certificate_valid: true,
            certificate_not_after_unix: Some(NOW_UNIX + 90 * 86_400),
            handshake_ms: 4,
        }),
        clean_headers(true),
    );
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert!(h.sink.candidates().is_empty(), "{:?}", h.sink.rule_ids());
}

#[test]
fn tls_basics_is_a_noop_for_plain_http_targets_and_network_errors_fail_the_run() {
    let h = harness(Box::new(|_| panic!("no request expected for an http target with only tls_basics")));
    let p = plan(&[("http://a.example", "/")], &[ActiveCheckClass::TlsBasics]);
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(outcome.requests_sent, 0);
    assert!(h.tls.calls().is_empty());

    // A TLS network failure is a run failure, not a finding.
    let h = tls_harness_with_script(TlsScript::Fail(TlsErrorKind::Network, "connect refused"), clean_headers(true));
    let p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::TlsBasics]);
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Failed);
    assert_eq!(outcome.stop_reason.as_deref(), Some("network_error"));
    assert!(h.sink.candidates().is_empty());
}

// ---------------------------------------------------------------------------
// Network errors / safe invariants
// ---------------------------------------------------------------------------

#[test]
fn network_error_fails_the_run_and_records_the_failed_attempt() {
    let h = harness(Box::new(|_| Err(TransportError::new(TransportErrorKind::Network, "connect refused"))));
    let p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::SecurityHeadersConfig]);
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Failed);
    assert_eq!(outcome.stop_reason.as_deref(), Some("network_error"));
    assert_eq!(outcome.requests_sent, 1, "the attempted request consumed budget");
    assert_eq!(h.transport.count(), 1);
    let records = h.sink.records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].status_code, None);
    assert!(records[0].response_summary.is_none());
}

#[test]
fn multiple_targets_never_send_requests_outside_each_target_scope() {
    let h = harness(Box::new(|req| {
        if req.method == HttpMethod::Options {
            Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""))
        } else {
            Ok(resp(200, &clean_headers(req.scheme == "https"), "<html>ok</html>"))
        }
    }));
    let p = plan(
        &[
            ("https://a.example", "/app"),
            ("http://b.example:8080", "/api"),
        ],
        &[ActiveCheckClass::SecurityHeadersConfig, ActiveCheckClass::TlsBasics],
    );
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    for r in h.transport.requests() {
        assert_safe_request(&r);
        let in_a = r.url.starts_with("https://a.example/app");
        let in_b = r.url.starts_with("http://b.example:8080/api");
        assert!(in_a || in_b, "request outside scope: {}", r.url);
    }
    // TLS only probed the https target (http target skipped).
    assert_eq!(h.tls.calls().len(), 1);
    assert_eq!(h.tls.calls()[0].0, "a.example");
    // No findings on both hardened targets.
    assert!(h.sink.candidates().is_empty(), "{:?}", h.sink.rule_ids());
}

#[test]
fn recorded_summaries_are_deterministic_and_headers_are_a_map() {
    let h = harness(Box::new(|req| {
        if req.method == HttpMethod::Options {
            Ok(resp(200, &[("allow", "GET, HEAD, OPTIONS")], ""))
        } else {
            Ok(resp(200, &clean_headers(true), "<html>ok</html>"))
        }
    }));
    let p = plan(&[("https://a.example", "/")], &[ActiveCheckClass::SecurityHeadersConfig]);
    let _ = run(&h, &p);
    let records = h.sink.records();
    let summary: &BTreeMap<String, String> = &records[0].response_summary.as_ref().unwrap().headers;
    assert_eq!(summary.get("x-content-type-options").map(String::as_str), Some("nosniff"));
    assert_eq!(records[0].request_summary.method, "GET");
    assert_eq!(records[0].request_summary.path, "/");
    assert_eq!(
        records[0].request_summary.headers.get("user-agent").map(String::as_str),
        Some("Duyarga-ActiveTest/1.0")
    );
    assert!(!records[0].request_summary.headers.contains_key("authorization"));
    assert!(!records[0].request_summary.headers.contains_key("cookie"));
}

#[test]
fn unknown_class_has_no_effect_and_empty_class_list_completes_with_no_requests() {
    let h = harness(Box::new(|_| panic!("no request expected")));
    let mut p = plan(&[("https://a.example", "/")], &[]);
    p.budget_requests = 10;
    let outcome = run(&h, &p);
    assert_eq!(outcome.status, ActiveRunStatus::Completed);
    assert_eq!(outcome.requests_sent, 0);
    assert_eq!(outcome.findings_count, 0);
}
