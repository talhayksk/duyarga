//! Event assembly (source -> destination, bytes, outbound direction) and
//! per-batch flow merging (architecture §6.6). An ETW send operation becomes a
//! `RawEvent`; this module turns it into the contract `DEvent` and merges
//! consecutive send operations of the same flow inside one writer batch so
//! that row volume stays bounded without losing byte counts.

use crate::capture::RawEvent;
use duyarga_contract::d_event::{
    DBytesQuality, DCaptureBackend, DContentVisibility, DDest, DDirection, DEvent, DHostSource,
    DProtocol, DApp,
};
use std::collections::HashMap;

/// Converts a captured raw event into the stored contract event shape
/// (`direction = outbound`, `content_visibility = not_visible`).
pub fn event_from_raw(
    raw: RawEvent,
    event_uuid: String,
    backend: DCaptureBackend,
    agent_version: &str,
    capture_ts: &str,
) -> DEvent {
    let host = raw.dest_host.filter(|h| !h.is_empty());
    let host_source = if host.is_some() { raw.host_source } else { DHostSource::Unknown };
    let ts_utc = if raw.ts_utc.trim().is_empty() { capture_ts.to_string() } else { raw.ts_utc };
    DEvent {
        event_uuid,
        ts_utc,
        app: DApp {
            name: raw.app_name,
            path: raw.app_path,
            signer: raw.app_signer,
            bundle_id: raw.app_bundle_id,
        },
        pid: raw.pid,
        dest: DDest {
            host,
            host_source,
            sni: raw.sni,
            ip: raw.dest_ip,
            port: raw.dest_port,
            protocol: raw.protocol,
        },
        direction: DDirection::Outbound,
        bytes_out: raw.bytes_out,
        bytes_quality: raw.bytes_quality,
        capture_backend: backend,
        content_visibility: DContentVisibility::NotVisible,
        agent_version: agent_version.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FlowKey {
    app_name: String,
    pid: Option<u32>,
    dest_ip: Option<String>,
    dest_port: Option<u16>,
    protocol: DProtocol,
}

fn flow_key(event: &DEvent) -> FlowKey {
    FlowKey {
        app_name: event.app.name.clone(),
        pid: event.pid,
        dest_ip: event.dest.ip.clone(),
        dest_port: event.dest.port,
        protocol: event.dest.protocol,
    }
}

fn quality_rank(quality: DBytesQuality) -> u8 {
    match quality {
        DBytesQuality::Unavailable => 0,
        DBytesQuality::Approximate => 1,
        DBytesQuality::Exact => 2,
    }
}

fn weaker_quality(a: DBytesQuality, b: DBytesQuality) -> DBytesQuality {
    // Merging never claims more certainty than the weakest part.
    if quality_rank(a) <= quality_rank(b) {
        a
    } else {
        b
    }
}

/// Merges events of the same flow (`app_name, pid, dest_ip, dest_port,
/// protocol`) inside one batch: bytes are summed (saturating), the earliest
/// `ts_utc` and the first `event_uuid` are kept, a missing host/sni is filled
/// from a later part of the batch, and the quality degrades to the weakest
/// merged quality. Output order follows the first occurrence of each flow.
pub fn merge_flow_batch(events: Vec<DEvent>) -> Vec<DEvent> {
    let mut order: Vec<FlowKey> = Vec::new();
    let mut merged: HashMap<FlowKey, DEvent> = HashMap::new();
    for event in events {
        let key = flow_key(&event);
        match merged.get_mut(&key) {
            Some(existing) => {
                existing.bytes_out = existing.bytes_out.saturating_add(event.bytes_out);
                if event.ts_utc < existing.ts_utc {
                    existing.ts_utc = event.ts_utc;
                }
                if existing.dest.host.is_none() && event.dest.host.is_some() {
                    existing.dest.host = event.dest.host;
                    existing.dest.host_source = event.dest.host_source;
                }
                if existing.dest.sni.is_none() && event.dest.sni.is_some() {
                    existing.dest.sni = event.dest.sni;
                }
                existing.bytes_quality = weaker_quality(existing.bytes_quality, event.bytes_quality);
            }
            None => {
                order.push(key.clone());
                merged.insert(key, event);
            }
        }
    }
    order.into_iter().filter_map(|key| merged.remove(&key)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use duyarga_contract::d_event::DProtocol;

    fn sample(uuid: &str, ts: &str, ip: &str, port: u16, bytes: u64, quality: DBytesQuality) -> DEvent {
        DEvent {
            event_uuid: uuid.to_string(),
            ts_utc: ts.to_string(),
            app: DApp {
                name: "chrome.exe".to_string(),
                path: Some("C:\\Program Files\\Chrome\\chrome.exe".to_string()),
                signer: None,
                bundle_id: None,
            },
            pid: Some(900),
            dest: DDest {
                host: Some("example.com".to_string()),
                host_source: DHostSource::Dns,
                sni: None,
                ip: Some(ip.to_string()),
                port: Some(port),
                protocol: DProtocol::Tcp,
            },
            direction: DDirection::Outbound,
            bytes_out: bytes,
            bytes_quality: quality,
            capture_backend: DCaptureBackend::WinEtwKernelNetwork,
            content_visibility: DContentVisibility::NotVisible,
            agent_version: "0.1.0".to_string(),
        }
    }

    #[test]
    fn converts_raw_event_to_the_contract_shape() {
        let raw = RawEvent {
            ts_utc: "2026-12-29T10:00:00.250Z".to_string(),
            app_name: "chrome.exe".to_string(),
            app_path: Some("C:\\chrome.exe".to_string()),
            app_signer: Some("Google LLC".to_string()),
            app_bundle_id: None,
            pid: Some(77),
            dest_host: Some("storage.example.com".to_string()),
            host_source: DHostSource::Dns,
            sni: None,
            dest_ip: Some("203.0.113.5".to_string()),
            dest_port: Some(443),
            protocol: DProtocol::Tcp,
            bytes_out: 1200,
            bytes_quality: DBytesQuality::Approximate,
        };
        let event = event_from_raw(raw, "uuid-1".to_string(), DCaptureBackend::WinEtwKernelNetwork, "0.1.0", "fallback");
        assert_eq!(event.event_uuid, "uuid-1");
        assert_eq!(event.ts_utc, "2026-12-29T10:00:00.250Z");
        assert_eq!(event.app.name, "chrome.exe");
        assert_eq!(event.app.path.as_deref(), Some("C:\\chrome.exe"));
        assert_eq!(event.app.signer.as_deref(), Some("Google LLC"));
        assert_eq!(event.pid, Some(77));
        assert_eq!(event.dest.host.as_deref(), Some("storage.example.com"));
        assert_eq!(event.dest.host_source, DHostSource::Dns);
        assert_eq!(event.dest.ip.as_deref(), Some("203.0.113.5"));
        assert_eq!(event.dest.port, Some(443));
        assert_eq!(event.dest.protocol, DProtocol::Tcp);
        assert_eq!(event.direction, DDirection::Outbound);
        assert_eq!(event.content_visibility, DContentVisibility::NotVisible);
        assert_eq!(event.capture_backend, DCaptureBackend::WinEtwKernelNetwork);
        assert_eq!(event.bytes_quality, DBytesQuality::Approximate);
        assert_eq!(event.agent_version, "0.1.0");
    }

    #[test]
    fn a_missing_host_forces_host_source_unknown() {
        let raw = RawEvent {
            ts_utc: String::new(),
            app_name: "app.exe".to_string(),
            app_path: None,
            app_signer: None,
            app_bundle_id: None,
            pid: None,
            dest_host: None,
            host_source: DHostSource::Dns,
            sni: None,
            dest_ip: Some("198.51.100.20".to_string()),
            dest_port: Some(53),
            protocol: DProtocol::Udp,
            bytes_out: 64,
            bytes_quality: DBytesQuality::Approximate,
        };
        let event = event_from_raw(raw, "uuid-2".to_string(), DCaptureBackend::WinEtwKernelNetwork, "0.1.0", "2026-12-29T10:00:01.000Z");
        assert_eq!(event.dest.host, None);
        assert_eq!(event.dest.host_source, DHostSource::Unknown);
        assert_eq!(event.ts_utc, "2026-12-29T10:00:01.000Z", "empty timestamp falls back to capture time");
    }

    #[test]
    fn same_flow_events_in_one_batch_merge_bytes_and_keep_the_earliest_time() {
        let batch = vec![
            sample("u1", "2026-12-29T10:00:01.000Z", "203.0.113.10", 443, 100, DBytesQuality::Approximate),
            sample("u2", "2026-12-29T10:00:00.500Z", "203.0.113.10", 443, 250, DBytesQuality::Approximate),
            sample("u3", "2026-12-29T10:00:02.000Z", "203.0.113.11", 443, 90, DBytesQuality::Approximate),
        ];
        let merged = merge_flow_batch(batch);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].event_uuid, "u1");
        assert_eq!(merged[0].bytes_out, 350);
        assert_eq!(merged[0].ts_utc, "2026-12-29T10:00:00.500Z");
        assert_eq!(merged[1].event_uuid, "u3");
        assert_eq!(merged[1].bytes_out, 90);
        assert_eq!(merged[1].dest.ip.as_deref(), Some("203.0.113.11"));
    }

    #[test]
    fn different_pid_port_or_protocol_never_merge_and_quality_degrades() {
        let mut a = sample("a", "2026-12-29T10:00:01.000Z", "203.0.113.10", 443, 10, DBytesQuality::Exact);
        let b = sample("b", "2026-12-29T10:00:01.000Z", "203.0.113.10", 443, 20, DBytesQuality::Approximate);
        let mut c = sample("c", "2026-12-29T10:00:01.000Z", "203.0.113.10", 443, 30, DBytesQuality::Exact);
        c.pid = Some(901);
        let mut d = sample("d", "2026-12-29T10:00:01.000Z", "203.0.113.10", 8443, 40, DBytesQuality::Exact);
        d.dest.port = Some(8443);
        let mut e = sample("e", "2026-12-29T10:00:01.000Z", "203.0.113.10", 443, 50, DBytesQuality::Exact);
        e.dest.protocol = DProtocol::Udp;
        a.dest.host = None;
        let merged = merge_flow_batch(vec![a, b, c, d, e]);
        assert_eq!(merged.len(), 4, "pid, port and protocol split flows");
        // a + b merged: weakest quality wins, host filled from b.
        assert_eq!(merged[0].bytes_out, 30);
        assert_eq!(merged[0].bytes_quality, DBytesQuality::Approximate);
        assert_eq!(merged[0].dest.host.as_deref(), Some("example.com"));
    }

    #[test]
    fn byte_overflow_saturates_instead_of_wrapping() {
        let a = sample("a", "2026-12-29T10:00:01.000Z", "203.0.113.10", 443, u64::MAX - 5, DBytesQuality::Exact);
        let b = sample("b", "2026-12-29T10:00:01.000Z", "203.0.113.10", 443, 100, DBytesQuality::Exact);
        let merged = merge_flow_batch(vec![a, b]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].bytes_out, u64::MAX);
    }
}
