//! TLS handshake boundary of the `tls_basics` control class (#12).
//!
//! The prober only performs a TLS handshake to the pinned IP of an in-scope
//! `https://` target: no HTTP request is sent, no cipher/protocol downgrade is
//! attempted and nothing is scanned. It reports the negotiated TLS version, the
//! chain verification result (invalid/expired certificates fail the handshake)
//! and the leaf certificate's `notAfter` timestamp.
//!
//! Production implementation: `rustls` 0.23 (the same stack as `reqwest`,
//! system root store via `rustls-native-certs`). Tests inject a fake prober.

use crate::scope::Target;
use crate::transport::connect_pinned;
use crate::{CONNECT_TIMEOUT_MS, REQUEST_TIMEOUT_MS};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsInfo {
    /// Negotiated protocol version label: `TLSv1.3`, `TLSv1.2`, ... .
    pub protocol_version: String,
    /// Always true on success: rustls only completes the handshake when the
    /// chain and hostname verify (an invalid/expired certificate is a `TlsError`).
    pub certificate_valid: bool,
    /// `notAfter` of the leaf certificate as Unix seconds (UTC), when parseable.
    pub certificate_not_after_unix: Option<i64>,
    pub handshake_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsErrorKind {
    /// The certificate chain/hostname did not verify (expired, invalid, untrusted).
    CertificateInvalid,
    /// The server refused TLS 1.2+ (legacy protocol only) or no common version.
    LegacyProtocol,
    /// Could not connect / the handshake failed for a non-certificate reason.
    Network,
    Timeout,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsError {
    pub kind: TlsErrorKind,
    pub message: String,
}

impl TlsError {
    pub fn new(kind: TlsErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// Injectable TLS prober (tests supply a scripted fake).
pub trait TlsProber: Send + Sync {
    /// Performs a TLS handshake to `host:port` over a connection pinned to `ip`.
    fn probe(&self, host: &str, port: u16, ip: IpAddr, timeout_ms: u64) -> Result<TlsInfo, TlsError>;
}

/// Returns `true` when a TLS version label is older than TLS 1.2.
pub fn is_legacy_tls_version(label: &str) -> bool {
    let l = label.to_ascii_lowercase().replace(' ', "");
    if l.is_empty() {
        return false;
    }
    let normalized = l.trim_start_matches("tlsv").trim_start_matches("tls");
    match normalized {
        "1.0" | "1.1" | "1" | "1.0.0" | "1.1.0" => true,
        "1.2" | "1.3" | "1.2.0" | "1.3.0" => false,
        // Unknown/custom labels: treat anything < 1.2 numerically as legacy.
        other => match other.parse::<f32>() {
            Ok(v) => v < 1.2,
            Err(_) => other.starts_with("ssl") || other.starts_with("sslv"),
        },
    }
}

/// Days until certificate expiry (negative when already expired).
pub fn days_until_expiry(not_after_unix: i64, now_unix: i64) -> i64 {
    (not_after_unix - now_unix).div_euclid(86_400)
}

// ---------------------------------------------------------------------------
// Production prober (rustls)
// ---------------------------------------------------------------------------

pub struct RustlsTlsProber {
    config: Option<Arc<rustls::ClientConfig>>,
}

impl Default for RustlsTlsProber {
    fn default() -> Self {
        Self::new()
    }
}

impl RustlsTlsProber {
    #[allow(deprecated)]
    pub fn new() -> Self {
        let mut roots = rustls::RootCertStore::empty();
        let native = rustls_native_certs::load_native_certs();
        for cert in native.certs {
            let _ = roots.add(cert);
        }
        let config = if roots.is_empty() {
            None
        } else {
            Some(Arc::new(
                rustls::ClientConfig::builder()
                    .with_root_certificates(roots)
                    .with_no_client_auth(),
            ))
        };
        Self { config }
    }

    /// Production prober is available when a system root store could be loaded.
    pub fn is_available(&self) -> bool {
        self.config.is_some()
    }
}

fn map_handshake_error(err: &std::io::Error) -> TlsErrorKind {
    use rustls::Error as R;
    if let Some(inner) = err.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()) {
        return match inner {
            R::InvalidCertificate(_) | R::NoCertificatesPresented => TlsErrorKind::CertificateInvalid,
            R::AlertReceived(alert) => match alert {
                rustls::AlertDescription::BadCertificate
                | rustls::AlertDescription::UnsupportedCertificate
                | rustls::AlertDescription::CertificateExpired
                | rustls::AlertDescription::CertificateRevoked
                | rustls::AlertDescription::CertificateUnknown
                | rustls::AlertDescription::UnknownCA
                | rustls::AlertDescription::AccessDenied
                | rustls::AlertDescription::DecryptError
                | rustls::AlertDescription::HandshakeFailure => TlsErrorKind::CertificateInvalid,
                rustls::AlertDescription::ProtocolVersion => TlsErrorKind::LegacyProtocol,
                _ => TlsErrorKind::Network,
            },
            R::PeerIncompatible(_) => TlsErrorKind::LegacyProtocol,
            _ => TlsErrorKind::Network,
        };
    }
    match err.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => TlsErrorKind::Timeout,
        _ => TlsErrorKind::Network,
    }
}

fn protocol_label(version: rustls::ProtocolVersion) -> String {
    use rustls::ProtocolVersion as V;
    match version {
        V::TLSv1_3 => "TLSv1.3".to_string(),
        V::TLSv1_2 => "TLSv1.2".to_string(),
        V::TLSv1_1 => "TLSv1.1".to_string(),
        V::TLSv1_0 => "TLSv1.0".to_string(),
        V::SSLv3 => "SSLv3".to_string(),
        V::SSLv2 => "SSLv2".to_string(),
        _ => "TLS".to_string(),
    }
}

impl TlsProber for RustlsTlsProber {
    fn probe(&self, host: &str, port: u16, ip: IpAddr, timeout_ms: u64) -> Result<TlsInfo, TlsError> {
        let Some(config) = &self.config else {
            return Err(TlsError::new(
                TlsErrorKind::Network,
                "no system trust anchors are available for the TLS probe",
            ));
        };
        let started = Instant::now();
        let server_name = rustls::pki_types::ServerName::try_from(host.to_string())
            .map_err(|_| TlsError::new(TlsErrorKind::CertificateInvalid, format!("invalid TLS server name '{host}'")))?;
        let mut conn = rustls::ClientConnection::new(config.clone(), server_name)
            .map_err(|e| TlsError::new(TlsErrorKind::Network, format!("TLS client init failed: {e}")))?;
        let mut sock = connect_pinned(ip, port, CONNECT_TIMEOUT_MS.min(timeout_ms.max(1))).map_err(|e| {
            let kind = if e.kind == crate::transport::TransportErrorKind::Timeout {
                TlsErrorKind::Timeout
            } else {
                TlsErrorKind::Network
            };
            TlsError::new(kind, e.message)
        })?;
        let deadline = Instant::now() + std::time::Duration::from_millis(timeout_ms.max(1).min(REQUEST_TIMEOUT_MS));
        while conn.is_handshaking() {
            if Instant::now() >= deadline {
                return Err(TlsError::new(TlsErrorKind::Timeout, "TLS handshake timed out"));
            }
            if let Err(e) = conn.complete_io(&mut sock) {
                let kind = map_handshake_error(&e);
                return Err(TlsError::new(kind, format!("TLS handshake failed: {e}")));
            }
        }
        let protocol_version = conn
            .protocol_version()
            .map(protocol_label)
            .unwrap_or_else(|| "unknown".to_string());
        let certificate_not_after_unix = conn
            .peer_certificates()
            .and_then(|certs| certs.first())
            .and_then(|leaf| cert_not_after_unix(leaf.as_ref()));
        Ok(TlsInfo {
            protocol_version,
            certificate_valid: true,
            certificate_not_after_unix,
            handshake_ms: started.elapsed().as_millis() as u64,
        })
    }
}

// ---------------------------------------------------------------------------
// Minimal DER walker for the leaf certificate's `notAfter`
// ---------------------------------------------------------------------------

struct Tlv<'a> {
    tag: u8,
    value: &'a [u8],
    rest: &'a [u8],
}

fn read_tlv(data: &[u8]) -> Option<Tlv<'_>> {
    if data.len() < 2 {
        return None;
    }
    let tag = data[0];
    let first_len = data[1];
    let (len, header) = if first_len & 0x80 == 0 {
        (first_len as usize, 2usize)
    } else {
        let n = (first_len & 0x7f) as usize;
        if n == 0 || n > 4 || data.len() < 2 + n {
            return None;
        }
        let mut len = 0usize;
        for b in &data[2..2 + n] {
            len = (len << 8) | (*b as usize);
        }
        (len, 2 + n)
    };
    if data.len() < header + len {
        return None;
    }
    Some(Tlv {
        tag,
        value: &data[header..header + len],
        rest: &data[header + len..],
    })
}

