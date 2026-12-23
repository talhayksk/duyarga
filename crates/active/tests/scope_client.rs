//! Unit/integration tests of the active crate boundaries: scope normalization
//! and `scope_hash`, budget, token-bucket rate limiter (injectable clock),
//! `ScopedClient` (method allowlist, scope, DNS pin, safe headers, body cap)
//! and the certificate DER helper. No sockets, no network.

use duyarga_active::budget::Budget;
use duyarga_active::cancel::CancellationToken;
use duyarga_active::client::ScopedClient;
use duyarga_active::error::ActiveErrorKind;
use duyarga_active::rate::{Clock, RateLimiter, Sleeper};
use duyarga_active::scope::{
    self, normalize_origin, normalize_path_prefix, normalize_targets, scope_contains, scope_hash, validate_param_name,
    validate_scope_path, Target,
};
use duyarga_active::tls::{cert_not_after_unix, days_until_expiry, is_legacy_tls_version};
use duyarga_active::transport::{
    HttpMethod, Resolver, ScopedTransport, TransportError, TransportErrorKind, TransportRequest, TransportResponse,
};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Fakes
// ---------------------------------------------------------------------------

struct FakeResolver {
    map: Mutex<HashMap<String, Vec<IpAddr>>>,
    calls: Mutex<Vec<(String, u16)>>,
}

impl FakeResolver {
    fn new() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn set(&self, host: &str, ip: &str) {
        self.map
            .lock()
            .unwrap()
            .insert(host.to_string(), vec![ip.parse().unwrap()]);
    }

    fn calls(&self) -> Vec<(String, u16)> {
        self.calls.lock().unwrap().clone()
    }
}

impl Resolver for FakeResolver {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, duyarga_active::ActiveError> {
        self.calls.lock().unwrap().push((host.to_string(), port));
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(vec![ip]);
        }
        Ok(self
            .map
            .lock()
            .unwrap()
            .get(host)
            .cloned()
            .unwrap_or_else(|| vec!["203.0.113.10".parse().unwrap()]))
    }
}

struct FakeTransport {
    requests: Mutex<Vec<TransportRequest>>,
    response: Mutex<TransportResponse>,
}

impl FakeTransport {
    fn new(response: TransportResponse) -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            response: Mutex::new(response),
        }
    }

    fn requests(&self) -> Vec<TransportRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl ScopedTransport for FakeTransport {
    fn send(&self, request: &TransportRequest) -> Result<TransportResponse, TransportError> {
        self.requests.lock().unwrap().push(request.clone());
        Ok(self.response.lock().unwrap().clone())
    }
}

fn ok_response(status: u16, body: &[u8]) -> TransportResponse {
    TransportResponse {
        status,
        headers: vec![("content-type".into(), "text/html".into())],
        body: body.to_vec(),
        truncated: false,
        duration_ms: 12,
    }
}

struct FakeClock(AtomicU64);

impl FakeClock {
    fn new(start_ms: u64) -> Self {
        Self(AtomicU64::new(start_ms))
    }
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
    fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> u64 {
        self.now()
    }
}

struct FakeSleeper {
    clock: Arc<FakeClock>,
    slept: Mutex<Vec<u64>>,
    cancel_after_first: Mutex<bool>,
}

impl FakeSleeper {
    fn new(clock: Arc<FakeClock>) -> Self {
        Self {
            clock,
            slept: Mutex::new(Vec::new()),
            cancel_after_first: Mutex::new(false),
        }
    }
    fn slept(&self) -> Vec<u64> {
        self.slept.lock().unwrap().clone()
    }
}

impl Sleeper for FakeSleeper {
    fn sleep_ms(&self, ms: u64, cancel: &CancellationToken) {
        self.slept.lock().unwrap().push(ms);
        if *self.cancel_after_first.lock().unwrap() {
            cancel.cancel();
            return;
        }
        self.clock.advance(ms);
    }
}

// ---------------------------------------------------------------------------
// Scope normalization + scope hash
// ---------------------------------------------------------------------------

