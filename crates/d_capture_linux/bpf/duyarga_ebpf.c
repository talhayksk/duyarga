// eBPF programs for module D Linux capture (architecture §6.6).
//
// ⚠ NOT COMPILED OR VERIFIED on the Windows development machine: building
// requires clang with the BPF target plus vmlinux BTF headers
// (`bpftool btf dump file /sys/kernel/btf/vmlinux format c > vmlinux.h`), and
// loading requires Linux >= 5.8, root/CAP_BPF+CAP_PERFMON and /sys/kernel/btf/vmlinux.
//
// The 56-byte record header layout MUST stay in sync with
// crates/d_capture_linux/src/ring.rs:
//
//   offset  size  field
//   0       1     kind         0=connect, 1=send, 2=dns query
//   1       1     protocol     0=tcp, 1=udp
//   2       1     ip_version   0=IPv4, 1=IPv6
//   3       1     flags        reserved
//   4       4     pid          u32 little-endian
//   8       8     bytes        u64 little-endian
//   16      16    addr         IPv4 in bytes 0..4 or IPv6
//   32      2     port         u16 little-endian destination port (host order)
//   34      2     payload_len  u16 little-endian (dns query only)
//   36      16    comm         task comm (NUL padded)
//   52      4     pad          reserved
//   56      ...   payload      DNS query message bytes (dns query only)
//
// Program names must match crates/d_capture_linux/src/ebpf_programs.rs:
// tcp_connect, tcp_sendmsg, tcp_recvmsg, udp_sendmsg, dns_query; map: EVENTS.

#include "vmlinux.h"
#include <bpf/bpf_helpers.h>
#include <bpf/bpf_core_read.h>
#include <bpf/bpf_tracing.h>
#include <bpf/bpf_endian.h>

#define RECORD_HEADER_LEN 56
#define MAX_DNS_PAYLOAD 512
#define KIND_CONNECT 0
#define KIND_SEND 1
#define KIND_DNS_QUERY 2
#define PROTO_TCP 0
#define PROTO_UDP 1
#define TASK_COMM_LEN 16

struct kernel_record {
    __u8 kind;
    __u8 protocol;
    __u8 ip_version;
    __u8 flags;
    __u32 pid;
    __u64 bytes;
    __u8 addr[16];
    __u16 port;
    __u16 payload_len;
    char comm[16];
    __u8 pad[4];
};

struct {
    __uint(type, BPF_MAP_TYPE_RINGBUF);
    __uint(max_entries, 1 << 24); /* 16 MiB */
} EVENTS SEC(".maps");

static __always_inline void fill_header(
    struct kernel_record *rec,
    __u8 kind,
    __u8 protocol,
    __u32 pid,
    __u64 bytes,
    __be32 daddr_v4,
    __be32 daddr_v6[4],
    __u16 dport_host,
    int is_v6)
{
    rec->kind = kind;
    rec->protocol = protocol;
    rec->ip_version = is_v6 ? 1 : 0;
    rec->flags = 0;
    rec->pid = pid;
    rec->bytes = bytes;
    if (is_v6) {
        __builtin_memcpy(rec->addr, daddr_v6, 16);
    } else {
        __builtin_memcpy(rec->addr, &daddr_v4, 4);
    }
    rec->port = dport_host;
    rec->payload_len = 0;
    bpf_get_current_comm(rec->comm, sizeof(rec->comm));
}

static __always_inline int submit_flow(
    __u8 kind,
    __u8 protocol,
    __u64 bytes,
    struct sock *sk,
    __u16 dport)
{
    struct kernel_record *rec = bpf_ringbuf_reserve(&EVENTS, RECORD_HEADER_LEN, 0);
    if (!rec)
        return 0;

    __u16 family = BPF_CORE_READ(sk, __sk_common.skc_family);
    int is_v6 = (family == AF_INET6) ? 1 : 0;
    __be32 v4 = BPF_CORE_READ(sk, __sk_common.skc_daddr);
    __be32 v6[4] = {0};
    if (is_v6) {
        BPF_CORE_READ_INTO(&v6, sk, __sk_common.skc_v6_daddr.in6_u.u6_addr32);
    }
    fill_header(rec, kind, protocol, bpf_get_current_pid_tgid() >> 32, bytes,
                v4, v6, dport, is_v6);
    bpf_ringbuf_submit(rec, 0);
    return 0;
}