fn parse_utc_or_generalized_time(tag: u8, value: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(value).ok()?.trim();
    let text = text.strip_suffix('Z')?;
    let digits: &str = text;
    if !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    use chrono::{NaiveDate, TimeZone, Utc};
    let (year, rest) = if tag == 0x17 {
        // UTCTime: YYMMDDHHMMSS (RFC 5280: 50..=99 => 19xx, 00..=49 => 20xx)
        if digits.len() != 12 {
            return None;
        }
        let yy: i32 = digits[0..2].parse().ok()?;
        let year = if yy >= 50 { 1900 + yy } else { 2000 + yy };
        (year, &digits[2..])
    } else if tag == 0x18 {
        // GeneralizedTime: YYYYMMDDHHMMSS
        if digits.len() != 14 {
            return None;
        }
        let year: i32 = digits[0..4].parse().ok()?;
        (year, &digits[4..])
    } else {
        return None;
    };
    let month: u32 = rest[0..2].parse().ok()?;
    let day: u32 = rest[2..4].parse().ok()?;
    let hour: u32 = rest[4..6].parse().ok()?;
    let minute: u32 = rest[6..8].parse().ok()?;
    let second: u32 = rest[8..10].parse().ok()?;
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    let dt = date.and_hms_opt(hour, minute, second)?;
    Some(Utc.from_utc_datetime(&dt).timestamp())
}