#[test]
fn origins_are_normalized_lowercase_and_default_ports_dropped() {
    assert_eq!(normalize_origin("HTTPS://Example.COM/").unwrap(), "https://example.com");
    assert_eq!(normalize_origin("https://Example.com:443").unwrap(), "https://example.com");
    assert_eq!(normalize_origin("http://example.com:80").unwrap(), "http://example.com");
    assert_eq!(normalize_origin(" http://Example.com:8080 ").unwrap(), "http://example.com:8080");
    assert_eq!(normalize_origin("https://example.com:8443/path-not-allowed").is_err(), true);
    assert_eq!(
        normalize_origin("https://[2001:db8::1]:8443").unwrap(),
        "https://[2001:db8::1]:8443"
    );

    // Rejections: non-http schemes, userinfo, query, fragment, path, empty, whitespace.
    for bad in [
        "",
        "ftp://example.com",
        "file:///etc/passwd",
        "https://user:pass@example.com",
        "https://user@example.com",
        "https://example.com/?x=1",
        "https://example.com/#frag",
        "https://example.com/app",
        "https://example.com/a/b",
        "https://exa mple.com",
        "http://",
        "staging.example.com",
    ] {
        assert!(normalize_origin(bad).is_err(), "{bad} must be rejected");
    }
}

#[test]
fn path_prefix_and_scope_paths_are_validated() {
    assert_eq!(normalize_path_prefix("").unwrap(), "/");
    assert_eq!(normalize_path_prefix(" / ").unwrap(), "/");
    assert_eq!(normalize_path_prefix("/app").unwrap(), "/app");
    for bad in ["app", "/../etc", "/a/../b", "/a?x=1", "/a#f", "/a b", "/a\\b", "/a\"b"] {
        assert!(normalize_path_prefix(bad).is_err(), "{bad} must be rejected");
    }
    assert!(validate_scope_path(&format!("/{}", "a".repeat(600))).is_err());
    assert!(validate_scope_path("/admin/users").is_ok());
}

#[test]
fn reflection_param_names_are_restricted_to_the_documented_alphabet() {
    assert_eq!(validate_param_name("q").unwrap(), "q");
    assert_eq!(validate_param_name("user_id-1.x").unwrap(), "user_id-1.x");
    for bad in ["", "a b", "q;drop", "<script>", "this_name_is_far_too_long_to_be_allowed_x", "a=b", "a&b", "a/b"] {
        assert!(validate_param_name(bad).is_err(), "{bad:?} must be rejected");
    }
}

#[test]
fn scope_matching_requires_exact_origin_and_segment_boundary_prefix() {
    let targets = normalize_targets(&[
        ("https://a.example".into(), "/app".into()),
        ("http://b.example:8080".into(), "/".into()),
    ])
    .unwrap();
    let check = |url: &str| scope_contains(&targets, &reqwest::Url::parse(url).unwrap());
    assert!(check("https://a.example/app"));
    assert!(check("https://a.example/app/"));
    assert!(check("https://a.example/app/users?id=1"));
    assert!(!check("https://a.example/application"));
    assert!(!check("https://a.example/"));
    assert!(!check("https://a.example:8443/app"), "port must match the target origin");
    assert!(!check("http://a.example/app"), "scheme must match the target origin");
    assert!(!check("https://b.example/app"), "different host");
    assert!(check("http://b.example:8080/anything"));
    assert!(!check("http://b.example/anything"), "default port differs from :8080");
    // `scope_covers_path` matches path prefixes across all targets (the targets
    // include a `/` prefix here).
    let only_app = normalize_targets(&[("https://a.example".into(), "/app".into())]).unwrap();
    assert!(scope::scope_covers_path(&only_app, "/app/x"));
    assert!(scope::scope_covers_path(&only_app, "/app"));
    assert!(!scope::scope_covers_path(&only_app, "/application"));
    assert!(!scope::scope_covers_path(&only_app, "/other"));
}

