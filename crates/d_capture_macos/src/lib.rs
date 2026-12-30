//! macOS Network Extension capture backend for module D (architecture §6.6,
//! §13.5). The Swift system extension (`platform/macos/duyarga-ne/`)
//! implements `NEFilterDataProvider` in allow-all mode (no blocking, no DNS
//! proxy, no TLS interception, no payload visibility) and reports closed-flow
//! metadata over an app-group Unix domain socket. `logic` maps those records
//! to `RawEvent`; `backend` implements `CaptureBackend`.
//!
//! No listening port is opened and no network client crate is linked.

#![forbid(unsafe_code)]

pub mod backend;
pub mod logic;

pub use backend::MacosNeBackend;

/// Returns the macOS Network Extension capture backend.
pub fn backend(agent_version: &str) -> Box<dyn CaptureBackend> {
    Box::new(MacosNeBackend::new(agent_version))
}

use duyarga_d_agent::capture::CaptureBackend;

#[cfg(test)]
mod tests {
    use super::*;
    use duyarga_contract::d_event::DCaptureBackend;
    use duyarga_d_agent::capture::{CaptureError, RawEvent};
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    #[test]
    fn backend_reports_the_macos_ne_filter_backend_and_stop_is_safe() {
        let mut b = backend("0.1.0");
        assert_eq!(b.capture_backend(), DCaptureBackend::MacosNeFilter);
        match b.probe() {
            Ok(()) => {}
            Err(CaptureError::BackendUnavailable(_)) | Err(CaptureError::PermissionRequired(_)) => {}
            other => panic!("unexpected probe result: {other:?}"),
        }
        b.stop();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn off_macos_backend_is_unavailable_and_start_fails() {
        let mut b = backend("0.1.0");
        assert_eq!(b.capture_backend(), DCaptureBackend::MacosNeFilter);
        match b.probe() {
            Err(CaptureError::BackendUnavailable(msg)) => {
                assert!(msg.contains("only available on macOS"), "message: {msg}");
                assert!(msg.contains("0.1.0"), "message: {msg}");
            }
            other => panic!("expected BackendUnavailable, got {other:?}"),
        }
        let sink: Box<dyn Fn(RawEvent) + Send + Sync> = Box::new(|_| {});
        let stop = Arc::new(AtomicBool::new(false));
        assert!(matches!(
            b.start(sink, stop),
            Err(CaptureError::BackendUnavailable(_))
        ));
        b.stop();
    }
}
