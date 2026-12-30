//! Transport abstraction for the D service IPC listener (architecture §13.4).
//!
//! Windows: named pipe `\\.\pipe\duyarga-d-ipc` with the frozen SDDL
//! (`D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)`), see `transport_windows.rs`.
//! Unix: domain socket `{data_dir}/d_ipc.sock` with `0700` dir / `0600` socket,
//! see `transport_unix.rs`. No TCP/UDP port is ever opened.
//!
//! The trait boundary keeps the protocol/framing logic in `ipc/mod.rs`
//! testable with an in-memory stream (unit tests) while production uses the
//! real platform transport.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Result of one read attempt with a timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOutcome {
    /// Bytes were appended to the caller's buffer.
    Data(usize),
    /// No data arrived inside the timeout (the connection stays open).
    Timeout,
    /// The peer closed the connection.
    Eof,
}

/// One accepted connection stream (duplex byte stream).
pub trait IpcStream: Send {
    /// Reads available bytes, waiting at most `timeout`.
    fn read_chunk(&mut self, buf: &mut [u8], timeout: Duration) -> Result<ReadOutcome, String>;
    /// Writes all bytes.
    fn write_all(&mut self, data: &[u8]) -> Result<(), String>;
    /// Tears the connection down (idempotent).
    fn shutdown(&mut self);
}

/// Listener for the IPC channel.
pub trait IpcListener: Send {
    /// Blocks until a client connects; returns an error when the listener is
    /// closed or `stop` becomes true.
    fn accept(&mut self, stop: &AtomicBool) -> Result<Box<dyn IpcStream>, String>;
    /// Releases the OS endpoint (idempotent).
    fn close(&mut self);
}

/// Opens the platform listener for the D service IPC channel.
/// `pipe_name_override` is used by tests to avoid the production pipe name on
/// Windows; on Unix the socket path is always `{data_dir}/d_ipc.sock`.
pub fn open_listener(
    data_dir: &Path,
    pipe_name_override: Option<&str>,
) -> Result<Box<dyn IpcListener>, String> {
    #[cfg(windows)]
    {
        let _ = data_dir;
        let name = pipe_name_override.unwrap_or(duyarga_contract::d_ipc::D_IPC_PIPE_NAME);
        let listener = super::transport_windows::WindowsPipeListener::open(
            name,
            super::transport_windows::D_IPC_PIPE_SDDL,
        )?;
        Ok(Box::new(listener))
    }
    #[cfg(unix)]
    {
        let _ = pipe_name_override;
        let listener = super::transport_unix::UnixIpcListener::open(data_dir)?;
        Ok(Box::new(listener))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (data_dir, pipe_name_override);
        Err("D IPC is not supported on this platform".to_string())
    }
}