#[test]
fn scope_hash_is_deterministic_over_sorted_canonical_targets_and_changes_with_scope() {
    let a = normalize_targets(&[("https://a.example".into(), "/".into())]).unwrap();
    let b = normalize_targets(&[("https://a.example".into(), "/app".into())]).unwrap();
    let c = normalize_targets(&[("https://b.example".into(), "/".into())]).unwrap();
    assert_ne!(scope_hash(&a), scope_hash(&b));
    assert_ne!(scope_hash(&a), scope_hash(&c));
    // Same targets in another order / with duplicates → identical hash.
    let x = normalize_targets(&[
        ("https://b.example".into(), "/".into()),
        ("https://a.example".into(), "/".into()),
    ])
    .unwrap();
    let y = normalize_targets(&[
        ("https://a.example".into(), "/".into()),
        ("https://b.example".into(), "/".into()),
        ("https://a.example".into(), "/".into()),
    ])
    .unwrap();
    assert_eq!(scope_hash(&x), scope_hash(&y));
    let canonical = scope::canonical_targets_json(&x);
    assert_eq!(
        canonical,
        r#"[{"origin":"https://a.example","path_prefix":"/"},{"origin":"https://b.example","path_prefix":"/"}]"#
    );
    // Normalized: uppercase/default port inputs map to the same hash.
    let upper = normalize_targets(&[("HTTPS://A.EXAMPLE:443/".into(), "".into())]).unwrap();
    assert_eq!(scope_hash(&upper), scope_hash(&a));
}

#[test]
fn target_list_is_bounded_to_one_and_twenty() {
    assert!(normalize_targets(&[]).is_err());
    let many: Vec<(String, String)> = (0..21)
        .map(|i| (format!("https://h{}.example", i), "/".to_string()))
        .collect();
    assert!(normalize_targets(&many).is_err());
    assert!(normalize_targets(&many[..20]).is_ok());
    // Duplicates collapse after the 20-target input cap is applied.
    let dup_three: Vec<(String, String)> = std::iter::repeat(("https://a.example".to_string(), "/".to_string()))
        .take(3)
        .collect();
    assert_eq!(normalize_targets(&dup_three).unwrap().len(), 1);
    let dup_many: Vec<(String, String)> = std::iter::repeat(("https://a.example".to_string(), "/".to_string()))
        .take(25)
        .collect();
    assert!(normalize_targets(&dup_many).is_err(), "more than 20 raw targets is rejected");
}

// ---------------------------------------------------------------------------
// Budget
// ---------------------------------------------------------------------------

#[test]
fn budget_never_exceeds_the_cap() {
    let mut b = Budget::new(3);
    assert_eq!(b.max(), 3);
    assert!(b.try_consume());
    assert!(b.try_consume());
    assert!(b.try_consume());
    assert!(!b.try_consume(), "the 4th request is refused");
    assert!(!b.try_consume());
    assert_eq!(b.sent(), 3);
    assert_eq!(b.remaining(), 0);

    let mut zero = Budget::new(0);
    assert!(!zero.try_consume());
    assert_eq!(zero.sent(), 0);
}

// ---------------------------------------------------------------------------
// Rate limiter
// ---------------------------------------------------------------------------

#[test]
fn rate_limiter_gives_the_first_token_immediately_then_spaces_by_rate() {
    let clock = Arc::new(FakeClock::new(1_000));
    let sleeper = FakeSleeper::new(clock.clone());
    let cancel = CancellationToken::new();
    let mut limiter = RateLimiter::new(5);
    let mut times = Vec::new();
    for _ in 0..11 {
        assert!(limiter.acquire(clock.as_ref(), &sleeper, &cancel));
        times.push(clock.now());
    }
    assert_eq!(times[0], 1_000, "the first request goes out immediately");
    let expected: Vec<u64> = (0..11).map(|i| 1_000 + i * 200).collect();
    assert_eq!(times, expected);
    // Token bucket capacity: at most 5 requests in any 1000 ms window.
    for window in times.windows(6) {
        assert!(window[5] - window[0] >= 1_000, "window {window:?}");
    }
}

