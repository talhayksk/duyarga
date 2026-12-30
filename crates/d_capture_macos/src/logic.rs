//! Pure macOS Network Extension capture logic (architecture §6.6, §13.5).
//!
//! Everything in this module is deterministic and platform independent so it
//! can be unit-tested on Windows: flow-key normalisation (5-tuple), hostname
//! normalisation (lowercase, trailing dot, ASCII/IDN boundary, IP-literal
//! separation), loopback/unspecified filtering (`IpAddr::is_loopback` /
//! `is_unspecified`), self-process filtering, the `bytes_out == 0` connect
//! rule and the mapping from one Network Extension `flow_closed` record
//! (JSON line written by the Swift filter data provider) to `RawEvent`.
//!
//! The NE provider always allows every flow; it never blocks, proxies DNS,
//! inspects payloads or terminates TLS. The records carry metadata only.

use duyarga_contract::d_event::{DBytesQuality, DHostSource, DProtocol};
use duyarga_d_agent::capture::{CaptureError, RawEvent};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::path::PathBuf;
use std::str::FromStr;

/// App group shared by the desktop app and the system extension.
pub const NE_APP_GROUP: &str = "group.app.duyarga.desktop";
/// Unix domain socket file name inside the app group container.
pub const NE_SOCKET_FILE: &str = "duyarga-ne.sock";
/// Bundle identifier of the Network Extension (system extension).
pub const NE_BUNDLE_ID: &str = "app.duyarga.desktop.ne";
/// The only record event emitted by the Swift provider (`NEFilterReport`
/// with `.flowClosed`).
pub const NE_FLOW_CLOSED_EVENT: &str = "flow_closed";

/// Normalised 5-tuple of one observed flow.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FlowKey {
    pub src_ip: Option<IpAddr>,
    pub src_port: Option<u16>,
    pub dst_ip: IpAddr,
    pub dst_port: u16,
    pub protocol: DProtocol,
}

/// Classification of a `remoteHostname` value from the Network Extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostClassification {
    /// A syntactically valid ASCII hostname (lowercase, no trailing dot).
    Hostname(String),
    /// An IP literal (canonical form, IPv4-mapped IPv6 folded to IPv4).
    IpLiteral(IpAddr),
    /// Empty or syntactically invalid for both hostname and IP literal.
    Invalid,
}

/// One JSON line written by the Swift filter data provider when a flow closes.
///
/// Unknown fields are rejected (`deny_unknown_fields`): the Swift side and
/// this struct are the entire wire contract (documented in
/// `platform/macos/duyarga-ne/README-build.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NeFlowRecord {
    /// Always `flow_closed` today.
    pub event: String,
    /// ISO-8601 UTC timestamp of the flow-closed report (`...Z`).
    pub ts_utc: String,
    /// `NEFilterFlow.sourceAppIdentifier` (opaque or reverse-DNS identifier).
    #[serde(default)]
    pub source_app_identifier: Option<String>,
    /// Bundle identifier when the provider can resolve it.
    #[serde(default)]
    pub source_app_bundle_id: Option<String>,
    /// Executable path when the provider can resolve it.
    #[serde(default)]
    pub source_app_path: Option<String>,
    /// Application display/executable name when the provider can resolve it.
    #[serde(default)]
    pub source_app_name: Option<String>,
    /// Code-signing identity when the provider can resolve it.
    #[serde(default)]
    pub signer: Option<String>,
    /// Process identifier when the provider can resolve it.
    #[serde(default)]
    pub pid: Option<u32>,
    /// `NEFilterSocketFlow.remoteHostname` (only for by-name flows).
    #[serde(default)]
    pub remote_hostname: Option<String>,
    /// Remote endpoint address as text.
    #[serde(default)]
    pub remote_ip: Option<String>,
    /// Remote endpoint port.
    #[serde(default)]
    pub remote_port: Option<u16>,
    /// `tcp` | `udp` | `quic` | `unknown`.
    #[serde(default)]
    pub protocol: Option<String>,
    /// `NEFilterReport.bytesOutboundCount` at flow close.
    #[serde(default)]
    pub bytes_out: u64,
    /// `NEFilterReport.bytesInboundCount` at flow close (never stored).
    #[serde(default)]
    pub bytes_in: u64,
}

impl FlowKey {
    /// Stable textual key, e.g. `tcp|src=10.0.0.2:51514|dst=93.184.216.34:443`.
    pub fn canonical_string(&self) -> String {
        let src = match (self.src_ip, self.src_port) {
            (Some(ip), Some(port)) => format!("{ip}:{port}"),
            _ => "none".to_string(),
        };
        format!(
            "{}|src={}|dst={}:{}",
            self.protocol.as_str(),
            src,
            self.dst_ip,
            self.dst_port
        )
    }

    /// True when the destination is loopback or unspecified.
    pub fn destination_is_local(&self) -> bool {
        is_loopback_or_unspecified(self.dst_ip)
    }

    /// Builds a flow key from a Network Extension record (no source endpoint
    /// is exposed by the provider).
    pub fn from_record(rec: &NeFlowRecord) -> Option<FlowKey> {
        let ip = rec
            .remote_ip
            .as_deref()
            .or(rec.remote_hostname.as_deref())?;
        let port = rec.remote_port?;
        normalize_flow_key(None, (ip, port), normalize_protocol(rec.protocol.as_deref()))
    }
}

