//! Injectable HTTP transport + DNS resolver boundaries and their production
//! implementations (architecture A6, §5.9).
//!
//! `ScopedClient` (in `client.rs`) checks the scope, resolves the host once and
//! pins the connection to that IP. The production transport therefore builds a
//! `reqwest` client per `(scheme, host, port, ip)` with `.resolve(host, ip)`,
//! redirects disabled (`Policy::none()`), no proxy, connect timeout 5 s, total
//! timeout 10 s and a bounded body read (64 KiB). Only safe headers are sent
//! (`Accept`, `User-Agent: Duyarga-ActiveTest/1.0`, `Accept-Encoding: identity`);
//! there is no field for a body and no `Authorization`/`Cookie` header.

use crate::error::{ActiveError, ActiveErrorKind};
use crate::{CONNECT_TIMEOUT_MS, MAX_RESPONSE_BYTES, REQUEST_TIMEOUT_MS, USER_AGENT};
use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Closed HTTP method allowlist of active testing. There is deliberately no
/// constructor from a string and no POST/PUT/DELETE/PATCH variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HttpMethod {
    Get,
    Head,
    Options,
}

impl HttpMethod {
    pub const ALL: &'static [HttpMethod] = &[HttpMethod::Get, HttpMethod::Head, HttpMethod::Options];

    pub fn as_str(self) -> &'static str {
        match self {
            HttpMethod::Get => "GET",
            HttpMethod::Head => "HEAD",
            HttpMethod::Options => "OPTIONS",
        }
    }
}

/// One scope-checked, DNS-pinned request handed to the transport. It has no
/// body field; headers are built by `ScopedClient` only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportRequest {
    pub method: HttpMethod,
    pub url: String,
    pub scheme: String,
    /// Hostname (never an IP literal unless the target URL used one).
    pub host: String,
    pub port: u16,
    /// The resolved IP the connection MUST be pinned to.
    pub pinned_ip: IpAddr,
    pub headers: Vec<(String, String)>,
    pub timeout_ms: u64,
    pub max_response_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportResponse {
    pub status: u16,
    /// Lowercase header names; repeated headers appear once per value.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub truncated: bool,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportErrorKind {
    Network,
    Timeout,
    Io,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportError {
    pub kind: TransportErrorKind,
    pub message: String,
}

impl TransportError {
    pub fn new(kind: TransportErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// Injectable HTTP transport (tests record requests and return scripted responses).
pub trait ScopedTransport: Send + Sync {
    fn send(&self, request: &TransportRequest) -> Result<TransportResponse, TransportError>;
}

/// Injectable DNS resolver; called once per request by `ScopedClient`.
pub trait Resolver: Send + Sync {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, ActiveError>;
}

/// Production resolver (OS resolver via `ToSocketAddrs`); IP literals resolve
/// to themselves without a lookup. Order is preserved and duplicates removed.
pub struct SystemResolver;

impl Resolver for SystemResolver {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, ActiveError> {
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(vec![ip]);
        }
        let addrs = (host, port)
            .to_socket_addrs()
            .map_err(|e| ActiveError::new(ActiveErrorKind::Network, format!("DNS lookup for {host} failed: {e}")))?;
        let mut out: Vec<IpAddr> = Vec::new();
        for addr in addrs {
            if !out.contains(&addr.ip()) {
                out.push(addr.ip());
            }
        }
        if out.is_empty() {
            return Err(ActiveError::new(
                ActiveErrorKind::Network,
                format!("DNS lookup for {host} returned no addresses"),
            ));
        }
        Ok(out)
    }
}

/// Production transport: blocking `reqwest` + rustls, one client per pinned
/// `(scheme, host, port, ip)` so the connection can never re-resolve (DNS
/// rebinding is closed). Redirects are disabled; `ScopedClient` follows them
/// manually and re-checks scope on every hop.
pub struct ReqwestScopedTransport {
    clients: Mutex<HashMap<String, reqwest::blocking::Client>>,
}

impl ReqwestScopedTransport {
    pub fn new() -> Self {
        Self {
            clients: Mutex::new(HashMap::new()),
        }
    }

    fn client_for(&self, request: &TransportRequest) -> Result<reqwest::blocking::Client, TransportError> {
        let key = format!("{}://{}:{}@{}", request.scheme, request.host, request.port, request.pinned_ip);
        if let Some(client) = self.clients.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Ok(client.clone());
        }
        let mut builder = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_millis(CONNECT_TIMEOUT_MS))
            .timeout(Duration::from_millis(REQUEST_TIMEOUT_MS))
            .user_agent(USER_AGENT);
        if request.host.parse::<IpAddr>().is_err() {
            builder = builder.resolve(&request.host, SocketAddr::new(request.pinned_ip, request.port));
        }
        let client = builder
            .build()
            .map_err(|e| TransportError::new(TransportErrorKind::Io, format!("active HTTP client init failed: {e}")))?;
        self.clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, client.clone());
        Ok(client)
    }
}

