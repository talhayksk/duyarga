//! Flow aggregation, DNS `(pid, ip)` TTL mapping and event filtering for the
//! Linux eBPF backend (architecture §6.6).
//!
//! All functions in this module are platform independent and unit tested on
//! every host: loopback/unspecified filtering uses `IpAddr::is_loopback()` /
//! `is_unspecified()` (never string literals), self-process filtering covers
//! the Duyarga service/app/runner/nm-host, and `bytes_out == 0` connect records
//! are never emitted as `d_events`.

use duyarga_contract::d_event::{DBytesQuality, DHostSource, DProtocol};
use duyarga_d_agent::capture::RawEvent;
use std::collections::HashMap;
use std::net::IpAddr;

/// Default TTL of a `(pid, ip) -> host` DNS mapping.
pub const DNS_MAPPING_TTL_MS: u64 = 60_000;
/// Upper bound of retained DNS mappings (oldest expiry is evicted first).
pub const MAX_DNS_ENTRIES: usize = 4096;

/// Process names whose traffic is never recorded (architecture §6.6).
/// Linux `task->comm` is truncated to 15 bytes, hence the truncated service
/// name entry.
pub const SELF_PROCESS_NAMES: &[&str] = &[
    "duyarga",
    "duyarga.exe",
    "duyarga-d-service",
    "duyarga-d-servi",
    "duyarga-runner",
    "duyarga-nm-host",
];

/// Identifies one observed outbound flow in user space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlowKey {
    pub pid: u32,
    pub dest_ip: IpAddr,
    pub dest_port: u16,
    pub protocol: DProtocol,
}

/// Aggregated bytes of one flow ready for emission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowRecord {
    pub key: FlowKey,
    pub comm: String,
    pub bytes_out: u64,
    pub last_seen_ms: u64,
}

/// Accumulates kernel send/connect records between two ring-buffer flushes.
#[derive(Debug, Default)]
pub struct FlowTable {
    entries: HashMap<FlowKey, FlowEntry>,
}

#[derive(Debug)]
struct FlowEntry {
    comm: String,
    bytes_out: u64,
    last_seen_ms: u64,
}

impl FlowTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a connect with zero bytes. It is kept only until the next
    /// flush (for mapping context) and never emitted as a `d_events` row.
    pub fn observe_connect(&mut self, key: FlowKey, comm: &str, now_ms: u64) {
        let entry = self.entries.entry(key).or_insert_with(|| FlowEntry {
            comm: comm.to_string(),
            bytes_out: 0,
            last_seen_ms: now_ms,
        });
        if entry.comm.is_empty() {
            entry.comm = comm.to_string();
        }
        entry.last_seen_ms = now_ms;
    }

    /// Adds transmitted bytes for a send operation. Zero-byte sends are ignored.
    pub fn observe_send(&mut self, key: FlowKey, comm: &str, bytes: u64, now_ms: u64) {
        if bytes == 0 {
            return;
        }
        let entry = self.entries.entry(key).or_insert_with(|| FlowEntry {
            comm: comm.to_string(),
            bytes_out: 0,
            last_seen_ms: now_ms,
        });
        if entry.comm.is_empty() && !comm.is_empty() {
            entry.comm = comm.to_string();
        }
        entry.bytes_out = entry.bytes_out.saturating_add(bytes);
        entry.last_seen_ms = now_ms;
    }

    /// Drains and returns every flow with `bytes_out > 0`. Zero-byte entries
    /// (connect-only) are dropped without being returned.
    pub fn drain_recordable(&mut self) -> Vec<FlowRecord> {
        let mut out = Vec::new();
        for (key, entry) in self.entries.drain() {
            if entry.bytes_out == 0 {
                continue;
            }
            out.push(FlowRecord {
                key,
                comm: entry.comm,
                bytes_out: entry.bytes_out,
                last_seen_ms: entry.last_seen_ms,
            });
        }
        out.sort_by_key(|r| (r.last_seen_ms, r.key.pid, r.key.dest_port));
        out
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Debug, Clone)]
struct DnsEntry {
    host: String,
    expires_at_ms: u64,
}