/// Extracts the `notAfter` timestamp (Unix seconds) from a DER certificate.
///
/// Structure (RFC 5280): `Certificate ::= SEQUENCE { tbsCertificate, sigAlg, sig }`
/// and `TBSCertificate ::= SEQUENCE { [0] version OPTIONAL, serialNumber,
/// signature, issuer, validity { notBefore, notAfter }, ... }`. Only the first
/// six elements are walked; no signature or extension is interpreted.
pub fn cert_not_after_unix(der: &[u8]) -> Option<i64> {
    let cert = read_tlv(der)?;
    if cert.tag != 0x30 {
        return None;
    }
    let tbs = read_tlv(cert.value)?;
    if tbs.tag != 0x30 {
        return None;
    }
    let mut cursor = tbs.value;
    // Optional explicit version [0].
    let first = read_tlv(cursor)?;
    if first.tag == 0xa0 {
        cursor = first.rest;
    }
    // serialNumber INTEGER, signature SEQUENCE, issuer SEQUENCE.
    for _ in 0..3 {
        let tlv = read_tlv(cursor)?;
        cursor = tlv.rest;
    }
    // validity SEQUENCE { notBefore Time, notAfter Time }.
    let validity = read_tlv(cursor)?;
    if validity.tag != 0x30 {
        return None;
    }
    let not_before = read_tlv(validity.value)?;
    let not_after = read_tlv(not_before.rest)?;
    parse_utc_or_generalized_time(not_after.tag, not_after.value)
}

/// Helper used by the engine: the first `https://` target check.
pub fn is_https_target(target: &Target) -> bool {
    target.origin.starts_with("https://")
}