#[test]
fn rate_limiter_one_per_second_and_cancellation_while_waiting() {
    let clock = Arc::new(FakeClock::new(0));
    let sleeper = FakeSleeper::new(clock.clone());
    let cancel = CancellationToken::new();
    let mut limiter = RateLimiter::new(1);
    assert!(limiter.acquire(clock.as_ref(), &sleeper, &cancel));
    assert_eq!(clock.now(), 0);
    assert!(limiter.acquire(clock.as_ref(), &sleeper, &cancel));
    assert_eq!(clock.now(), 1_000);
    assert!(limiter.acquire(clock.as_ref(), &sleeper, &cancel));
    assert_eq!(clock.now(), 2_000);

    // Cancellation during the wait returns false without consuming a token.
    let clock2 = Arc::new(FakeClock::new(0));
    let sleeper2 = FakeSleeper::new(clock2.clone());
    *sleeper2.cancel_after_first.lock().unwrap() = true;
    let cancel2 = CancellationToken::new();
    let mut limiter2 = RateLimiter::new(2);
    assert!(limiter2.acquire(clock2.as_ref(), &sleeper2, &cancel2));
    assert!(!limiter2.acquire(clock2.as_ref(), &sleeper2, &cancel2));
    assert_eq!(sleeper2.slept().len(), 1);

    // Already cancelled → false immediately, no sleep.
    let cancel3 = CancellationToken::new();
    cancel3.cancel();
    let clock3 = Arc::new(FakeClock::new(0));
    let sleeper3 = FakeSleeper::new(clock3.clone());
    let mut limiter3 = RateLimiter::new(5);
    assert!(!limiter3.acquire(clock3.as_ref(), &sleeper3, &cancel3));
    assert!(sleeper3.slept().is_empty());
}

// ---------------------------------------------------------------------------
// ScopedClient
// ---------------------------------------------------------------------------

fn test_client(resolver: Arc<FakeResolver>, transport: Arc<FakeTransport>, targets: Vec<Target>) -> ScopedClient {
    ScopedClient::new(targets, resolver, transport)
}

#[test]
fn out_of_scope_and_disallowed_scheme_are_refused_before_resolver_or_transport() {
    let resolver = Arc::new(FakeResolver::new());
    let transport = Arc::new(FakeTransport::new(ok_response(200, b"ok")));
    let targets = normalize_targets(&[("https://a.example".into(), "/app".into())]).unwrap();
    let client = test_client(resolver.clone(), transport.clone(), targets);

    for url in [
        "https://a.example/",
        "https://a.example/application",
        "https://a.example/app/../secret",
        "https://other.example/app",
        "https://a.example:8443/app",
        "http://a.example/app",
        "ftp://a.example/app",
        "https://user@a.example/app",
    ] {
        let err = client.prepare(HttpMethod::Get, url).unwrap_err();
        assert_eq!(err.kind, ActiveErrorKind::OutOfScope, "{url}: {err:?}");
    }
    assert!(resolver.calls().is_empty(), "out-of-scope URLs never hit DNS");
    assert!(transport.requests().is_empty(), "out-of-scope URLs never hit the transport");
}

#[test]
fn request_is_pinned_to_the_resolved_ip_with_safe_headers_and_no_body_field() {
    let resolver = Arc::new(FakeResolver::new());
    resolver.set("a.example", "198.51.100.7");
    let transport = Arc::new(FakeTransport::new(ok_response(200, b"ok")));
    let targets = normalize_targets(&[("https://a.example".into(), "/app".into())]).unwrap();
    let client = test_client(resolver.clone(), transport.clone(), targets);

    let prepared = client.prepare(HttpMethod::Options, "https://a.example/app/x?y=1").unwrap();
    assert_eq!(prepared.host, "a.example");
    assert_eq!(prepared.port, 443);
    assert_eq!(prepared.pinned_ip, "198.51.100.7".parse::<IpAddr>().unwrap());
    assert_eq!(resolver.calls(), vec![("a.example".to_string(), 443)]);

    let response = client.send(&prepared).unwrap();
    assert_eq!(response.status, 200);
    let sent = transport.requests();
    assert_eq!(sent.len(), 1);
    let req = &sent[0];
    assert_eq!(req.method, HttpMethod::Options);
    assert_eq!(req.host, "a.example");
    assert_eq!(req.port, 443);
    assert_eq!(req.pinned_ip, "198.51.100.7".parse::<IpAddr>().unwrap());
    assert_eq!(req.url, "https://a.example/app/x?y=1");
    let header_names: Vec<String> = req.headers.iter().map(|(k, _)| k.to_ascii_lowercase()).collect();
    assert_eq!(header_names, vec!["accept", "user-agent", "accept-encoding"]);
    assert!(!header_names.iter().any(|h| h == "authorization" || h == "cookie" || h == "proxy-authorization"));
    assert!(req.headers.iter().any(|(k, v)| k == "User-Agent" && v == "Duyarga-ActiveTest/1.0"));
    assert!(req.max_response_bytes <= 64 * 1024);
    // The resolver is called exactly once per request (no re-resolution / DNS pin).
    assert_eq!(resolver.calls().len(), 1);
    // Redirects are never auto-followed by the client: the response is returned as-is.
}

