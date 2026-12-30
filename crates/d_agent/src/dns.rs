//! DNS `(pid, ip)` -> hostname mapping with a TTL window (architecture §6.6).
//!
//! Windows: fed from `Microsoft-Windows-DNS-Client` query/response events; the
//! ETW record gives the PID and the resolved addresses, the TTL is bounded by
//! this map because DNS-Client records do not carry the resolver TTL.
//! Linux/macOS backends may feed the same map from their own DNS sources.
//! There is no SNI on Windows: a host is only known when a DNS answer was seen
//! for the same `(pid, ip)` inside the TTL window (DoH/cached clients show an
//! IP with `host_source = unknown`).

use chrono::{DateTime, Duration, Utc};
use std::collections::HashMap;
use std::net::IpAddr;

/// TTL used when the backend has no explicit answer TTL.
pub const DEFAULT_TTL_SECONDS: i64 = 300;
/// Lower bound for a map entry.
pub const MIN_TTL_SECONDS: i64 = 10;
/// Upper bound for a map entry (one day).
pub const MAX_TTL_SECONDS: i64 = 24 * 3600;
/// Maximum length of a hostname kept in the map.
pub const MAX_HOST_LEN: usize = 253;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    host: String,
    expires_at: DateTime<Utc>,
}

/// In-memory `(pid, ip)` -> host map with TTL expiry.
#[derive(Debug, Default)]
pub struct DnsMap {
    entries: HashMap<(u32, IpAddr), Entry>,
    pending: HashMap<(u32, String), DateTime<Utc>>,
}

/// Normalises a DNS query name: trimmed, lower-case, without the trailing dot.
/// Returns `None` for empty/oversized/whitespace-containing names.
pub fn normalize_host(host: &str) -> Option<String> {
    let trimmed = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > MAX_HOST_LEN {
        return None;
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c == '\0') {
        return None;
    }
    Some(trimmed)
}