#[derive(Debug, Clone)]
struct PendingQuery {
    host: String,
    expires_at_ms: u64,
}

/// TTL cache mapping `(pid, ip)` to a resolved host name plus the latest DNS
/// query name per PID (used to create the `(pid, ip)` mapping on first contact).
#[derive(Debug)]
pub struct DnsCache {
    ttl_ms: u64,
    entries: HashMap<(u32, IpAddr), DnsEntry>,
    pending: HashMap<u32, PendingQuery>,
}

impl DnsCache {
    pub fn new(ttl_ms: u64) -> Self {
        Self {
            ttl_ms,
            entries: HashMap::new(),
            pending: HashMap::new(),
        }
    }

    pub fn default_ttl() -> Self {
        Self::new(DNS_MAPPING_TTL_MS)
    }

    /// Stores an explicit `(pid, ip) -> host` mapping.
    pub fn insert(&mut self, pid: u32, ip: IpAddr, host: &str, now_ms: u64) {
        let host = normalize_host(host);
        if host.is_empty() {
            return;
        }
        self.purge_expired(now_ms);
        if !self.entries.contains_key(&(pid, ip)) && self.entries.len() >= MAX_DNS_ENTRIES {
            self.evict_earliest();
        }
        self.entries.insert(
            (pid, ip),
            DnsEntry {
                host,
                expires_at_ms: now_ms.saturating_add(self.ttl_ms),
            },
        );
    }

    /// Records a DNS query name observed for `pid`; the next non-DNS flow of
    /// that PID creates the `(pid, ip) -> host` mapping.
    pub fn insert_query(&mut self, pid: u32, host: &str, now_ms: u64) {
        let host = normalize_host(host);
        if host.is_empty() {
            return;
        }
        self.pending.insert(
            pid,
            PendingQuery {
                host,
                expires_at_ms: now_ms.saturating_add(self.ttl_ms),
            },
        );
    }

    /// Looks up an existing, unexpired `(pid, ip)` mapping.
    pub fn lookup(&mut self, pid: u32, ip: IpAddr, now_ms: u64) -> Option<String> {
        self.lookup_canonical(pid, canonical_ip(ip), now_ms)
    }

    fn lookup_canonical(&mut self, pid: u32, ip: IpAddr, now_ms: u64) -> Option<String> {
        match self.entries.get(&(pid, ip)) {
            Some(entry) if entry.expires_at_ms > now_ms => Some(entry.host.clone()),
            Some(_) => {
                self.entries.remove(&(pid, ip));
                None
            }
            None => None,
        }
    }

    /// Returns the host for `(pid, ip)`, creating the mapping from the latest
    /// pending DNS query of `pid` when no mapping exists yet.
    pub fn resolve_or_lookup(&mut self, pid: u32, ip: IpAddr, now_ms: u64) -> Option<String> {
        let ip = canonical_ip(ip);
        if let Some(host) = self.lookup_canonical(pid, ip, now_ms) {
            return Some(host);
        }
        let pending = self.pending.get(&pid)?;
        if pending.expires_at_ms <= now_ms {
            self.pending.remove(&pid);
            return None;
        }
        let host = pending.host.clone();
        self.insert(pid, ip, &host, now_ms);
        Some(host)
    }

    pub fn purge_expired(&mut self, now_ms: u64) {
        self.entries.retain(|_, entry| entry.expires_at_ms > now_ms);
        self.pending.retain(|_, entry| entry.expires_at_ms > now_ms);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.pending.is_empty()
    }

    fn evict_earliest(&mut self) {
        if let Some(key) = self
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.expires_at_ms)
            .map(|(key, _)| *key)
        {
            self.entries.remove(&key);
        }
    }
}