#[test]
fn method_allowlist_is_closed_to_get_head_options() {
    let names: Vec<&str> = HttpMethod::ALL.iter().map(|m| m.as_str()).collect();
    assert_eq!(names, vec!["GET", "HEAD", "OPTIONS"]);
}

#[test]
fn response_body_is_capped_at_64_kib() {
    let resolver = Arc::new(FakeResolver::new());
    let big = vec![b'a'; 70_000];
    let transport = Arc::new(FakeTransport::new(ok_response(200, &big)));
    let targets = normalize_targets(&[("https://a.example".into(), "/".into())]).unwrap();
    let client = test_client(resolver, transport, targets);
    let (_req, response) = client.send_once(HttpMethod::Get, "https://a.example/").unwrap();
    assert_eq!(response.body.len(), 64 * 1024);
    assert!(response.truncated);
    assert_eq!(response.header("content-type"), Some("text/html"));
}

#[test]
fn transport_errors_map_to_typed_network_or_timeout_errors() {
    struct FailingTransport(TransportErrorKind);
    impl ScopedTransport for FailingTransport {
        fn send(&self, request: &TransportRequest) -> Result<TransportResponse, TransportError> {
            Err(TransportError::new(self.0, format!("boom for {}", request.url)))
        }
    }
    let resolver = Arc::new(FakeResolver::new());
    let targets = normalize_targets(&[("https://a.example".into(), "/".into())]).unwrap();
    let client = ScopedClient::new(targets.clone(), resolver.clone(), Arc::new(FailingTransport(TransportErrorKind::Timeout)));
    let err = client.send_once(HttpMethod::Get, "https://a.example/?token=SECRET").unwrap_err();
    assert_eq!(err.kind, ActiveErrorKind::Timeout);
    assert!(!err.message.contains("SECRET"), "query values are stripped from error messages: {}", err.message);

    let client = ScopedClient::new(targets, resolver, Arc::new(FailingTransport(TransportErrorKind::Network)));
    let err = client.send_once(HttpMethod::Get, "https://a.example/").unwrap_err();
    assert_eq!(err.kind, ActiveErrorKind::Network);
}

// ---------------------------------------------------------------------------
// TLS DER helper + version helpers
// ---------------------------------------------------------------------------

fn der_tlv(tag: u8, value: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    if value.len() < 128 {
        out.push(value.len() as u8);
    } else {
        out.push(0x81);
        out.push(value.len() as u8);
    }
    out.extend_from_slice(value);
    out
}

fn synthetic_certificate(not_before: &str, not_after: &str) -> Vec<u8> {
    let mut tbs = Vec::new();
    tbs.extend(der_tlv(0xa0, &der_tlv(0x02, &[2]))); // [0] version v3
    tbs.extend(der_tlv(0x02, &[1])); // serial
    tbs.extend(der_tlv(0x30, &[])); // signature algorithm
    tbs.extend(der_tlv(0x30, &[])); // issuer
    let mut validity = Vec::new();
    validity.extend(der_tlv(0x17, not_before.as_bytes()));
    validity.extend(der_tlv(0x17, not_after.as_bytes()));
    tbs.extend(der_tlv(0x30, &validity));
    let mut cert = Vec::new();
    cert.extend(der_tlv(0x30, &tbs));
    cert.extend(der_tlv(0x30, &[])); // signatureAlgorithm
    cert.extend(der_tlv(0x03, &[0, 1, 2])); // signatureValue
    der_tlv(0x30, &cert)
}

