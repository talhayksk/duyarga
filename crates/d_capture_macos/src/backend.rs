//! macOS Network Extension capture backend (`DCaptureBackend::MacosNeFilter`).
//!
//! The Swift system extension (`platform/macos/duyarga-ne/`) implements
//! `NEFilterDataProvider` in allow-all mode: every flow is allowed, no
//! payload is read, no DNS proxy and no TLS interception exist. When a flow
//! closes the provider writes one NDJSON record to the app-group Unix domain
//! socket (`duyarga-ne.sock`); this backend connects to that local socket,
//! maps each record through `logic::decode_line` and forwards `RawEvent`s to
//! the service sink.
//!
//! No listening port is opened here and no HTTP client is linked. On every
//! non-macOS build `probe`/`start` report `BackendUnavailable` so the crate
//! compiles and its pure logic is tested on Windows.

use crate::logic::ne_socket_path;
use duyarga_contract::d_event::DCaptureBackend;
use duyarga_d_agent::capture::{CaptureBackend, CaptureError, RawEvent};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Environment override for the app-group socket path (tests, development).
pub const NE_SOCKET_ENV: &str = "DUYARGA_NE_SOCKET";

pub struct MacosNeBackend {
    agent_version: String,
    stop: Arc<AtomicBool>,
    running: bool,
    #[cfg(target_os = "macos")]
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MacosNeBackend {
    pub fn new(agent_version: &str) -> Self {
        Self {
            agent_version: agent_version.to_string(),
            stop: Arc::new(AtomicBool::new(false)),
            running: false,
            #[cfg(target_os = "macos")]
            handle: None,
        }
    }

    /// Resolves the app-group socket path from the process environment.
    pub fn resolved_socket_path() -> Option<PathBuf> {
        let home = std::env::var("HOME").ok();
        let override_path = std::env::var(NE_SOCKET_ENV).ok();
        ne_socket_path(home.as_deref(), override_path.as_deref())
    }

    fn unavailable(&self) -> CaptureError {
        CaptureError::BackendUnavailable(format!(
            "macOS Network Extension capture backend is only available on macOS (agent {})",
            self.agent_version
        ))
    }
}

impl CaptureBackend for MacosNeBackend {
    fn capture_backend(&self) -> DCaptureBackend {
        DCaptureBackend::MacosNeFilter
    }

    fn probe(&self) -> Result<(), CaptureError> {
        #[cfg(target_os = "macos")]
        {
            let socket = Self::resolved_socket_path().ok_or_else(|| {
                CaptureError::PermissionRequired(format!(
                    "macOS Network Extension socket path cannot be resolved (agent {})",
                    self.agent_version
                ))
            })?;
            crate::logic::probe_from_socket_state(socket.exists()).map_err(|err| match err {
                CaptureError::PermissionRequired(message) => CaptureError::PermissionRequired(format!(
                    "{message} (agent {})",
                    self.agent_version
                )),
                other => other,
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(self.unavailable())
        }
    }

    fn start(
        &mut self,
        sink: Box<dyn Fn(RawEvent) + Send + Sync>,
        stop: Arc<AtomicBool>,
    ) -> Result<(), CaptureError> {
        if self.running {
            return Err(CaptureError::Io(
                "macOS Network Extension capture is already running".to_string(),
            ));
        }
        self.probe()?;
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (sink, stop);
            Err(self.unavailable())
        }
        #[cfg(target_os = "macos")]
        {
            use crate::logic::{decode_line, BoundedLineReader, LineChunk, NE_MAX_LINE_BYTES};
            use std::io::Read;
            use std::os::unix::net::UnixStream;
            use std::time::Duration;

            let socket = Self::resolved_socket_path().ok_or_else(|| {
                CaptureError::PermissionRequired(
                    "macOS Network Extension socket path cannot be resolved".to_string(),
                )
            })?;
            let stream = UnixStream::connect(&socket).map_err(|err| {
                CaptureError::PermissionRequired(format!(
                    "cannot connect to the Network Extension socket {}: {err}",
                    socket.display()
                ))
            })?;
            // S3-03: bounded read timeout + bounded line reader (max 256 KiB per
            // line, buffer capped; an oversized or slow line cannot exhaust root
            // service memory).
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .map_err(|err| CaptureError::Io(format!("set socket read timeout: {err}")))?;
            let reader = stream
                .try_clone()
                .map_err(|err| CaptureError::Io(format!("clone NE socket: {err}")))?;
            self.stop.store(false, Ordering::SeqCst);
            let own_stop = Arc::clone(&self.stop);
            let handle = std::thread::Builder::new()
                .name("duyarga-ne-reader".to_string())
                .spawn(move || {
                    let mut reader = reader;
                    let mut bounded = BoundedLineReader::new(NE_MAX_LINE_BYTES);
                    let mut chunk = [0u8; 8192];
                    loop {
                        if own_stop.load(Ordering::SeqCst) || stop.load(Ordering::SeqCst) {
                            break;
                        }
                        match reader.read(&mut chunk) {
                            Ok(0) => break,
                            Ok(n) => {
                                for item in bounded.push(&chunk[..n]) {
                                    match item {
                                        LineChunk::Line(line) => match decode_line(&line) {
                                            Ok(Some(event)) => sink(event),
                                            Ok(None) => {}
                                            Err(_) => {
                                                // Malformed record: dropped, never logged (no content in logs).
                                            }
                                        },
                                        LineChunk::Oversize { .. } => {
                                            // Oversized line discarded by the bounded reader.
                                        }
                                    }
                                }
                            }
                            Err(err)
                                if matches!(
                                    err.kind(),
                                    std::io::ErrorKind::WouldBlock
                                        | std::io::ErrorKind::TimedOut
                                        | std::io::ErrorKind::Interrupted
                                ) =>
                            {
                                continue;
                            }
                            Err(_) => break,
                        }
                    }
                })
                .map_err(|err| CaptureError::Io(format!("spawn NE reader thread: {err}")))?;
            self.running = true;
            self.handle = Some(handle);
            Ok(())
        }
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(target_os = "macos")]
        {
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
        self.running = false;
    }
}

impl Drop for MacosNeBackend {
    fn drop(&mut self) {
        self.stop();
    }
}