/// Parses an IP literal (accepts `[v6]` brackets, rejects zone identifiers),
/// folds IPv4-mapped IPv6 addresses to IPv4 and returns the canonical form.
pub fn normalize_ip(raw: &str) -> Option<IpAddr> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('%') {
        return None;
    }
    let unbracketed = if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() > 2 {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    if unbracketed.contains('[') || unbracketed.contains(']') {
        return None;
    }
    let parsed = IpAddr::from_str(unbracketed).ok()?;
    Some(canonical_ip(parsed))
}

fn canonical_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        v4 => v4,
    }
}

/// True for loopback and unspecified destinations (IPv4-mapped IPv6 folded
/// first). Uses `IpAddr::is_loopback` / `IpAddr::is_unspecified` exclusively.
pub fn is_loopback_or_unspecified(ip: IpAddr) -> bool {
    let canonical = canonical_ip(ip);
    canonical.is_loopback() || canonical.is_unspecified()
}

/// Classifies a `remoteHostname` value as hostname, IP literal or invalid.
pub fn classify_host(raw: &str) -> HostClassification {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return HostClassification::Invalid;
    }
    if let Some(ip) = normalize_ip(trimmed) {
        return HostClassification::IpLiteral(ip);
    }
    match normalize_ascii_hostname(trimmed) {
        Some(host) => HostClassification::Hostname(host),
        None => HostClassification::Invalid,
    }
}

fn normalize_ascii_hostname(trimmed: &str) -> Option<String> {
    if !trimmed.is_ascii() {
        return None;
    }
    let without_root_dot = trimmed.strip_suffix('.').unwrap_or(trimmed);
    if without_root_dot.is_empty() || without_root_dot.len() > 253 {
        return None;
    }
    let lowered = without_root_dot.to_ascii_lowercase();
    for label in lowered.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        if label.starts_with('-') || label.ends_with('-') {
            return None;
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return None;
        }
    }
    Some(lowered)
}

/// Normalises a hostname: trims, drops one trailing root dot, lowercases ASCII
/// and validates LDH labels (1..=63, total <= 253). Returns `None` for empty,
/// invalid, non-ASCII (IDN) and IP-literal inputs.
pub fn normalize_hostname(raw: &str) -> Option<String> {
    match classify_host(raw) {
        HostClassification::Hostname(host) => Some(host),
        _ => None,
    }
}

/// Normalises a 5-tuple. Destination IP and a non-zero destination port are
/// required; the source endpoint is optional, but when present it must be
/// valid with a non-zero port.
pub fn normalize_flow_key(
    src: Option<(&str, u16)>,
    dst: (&str, u16),
    protocol: DProtocol,
) -> Option<FlowKey> {
    let dst_ip = normalize_ip(dst.0)?;
    if dst.1 == 0 {
        return None;
    }
    let (src_ip, src_port) = match src {
        None => (None, None),
        Some((ip, port)) => {
            let parsed = normalize_ip(ip)?;
            if port == 0 {
                return None;
            }
            (Some(parsed), Some(port))
        }
    };
    Some(FlowKey {
        src_ip,
        src_port,
        dst_ip,
        dst_port: dst.1,
        protocol,
    })
}

/// Maps the NE wire protocol string to `DProtocol`.
pub fn normalize_protocol(raw: Option<&str>) -> DProtocol {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("tcp") => DProtocol::Tcp,
        Some("udp") => DProtocol::Udp,
        Some("quic") => DProtocol::Quic,
        _ => DProtocol::Unknown,
    }
}

/// True for the product's own processes and bundle identifiers; their traffic
/// is never recorded.
pub fn is_self_process(app_name: &str, bundle_id: Option<&str>) -> bool {
    const SELF_NAMES: &[&str] = &[
        "duyarga",
        "duyarga-d-service",
        "duyarga-nm-host",
        "duyarga-runner",
    ];
    const SELF_BUNDLE_ROOT: &str = "app.duyarga.desktop";
    let trimmed = app_name.trim();
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let lowered = base.to_ascii_lowercase();
    let without_exe = lowered.strip_suffix(".exe").unwrap_or(&lowered);
    let without_app = without_exe.strip_suffix(".app").unwrap_or(without_exe);
    if SELF_NAMES.contains(&without_app) {
        return true;
    }
    if let Some(bundle) = bundle_id {
        let bundle = bundle.trim().to_ascii_lowercase();
        if bundle == SELF_BUNDLE_ROOT || bundle.starts_with(&format!("{SELF_BUNDLE_ROOT}.")) {
            return true;
        }
    }
    false
}

/// Validates an ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SS[.fff…]Z`).
pub fn is_valid_utc_timestamp(raw: &str) -> bool {
    let s = raw.trim();
    if !s.is_ascii() || !s.ends_with('Z') || s.len() < 20 {
        return false;
    }
    let bytes = s.as_bytes();
    let digits = |range: std::ops::Range<usize>| -> Option<u32> {
        let mut value: u32 = 0;
        for b in &bytes[range] {
            if !b.is_ascii_digit() {
                return None;
            }
            value = value * 10 + u32::from(b - b'0');
        }
        Some(value)
    };
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':'
    {
        return false;
    }
    let Some(year) = digits(0..4) else { return false };
    let Some(month) = digits(5..7) else { return false };
    let Some(day) = digits(8..10) else { return false };
    let Some(hour) = digits(11..13) else { return false };
    let Some(minute) = digits(14..16) else { return false };
    let Some(second) = digits(17..19) else { return false };
    let tail = &s[19..];
    if tail != "Z" {
        if !tail.starts_with('.') || tail.len() < 3 {
            return false;
        }
        let fraction = &tail[1..tail.len() - 1];
        if fraction.is_empty() || fraction.len() > 9 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
    }
    if !(1..=12).contains(&month) || hour > 23 || minute > 59 || second > 59 {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=max_day).contains(&day)
}

