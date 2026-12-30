//! Linux eBPF capture backend for module D (architecture §6.6, §13.5).
//!
//! Pure logic lives in platform-independent, unit-tested modules:
//! - [`dns`]: DNS query-name parsing from UDP port 53 payloads;
//! - [`flows`]: flow byte aggregation, `(pid, ip)` DNS TTL mapping, loopback /
//!   self-process filtering, `bytes_out = 0` connect skipping and `RawEvent`
//!   construction;
//! - [`ring`]: decoding of the fixed-layout eBPF ring-buffer records;
//! - [`logic`]: kernel version / BTF / capability prerequisite checks.
//!
//! The Linux-only `ebpf*.rs` modules hold the `aya` loader, kprobe attachments
//! and the ring-buffer reader thread. On non-Linux hosts the backend compiles
//! and reports `BackendUnavailable` without starting any capture.

#![deny(unsafe_code)]

pub mod dns;
pub mod flows;
pub mod logic;
pub mod ring;

#[cfg(target_os = "linux")]
mod ebpf_loader;
#[cfg(target_os = "linux")]
mod ebpf_programs;

use duyarga_contract::d_event::DCaptureBackend;
use duyarga_d_agent::capture::{CaptureBackend, CaptureError, RawEvent};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Linux eBPF capture backend.
pub struct LinuxEbpfBackend {
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    agent_version: String,
    #[cfg(target_os = "linux")]
    running: Option<ebpf_loader::RunningCapture>,
}

impl LinuxEbpfBackend {
    pub fn new(agent_version: &str) -> Self {
        Self {
            agent_version: agent_version.to_string(),
            #[cfg(target_os = "linux")]
            running: None,
        }
    }
}

impl CaptureBackend for LinuxEbpfBackend {
    fn capture_backend(&self) -> DCaptureBackend {
        DCaptureBackend::LinuxEbpf
    }

    #[cfg(target_os = "linux")]
    fn probe(&self) -> Result<(), CaptureError> {
        let release = std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .map_err(|e| CaptureError::Io(format!("read /proc/sys/kernel/osrelease: {e}")))?;
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let btf_present = std::path::Path::new("/sys/kernel/btf/vmlinux").exists();
        logic::probe_prerequisites(
            release.trim(),
            btf_present,
            logic::is_privileged_status(&status),
        )
    }

    #[cfg(not(target_os = "linux"))]
    fn probe(&self) -> Result<(), CaptureError> {
        Err(CaptureError::BackendUnavailable(format!(
            "Linux eBPF capture backend requires Linux (agent {})",
            self.agent_version
        )))
    }

    fn start(
        &mut self,
        sink: Box<dyn Fn(RawEvent) + Send + Sync>,
        stop: Arc<AtomicBool>,
    ) -> Result<(), CaptureError> {
        #[cfg(target_os = "linux")]
        {
            self.probe()?;
            if self.running.is_some() {
                return Err(CaptureError::Io(
                    "Linux eBPF capture is already running".to_string(),
                ));
            }
            let running = ebpf_loader::start_loader(sink, stop)?;
            self.running = Some(running);
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (sink, stop);
            self.probe()
        }
    }

    fn stop(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(mut running) = self.running.take() {
            running.stop();
        }
    }
}

/// Returns the Linux eBPF capture backend.
pub fn backend(agent_version: &str) -> Box<dyn CaptureBackend> {
    Box::new(LinuxEbpfBackend::new(agent_version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_reports_the_linux_ebpf_backend() {
        let mut b = backend("0.1.0");
        assert_eq!(b.capture_backend(), DCaptureBackend::LinuxEbpf);
        b.stop();
        b.stop();
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn non_linux_backend_reports_backend_unavailable() {
        let mut b = backend("0.1.0");
        match b.probe() {
            Err(CaptureError::BackendUnavailable(msg)) => {
                assert!(msg.contains("requires Linux"), "{msg}");
                assert!(msg.contains("0.1.0"), "{msg}");
            }
            other => panic!("expected BackendUnavailable, got {other:?}"),
        }
        let sink: Box<dyn Fn(RawEvent) + Send + Sync> = Box::new(|_| {});
        let stop = Arc::new(AtomicBool::new(false));
        assert!(matches!(
            b.start(sink, stop),
            Err(CaptureError::BackendUnavailable(_))
        ));
    }
}
