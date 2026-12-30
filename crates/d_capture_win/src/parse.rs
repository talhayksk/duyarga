//! Pure ETW record parsers for the Windows capture backend (architecture
//! §6.6). No Win32 calls happen here, so every rule is unit-testable from
//! synthetic payloads.
//!
//! Payload layouts (documented assumptions verified on a live elevated
//! session at manual smoke time; all parsers are length-checked and return
//! `None` instead of reading out of bounds):
//!
//! `Microsoft-Windows-Kernel-Network` send events 10 (TCP/IPv4), 26 (TCP/IPv6),
//! 42 (UDP/IPv4), 58 (UDP/IPv6):
//! ```text
//! PID u32 | size u32 | daddr (4 or 16 bytes) | saddr (4 or 16 bytes) |
//! dport u16 | sport u16 | [connid u64 or u32, optional trailing]
//! ```
//! `Microsoft-Windows-DNS-Client` response event 3008:
//! ```text
//! QueryName UTF-16LE null-terminated | QueryType u32 | QueryOptions u64 |
//! QueryStatus u32 | records: [addr_len u32 (4|16) | addr bytes]*
//! ```

use chrono::{DateTime, Utc};
use duyarga_contract::d_event::DProtocol;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// `Microsoft-Windows-Kernel-Network` TCP send (IPv4).
pub const EVT_TCP_SEND_IPV4: u16 = 10;
/// `Microsoft-Windows-Kernel-Network` TCP send (IPv6).
pub const EVT_TCP_SEND_IPV6: u16 = 26;
/// `Microsoft-Windows-Kernel-Network` UDP send (IPv4).
pub const EVT_UDP_SEND_IPV4: u16 = 42;
/// `Microsoft-Windows-Kernel-Network` UDP send (IPv6).
pub const EVT_UDP_SEND_IPV6: u16 = 58;
/// `Microsoft-Windows-DNS-Client` query started.
pub const EVT_DNS_QUERY: u16 = 3006;
/// `Microsoft-Windows-DNS-Client` query completed.
pub const EVT_DNS_RESPONSE: u16 = 3008;

/// 100 ns ticks between 1601-01-01 (FILETIME epoch) and 1970-01-01 (Unix epoch).
const FILETIME_UNIX_EPOCH_100NS: i64 = 116_444_736_000_000_000;
/// Maximum UTF-16 code units accepted for a DNS name (253 chars + guard).
const MAX_NAME_UTF16: usize = 512;

/// One send operation parsed from a Kernel-Network event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkSend {
    pub pid: u32,
    pub size: u32,
    pub dest_ip: IpAddr,
    pub dest_port: u16,
    pub source_ip: IpAddr,
    pub source_port: u16,
    pub protocol: DProtocol,
    pub conn_id: Option<u64>,
}

/// One DNS response parsed from a DNS-Client event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsAnswer {
    pub host: String,
    pub addresses: Vec<IpAddr>,
}

/// Converts a FILETIME-style 100 ns timestamp (since 1601-01-01 UTC) into a
/// UTC `DateTime`. Out-of-range values clamp to the Unix epoch.
pub fn filetime_to_datetime(timestamp_100ns: i64) -> DateTime<Utc> {
    let unix_100ns = timestamp_100ns.saturating_sub(FILETIME_UNIX_EPOCH_100NS);
    let secs = unix_100ns.div_euclid(10_000_000);
    let nanos = (unix_100ns.rem_euclid(10_000_000) * 100) as u32;
    DateTime::<Utc>::from_timestamp(secs, nanos).unwrap_or_else(|| {
        DateTime::<Utc>::from_timestamp(0, 0).expect("unix epoch is a valid timestamp")
    })
}