fn normalize_host(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// Normalizes IPv4-mapped IPv6 addresses to IPv4 so loopback/unspecified and
/// DNS mapping comparisons are consistent.
pub fn canonical_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        IpAddr::V4(_) => ip,
    }
}

/// Loopback (127.0.0.0/8, ::1) and unspecified (0.0.0.0, ::) destinations are
/// never recorded (architecture §6.6).
pub fn is_recordable_ip(ip: IpAddr) -> bool {
    let ip = canonical_ip(ip);
    !(ip.is_loopback() || ip.is_unspecified())
}

/// True when the process name/path belongs to Duyarga itself (never recorded).
pub fn is_self_process(name: &str) -> bool {
    let trimmed = name.trim();
    let without_deleted = trimmed.strip_suffix(" (deleted)").unwrap_or(trimmed);
    let base = without_deleted
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(without_deleted)
        .trim();
    SELF_PROCESS_NAMES
        .iter()
        .any(|self_name| base.eq_ignore_ascii_case(self_name))
}

/// Resolves `(app_name, app_path)` from the kernel comm and `/proc/<pid>/exe`.
/// A deleted executable keeps the ` (deleted)` note in `app_path` but the
/// clean basename in `app_name`.
pub fn app_identity(comm: &str, exe_path: Option<&str>) -> (String, Option<String>) {
    let path = exe_path.map(str::trim).filter(|p| !p.is_empty()).map(str::to_string);
    let name = path
        .as_deref()
        .and_then(|p| {
            let cleaned = p.strip_suffix(" (deleted)").unwrap_or(p);
            cleaned.rsplit(['/', '\\']).next()
        })
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            let c = comm.trim();
            if c.is_empty() {
                None
            } else {
                Some(c.to_string())
            }
        })
        .unwrap_or_else(|| "unknown".to_string());
    (name, path)
}