/// Probe result from the presence of the Network Extension Unix socket.
/// A missing socket means the system extension is not installed, not approved
/// or not running: `D_PERMISSION_REQUIRED` at the install edge.
pub fn probe_from_socket_state(socket_exists: bool) -> Result<(), CaptureError> {
    if socket_exists {
        Ok(())
    } else {
        Err(CaptureError::PermissionRequired(format!(
            "macOS Network Extension {NE_BUNDLE_ID} is not installed, approved or running; approve the system extension in System Settings and enable the Duyarga network filter"
        )))
    }
}

/// Resolves the NE Unix socket path: explicit override (for example
/// `DUYARGA_NE_SOCKET`) wins, otherwise
/// `<home>/Library/Group Containers/<app group>/duyarga-ne.sock`.
pub fn ne_socket_path(home: Option<&str>, override_path: Option<&str>) -> Option<PathBuf> {
    if let Some(path) = override_path.map(str::trim).filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let home = home.map(str::trim).filter(|h| !h.is_empty())?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("Group Containers")
            .join(NE_APP_GROUP)
            .join(NE_SOCKET_FILE),
    )
}

fn trim_nonempty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn is_bundle_like(value: &str) -> bool {
    if value.len() > 255 || value.starts_with('.') || value.ends_with('.') || value.contains("..") {
        return false;
    }
    value.contains('.')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
}

fn resolve_app_name(rec: &NeFlowRecord) -> String {
    if let Some(name) = trim_nonempty(rec.source_app_name.as_deref()) {
        return name;
    }
    if let Some(bundle) = trim_nonempty(rec.source_app_bundle_id.as_deref()) {
        return bundle;
    }
    if let Some(identifier) = trim_nonempty(rec.source_app_identifier.as_deref()) {
        return identifier;
    }
    "unknown".to_string()
}

fn resolve_bundle_id(rec: &NeFlowRecord) -> Option<String> {
    if let Some(bundle) = trim_nonempty(rec.source_app_bundle_id.as_deref()) {
        return Some(bundle);
    }
    let identifier = trim_nonempty(rec.source_app_identifier.as_deref())?;
    if is_bundle_like(&identifier) {
        Some(identifier)
    } else {
        None
    }
}

/// Maps one Network Extension `flow_closed` record to a `RawEvent`.
///
/// Returns `None` (event not written) when:
/// - the event is not `flow_closed`;
/// - `bytes_out == 0` (connect-only flows are never written, §6.6);
/// - the timestamp is not a valid UTC ISO-8601 instant;
/// - the source application is one of our own processes;
/// - the destination is missing, invalid, loopback or unspecified.
///
/// `remoteHostname` present → `host_source = flow_hostname`; otherwise the
/// IP address is kept in `dest_ip` with `host_source = unknown`. There is no
/// SNI and no payload inspection; byte counts are approximate flow totals.
pub fn record_to_raw_event(rec: &NeFlowRecord) -> Option<RawEvent> {
    if rec.event != NE_FLOW_CLOSED_EVENT {
        return None;
    }
    if rec.bytes_out == 0 {
        return None;
    }
    let ts = rec.ts_utc.trim();
    if !is_valid_utc_timestamp(ts) {
        return None;
    }
    let app_name = resolve_app_name(rec);
    let bundle_id = resolve_bundle_id(rec);
    if is_self_process(&app_name, bundle_id.as_deref()) {
        return None;
    }
    let hostname = rec.remote_hostname.as_deref().and_then(normalize_hostname);
    let mut ip = rec.remote_ip.as_deref().and_then(normalize_ip);
    if hostname.is_none() {
        if let Some(raw_host) = rec.remote_hostname.as_deref() {
            if let HostClassification::IpLiteral(parsed) = classify_host(raw_host) {
                if ip.is_none() {
                    ip = Some(parsed);
                }
            }
        }
    }
    if hostname.is_none() && ip.is_none() {
        return None;
    }
    if let Some(address) = ip {
        if is_loopback_or_unspecified(address) {
            return None;
        }
    }
    let host_source = if hostname.is_some() {
        DHostSource::FlowHostname
    } else {
        DHostSource::Unknown
    };
    Some(RawEvent {
        ts_utc: ts.to_string(),
        app_name,
        app_path: trim_nonempty(rec.source_app_path.as_deref()),
        app_signer: trim_nonempty(rec.signer.as_deref()),
        app_bundle_id: bundle_id,
        pid: rec.pid.filter(|p| *p != 0),
        dest_host: hostname,
        host_source,
        sni: None,
        dest_ip: ip.map(|address| address.to_string()),
        dest_port: rec.remote_port.filter(|p| *p != 0),
        protocol: normalize_protocol(rec.protocol.as_deref()),
        bytes_out: rec.bytes_out,
        bytes_quality: DBytesQuality::Approximate,
    })
}

