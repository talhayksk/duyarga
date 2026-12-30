//! Linux eBPF loader: BTF check, `aya` object load, kprobe attachment, ring
//! buffer drain thread and `RawEvent` sink (architecture §6.6).
//!
//! ⚠ This module compiles only on `target_os = "linux"` and could not be
//! executed on the Windows development machine: loading the object, attaching
//! kprobes and reading the ring buffer require Linux + root + BTF. The pure
//! decoding/aggregation logic it calls is unit tested on every platform.

use crate::ebpf_programs;
use crate::flows::{build_raw_event, DnsCache, FlowKey, FlowTable};
use crate::logic;
use crate::ring::{decode_record, KernelRecord};
use aya::maps::{MapData, RingBuf};
use aya::programs::KProbe;
use aya::Ebpf;
use duyarga_d_agent::capture::{CaptureError, RawEvent};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Architecture §6.6: user-space flush cadence for the eBPF ring buffer.
const FLUSH_INTERVAL: Duration = Duration::from_millis(250);
const EXE_CACHE_LIMIT: usize = 1024;

/// A running capture: the loaded `Ebpf` keeps programs/maps alive while the
/// reader thread drains the `EVENTS` ring buffer.
pub struct RunningCapture {
    ebpf: Option<Ebpf>,
    thread: Option<JoinHandle<()>>,
    stop_flag: Arc<AtomicBool>,
}

impl RunningCapture {
    /// Stops the reader thread and unloads the eBPF programs (detaching all
    /// kprobes). Idempotent.
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        // Dropping the Ebpf handle detaches links and unloads programs/maps.
        self.ebpf.take();
    }
}