/// Formats Unix epoch milliseconds as UTC `YYYY-MM-DDTHH:MM:SS.mmmZ` (the
/// contract timestamp shape used across module D).
pub fn format_utc_ms(unix_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(unix_ms)
        .map(|dt| dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_else(|| "1970-01-01T00:00:00.000Z".to_string())
}

/// Builds one `RawEvent` from an aggregated flow, or `None` when the flow must
/// not become a `d_events` row (zero bytes, loopback/unspecified destination,
/// or Duyarga's own process).
pub fn build_raw_event(
    flow: &FlowRecord,
    host: Option<String>,
    exe_path: Option<&str>,
    ts_unix_ms: i64,
) -> Option<RawEvent> {
    if flow.bytes_out == 0 {
        return None;
    }
    if !is_recordable_ip(flow.key.dest_ip) {
        return None;
    }
    if is_self_process(&flow.comm) || exe_path.map(is_self_process).unwrap_or(false) {
        return None;
    }
    let (app_name, app_path) = app_identity(&flow.comm, exe_path);
    let host = host.map(|h| normalize_host(&h)).filter(|h| !h.is_empty());
    let host_source = if host.is_some() {
        DHostSource::Dns
    } else {
        DHostSource::Unknown
    };
    Some(RawEvent {
        ts_utc: format_utc_ms(ts_unix_ms),
        app_name,
        app_path,
        app_signer: None,
        app_bundle_id: None,
        pid: Some(flow.key.pid),
        dest_host: host,
        host_source,
        sni: None,
        dest_ip: Some(canonical_ip(flow.key.dest_ip).to_string()),
        dest_port: Some(flow.key.dest_port),
        protocol: flow.key.protocol,
        bytes_out: flow.bytes_out,
        bytes_quality: DBytesQuality::Approximate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn key(pid: u32, ip: &str, port: u16, protocol: DProtocol) -> FlowKey {
        FlowKey {
            pid,
            dest_ip: ip.parse().unwrap(),
            dest_port: port,
            protocol,
        }
    }

    #[test]
    fn combines_bytes_of_the_same_flow_and_separates_other_flows() {
        let mut table = FlowTable::new();
        let a = key(100, "93.184.216.34", 443, DProtocol::Tcp);
        let b = key(100, "93.184.216.34", 80, DProtocol::Tcp);
        let c = key(101, "93.184.216.34", 443, DProtocol::Tcp);
        table.observe_send(a, "curl", 100, 1_000);
        table.observe_send(a, "curl", 250, 1_100);
        table.observe_send(b, "curl", 40, 1_050);
        table.observe_send(c, "wget", 7, 1_060);
        let drained = table.drain_recordable();
        assert_eq!(drained.len(), 3);
        let rec_a = drained.iter().find(|r| r.key == a).unwrap();
        assert_eq!(rec_a.bytes_out, 350);
        assert_eq!(rec_a.last_seen_ms, 1_100);
        assert_eq!(rec_a.comm, "curl");
        assert_eq!(drained.iter().find(|r| r.key == b).unwrap().bytes_out, 40);
        assert_eq!(drained.iter().find(|r| r.key == c).unwrap().bytes_out, 7);
        assert!(table.is_empty());
    }

    #[test]
    fn saturates_byte_counters_instead_of_overflowing() {
        let mut table = FlowTable::new();
        let a = key(1, "93.184.216.34", 443, DProtocol::Tcp);
        table.observe_send(a, "app", u64::MAX - 5, 1);
        table.observe_send(a, "app", 100, 2);
        assert_eq!(table.drain_recordable()[0].bytes_out, u64::MAX);
    }

    #[test]
    fn connect_only_flows_with_zero_bytes_are_never_emitted() {
        let mut table = FlowTable::new();
        let a = key(200, "93.184.216.34", 443, DProtocol::Tcp);
        table.observe_connect(a, "curl", 500);
        assert!(!table.is_empty());
        let drained = table.drain_recordable();
        assert!(drained.is_empty(), "bytes_out=0 connect must not be emitted");
        assert!(table.is_empty());

        // A connect followed by a send aggregates into one record.
        let mut table = FlowTable::new();
        table.observe_connect(a, "curl", 500);
        table.observe_send(a, "curl", 128, 600);
        let drained = table.drain_recordable();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].bytes_out, 128);
    }

    #[test]
    fn zero_byte_send_is_ignored() {
        let mut table = FlowTable::new();
        let a = key(200, "93.184.216.34", 443, DProtocol::Tcp);
        table.observe_send(a, "curl", 0, 500);
        assert!(table.drain_recordable().is_empty());
    }

    #[test]
    fn dns_cache_maps_pid_and_ip_until_ttl_expires() {
        let mut cache = DnsCache::new(1_000);
        let ip: IpAddr = "93.184.216.34".parse().unwrap();
        cache.insert(10, ip, "Example.COM", 5_000);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.lookup(10, ip, 5_000).as_deref(), Some("example.com"));
        assert_eq!(cache.lookup(10, ip, 5_999).as_deref(), Some("example.com"));
        assert_eq!(cache.lookup(11, ip, 5_500), None, "other pid must not match");
        assert_eq!(cache.lookup(10, ip, 6_000), None, "expiry is exclusive");
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn dns_cache_purges_expired_entries() {
        let mut cache = DnsCache::new(500);
        let ip: IpAddr = "93.184.216.34".parse().unwrap();
        cache.insert(1, ip, "a.example", 1_000);
        cache.insert(2, ip, "b.example", 1_200);
        cache.purge_expired(1_500);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.lookup(2, ip, 1_600).as_deref(), Some("b.example"));
    }

    #[test]
    fn dns_query_name_maps_to_first_non_dns_destination_of_same_pid() {
        let mut cache = DnsCache::new(60_000);
        let ip: IpAddr = "93.184.216.34".parse().unwrap();
        cache.insert_query(7, "github.com", 1_000);
        assert_eq!(cache.resolve_or_lookup(7, ip, 1_200).as_deref(), Some("github.com"));
        assert_eq!(cache.len(), 1);
        // Later flows of the same (pid, ip) reuse the mapping after pending expiry.
        assert_eq!(cache.resolve_or_lookup(7, ip, 30_000).as_deref(), Some("github.com"));
    }

    #[test]
    fn pending_dns_query_expires_with_ttl_and_does_not_leak_other_pids() {
        let mut cache = DnsCache::new(1_000);
        let ip: IpAddr = "93.184.216.34".parse().unwrap();
        cache.insert_query(7, "old.example", 1_000);
        assert_eq!(cache.resolve_or_lookup(7, ip, 2_000), None);
        assert_eq!(cache.resolve_or_lookup(8, ip, 1_100), None);
    }

    #[test]
    fn dns_cache_is_bounded() {
        let mut cache = DnsCache::new(10_000);
        for i in 0..(MAX_DNS_ENTRIES as u32 + 50) {
            let ip = IpAddr::V4(Ipv4Addr::new(10, 0, (i / 250) as u8, (i % 250) as u8 + 1));
            cache.insert(i, ip, "host.example", i as u64);
        }
        assert!(cache.len() <= MAX_DNS_ENTRIES);
        assert_eq!(cache.len(), MAX_DNS_ENTRIES);
    }

    #[test]
    fn ipv4_mapped_ipv6_is_canonicalized_for_dns_lookup() {
        let mut cache = DnsCache::new(10_000);
        let v4: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
        let v6: IpAddr = IpAddr::V6(Ipv4Addr::new(93, 184, 216, 34).to_ipv6_mapped());
        cache.insert(5, v4, "example.com", 1_000);
        assert_eq!(cache.lookup(5, v6, 1_100).as_deref(), Some("example.com"));
    }

    #[test]
    fn loopback_and_unspecified_destinations_are_not_recordable() {
        let loop_v4 = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1));
        let loop_v4_other = IpAddr::V4(Ipv4Addr::new(127, 10, 20, 30));
        let loop_v6: IpAddr = "::1".parse().unwrap();
        let unspecified_v4 = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
        let unspecified_v6: IpAddr = "::".parse().unwrap();
        let mapped_loop = IpAddr::V6(Ipv4Addr::new(127, 0, 0, 1).to_ipv6_mapped());
        for ip in [loop_v4, loop_v4_other, loop_v6, unspecified_v4, unspecified_v6, mapped_loop] {
            assert!(!is_recordable_ip(ip), "{ip} must be filtered");
        }
        let public: IpAddr = "93.184.216.34".parse().unwrap();
        let public_v6: IpAddr = "2001:db8::1".parse().unwrap();
        assert!(is_recordable_ip(public));
        assert!(is_recordable_ip(public_v6));
    }

    #[test]
    fn self_process_names_are_filtered_with_truncated_comm_and_paths() {
        for name in [
            "duyarga",
            "duyarga.exe",
            "duyarga-d-service",
            "duyarga-d-servi",
            "duyarga-runner",
            "duyarga-nm-host",
            "/usr/lib/duyarga/duyarga-d-service",
            "/opt/duyarga/duyarga.exe",
            "/usr/bin/duyarga-runner (deleted)",
            "DUYARGA-NM-HOST",
        ] {
            assert!(is_self_process(name), "{name} should be filtered");
        }
        for name in ["curl", "chrome", "firefox", "duyargan", "duyarga-helper", ""] {
            assert!(!is_self_process(name), "{name} should not be filtered");
        }
    }

    #[test]
    fn app_identity_prefers_exe_basename_and_keeps_deleted_note_in_path() {
        assert_eq!(
            app_identity("curl", Some("/usr/bin/curl")),
            ("curl".to_string(), Some("/usr/bin/curl".to_string()))
        );
        assert_eq!(
            app_identity("curl", Some("/usr/bin/curl (deleted)")),
            (
                "curl".to_string(),
                Some("/usr/bin/curl (deleted)".to_string())
            )
        );
        assert_eq!(app_identity("sleep", None), ("sleep".to_string(), None));
        assert_eq!(app_identity("   ", None), ("unknown".to_string(), None));
    }

    #[test]
    fn formats_utc_timestamps_with_milliseconds() {
        assert_eq!(format_utc_ms(1_700_000_000_000), "2023-11-14T22:13:20.000Z");
        assert_eq!(format_utc_ms(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
        assert_eq!(format_utc_ms(0), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn builds_raw_event_with_dns_host_and_approximate_bytes() {
        let flow = FlowRecord {
            key: key(4242, "93.184.216.34", 443, DProtocol::Tcp),
            comm: "curl".to_string(),
            bytes_out: 1_500,
            last_seen_ms: 10,
        };
        let ev = build_raw_event(&flow, Some("Example.com.".into()), None, 1_700_000_000_000).unwrap();
        assert_eq!(ev.ts_utc, "2023-11-14T22:13:20.000Z");
        assert_eq!(ev.app_name, "curl");
        assert_eq!(ev.app_path, None);
        assert_eq!(ev.pid, Some(4242));
        assert_eq!(ev.dest_host.as_deref(), Some("example.com"));
        assert_eq!(ev.host_source, DHostSource::Dns);
        assert_eq!(ev.sni, None);
        assert_eq!(ev.dest_ip.as_deref(), Some("93.184.216.34"));
        assert_eq!(ev.dest_port, Some(443));
        assert_eq!(ev.protocol, DProtocol::Tcp);
        assert_eq!(ev.bytes_out, 1_500);
        assert_eq!(ev.bytes_quality, DBytesQuality::Approximate);
        assert_eq!(ev.app_signer, None);
        assert_eq!(ev.app_bundle_id, None);
    }

    #[test]
    fn raw_event_without_dns_host_uses_ip_and_unknown_source() {
        let flow = FlowRecord {
            key: key(7, "93.184.216.34", 80, DProtocol::Udp),
            comm: "app".to_string(),
            bytes_out: 12,
            last_seen_ms: 5,
        };
        let ev = build_raw_event(&flow, None, Some("/usr/bin/app"), 1_000).unwrap();
        assert_eq!(ev.dest_host, None);
        assert_eq!(ev.host_source, DHostSource::Unknown);
        assert_eq!(ev.dest_ip.as_deref(), Some("93.184.216.34"));
        assert_eq!(ev.app_path.as_deref(), Some("/usr/bin/app"));
        assert_eq!(ev.bytes_quality, DBytesQuality::Approximate);
    }

    #[test]
    fn raw_event_is_skipped_for_zero_bytes_loopback_and_self_process() {
        let mut flow = FlowRecord {
            key: key(7, "93.184.216.34", 443, DProtocol::Tcp),
            comm: "app".to_string(),
            bytes_out: 0,
            last_seen_ms: 5,
        };
        assert!(build_raw_event(&flow, None, None, 1_000).is_none());
        flow.bytes_out = 10;
        assert!(build_raw_event(&flow, None, None, 1_000).is_some());

        let loopback = FlowRecord {
            key: key(7, "::1", 443, DProtocol::Tcp),
            comm: "app".to_string(),
            bytes_out: 10,
            last_seen_ms: 5,
        };
        assert!(build_raw_event(&loopback, None, None, 1_000).is_none());

        let self_proc = FlowRecord {
            key: key(7, "93.184.216.34", 443, DProtocol::Tcp),
            comm: "duyarga-d-servi".to_string(),
            bytes_out: 10,
            last_seen_ms: 5,
        };
        assert!(build_raw_event(&self_proc, None, None, 1_000).is_none());

        let self_exe = FlowRecord {
            key: key(7, "93.184.216.34", 443, DProtocol::Tcp),
            comm: "duyarga".to_string(),
            bytes_out: 10,
            last_seen_ms: 5,
        };
        assert!(build_raw_event(&self_exe, None, Some("/usr/bin/duyarga-nm-host"), 1_000).is_none());
    }
}