/// Parses one NDJSON line from the Network Extension socket and maps it to a
/// `RawEvent`. Blank lines and filtered records return `Ok(None)`; malformed
/// JSON or unknown fields return `Err`.
pub fn decode_line(line: &str) -> Result<Option<RawEvent>, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let record: NeFlowRecord = serde_json::from_str(trimmed)
        .map_err(|err| format!("invalid Network Extension flow record: {err}"))?;
    Ok(record_to_raw_event(&record))
}

/// Maximum bytes of one Network Extension NDJSON line (S3-03). A line longer
/// than this is discarded without buffering the excess.
pub const NE_MAX_LINE_BYTES: usize = 256 * 1024;

/// Result of feeding bytes into [`BoundedLineReader`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineChunk {
    /// One complete line (without the trailing newline / CR).
    Line(String),
    /// A line crossed the byte cap; it was discarded up to its newline.
    Oversize { bytes: usize },
}

/// Incremental, memory-bounded NDJSON line splitter for the privileged NE
/// socket reader (S3-03): the internal buffer never grows beyond
/// `max_bytes`, and an oversized line is drained until its newline without
/// storing its bytes. Split from the socket so it is unit-tested on any OS.
#[derive(Debug)]
pub struct BoundedLineReader {
    max_bytes: usize,
    buffer: Vec<u8>,
    discarding: bool,
    discarded: usize,
    invalid_utf8: bool,
}

