//! Decoding of fixed-layout records written by the eBPF programs into the
//! `EVENTS` ring buffer (architecture §6.6: PID/comm/ip/port/byte from kernel
//! structs). The layout is shared with `bpf/duyarga_ebpf.c`:
//!
//! ```text
//! offset  size  field
//! 0       1     kind         0 = connect, 1 = send, 2 = dns query
//! 1       1     protocol     0 = tcp, 1 = udp
//! 2       1     ip_version   0 = IPv4, 1 = IPv6
//! 3       1     flags        reserved (0)
//! 4       4     pid          little-endian u32
//! 8       8     bytes        little-endian u64 (kernel-to-wire bytes)
//! 16      16    addr         IPv4 in bytes 0..4 or full IPv6
//! 32      2     port         little-endian u16, destination port
//! 34      2     payload_len  little-endian u16 (DNS query records only)
//! 36      16    comm         task comm, NUL padded
//! 52      4     pad          reserved
//! 56      ...   payload      DNS query message bytes (payload_len bytes)
//! ```

use crate::dns;
use duyarga_contract::d_event::DProtocol;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Fixed header length of one ring-buffer record.
pub const RECORD_HEADER_LEN: usize = 56;
/// Maximum DNS payload bytes carried after the header.
pub const MAX_DNS_PAYLOAD: usize = 512;

pub const KIND_CONNECT: u8 = 0;
pub const KIND_SEND: u8 = 1;
pub const KIND_DNS_QUERY: u8 = 2;

pub const PROTO_TCP: u8 = 0;
pub const PROTO_UDP: u8 = 1;

/// Decoded kernel record (PID/comm/ip/port/bytes only; never payload content).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KernelRecord {
    Connect {
        pid: u32,
        protocol: DProtocol,
        dest_ip: IpAddr,
        dest_port: u16,
        comm: String,
    },
    Send {
        pid: u32,
        protocol: DProtocol,
        dest_ip: IpAddr,
        dest_port: u16,
        bytes: u64,
        comm: String,
    },
    DnsQuery {
        pid: u32,
        dns_name: String,
        comm: String,
    },
}

/// Decodes one ring-buffer record. Malformed, truncated or unknown records
/// return `None` (they are ignored, never trusted).
pub fn decode_record(buf: &[u8]) -> Option<KernelRecord> {
    if buf.len() < RECORD_HEADER_LEN {
        return None;
    }
    let kind = buf[0];
    let protocol_byte = buf[1];
    let ip_version = buf[2];
    let pid = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
    let bytes = u64::from_le_bytes([
        buf[8], buf[9], buf[10], buf[11], buf[12], buf[13], buf[14], buf[15],
    ]);
    let port = u16::from_le_bytes([buf[32], buf[33]]);
    let payload_len = u16::from_le_bytes([buf[34], buf[35]]) as usize;
    let comm = parse_comm(&buf[36..52]);

    if kind == KIND_DNS_QUERY {
        if payload_len == 0 || payload_len > MAX_DNS_PAYLOAD {
            return None;
        }
        let payload = buf.get(RECORD_HEADER_LEN..RECORD_HEADER_LEN + payload_len)?;
        let dns_name = dns::parse_query_name(payload)?;
        return Some(KernelRecord::DnsQuery {
            pid,
            dns_name,
            comm,
        });
    }

    let protocol = match protocol_byte {
        PROTO_TCP => DProtocol::Tcp,
        PROTO_UDP => DProtocol::Udp,
        _ => return None,
    };
    let dest_ip = match ip_version {
        0 => IpAddr::V4(Ipv4Addr::new(buf[16], buf[17], buf[18], buf[19])),
        1 => {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&buf[16..32]);
            IpAddr::V6(Ipv6Addr::from(octets))
        }
        _ => return None,
    };
    match kind {
        KIND_CONNECT => Some(KernelRecord::Connect {
            pid,
            protocol,
            dest_ip,
            dest_port: port,
            comm,
        }),
        KIND_SEND => Some(KernelRecord::Send {
            pid,
            protocol,
            dest_ip,
            dest_port: port,
            bytes,
            comm,
        }),
        _ => None,
    }
}