impl Drop for RunningCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Loads the eBPF object, attaches the kprobes and starts the ring-buffer
/// reader thread. `sink` is called from that thread for every recordable flow.
pub fn start_loader(
    sink: Box<dyn Fn(RawEvent) + Send + Sync>,
    stop: Arc<AtomicBool>,
) -> Result<RunningCapture, CaptureError> {
    // Kernel BTF is required for CO-RE relocation of the object.
    aya::Btf::from_sys_fs().map_err(|e| {
        CaptureError::UnsupportedKernel(format!(
            "kernel BTF (/sys/kernel/btf/vmlinux) is not available: {e}"
        ))
    })?;

    let object_path = logic::choose_object_path(
        std::env::var_os("DUYARGA_EBPF_OBJECT").map(PathBuf::from),
        std::env::current_exe().ok(),
        &|path| path.exists(),
    )
    .ok_or_else(|| {
        CaptureError::BackendUnavailable(format!(
            "eBPF object '{}' was not found (set DUYARGA_EBPF_OBJECT or install it beside the service binary)",
            logic::OBJECT_FILE_NAME
        ))
    })?;
    let bytes = std::fs::read(&object_path)
        .map_err(|e| CaptureError::Io(format!("read eBPF object {}: {e}", object_path.display())))?;
    let mut ebpf = Ebpf::load(&bytes)
        .map_err(|e| CaptureError::Io(format!("load eBPF object {}: {e}", object_path.display())))?;

    for (program_name, symbol) in ebpf_programs::PROBE_PROGRAMS {
        let program: &mut KProbe = ebpf
            .program_mut(program_name)
            .ok_or_else(|| {
                CaptureError::Io(format!(
                    "eBPF program '{program_name}' is missing from {}",
                    object_path.display()
                ))
            })?
            .try_into()
            .map_err(|e| {
                CaptureError::Io(format!("eBPF program '{program_name}' is not a kprobe: {e}"))
            })?;
        program
            .load()
            .map_err(|e| CaptureError::Io(format!("load eBPF program '{program_name}': {e}")))?;
        program.attach(*symbol, 0).map_err(|e| {
            CaptureError::Io(format!(
                "attach eBPF program '{program_name}' to '{symbol}': {e}"
            ))
        })?;
    }

    let map = ebpf.take_map(ebpf_programs::EVENTS_MAP).ok_or_else(|| {
        CaptureError::Io(format!(
            "eBPF ring-buffer map '{}' is missing from {}",
            ebpf_programs::EVENTS_MAP,
            object_path.display()
        ))
    })?;
    let mut ring = RingBuf::try_from(map).map_err(|e| {
        CaptureError::Io(format!(
            "eBPF ring-buffer map '{}': {e}",
            ebpf_programs::EVENTS_MAP
        ))
    })?;

    let inner_stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&inner_stop);
    let thread = std::thread::Builder::new()
        .name("duyarga-ebpf-ring".to_string())
        .spawn(move || {
            let mut flows = FlowTable::new();
            let mut dns_cache = DnsCache::default_ttl();
            let mut exe_cache: HashMap<u32, Option<String>> = HashMap::new();
            while !stop.load(Ordering::Relaxed) && !thread_stop.load(Ordering::Relaxed) {
                let now_ms = now_unix_ms();
                drain_ring(&mut ring, &mut flows, &mut dns_cache, now_ms);
                flush_flows(&mut flows, &mut dns_cache, &mut exe_cache, &sink, now_ms);
                std::thread::sleep(FLUSH_INTERVAL);
            }
            let now_ms = now_unix_ms();
            drain_ring(&mut ring, &mut flows, &mut dns_cache, now_ms);
            flush_flows(&mut flows, &mut dns_cache, &mut exe_cache, &sink, now_ms);
        })
        .map_err(|e| CaptureError::Io(format!("spawn eBPF ring reader thread: {e}")))?;

    Ok(RunningCapture {
        ebpf: Some(ebpf),
        thread: Some(thread),
        stop_flag: inner_stop,
    })
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn drain_ring(
    ring: &mut RingBuf<MapData>,
    flows: &mut FlowTable,
    dns_cache: &mut DnsCache,
    now_ms: u64,
) {
    while let Some(item) = ring.next() {
        let Some(record) = decode_record(&item) else {
            continue;
        };
        match record {
            KernelRecord::Connect {
                pid,
                protocol,
                dest_ip,
                dest_port,
                comm,
            } => {
                flows.observe_connect(
                    FlowKey {
                        pid,
                        dest_ip,
                        dest_port,
                        protocol,
                    },
                    &comm,
                    now_ms,
                );
            }
            KernelRecord::Send {
                pid,
                protocol,
                dest_ip,
                dest_port,
                bytes,
                comm,
            } => {
                flows.observe_send(
                    FlowKey {
                        pid,
                        dest_ip,
                        dest_port,
                        protocol,
                    },
                    &comm,
                    bytes,
                    now_ms,
                );
            }
            KernelRecord::DnsQuery { pid, dns_name, .. } => {
                dns_cache.insert_query(pid, &dns_name, now_ms);
            }
        }
    }
}

fn flush_flows(
    flows: &mut FlowTable,
    dns_cache: &mut DnsCache,
    exe_cache: &mut HashMap<u32, Option<String>>,
    sink: &(dyn Fn(RawEvent) + Send + Sync),
    now_ms: u64,
) {
    dns_cache.purge_expired(now_ms);
    for flow in flows.drain_recordable() {
        // DNS resolver flows themselves are not mapped to the queried name.
        let host = if flow.key.dest_port == 53 {
            None
        } else {
            dns_cache.resolve_or_lookup(flow.key.pid, flow.key.dest_ip, now_ms)
        };
        let exe = resolve_exe_cached(flow.key.pid, exe_cache);
        if let Some(event) = build_raw_event(&flow, host, exe.as_deref(), now_ms as i64) {
            sink(event);
        }
    }
}

fn resolve_exe_cached(pid: u32, cache: &mut HashMap<u32, Option<String>>) -> Option<String> {
    if let Some(cached) = cache.get(&pid) {
        return cached.clone();
    }
    if cache.len() >= EXE_CACHE_LIMIT {
        cache.clear();
    }
    let path = std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .map(|p| p.to_string_lossy().to_string());
    cache.insert(pid, path.clone());
    path
}
