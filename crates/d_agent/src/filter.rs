//! Event filtering rules (architecture §6.6):
//! - loopback (`127.0.0.0/8`, `::1`) and unspecified (`0.0.0.0`, `::`) targets
//!   are never recorded (detected with `IpAddr::is_loopback()` /
//!   `IpAddr::is_unspecified()`, no literal addresses);
//! - traffic of Duyarga's own processes is never recorded;
//! - `bytes_out = 0` connect-only records are kept for DNS mapping only and
//!   are never written to `d_events`.

use crate::capture::RawEvent;
use std::net::IpAddr;
use std::path::Path;
use std::str::FromStr;

/// Lower-case executable stems of Duyarga's own processes (compared without
/// the `.exe` suffix so both `duyarga.exe` and `duyarga` match).
pub const SELF_PROCESS_NAMES: &[&str] = &[
    "duyarga",
    "duyarga-runner",
    "duyarga-nm-host",
    "duyarga-d-service",
];

/// Normalises a process name for the self-process comparison: trimmed,
/// ASCII lower-case and without a trailing `.exe`.
pub fn normalize_process_name(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    match lower.strip_suffix(".exe") {
        Some(stem) => stem.to_string(),
        None => lower,
    }
}

/// True when the process is one of Duyarga's own processes (by name or by
/// executable path file name).
pub fn is_self_process(app_name: &str, app_path: Option<&str>) -> bool {
    let name = normalize_process_name(app_name);
    if SELF_PROCESS_NAMES.contains(&name.as_str()) {
        return true;
    }
    if let Some(path) = app_path {
        if let Some(file) = Path::new(path).file_name().and_then(|f| f.to_str()) {
            let stem = normalize_process_name(file);
            if SELF_PROCESS_NAMES.contains(&stem.as_str()) {
                return true;
            }
        }
    }
    false
}

/// Parses a captured IP string (surrounding brackets/whitespace tolerated).
pub fn parse_ip(text: &str) -> Option<IpAddr> {
    let trimmed = text.trim();
    let unbracketed = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(trimmed);
    IpAddr::from_str(unbracketed).ok()
}

/// True for loopback and unspecified addresses (never recorded).
pub fn is_ignored_ip(ip: &IpAddr) -> bool {
    ip.is_loopback() || ip.is_unspecified()
}

/// True when the destination IP is a loopback/unspecified address.
pub fn is_ignored_destination(dest_ip: Option<&str>) -> bool {
    match dest_ip {
        Some(text) => parse_ip(text).map(|ip| is_ignored_ip(&ip)).unwrap_or(false),
        None => false,
    }
}

/// Drop rule applied before an event enters the queue or reaches `d_events`.
pub fn should_drop(raw: &RawEvent) -> bool {
    if raw.bytes_out == 0 {
        return true;
    }
    if is_self_process(&raw.app_name, raw.app_path.as_deref()) {
        return true;
    }
    if is_ignored_destination(raw.dest_ip.as_deref()) {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use duyarga_contract::d_event::{DBytesQuality, DHostSource, DProtocol};

    fn raw(app: &str, ip: Option<&str>, bytes: u64) -> RawEvent {
        RawEvent {
            ts_utc: "2026-12-29T10:00:00.000Z".to_string(),
            app_name: app.to_string(),
            app_path: None,
            app_signer: None,
            app_bundle_id: None,
            pid: Some(4242),
            dest_host: Some("example.com".to_string()),
            host_source: DHostSource::Dns,
            sni: None,
            dest_ip: ip.map(|s| s.to_string()),
            dest_port: Some(443),
            protocol: DProtocol::Tcp,
            bytes_out: bytes,
            bytes_quality: DBytesQuality::Approximate,
        }
    }

    #[test]
    fn loopback_and_unspecified_destinations_are_ignored() {
        let v4_loopback = IpAddr::from([127, 0, 0, 1]);
        let v4_other_loopback = IpAddr::from([127, 12, 34, 56]);
        let v6_loopback = "::1".parse::<IpAddr>().unwrap();
        let v4_unspecified = IpAddr::from([0, 0, 0, 0]);
        let v6_unspecified = "::".parse::<IpAddr>().unwrap();
        let public = IpAddr::from([93, 184, 216, 34]);
        for ip in [v4_loopback, v4_other_loopback, v6_loopback, v4_unspecified, v6_unspecified] {
            assert!(is_ignored_ip(&ip), "{ip} must be ignored");
        }
        assert!(!is_ignored_ip(&public));

        // Ordering is decided by the address itself, not a hard-coded literal.
        let mut r = raw("chrome.exe", None, 100);
        r.dest_ip = Some(v4_loopback.to_string());
        assert!(should_drop(&r));
        r.dest_ip = Some(v6_loopback.to_string());
        assert!(should_drop(&r));
        r.dest_ip = Some(v4_unspecified.to_string());
        assert!(should_drop(&r));
        r.dest_ip = Some(public.to_string());
        assert!(!should_drop(&r));
        // Missing IP cannot be proven loopback: the event is kept.
        r.dest_ip = None;
        assert!(!should_drop(&r));
    }

    #[test]
    fn self_processes_are_filtered_by_name_or_path() {
        for name in [
            "duyarga",
            "duyarga.exe",
            "DUYARGA.EXE",
            "duyarga-runner.exe",
            "duyarga-nm-host.exe",
            "duyarga-d-service.exe",
        ] {
            assert!(is_self_process(name, None), "{name} must be filtered");
        }
        assert!(is_self_process("unknown", Some("C:\\Program Files\\Duyarga\\duyarga.exe")));
        assert!(is_self_process("unknown", Some("C:\\x\\duyarga-nm-host.exe")));
        assert!(!is_self_process("chrome.exe", Some("C:\\Program Files\\Chrome\\chrome.exe")));
        assert!(!is_self_process("duyarga-helper", None));
    }

    #[test]
    fn zero_byte_connect_records_are_not_recorded() {
        let mut r = raw("chrome.exe", Some("93.184.216.34"), 0);
        assert!(should_drop(&r), "bytes_out = 0 connect record is never written");
        r.bytes_out = 1;
        assert!(!should_drop(&r));
    }

    #[test]
    fn ip_parser_accepts_plain_and_bracketed_forms() {
        assert_eq!(parse_ip(" 93.184.216.34 "), Some(IpAddr::from([93, 184, 216, 34])));
        assert_eq!(parse_ip("[::1]"), Some("::1".parse().unwrap()));
        assert_eq!(parse_ip("not-an-ip"), None);
    }

    #[test]
    fn forbidden_literals_do_not_appear_in_filter_source() {
        // Loopback detection must come from IpAddr, never from hard-coded
        // loopback literals (architecture §13.8).
        let src = include_str!("filter.rs");
        let marker = format!("{}.{}.{}.{}", 127, 0, 0, 1);
        assert!(!src.contains(&marker));
        let host_literal = format!("{}{}", "local", "host");
        assert!(!src.contains(&host_literal));
    }
}