impl Default for ReqwestScopedTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl ScopedTransport for ReqwestScopedTransport {
    fn send(&self, request: &TransportRequest) -> Result<TransportResponse, TransportError> {
        let url = reqwest::Url::parse(&request.url)
            .map_err(|e| TransportError::new(TransportErrorKind::Io, format!("invalid request URL: {e}")))?;
        // Defense in depth: the transport itself refuses a URL whose origin is
        // not the scope-checked/pinned origin handed over by `ScopedClient`.
        let origin = url.origin().ascii_serialization();
        if origin != format!("{}://{}:{}", request.scheme, request.host, request.port)
            && origin != format!("{}://{}", request.scheme, request.host)
        {
            return Err(TransportError::new(
                TransportErrorKind::Io,
                "request URL origin does not match the pinned origin",
            ));
        }
        let client = self.client_for(request)?;
        let method = match request.method {
            HttpMethod::Get => reqwest::Method::GET,
            HttpMethod::Head => reqwest::Method::HEAD,
            HttpMethod::Options => reqwest::Method::OPTIONS,
        };
        let mut builder = client.request(method, url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        let started = Instant::now();
        let response = builder.send().map_err(|e| {
            let kind = if e.is_timeout() {
                TransportErrorKind::Timeout
            } else if e.is_connect() {
                TransportErrorKind::Network
            } else {
                TransportErrorKind::Io
            };
            TransportError::new(kind, format!("active request failed: {e}"))
        })?;
        let status = response.status().as_u16();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_ascii_lowercase(),
                    String::from_utf8_lossy(value.as_bytes()).to_string(),
                )
            })
            .collect();
        let limit = request.max_response_bytes.min(MAX_RESPONSE_BYTES);
        let mut body: Vec<u8> = Vec::new();
        let mut limited = response.take((limit + 1) as u64);
        limited
            .read_to_end(&mut body)
            .map_err(|e| TransportError::new(TransportErrorKind::Io, format!("active response read failed: {e}")))?;
        let mut truncated = false;
        if body.len() > limit {
            body.truncate(limit);
            truncated = true;
        }
        Ok(TransportResponse {
            status,
            headers,
            body,
            truncated,
            duration_ms: started.elapsed().as_millis() as u64,
        })
    }
}

/// DNS resolution used by `ScopedClient` once per request; returns the first
/// resolved address (all addresses are returned to callers that want to log them).
pub fn resolve_first(resolver: &dyn Resolver, host: &str, port: u16) -> Result<(IpAddr, Vec<IpAddr>), ActiveError> {
    let ips = resolver.resolve(host, port)?;
    let first = ips
        .first()
        .copied()
        .ok_or_else(|| ActiveError::new(ActiveErrorKind::Network, format!("no address for {host}")))?;
    Ok((first, ips))
}

/// Pins a TCP connection to `ip` (used by the real TLS prober); kept here so
/// `tls.rs` has no direct socket setup of its own.
pub fn connect_pinned(ip: IpAddr, port: u16, timeout_ms: u64) -> Result<TcpStream, TransportError> {
    let stream = TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_millis(timeout_ms))
        .map_err(|e| {
            let kind = if e.kind() == std::io::ErrorKind::TimedOut {
                TransportErrorKind::Timeout
            } else {
                TransportErrorKind::Network
            };
            TransportError::new(kind, format!("TCP connect to {ip}:{port} failed: {e}"))
        })?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(timeout_ms)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(timeout_ms)));
    Ok(stream)
}