fn parse_comm(raw: &[u8]) -> String {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_record(
        kind: u8,
        protocol: u8,
        ip_version: u8,
        pid: u32,
        bytes: u64,
        addr: [u8; 16],
        port: u16,
        comm: &[u8],
        payload: &[u8],
    ) -> Vec<u8> {
        let mut buf = vec![0u8; RECORD_HEADER_LEN];
        buf[0] = kind;
        buf[1] = protocol;
        buf[2] = ip_version;
        buf[4..8].copy_from_slice(&pid.to_le_bytes());
        buf[8..16].copy_from_slice(&bytes.to_le_bytes());
        buf[16..32].copy_from_slice(&addr);
        buf[32..34].copy_from_slice(&port.to_le_bytes());
        buf[34..36].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        let n = comm.len().min(16);
        buf[36..36 + n].copy_from_slice(&comm[..n]);
        buf.extend_from_slice(payload);
        buf
    }

    fn v4_addr(ip: [u8; 4]) -> [u8; 16] {
        let mut addr = [0u8; 16];
        addr[..4].copy_from_slice(&ip);
        addr
    }

    fn dns_query_payload(name: &str) -> Vec<u8> {
        let mut msg = vec![0u8; 12];
        msg[2] = 0x01;
        msg[5] = 1;
        for label in name.split('.') {
            msg.push(label.len() as u8);
            msg.extend_from_slice(label.as_bytes());
        }
        msg.push(0);
        msg.extend_from_slice(&[0, 1, 0, 1]);
        msg
    }

    #[test]
    fn decodes_ipv4_tcp_send_record() {
        let mut comm = [0u8; 16];
        comm[..4].copy_from_slice(b"curl");
        let buf = build_record(
            KIND_SEND,
            PROTO_TCP,
            0,
            4242,
            1500,
            v4_addr([93, 184, 216, 34]),
            443,
            &comm,
            &[],
        );
        assert_eq!(
            decode_record(&buf),
            Some(KernelRecord::Send {
                pid: 4242,
                protocol: DProtocol::Tcp,
                dest_ip: "93.184.216.34".parse().unwrap(),
                dest_port: 443,
                bytes: 1500,
                comm: "curl".to_string(),
            })
        );
    }

    #[test]
    fn decodes_ipv6_udp_send_record() {
        let ipv6 = "2001:db8::1".parse::<Ipv6Addr>().unwrap().octets();
        let buf = build_record(
            KIND_SEND,
            PROTO_UDP,
            1,
            77,
            512,
            ipv6,
            53,
            b"dig",
            &[],
        );
        assert_eq!(
            decode_record(&buf),
            Some(KernelRecord::Send {
                pid: 77,
                protocol: DProtocol::Udp,
                dest_ip: "2001:db8::1".parse().unwrap(),
                dest_port: 53,
                bytes: 512,
                comm: "dig".to_string(),
            })
        );
    }

    #[test]
    fn decodes_connect_record_with_zero_bytes() {
        let buf = build_record(
            KIND_CONNECT,
            PROTO_TCP,
            0,
            9,
            0,
            v4_addr([10, 1, 2, 3]),
            443,
            b"nc",
            &[],
        );
        match decode_record(&buf) {
            Some(KernelRecord::Connect { pid, dest_port, comm, .. }) => {
                assert_eq!(pid, 9);
                assert_eq!(dest_port, 443);
                assert_eq!(comm, "nc");
            }
            other => panic!("expected Connect, got {other:?}"),
        }
    }

    #[test]
    fn decodes_dns_query_record_and_ignores_invalid_dns_payload() {
        let payload = dns_query_payload("Example.com");
        let buf = build_record(KIND_DNS_QUERY, PROTO_UDP, 0, 31, 0, [0u8; 16], 53, b"firefox", &payload);
        assert_eq!(
            decode_record(&buf),
            Some(KernelRecord::DnsQuery {
                pid: 31,
                dns_name: "example.com".to_string(),
                comm: "firefox".to_string(),
            })
        );
        // Compressed name payload -> ignored.
        let mut bad = vec![0u8; 12];
        bad[5] = 1;
        bad.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1]);
        let buf = build_record(KIND_DNS_QUERY, PROTO_UDP, 0, 31, 0, [0u8; 16], 53, b"firefox", &bad);
        assert_eq!(decode_record(&buf), None);
        // Zero payload length -> ignored.
        let buf = build_record(KIND_DNS_QUERY, PROTO_UDP, 0, 31, 0, [0u8; 16], 53, b"firefox", &[]);
        assert_eq!(decode_record(&buf), None);
    }

    #[test]
    fn rejects_truncated_header_and_truncated_dns_payload() {
        let full = build_record(KIND_SEND, PROTO_TCP, 0, 1, 2, v4_addr([1, 2, 3, 4]), 80, b"a", &[]);
        for len in 0..RECORD_HEADER_LEN {
            assert_eq!(decode_record(&full[..len]), None);
        }
        let payload = dns_query_payload("example.com");
        let mut truncated = build_record(KIND_DNS_QUERY, PROTO_UDP, 0, 1, 0, [0u8; 16], 53, b"a", &payload);
        truncated.truncate(RECORD_HEADER_LEN + payload.len() - 1);
        assert_eq!(decode_record(&truncated), None);
    }

    #[test]
    fn rejects_unknown_kind_protocol_and_ip_version() {
        let base = build_record(KIND_SEND, PROTO_TCP, 0, 1, 10, v4_addr([1, 2, 3, 4]), 80, b"a", &[]);
        let mut unknown_kind = base.clone();
        unknown_kind[0] = 9;
        assert_eq!(decode_record(&unknown_kind), None);

        let mut unknown_proto = base.clone();
        unknown_proto[1] = 7;
        assert_eq!(decode_record(&unknown_proto), None);

        let mut unknown_ip = base.clone();
        unknown_ip[2] = 2;
        assert_eq!(decode_record(&unknown_ip), None);
    }

    #[test]
    fn trims_comm_at_nul_and_handles_empty_or_non_utf8() {
        let mut comm = [0u8; 16];
        comm[..6].copy_from_slice(b"chrome");
        comm[6] = 0;
        comm[7] = b'X';
        let buf = build_record(KIND_SEND, PROTO_TCP, 0, 5, 10, v4_addr([1, 2, 3, 4]), 443, &comm, &[]);
        match decode_record(&buf) {
            Some(KernelRecord::Send { comm, .. }) => assert_eq!(comm, "chrome"),
            other => panic!("expected Send, got {other:?}"),
        }

        let buf = build_record(KIND_SEND, PROTO_TCP, 0, 5, 10, v4_addr([1, 2, 3, 4]), 443, &[0u8; 16], &[]);
        match decode_record(&buf) {
            Some(KernelRecord::Send { comm, .. }) => assert_eq!(comm, ""),
            other => panic!("expected Send, got {other:?}"),
        }

        let buf = build_record(KIND_SEND, PROTO_TCP, 0, 5, 10, v4_addr([1, 2, 3, 4]), 443, &[0xff, 0xfe, b'a'], &[]);
        match decode_record(&buf) {
            Some(KernelRecord::Send { comm, .. }) => assert!(comm.contains('a')),
            other => panic!("expected Send, got {other:?}"),
        }
    }
}