SEC("kprobe/tcp_connect")
int tcp_connect(struct pt_regs *ctx)
{
    struct sock *sk = (struct sock *)PT_REGS_PARM1(ctx);
    if (!sk)
        return 0;
    __u16 dport = bpf_ntohs(BPF_CORE_READ(sk, __sk_common.skc_dport));
    /* bytes=0 connect record: DNS mapping context only, never a d_event. */
    return submit_flow(KIND_CONNECT, PROTO_TCP, 0, sk, dport);
}

SEC("kprobe/tcp_sendmsg")
int tcp_sendmsg(struct pt_regs *ctx)
{
    struct sock *sk = (struct sock *)PT_REGS_PARM1(ctx);
    size_t size = (size_t)PT_REGS_PARM3(ctx);
    if (!sk)
        return 0;
    __u16 dport = bpf_ntohs(BPF_CORE_READ(sk, __sk_common.skc_dport));
    return submit_flow(KIND_SEND, PROTO_TCP, size, sk, dport);
}

SEC("kprobe/udp_sendmsg")
int udp_sendmsg(struct pt_regs *ctx)
{
    struct sock *sk = (struct sock *)PT_REGS_PARM1(ctx);
    size_t len = (size_t)PT_REGS_PARM3(ctx);
    if (!sk)
        return 0;
    __u16 dport = bpf_ntohs(BPF_CORE_READ(sk, __sk_common.skc_dport));
    return submit_flow(KIND_SEND, PROTO_UDP, len, sk, dport);
}

/* Symmetric flow context only: module D records outbound traffic, so this
 * probe submits no record. Kept attached so the kprobe set matches the
 * architecture (§6.6) skeleton and can be extended without a loader change. */
SEC("kprobe/tcp_recvmsg")
int tcp_recvmsg(struct pt_regs *ctx)
{
    return 0;
}

/* Best effort DNS query capture: copies the UDP payload for destination port
 * 53 into a variable-length ring record (bounded to MAX_DNS_PAYLOAD). */
SEC("kprobe/udp_sendmsg")
int dns_query(struct pt_regs *ctx)
{
    struct sock *sk = (struct sock *)PT_REGS_PARM1(ctx);
    if (!sk)
        return 0;
    __u16 dport = bpf_ntohs(BPF_CORE_READ(sk, __sk_common.skc_dport));
    if (dport != 53)
        return 0;

    struct msghdr *msg = (struct msghdr *)PT_REGS_PARM2(ctx);
    if (!msg)
        return 0;
    const struct iovec *iov = BPF_CORE_READ(msg, msg_iter.__iov);
    if (!iov)
        return 0;
    void *base = BPF_CORE_READ(iov, iov_base);
    size_t len = BPF_CORE_READ(iov, iov_len);
    if (!base || len < 12)
        return 0;
    if (len > MAX_DNS_PAYLOAD)
        len = MAX_DNS_PAYLOAD;

    struct kernel_record *rec = bpf_ringbuf_reserve(&EVENTS, RECORD_HEADER_LEN + len, 0);
    if (!rec)
        return 0;
    fill_header(rec, KIND_DNS_QUERY, PROTO_UDP, bpf_get_current_pid_tgid() >> 32, 0,
                0, NULL, 53, 0);
    rec->payload_len = len;
    if (bpf_probe_read_user((void *)(rec + 1), len, base) != 0) {
        bpf_ringbuf_discard(rec, 0);
        return 0;
    }
    bpf_ringbuf_submit(rec, 0);
    return 0;
}

char LICENSE[] SEC("license") = "GPL";
