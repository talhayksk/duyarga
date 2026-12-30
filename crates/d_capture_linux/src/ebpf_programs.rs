//! Names shared between the userspace loader and the eBPF object
//! (`bpf/duyarga_ebpf.c`). Linux only.

/// Ring-buffer map name declared in `bpf/duyarga_ebpf.c`.
pub const EVENTS_MAP: &str = "EVENTS";

/// `(program name in the ELF, kernel symbol to attach the kprobe to)`.
///
/// The outbound capture records `tcp_connect`, `tcp_sendmsg` and
/// `udp_sendmsg`; `dns_query` reuses the `udp_sendmsg` kprobe to copy port-53
/// query names (best effort). `tcp_recvmsg` is attached for symmetric flow
/// context only and emits no outbound event.
pub const PROBE_PROGRAMS: &[(&str, &str)] = &[
    ("tcp_connect", "tcp_connect"),
    ("tcp_sendmsg", "tcp_sendmsg"),
    ("tcp_recvmsg", "tcp_recvmsg"),
    ("udp_sendmsg", "udp_sendmsg"),
    ("dns_query", "udp_sendmsg"),
];