/// Formats a UTC timestamp the same way the core and contract do
/// (`%Y-%m-%dT%H:%M:%S%.3fZ`).
pub fn format_datetime_utc(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

fn read_u16(payload: &[u8], offset: &mut usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let bytes: [u8; 2] = payload.get(*offset..end)?.try_into().ok()?;
    *offset = end;
    Some(u16::from_le_bytes(bytes))
}

fn read_u32(payload: &[u8], offset: &mut usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let bytes: [u8; 4] = payload.get(*offset..end)?.try_into().ok()?;
    *offset = end;
    Some(u32::from_le_bytes(bytes))
}

fn read_u64(payload: &[u8], offset: &mut usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let bytes: [u8; 8] = payload.get(*offset..end)?.try_into().ok()?;
    *offset = end;
    Some(u64::from_le_bytes(bytes))
}

fn read_ipv4(payload: &[u8], offset: &mut usize) -> Option<IpAddr> {
    let end = offset.checked_add(4)?;
    let bytes: [u8; 4] = payload.get(*offset..end)?.try_into().ok()?;
    *offset = end;
    Some(IpAddr::V4(Ipv4Addr::from(bytes)))
}

fn read_ipv6(payload: &[u8], offset: &mut usize) -> Option<IpAddr> {
    let end = offset.checked_add(16)?;
    let bytes: [u8; 16] = payload.get(*offset..end)?.try_into().ok()?;
    *offset = end;
    Some(IpAddr::V6(Ipv6Addr::from(bytes)))
}

/// Parses one Kernel-Network send event payload. Returns `None` for other
/// event ids or a truncated/malformed payload.
pub fn parse_network_send(event_id: u16, payload: &[u8]) -> Option<NetworkSend> {
    let (protocol, ipv6) = match event_id {
        EVT_TCP_SEND_IPV4 => (DProtocol::Tcp, false),
        EVT_TCP_SEND_IPV6 => (DProtocol::Tcp, true),
        EVT_UDP_SEND_IPV4 => (DProtocol::Udp, false),
        EVT_UDP_SEND_IPV6 => (DProtocol::Udp, true),
        _ => return None,
    };
    let mut offset = 0usize;
    let pid = read_u32(payload, &mut offset)?;
    let size = read_u32(payload, &mut offset)?;
    let (dest_ip, source_ip) = if ipv6 {
        (read_ipv6(payload, &mut offset)?, read_ipv6(payload, &mut offset)?)
    } else {
        (read_ipv4(payload, &mut offset)?, read_ipv4(payload, &mut offset)?)
    };
    let dest_port = read_u16(payload, &mut offset)?;
    let source_port = read_u16(payload, &mut offset)?;
    // Optional trailing connection id (u64 when present, else u32).
    let conn_id = if payload.len() >= offset + 8 {
        read_u64(payload, &mut offset)
    } else if payload.len() >= offset + 4 {
        read_u32(payload, &mut offset).map(u64::from)
    } else {
        None
    };
    Some(NetworkSend {
        pid,
        size,
        dest_ip,
        dest_port,
        source_ip,
        source_port,
        protocol,
        conn_id,
    })
}

fn read_utf16_nul(payload: &[u8], offset: &mut usize) -> Option<String> {
    let start = *offset;
    let mut units: Vec<u16> = Vec::new();
    let mut cursor = start;
    loop {
        if units.len() >= MAX_NAME_UTF16 {
            return None;
        }
        let end = cursor.checked_add(2)?;
        let bytes: [u8; 2] = payload.get(cursor..end)?.try_into().ok()?;
        let unit = u16::from_le_bytes(bytes);
        cursor = end;
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    *offset = cursor;
    Some(String::from_utf16_lossy(&units))
}

/// Extracts the query name from a DNS-Client response/query payload.
pub fn parse_dns_query_name(payload: &[u8]) -> Option<String> {
    let mut offset = 0usize;
    let name = read_utf16_nul(payload, &mut offset)?;
    if name.trim().is_empty() {
        None
    } else {
        Some(name)
    }
}

/// Parses a DNS-Client response event (3008): the query name plus every
/// address record that follows the fixed header fields.
pub fn parse_dns_response(payload: &[u8]) -> Option<DnsAnswer> {
    let mut offset = 0usize;
    let host = read_utf16_nul(payload, &mut offset)?;
    if host.trim().is_empty() {
        return None;
    }
    // QueryType u32, QueryOptions u64, QueryStatus u32.
    let _query_type = read_u32(payload, &mut offset)?;
    let _query_options = read_u64(payload, &mut offset)?;
    let _query_status = read_u32(payload, &mut offset)?;
    let mut addresses = Vec::new();
    loop {
        let Some(len) = read_u32(payload, &mut offset) else {
            break;
        };
        let address = match len {
            4 => match read_ipv4(payload, &mut offset) {
                Some(ip) => ip,
                None => break,
            },
            16 => match read_ipv6(payload, &mut offset) {
                Some(ip) => ip,
                None => break,
            },
            _ => break,
        };
        addresses.push(address);
    }
    Some(DnsAnswer { host, addresses })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_u16(buf: &mut Vec<u8>, v: u16) {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    fn push_u32(buf: &mut Vec<u8>, v: u32) {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    fn push_u64(buf: &mut Vec<u8>, v: u64) {
        buf.extend_from_slice(&v.to_le_bytes());
    }

    fn network_payload_v4(pid: u32, size: u32, dst: [u8; 4], src: [u8; 4], dport: u16, sport: u16) -> Vec<u8> {
        let mut p = Vec::new();
        push_u32(&mut p, pid);
        push_u32(&mut p, size);
        p.extend_from_slice(&dst);
        p.extend_from_slice(&src);
        push_u16(&mut p, dport);
        push_u16(&mut p, sport);
        p
    }

    fn network_payload_v6(pid: u32, size: u32, dst: [u8; 16], src: [u8; 16], dport: u16, sport: u16) -> Vec<u8> {
        let mut p = Vec::new();
        push_u32(&mut p, pid);
        push_u32(&mut p, size);
        p.extend_from_slice(&dst);
        p.extend_from_slice(&src);
        push_u16(&mut p, dport);
        push_u16(&mut p, sport);
        p
    }

    #[test]
    fn filetime_converts_to_utc_with_millisecond_precision() {
        // Unix epoch in FILETIME ticks.
        let epoch = filetime_to_datetime(FILETIME_UNIX_EPOCH_100NS);
        assert_eq!(format_datetime_utc(epoch), "1970-01-01T00:00:00.000Z");
        // 2026-12-29T10:00:00.250Z
        let base = DateTime::parse_from_rfc3339("2026-12-29T10:00:00.250Z")
            .unwrap()
            .timestamp();
        let ticks = FILETIME_UNIX_EPOCH_100NS + base * 10_000_000 + 2_500_000;
        assert_eq!(
            format_datetime_utc(filetime_to_datetime(ticks)),
            "2026-12-29T10:00:00.250Z"
        );
        // Extreme ticks never panic; unrepresentable values fall back to the epoch.
        let _ = format_datetime_utc(filetime_to_datetime(i64::MIN));
        let _ = format_datetime_utc(filetime_to_datetime(i64::MAX));
        // The FILETIME epoch itself (1601-01-01) is representable and exact.
        assert_eq!(format_datetime_utc(filetime_to_datetime(0)), "1601-01-01T00:00:00.000Z");
    }

    #[test]
    fn parses_ipv4_tcp_and_udp_send_payloads() {
        let payload = network_payload_v4(1234, 512, [93, 184, 216, 34], [10, 1, 2, 3], 443, 51515);
        let tcp = parse_network_send(EVT_TCP_SEND_IPV4, &payload).unwrap();
        assert_eq!(tcp.pid, 1234);
        assert_eq!(tcp.size, 512);
        assert_eq!(tcp.dest_ip, IpAddr::from([93, 184, 216, 34]));
        assert_eq!(tcp.dest_port, 443);
        assert_eq!(tcp.source_ip, IpAddr::from([10, 1, 2, 3]));
        assert_eq!(tcp.source_port, 51515);
        assert_eq!(tcp.protocol, DProtocol::Tcp);
        assert_eq!(tcp.conn_id, None);

        let udp = parse_network_send(EVT_UDP_SEND_IPV4, &payload).unwrap();
        assert_eq!(udp.protocol, DProtocol::Udp);
        assert_eq!(udp.dest_port, 443);

        // Trailing u32/u64 connection id is picked up when present.
        let mut with_u32 = payload.clone();
        push_u32(&mut with_u32, 0xAABBCCDD);
        assert_eq!(parse_network_send(EVT_TCP_SEND_IPV4, &with_u32).unwrap().conn_id, Some(0xAABBCCDD));
        let mut with_u64 = payload.clone();
        push_u64(&mut with_u64, 0x0102030405060708);
        assert_eq!(
            parse_network_send(EVT_TCP_SEND_IPV4, &with_u64).unwrap().conn_id,
            Some(0x0102030405060708)
        );
    }

    #[test]
    fn parses_ipv6_tcp_and_udp_send_payloads() {
        let dst = [0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00, 0x2a];
        let src = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        let payload = network_payload_v6(77, 1024, dst, src, 443, 40000);
        let tcp = parse_network_send(EVT_TCP_SEND_IPV6, &payload).unwrap();
        assert_eq!(tcp.pid, 77);
        assert_eq!(tcp.size, 1024);
        assert_eq!(tcp.dest_ip, "2001:db8::2a".parse::<IpAddr>().unwrap());
        assert_eq!(tcp.source_ip, "fe80::1".parse::<IpAddr>().unwrap());
        assert_eq!(tcp.protocol, DProtocol::Tcp);
        assert_eq!(parse_network_send(EVT_UDP_SEND_IPV6, &payload).unwrap().protocol, DProtocol::Udp);
        // A v6 payload is shorter than the v6 header minimum -> None.
        assert!(parse_network_send(EVT_TCP_SEND_IPV6, &payload[..40]).is_none());
    }

    #[test]
    fn unknown_ids_and_truncated_payloads_are_rejected() {
        let payload = network_payload_v4(1, 2, [1, 2, 3, 4], [5, 6, 7, 8], 9, 10);
        assert!(parse_network_send(11, &payload).is_none());
        assert!(parse_network_send(60, &payload).is_none());
        for cut in 0..payload.len() {
            assert!(parse_network_send(EVT_TCP_SEND_IPV4, &payload[..cut]).is_none(), "cut {cut}");
        }
    }

    fn dns_payload(name: &str, status: u32, addresses: &[&[u8]]) -> Vec<u8> {
        let mut p = Vec::new();
        for unit in name.encode_utf16() {
            push_u16(&mut p, unit);
        }
        push_u16(&mut p, 0);
        push_u32(&mut p, 1); // QueryType A
        push_u64(&mut p, 0); // QueryOptions
        push_u32(&mut p, status);
        for addr in addresses {
            push_u32(&mut p, addr.len() as u32);
            p.extend_from_slice(addr);
        }
        p
    }

    #[test]
    fn parses_dns_response_name_and_addresses() {
        let payload = dns_payload("storage.example.com", 0, &[&[203, 0, 113, 10], &[203, 0, 113, 11]]);
        let answer = parse_dns_response(&payload).unwrap();
        assert_eq!(answer.host, "storage.example.com");
        assert_eq!(
            answer.addresses,
            vec![IpAddr::from([203, 0, 113, 10]), IpAddr::from([203, 0, 113, 11])]
        );
        assert_eq!(parse_dns_query_name(&payload).as_deref(), Some("storage.example.com"));

        let v6: [u8; 16] = [0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        let payload = dns_payload("v6.example.com", 0, &[&v6]);
        let answer = parse_dns_response(&payload).unwrap();
        assert_eq!(answer.addresses, vec!["2001:db8::1".parse::<IpAddr>().unwrap()]);
    }

    #[test]
    fn dns_response_tolerates_missing_results_and_rejects_bad_shapes() {
        // No result records (e.g. NXDOMAIN): name is kept, addresses empty.
        let payload = dns_payload("missing.example.com", 9003, &[]);
        let answer = parse_dns_response(&payload).unwrap();
        assert_eq!(answer.host, "missing.example.com");
        assert!(answer.addresses.is_empty());

        // Invalid address lengths stop the scan without panicking.
        let mut weird = dns_payload("weird.example.com", 0, &[]);
        push_u32(&mut weird, 7);
        weird.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7]);
        let answer = parse_dns_response(&weird).unwrap();
        assert!(answer.addresses.is_empty());

        // Truncated header or empty name -> None.
        assert!(parse_dns_response(&[0u8; 8]).is_none());
        let empty_name = dns_payload("", 0, &[]);
        assert!(parse_dns_response(&empty_name).is_none());
        assert!(parse_dns_query_name(&[]).is_none());
    }
}
