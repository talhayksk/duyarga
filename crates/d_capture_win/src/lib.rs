//! Windows ETW capture backend for module D (architecture §6.6, §13.5).
//!
//! Real-time ETW session over `Microsoft-Windows-Kernel-Network` (TCP/IPv4
//! send 10, TCP/IPv6 send 26, UDP/IPv4 send 42, UDP/IPv6 send 58) and
//! `Microsoft-Windows-DNS-Client` (query/response name resolution). Process
//! identity comes from `QueryFullProcessImageNameW` (+ creation time against
//! PID reuse) and the Authenticode signer name from `WinVerifyTrust`.
//!
//! Packet/send payload parsing is pure and unit-tested in `parse`; the unsafe
//! Win32/ETW session code lives in `etw` (allowed only in this crate). The
//! live session needs an elevated (administrator/SYSTEM) process and is not
//! exercised by automated tests; `probe()` reports `PermissionRequired` when
//! the current token is not elevated.

pub mod parse;

#[cfg(windows)]
mod etw;

use duyarga_d_agent::capture::CaptureBackend;

#[cfg(not(windows))]
use duyarga_d_agent::capture::{CaptureError, RawEvent};
#[cfg(not(windows))]
use duyarga_contract::d_event::DCaptureBackend;
#[cfg(not(windows))]
use std::sync::atomic::AtomicBool;
#[cfg(not(windows))]
use std::sync::Arc;

#[cfg(not(windows))]
struct UnsupportedBackend;

#[cfg(not(windows))]
impl CaptureBackend for UnsupportedBackend {
    fn capture_backend(&self) -> DCaptureBackend {
        DCaptureBackend::WinEtwKernelNetwork
    }

    fn probe(&self) -> Result<(), CaptureError> {
        Err(CaptureError::BackendUnavailable(
            "the Windows ETW capture backend only runs on Windows".to_string(),
        ))
    }

    fn start(
        &mut self,
        _sink: Box<dyn Fn(RawEvent) + Send + Sync>,
        _stop: Arc<AtomicBool>,
    ) -> Result<(), CaptureError> {
        self.probe()
    }

    fn stop(&mut self) {}
}

/// Returns the Windows ETW capture backend.
pub fn backend(agent_version: &str) -> Box<dyn CaptureBackend> {
    #[cfg(windows)]
    {
        Box::new(etw::EtwBackend::new(agent_version))
    }
    #[cfg(not(windows))]
    {
        let _ = agent_version;
        Box::new(UnsupportedBackend)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duyarga_contract::d_event::DCaptureBackend;
    #[cfg(not(windows))]
    use duyarga_d_agent::capture::CaptureError;

    #[test]
    fn backend_reports_the_etw_capture_backend() {
        let mut b = backend("0.1.0");
        assert_eq!(b.capture_backend(), DCaptureBackend::WinEtwKernelNetwork);
        // On Windows the probe either finds an elevated token (Ok) or reports
        // PermissionRequired; on other platforms it is BackendUnavailable.
        match b.probe() {
            Ok(()) => {}
            #[cfg(windows)]
            Err(duyarga_d_agent::capture::CaptureError::PermissionRequired(msg)) => {
                let lower = msg.to_lowercase();
                assert!(lower.contains("elevat") || lower.contains("administrator"), "{msg}");
            }
            #[cfg(not(windows))]
            Err(CaptureError::BackendUnavailable(_)) => {}
            other => panic!("unexpected probe result: {other:?}"),
        }
        b.stop();
    }
}