impl BoundedLineReader {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            buffer: Vec::new(),
            discarding: false,
            discarded: 0,
            invalid_utf8: false,
        }
    }

    /// Bytes currently buffered for the line in progress (never above the cap).
    pub fn pending_len(&self) -> usize {
        self.buffer.len()
    }

    /// Pushes raw bytes and returns every completed line event in order.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<LineChunk> {
        let mut out = Vec::new();
        for &byte in bytes {
            if self.discarding {
                if byte == b'\n' {
                    let extra = self.discarded;
                    self.discarding = false;
                    self.discarded = 0;
                    out.push(LineChunk::Oversize {
                        bytes: self.max_bytes.saturating_add(extra),
                    });
                } else {
                    self.discarded = self.discarded.saturating_add(1);
                }
                continue;
            }
            if byte == b'\n' {
                let mut line = std::mem::take(&mut self.buffer);
                let invalid = std::mem::take(&mut self.invalid_utf8);
                while line.last().is_some_and(|b| *b == b'\r') {
                    line.pop();
                }
                if !invalid {
                    if let Ok(text) = String::from_utf8(line) {
                        out.push(LineChunk::Line(text));
                    }
                    // Invalid UTF-8 lines are dropped like malformed JSON.
                }
                continue;
            }
            if self.buffer.len() >= self.max_bytes {
                self.buffer.clear();
                self.buffer.shrink_to_fit();
                self.discarding = true;
                self.discarded = 1;
                self.invalid_utf8 = false;
            } else {
                self.buffer.push(byte);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> NeFlowRecord {
        NeFlowRecord {
            event: "flow_closed".to_string(),
            ts_utc: "2026-12-29T16:00:00.123Z".to_string(),
            source_app_identifier: Some("com.apple.Safari".to_string()),
            source_app_bundle_id: Some("com.apple.Safari".to_string()),
            source_app_path: Some("/Applications/Safari.app/Contents/MacOS/Safari".to_string()),
            source_app_name: Some("Safari".to_string()),
            signer: Some("Apple Inc.".to_string()),
            pid: Some(4242),
            remote_hostname: Some("Example.COM.".to_string()),
            remote_ip: Some("93.184.216.34".to_string()),
            remote_port: Some(443),
            protocol: Some("tcp".to_string()),
            bytes_out: 2410,
            bytes_in: 5120,
        }
    }

    // -- hostname normalisation ---------------------------------------------

    #[test]
    fn hostname_lowercases_strips_one_trailing_dot_and_trims() {
        assert_eq!(normalize_hostname("  Example.COM.  ").as_deref(), Some("example.com"));
        assert_eq!(normalize_hostname("api.v2.Example.org").as_deref(), Some("api.v2.example.org"));
        assert_eq!(normalize_hostname("tanimsiz").as_deref(), Some("tanimsiz"));
        assert_eq!(
            normalize_hostname("xn--rnek-3qa.example").as_deref(),
            Some("xn--rnek-3qa.example")
        );
    }

    #[test]
    fn hostname_rejects_empty_invalid_and_double_dot_forms() {
        for raw in ["", "   ", ".", "..", ".example.com", "example..com", "example.com..", "bad host", "a_b.com", "-bad.com", "bad-.com", "example.com:443", "user@example.com", "*"] {
            assert_eq!(normalize_hostname(raw), None, "raw={raw:?}");
        }
    }

    #[test]
    fn hostname_enforces_length_limits_and_idn_boundary() {
        let label63 = "a".repeat(63);
        let label64 = "a".repeat(64);
        assert_eq!(normalize_hostname(&label63).as_deref(), Some(label63.as_str()));
        assert_eq!(normalize_hostname(&label64), None);
        let label63_a = "a".repeat(63);
        let label63_b = "b".repeat(63);
        let label63_c = "c".repeat(63);
        let label61_d = "d".repeat(61);
        let long_ok = format!("{label63_a}.{label63_b}.{label63_c}.{label61_d}");
        assert_eq!(long_ok.len(), 63 + 63 + 63 + 61 + 3);
        assert_eq!(long_ok.len(), 253);
        assert_eq!(normalize_hostname(&long_ok), Some(long_ok.clone()));
        let label62_d = "d".repeat(62);
        let too_long = format!("{label63_a}.{label63_b}.{label63_c}.{label62_d}");
        assert_eq!(too_long.len(), 254);
        assert_eq!(normalize_hostname(&too_long), None);
        // IDN boundary: raw Unicode is rejected, punycode is accepted as ASCII.
        assert_eq!(normalize_hostname("örnek.example"), None);
        assert_eq!(normalize_hostname("例え.jp"), None);
    }

    #[test]
    fn host_classification_separates_ip_literals_from_hostnames() {
        assert_eq!(normalize_hostname("192.0.2.10"), None);
        assert_eq!(normalize_hostname("[2001:db8::1]"), None);
        assert_eq!(
            classify_host("192.0.2.10"),
            HostClassification::IpLiteral("192.0.2.10".parse().unwrap())
        );
        assert_eq!(
            classify_host("[2001:0db8::1]"),
            HostClassification::IpLiteral("2001:db8::1".parse().unwrap())
        );
        assert_eq!(
            classify_host("::ffff:192.0.2.10"),
            HostClassification::IpLiteral("192.0.2.10".parse().unwrap())
        );
        assert_eq!(
            classify_host("Example.COM."),
            HostClassification::Hostname("example.com".to_string())
        );
        assert_eq!(classify_host("not a host"), HostClassification::Invalid);
        assert_eq!(classify_host(""), HostClassification::Invalid);
    }

    // -- IP normalisation and loopback filter -------------------------------

    #[test]
    fn normalize_ip_canonicalises_brackets_ipv6_and_v4_mapped() {
        assert_eq!(normalize_ip("192.0.2.10").unwrap().to_string(), "192.0.2.10");
        assert_eq!(normalize_ip("[2001:0db8:0:0::1]").unwrap().to_string(), "2001:db8::1");
        assert_eq!(normalize_ip("::ffff:192.0.2.10").unwrap().to_string(), "192.0.2.10");
        assert_eq!(normalize_ip("fe80::1%en0"), None);
        assert_eq!(normalize_ip("example.com"), None);
        assert_eq!(normalize_ip(""), None);
        assert_eq!(normalize_ip("[[::1]]"), None);
    }

    #[test]
    fn loopback_and_unspecified_destinations_are_detected() {
        for local in ["::1", "127.0.0.2", "127.8.9.10", "0.0.0.0", "::", "::ffff:127.4.5.6", "::ffff:0.0.0.0"] {
            let ip = normalize_ip(local).unwrap();
            assert!(is_loopback_or_unspecified(ip), "expected local: {local}");
        }
        for remote in ["93.184.216.34", "2001:db8::1", "10.0.0.5", "::ffff:93.184.216.34"] {
            let ip = normalize_ip(remote).unwrap();
            assert!(!is_loopback_or_unspecified(ip), "expected remote: {remote}");
        }
    }

    // -- flow key (5-tuple) --------------------------------------------------

    #[test]
    fn flow_key_normalises_both_endpoints_and_is_stable() {
        let a = normalize_flow_key(
            Some(("10.0.0.2", 51514)),
            ("[2001:0db8::10]", 443),
            DProtocol::Tcp,
        )
        .unwrap();
        let b = normalize_flow_key(Some(("10.0.0.2", 51514)), ("2001:db8::10", 443), DProtocol::Tcp)
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(a.canonical_string(), "tcp|src=10.0.0.2:51514|dst=2001:db8::10:443");
        assert!(!a.destination_is_local());
        let mapped = normalize_flow_key(None, ("::ffff:93.184.216.34", 443), DProtocol::Tcp).unwrap();
        assert_eq!(mapped.dst_ip.to_string(), "93.184.216.34");
        assert_eq!(mapped.canonical_string(), "tcp|src=none|dst=93.184.216.34:443");
    }

    #[test]
    fn flow_key_rejects_invalid_endpoints_ports_and_keeps_protocol_in_key() {
        assert!(normalize_flow_key(None, ("93.184.216.34", 0), DProtocol::Tcp).is_none());
        assert!(normalize_flow_key(None, ("not-an-ip", 443), DProtocol::Tcp).is_none());
        assert!(normalize_flow_key(Some(("10.0.0.2", 0)), ("93.184.216.34", 443), DProtocol::Tcp).is_none());
        assert!(normalize_flow_key(Some(("bad", 51514)), ("93.184.216.34", 443), DProtocol::Tcp).is_none());
        let tcp = normalize_flow_key(None, ("93.184.216.34", 443), DProtocol::Tcp).unwrap();
        let quic = normalize_flow_key(None, ("93.184.216.34", 443), DProtocol::Quic).unwrap();
        assert_ne!(tcp, quic);
        assert_eq!(quic.protocol, DProtocol::Quic);
    }

    #[test]
    fn flow_key_from_record_and_local_destination_check() {
        let rec = record();
        let key = FlowKey::from_record(&rec).unwrap();
        assert_eq!(key.dst_port, 443);
        assert_eq!(key.protocol, DProtocol::Tcp);
        assert!(key.src_ip.is_none());
        assert!(!key.destination_is_local());
        let mut local = record();
        local.remote_ip = Some("::1".to_string());
        assert!(FlowKey::from_record(&local).unwrap().destination_is_local());
        let mut hostname_only = record();
        hostname_only.remote_ip = None;
        assert!(FlowKey::from_record(&hostname_only).is_none());
    }

    // -- protocol / timestamp ------------------------------------------------

    #[test]
    fn protocol_mapping_is_case_insensitive_and_unknown_by_default() {
        assert_eq!(normalize_protocol(Some("TCP")), DProtocol::Tcp);
        assert_eq!(normalize_protocol(Some("udp")), DProtocol::Udp);
        assert_eq!(normalize_protocol(Some(" quic ")), DProtocol::Quic);
        assert_eq!(normalize_protocol(Some("sctp")), DProtocol::Unknown);
        assert_eq!(normalize_protocol(None), DProtocol::Unknown);
    }

    #[test]
    fn utc_timestamp_validation_accepts_iso_forms_and_rejects_bad_ones() {
        for ok in [
            "2026-12-29T16:00:00Z",
            "2026-12-29T16:00:00.123Z",
            "2026-12-29T16:00:00.123456789Z",
            "2024-02-29T23:59:59Z",
        ] {
            assert!(is_valid_utc_timestamp(ok), "expected valid: {ok}");
        }
        for bad in [
            "",
            "2026-12-29 16:00:00Z",
            "2026-12-29T16:00:00",
            "2026-12-29T16:00:00+03:00",
            "2026-13-01T00:00:00Z",
            "2026-00-01T00:00:00Z",
            "2026-12-32T00:00:00Z",
            "2025-02-29T00:00:00Z",
            "2026-12-29T24:00:00Z",
            "2026-12-29T16:60:00Z",
            "2026-12-29T16:00:60Z",
            "2026-12-29T16:00:00.Z",
            "2026-12-29T16:00:00.1234567890Z",
            "not-a-timestamp",
        ] {
            assert!(!is_valid_utc_timestamp(bad), "expected invalid: {bad}");
        }
    }

    // -- self-process filter -------------------------------------------------

    #[test]
    fn self_process_filter_matches_own_names_paths_and_bundle_ids() {
        for name in [
            "duyarga",
            "Duyarga",
            "duyarga-d-service",
            "duyarga-nm-host",
            "duyarga-runner",
            "duyarga.exe",
            "Duyarga.app",
            "/Applications/Duyarga.app/Contents/MacOS/duyarga",
        ] {
            assert!(is_self_process(name, None), "expected self: {name}");
        }
        for bundle in ["app.duyarga.desktop", "app.duyarga.desktop.ne", "APP.DUYARGA.DESKTOP.Helper"] {
            assert!(is_self_process("Helper", Some(bundle)), "expected self bundle: {bundle}");
        }
        for (name, bundle) in [
            ("Safari", Some("com.apple.Safari")),
            ("chrome", None),
            ("duyarga-helper", None),
            ("notduyarga", Some("com.example.notduyarga")),
        ] {
            assert!(!is_self_process(name, bundle), "expected foreign: {name}/{bundle:?}");
        }
    }

    // -- record → RawEvent ---------------------------------------------------

    #[test]
    fn flow_record_maps_to_raw_event_with_flow_hostname() {
        let raw = record_to_raw_event(&record()).expect("mapped");
        assert_eq!(raw.ts_utc, "2026-12-29T16:00:00.123Z");
        assert_eq!(raw.app_name, "Safari");
        assert_eq!(raw.app_path.as_deref(), Some("/Applications/Safari.app/Contents/MacOS/Safari"));
        assert_eq!(raw.app_signer.as_deref(), Some("Apple Inc."));
        assert_eq!(raw.app_bundle_id.as_deref(), Some("com.apple.Safari"));
        assert_eq!(raw.pid, Some(4242));
        assert_eq!(raw.dest_host.as_deref(), Some("example.com"));
        assert_eq!(raw.host_source, DHostSource::FlowHostname);
        assert_eq!(raw.sni, None);
        assert_eq!(raw.dest_ip.as_deref(), Some("93.184.216.34"));
        assert_eq!(raw.dest_port, Some(443));
        assert_eq!(raw.protocol, DProtocol::Tcp);
        assert_eq!(raw.bytes_out, 2410);
        assert_eq!(raw.bytes_quality, DBytesQuality::Approximate);
    }

    #[test]
    fn flow_record_without_hostname_keeps_ip_and_unknown_host_source() {
        let mut rec = record();
        rec.remote_hostname = None;
        let raw = record_to_raw_event(&rec).unwrap();
        assert_eq!(raw.dest_host, None);
        assert_eq!(raw.host_source, DHostSource::Unknown);
        assert_eq!(raw.dest_ip.as_deref(), Some("93.184.216.34"));
        assert_eq!(raw.sni, None);
        assert_eq!(raw.bytes_quality, DBytesQuality::Approximate);
    }

    #[test]
    fn flow_record_with_ip_literal_in_hostname_field_moves_it_to_dest_ip() {
        let mut rec = record();
        rec.remote_hostname = Some("[2001:0db8::5]".to_string());
        rec.remote_ip = None;
        let raw = record_to_raw_event(&rec).unwrap();
        assert_eq!(raw.dest_host, None);
        assert_eq!(raw.host_source, DHostSource::Unknown);
        assert_eq!(raw.dest_ip.as_deref(), Some("2001:db8::5"));
    }

    #[test]
    fn flow_record_with_unknown_app_fields_uses_explicit_unknown_paths() {
        let mut rec = record();
        rec.source_app_name = None;
        rec.source_app_bundle_id = None;
        rec.source_app_path = None;
        rec.signer = None;
        rec.pid = None;
        rec.source_app_identifier = Some("audit-token:0x1f".to_string());
        let raw = record_to_raw_event(&rec).unwrap();
        assert_eq!(raw.app_name, "audit-token:0x1f");
        assert_eq!(raw.app_bundle_id, None);
        assert_eq!(raw.app_path, None);
        assert_eq!(raw.app_signer, None);
        assert_eq!(raw.pid, None);

        let mut anonymous = record();
        anonymous.source_app_name = None;
        anonymous.source_app_bundle_id = None;
        anonymous.source_app_identifier = None;
        let raw = record_to_raw_event(&anonymous).unwrap();
        assert_eq!(raw.app_name, "unknown");
        assert_eq!(raw.app_bundle_id, None);
    }

    #[test]
    fn bundle_id_falls_back_to_reverse_dns_identifier_only() {
        let mut rec = record();
        rec.source_app_bundle_id = None;
        rec.source_app_identifier = Some("com.example.CustomApp".to_string());
        assert_eq!(
            record_to_raw_event(&rec).unwrap().app_bundle_id.as_deref(),
            Some("com.example.CustomApp")
        );
        rec.source_app_identifier = Some("opaque token".to_string());
        assert_eq!(record_to_raw_event(&rec).unwrap().app_bundle_id, None);
        rec.source_app_bundle_id = Some("  ".to_string());
        assert_eq!(record_to_raw_event(&rec).unwrap().app_bundle_id, None);
    }

    #[test]
    fn zero_byte_connect_flows_are_never_written() {
        let mut rec = record();
        rec.bytes_out = 0;
        assert_eq!(record_to_raw_event(&rec), None);
        rec.bytes_out = 1;
        assert!(record_to_raw_event(&rec).is_some());
    }

    #[test]
    fn non_closed_events_and_invalid_timestamps_are_ignored() {
        let mut rec = record();
        rec.event = "flow_opened".to_string();
        assert_eq!(record_to_raw_event(&rec), None);
        let mut rec = record();
        rec.ts_utc = "yesterday".to_string();
        assert_eq!(record_to_raw_event(&rec), None);
    }

    #[test]
    fn loopback_unspecified_and_missing_destinations_are_dropped() {
        for ip in ["127.0.0.2", "::1", "0.0.0.0", "::", "::ffff:127.9.9.9"] {
            let mut rec = record();
            rec.remote_hostname = None;
            rec.remote_ip = Some(ip.to_string());
            assert_eq!(record_to_raw_event(&rec), None, "expected loopback/unspecified drop: {ip}");
        }
        let mut mapped_with_hostname = record();
        mapped_with_hostname.remote_ip = Some("::ffff:127.4.5.6".to_string());
        assert_eq!(record_to_raw_event(&mapped_with_hostname), None);

        let mut missing = record();
        missing.remote_hostname = None;
        missing.remote_ip = None;
        assert_eq!(record_to_raw_event(&missing), None);

        let mut hostname_only = record();
        hostname_only.remote_ip = None;
        let raw = record_to_raw_event(&hostname_only).unwrap();
        assert_eq!(raw.dest_host.as_deref(), Some("example.com"));
        assert_eq!(raw.dest_ip, None);
        assert_eq!(raw.host_source, DHostSource::FlowHostname);
    }

    #[test]
    fn own_process_records_are_filtered_including_bundle_identifiers() {
        let mut rec = record();
        rec.source_app_name = Some("duyarga-d-service".to_string());
        assert_eq!(record_to_raw_event(&rec), None);
        let mut rec = record();
        rec.source_app_name = Some("Helper".to_string());
        rec.source_app_bundle_id = Some("app.duyarga.desktop.ne".to_string());
        assert_eq!(record_to_raw_event(&rec), None);
        let mut rec = record();
        rec.source_app_name = Some("duyarga-nm-host".to_string());
        rec.source_app_bundle_id = None;
        assert_eq!(record_to_raw_event(&rec), None);
    }

    #[test]
    fn port_zero_and_zero_pid_are_normalised_to_none() {
        let mut rec = record();
        rec.remote_port = Some(0);
        rec.pid = Some(0);
        let raw = record_to_raw_event(&rec).unwrap();
        assert_eq!(raw.dest_port, None);
        assert_eq!(raw.pid, None);
    }

    #[test]
    fn protocol_strings_map_to_contract_enum_from_record() {
        let mut rec = record();
        rec.protocol = Some("UDP".to_string());
        assert_eq!(record_to_raw_event(&rec).unwrap().protocol, DProtocol::Udp);
        rec.protocol = Some("quic".to_string());
        assert_eq!(record_to_raw_event(&rec).unwrap().protocol, DProtocol::Quic);
        rec.protocol = None;
        assert_eq!(record_to_raw_event(&rec).unwrap().protocol, DProtocol::Unknown);
    }

    // -- JSON wire decoding ---------------------------------------------------

    #[test]
    fn decode_line_accepts_wire_json_and_ignores_blank_lines() {
        let line = r#"{"event":"flow_closed","ts_utc":"2026-12-29T16:00:00Z","source_app_identifier":"com.apple.Safari","source_app_bundle_id":"com.apple.Safari","source_app_path":"/Applications/Safari.app/Contents/MacOS/Safari","source_app_name":"Safari","signer":"Apple Inc.","pid":4242,"remote_hostname":"Example.COM.","remote_ip":"93.184.216.34","remote_port":443,"protocol":"tcp","bytes_out":2410,"bytes_in":5120}"#;
        let raw = decode_line(line).unwrap().expect("event");
        assert_eq!(raw.dest_host.as_deref(), Some("example.com"));
        assert_eq!(raw.bytes_out, 2410);
        assert_eq!(decode_line("   ").unwrap(), None);
        assert_eq!(decode_line("").unwrap(), None);
    }

    #[test]
    fn decode_line_rejects_malformed_json_and_unknown_fields() {
        assert!(decode_line("{not json").is_err());
        let unknown = r#"{"event":"flow_closed","ts_utc":"2026-12-29T16:00:00Z","payload":"secret"}"#;
        assert!(decode_line(unknown).is_err());
        let missing_event = r#"{"ts_utc":"2026-12-29T16:00:00Z"}"#;
        assert!(decode_line(missing_event).is_err());
    }

    #[test]
    fn decode_line_with_minimal_optional_fields_still_maps() {
        let line = r#"{"event":"flow_closed","ts_utc":"2026-12-29T16:00:00Z","remote_ip":"93.184.216.34","remote_port":443,"protocol":"tcp","bytes_out":64}"#;
        let raw = decode_line(line).unwrap().expect("event");
        assert_eq!(raw.app_name, "unknown");
        assert_eq!(raw.host_source, DHostSource::Unknown);
        assert_eq!(raw.dest_ip.as_deref(), Some("93.184.216.34"));
        assert_eq!(raw.dest_port, Some(443));
        assert_eq!(raw.bytes_quality, DBytesQuality::Approximate);
    }

    // -- bounded NDJSON reader (S3-03) ---------------------------------------

    #[test]
    fn bounded_reader_splits_lines_across_chunks_and_strips_crlf() {
        let mut reader = BoundedLineReader::new(64);
        assert_eq!(reader.push(b"{\"a\":1}\r"), vec![]);
        let events = reader.push(b"\n{\"b\":2}\n\n");
        assert_eq!(
            events,
            vec![
                LineChunk::Line("{\"a\":1}".to_string()),
                LineChunk::Line("{\"b\":2}".to_string()),
                LineChunk::Line(String::new()),
            ]
        );
        assert_eq!(reader.pending_len(), 0);
    }

    #[test]
    fn bounded_reader_accepts_a_line_at_the_cap_and_rejects_one_over_it() {
        let max = 16;
        let mut reader = BoundedLineReader::new(max);
        let exact = format!("{}\n", "a".repeat(max));
        assert_eq!(reader.push(exact.as_bytes()), vec![LineChunk::Line("a".repeat(max))]);

        // A line of max + 50 bytes: the reader never buffers more than max and
        // reports one Oversize, then parses the following line normally.
        let oversized = format!("{}\n", "b".repeat(max + 50));
        let events = reader.push(oversized.as_bytes());
        assert_eq!(events, vec![LineChunk::Oversize { bytes: max + 50 }]);
        assert!(reader.pending_len() <= max);
        let events = reader.push(b"{\"ok\":true}\n");
        assert_eq!(events, vec![LineChunk::Line("{\"ok\":true}".to_string())]);
    }

    #[test]
    fn bounded_reader_does_not_grow_on_an_unterminated_flood() {
        let max = 1024;
        let mut reader = BoundedLineReader::new(max);
        let flood = vec![b'x'; 1_000_000];
        let events = reader.push(&flood);
        assert!(events.is_empty(), "no newline yet: no event");
        assert!(reader.pending_len() <= max, "buffer capped at {} bytes", reader.pending_len());
        assert_eq!(reader.push(b"\n"), vec![LineChunk::Oversize { bytes: 1_000_000 }]);
        // The reader recovers for the next valid record.
        let events = reader.push(b"line\n");
        assert_eq!(events, vec![LineChunk::Line("line".to_string())]);
    }

    #[test]
    fn bounded_reader_drops_invalid_utf8_lines_without_panicking() {
        let mut reader = BoundedLineReader::new(16);
        assert_eq!(reader.push(&[0xff, 0xfe, b'\n']), vec![]);
        let events = reader.push(b"ok\n");
        assert_eq!(events, vec![LineChunk::Line("ok".to_string())]);
    }

    // -- probe and socket path ------------------------------------------------

    #[test]
    fn probe_reports_permission_required_when_socket_is_missing() {
        assert_eq!(probe_from_socket_state(true), Ok(()));
        match probe_from_socket_state(false) {
            Err(CaptureError::PermissionRequired(message)) => {
                assert!(message.contains(NE_BUNDLE_ID), "message: {message}");
            }
            other => panic!("expected PermissionRequired, got {other:?}"),
        }
    }

    #[test]
    fn socket_path_prefers_override_then_app_group_container() {
        let override_path = ne_socket_path(Some("/Users/demo"), Some("/tmp/custom.sock")).unwrap();
        assert_eq!(override_path, PathBuf::from("/tmp/custom.sock"));
        let default_path = ne_socket_path(Some("/Users/demo"), None).unwrap();
        assert_eq!(
            default_path,
            PathBuf::from("/Users/demo")
                .join("Library")
                .join("Group Containers")
                .join(NE_APP_GROUP)
                .join(NE_SOCKET_FILE)
        );
        assert_eq!(ne_socket_path(Some("  "), Some(" ")), None);
        assert_eq!(ne_socket_path(None, None), None);
    }
}