impl DnsMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a DNS query seen for `pid` (kept until the matching response
    /// arrives; query-only traffic never resolves an address by itself).
    pub fn record_query(&mut self, pid: u32, host: &str, now: DateTime<Utc>) {
        if let Some(host) = normalize_host(host) {
            self.pending.insert((pid, host), now);
        }
    }

    /// Records a DNS answer: maps every returned address of `pid` to `host`
    /// until `now + ttl`. `host` may be empty when only a pending query name
    /// is known; `ttl_seconds = None` uses `DEFAULT_TTL_SECONDS`.
    pub fn record_response(
        &mut self,
        pid: u32,
        host: &str,
        addresses: &[IpAddr],
        ttl_seconds: Option<i64>,
        now: DateTime<Utc>,
    ) {
        let host = match normalize_host(host) {
            Some(h) => h,
            None => return,
        };
        let ttl = ttl_seconds
            .unwrap_or(DEFAULT_TTL_SECONDS)
            .clamp(MIN_TTL_SECONDS, MAX_TTL_SECONDS);
        let expires_at = now + Duration::seconds(ttl);
        self.pending.remove(&(pid, host.clone()));
        for ip in addresses {
            // Loopback/unspecified answers are never useful for outbound
            // destination resolution; keep the map clean.
            if ip.is_loopback() || ip.is_unspecified() {
                continue;
            }
            self.entries.insert((pid, *ip), Entry { host: host.clone(), expires_at });
        }
    }

    /// Resolves `(pid, ip)` to a host if the entry is still inside its TTL.
    /// Expired entries are removed lazily.
    pub fn resolve(&mut self, pid: u32, ip: IpAddr, now: DateTime<Utc>) -> Option<String> {
        match self.entries.get(&(pid, ip)) {
            Some(entry) if entry.expires_at > now => Some(entry.host.clone()),
            Some(_) => {
                self.entries.remove(&(pid, ip));
                None
            }
            None => None,
        }
    }

    /// Removes expired entries and stale pending queries.
    pub fn prune(&mut self, now: DateTime<Utc>) {
        self.entries.retain(|_, entry| entry.expires_at > now);
        let stale_pending = self.pending.len();
        let _ = stale_pending;
        self.pending.retain(|_, seen| now - *seen < Duration::seconds(DEFAULT_TTL_SECONDS));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-29T10:00:00.000Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    fn ip(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
        IpAddr::from([a, b, c, d])
    }

    #[test]
    fn resolves_within_ttl_and_expires_afterwards() {
        let mut map = DnsMap::new();
        let now = t0();
        map.record_query(1200, "Storage.Example.COM.", now);
        map.record_response(1200, "Storage.Example.COM.", &[ip(203, 0, 113, 10), ip(203, 0, 113, 11)], Some(60), now);

        assert_eq!(map.len(), 2);
        assert_eq!(map.resolve(1200, ip(203, 0, 113, 10), now).as_deref(), Some("storage.example.com"));
        // Different pid: no cross-process leakage.
        assert_eq!(map.resolve(1300, ip(203, 0, 113, 10), now), None);
        // Different ip on the same pid: unknown.
        assert_eq!(map.resolve(1200, ip(203, 0, 113, 99), now), None);

        let within = now + Duration::seconds(59);
        assert_eq!(map.resolve(1200, ip(203, 0, 113, 11), within).as_deref(), Some("storage.example.com"));

        let after = now + Duration::seconds(60);
        assert_eq!(map.resolve(1200, ip(203, 0, 113, 10), after), None, "entry must expire at the TTL boundary");
        assert_eq!(map.len(), 1, "the expired key for ip .10 was removed lazily");

        map.prune(after + Duration::seconds(1));
        assert!(map.is_empty());
    }

    #[test]
    fn default_ttl_is_used_when_no_ttl_is_given_and_bounds_apply() {
        let mut map = DnsMap::new();
        let now = t0();
        map.record_response(42, "api.example.net", &[ip(198, 51, 100, 7)], None, now);
        assert_eq!(map.resolve(42, ip(198, 51, 100, 7), now + Duration::seconds(DEFAULT_TTL_SECONDS - 1)).as_deref(), Some("api.example.net"));
        assert_eq!(map.resolve(42, ip(198, 51, 100, 7), now + Duration::seconds(DEFAULT_TTL_SECONDS + 1)), None);

        // Tiny TTL is clamped up to MIN_TTL_SECONDS.
        map.record_response(43, "tiny.example.net", &[ip(198, 51, 100, 8)], Some(0), now);
        assert_eq!(map.resolve(43, ip(198, 51, 100, 8), now + Duration::seconds(MIN_TTL_SECONDS - 1)).as_deref(), Some("tiny.example.net"));
        // Huge TTL is clamped down to MAX_TTL_SECONDS.
        map.record_response(44, "huge.example.net", &[ip(198, 51, 100, 9)], Some(10 * 365 * 24 * 3600), now);
        assert_eq!(map.resolve(44, ip(198, 51, 100, 9), now + Duration::seconds(MAX_TTL_SECONDS - 1)).as_deref(), Some("huge.example.net"));
        assert_eq!(map.resolve(44, ip(198, 51, 100, 9), now + Duration::seconds(MAX_TTL_SECONDS + 1)), None);
    }

    #[test]
    fn reanswering_refreshes_the_ttl_and_ignores_invalid_hosts_and_loopback() {
        let mut map = DnsMap::new();
        let now = t0();
        map.record_response(7, "cdn.example.org", &[ip(192, 0, 2, 5)], Some(30), now);
        let refreshed = now + Duration::seconds(20);
        map.record_response(7, "cdn.example.org", &[ip(192, 0, 2, 5)], Some(30), refreshed);
        assert_eq!(map.resolve(7, ip(192, 0, 2, 5), now + Duration::seconds(45)).as_deref(), Some("cdn.example.org"));

        map.record_response(7, "", &[ip(192, 0, 2, 6)], Some(30), now);
        map.record_response(7, "   ", &[ip(192, 0, 2, 7)], Some(30), now);
        assert_eq!(map.resolve(7, ip(192, 0, 2, 6), now), None);
        assert_eq!(map.resolve(7, ip(192, 0, 2, 7), now), None);

        let loopback = IpAddr::from([127, 0, 0, 1]);
        map.record_response(7, "loop.example.org", &[loopback], Some(30), now);
        assert_eq!(map.resolve(7, loopback, now), None);
        assert!(normalize_host(&"a".repeat(MAX_HOST_LEN + 1)).is_none());
    }
}