#[test]
fn certificate_not_after_is_parsed_from_der_utctime_and_generalizedtime() {
    let cert = synthetic_certificate("260101000000Z", "270315123045Z");
    let expected = chrono::DateTime::parse_from_rfc3339("2027-03-15T12:30:45Z")
        .unwrap()
        .timestamp();
    assert_eq!(cert_not_after_unix(&cert), Some(expected));

    // RFC 5280 UTCTime pivot: 50..=99 => 19xx, 00..=49 => 20xx.
    let old = synthetic_certificate("490101000000Z", "491231235959Z");
    let expected_old = chrono::DateTime::parse_from_rfc3339("2049-12-31T23:59:59Z")
        .unwrap()
        .timestamp();
    assert_eq!(cert_not_after_unix(&old), Some(expected_old));
    // 99 => 1999 (in the past).
    let past = synthetic_certificate("980101000000Z", "990101000000Z");
    let expected_past = chrono::DateTime::parse_from_rfc3339("1999-01-01T00:00:00Z")
        .unwrap()
        .timestamp();
    assert_eq!(cert_not_after_unix(&past), Some(expected_past));

    // Garbage / truncated DER is rejected, not panicked on.
    assert_eq!(cert_not_after_unix(&[]), None);
    assert_eq!(cert_not_after_unix(&[0x30, 0x05, 0x30, 0x00]), None);
    assert_eq!(cert_not_after_unix(&cert[..cert.len() / 2]), None);
}

#[test]
fn tls_version_and_expiry_helpers() {
    for legacy in ["TLSv1.0", "TLSv1.1", "TLSv1", "tlsv1.0", "SSLv3", "1.0", "1.1"] {
        assert!(is_legacy_tls_version(legacy), "{legacy}");
    }
    for modern in ["TLSv1.2", "TLSv1.3", "tlsv1.2", "1.2", "1.3", ""] {
        assert!(!is_legacy_tls_version(modern), "{modern}");
    }
    let now = 1_800_000_000;
    assert_eq!(days_until_expiry(now + 6 * 86_400, now), 6);
    assert_eq!(days_until_expiry(now + 7 * 86_400, now), 7);
    assert_eq!(days_until_expiry(now - 1, now), -1);
}

#[test]
fn set_cookie_sanitizer_drops_the_cookie_value() {
    let sanitized = duyarga_active::engine::sanitize_set_cookie("sid=TOP-SECRET-VALUE; Path=/; HttpOnly; SameSite=Lax");
    assert!(!sanitized.contains("TOP-SECRET-VALUE"), "{sanitized}");
    assert!(sanitized.starts_with("sid=***"));
    assert!(sanitized.contains("HttpOnly"));
    assert!(sanitized.contains("SameSite=Lax"));

    let (name, missing) = duyarga_active::catalog::cookie_missing_flags("session=abc; Path=/", true);
    assert_eq!(name, "session");
    assert_eq!(missing, vec!["Secure", "HttpOnly", "SameSite"]);
    let (_, missing_http) = duyarga_active::catalog::cookie_missing_flags("session=abc; HttpOnly; SameSite=Lax", false);
    assert!(missing_http.is_empty(), "plain http targets do not require Secure");
    let (_, missing_https) = duyarga_active::catalog::cookie_missing_flags("session=abc; HttpOnly; SameSite=Lax", true);
    assert_eq!(missing_https, vec!["Secure"]);
    assert_eq!(duyarga_active::catalog::ALL_RULE_IDS.len(), 14);
}

#[test]
fn reflection_marker_is_benign_and_looks_like_duyarga_12_hex() {
    let marker = duyarga_active::catalog::reflection_marker("run-1", 0, 1);
    assert!(marker.starts_with("duyarga-"));
    let hex = &marker["duyarga-".len()..];
    assert_eq!(hex.len(), 12);
    assert!(hex.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(marker.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    assert_ne!(marker, duyarga_active::catalog::reflection_marker("run-1", 0, 2));
    assert_ne!(marker, duyarga_active::catalog::reflection_marker("run-2", 0, 1));
}
