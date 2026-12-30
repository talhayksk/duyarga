//! Platform capture boundary (architecture §13.5, frozen S0 skeleton).
//!
//! Each `d_capture_*` crate implements `CaptureBackend` and exposes
//! `pub fn backend(agent_version: &str) -> Box<dyn CaptureBackend>`. Raw events
//! carry application/target/time/byte metadata only; content is never visible.

use duyarga_contract::d_event::{DBytesQuality, DCaptureBackend, DHostSource, DProtocol};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// One platform capture backend (ETW / Network Extension / eBPF).
pub trait CaptureBackend: Send + 'static {
    fn capture_backend(&self) -> DCaptureBackend;
    /// Checks kernel/permission prerequisites without starting capture.
    fn probe(&self) -> Result<(), CaptureError>;
    fn start(
        &mut self,
        sink: Box<dyn Fn(RawEvent) + Send + Sync>,
        stop: Arc<AtomicBool>,
    ) -> Result<(), CaptureError>;
    fn stop(&mut self);
}

/// Raw captured outbound event before queueing/persistence (`d_events` draft).
#[derive(Debug, Clone, PartialEq)]
pub struct RawEvent {
    pub ts_utc: String,
    pub app_name: String,
    pub app_path: Option<String>,
    pub app_signer: Option<String>,
    pub app_bundle_id: Option<String>,
    pub pid: Option<u32>,
    pub dest_host: Option<String>,
    pub host_source: DHostSource,
    pub sni: Option<String>,
    pub dest_ip: Option<String>,
    pub dest_port: Option<u16>,
    pub protocol: DProtocol,
    pub bytes_out: u64,
    pub bytes_quality: DBytesQuality,
}

/// Typed capture failure mapped to the contract error codes at the service edge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    /// Kernel/platform cannot run the backend (Linux: no BTF / kernel < 5.8).
    UnsupportedKernel(String),
    /// OS permission/extension approval was not granted.
    PermissionRequired(String),
    /// The backend is not available in this build/platform.
    BackendUnavailable(String),
    /// OS API or I/O failure while probing/starting.
    Io(String),
}
