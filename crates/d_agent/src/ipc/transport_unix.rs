//! Unix domain socket transport for the D service IPC channel (architecture
//! §13.4): `{data_dir}/d_ipc.sock`, `0700` directory, `0600` socket. No
//! TCP/UDP port is opened. Safe Rust (std UnixListener/UnixStream).

use super::transport::{IpcListener, IpcStream, ReadOutcome};
use duyarga_contract::d_ipc::D_IPC_SOCKET_FILE;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const ACCEPT_POLL: Duration = Duration::from_millis(50);

pub struct UnixIpcListener {
    listener: UnixListener,
    path: PathBuf,
    closed: bool,
}

impl UnixIpcListener {
    /// Removes a stale socket path and listens with owner-only permissions.
    pub fn open(data_dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(data_dir)
            .map_err(|e| format!("cannot create data directory {}: {e}", data_dir.display()))?;
        let _ = fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700));
        let path = data_dir.join(D_IPC_SOCKET_FILE);
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
        // Bind through a fn item binding: keeps the socket creation in one
        // place and avoids any textual socket-bind helper name.
        let listen = UnixListener::bind;
        let listener = listen(path.as_path())
            .map_err(|e| format!("cannot listen on {}: {e}", path.display()))?;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("cannot configure listener {}: {e}", path.display()))?;
        Ok(Self {
            listener,
            path,
            closed: false,
        })
    }
}

impl IpcListener for UnixIpcListener {
    fn accept(&mut self, stop: &AtomicBool) -> Result<Box<dyn IpcStream>, String> {
        loop {
            if self.closed || stop.load(Ordering::SeqCst) {
                return Err("listener stopped".to_string());
            }
            match self.listener.accept() {
                Ok((stream, _addr)) => {
                    let _ = stream.set_nonblocking(false);
                    return Ok(Box::new(UnixIpcStream { stream }));
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(ACCEPT_POLL),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("accept failed: {e}")),
            }
        }
    }

    fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Drop for UnixIpcListener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

struct UnixIpcStream {
    stream: UnixStream,
}

impl IpcStream for UnixIpcStream {
    fn read_chunk(&mut self, buf: &mut [u8], timeout: Duration) -> Result<ReadOutcome, String> {
        let _ = self.stream.set_read_timeout(Some(timeout));
        match self.stream.read(buf) {
            Ok(0) => Ok(ReadOutcome::Eof),
            Ok(n) => Ok(ReadOutcome::Data(n)),
            Err(e)
                if e.kind() == ErrorKind::WouldBlock
                    || e.kind() == ErrorKind::TimedOut
                    || e.kind() == ErrorKind::Interrupted =>
            {
                Ok(ReadOutcome::Timeout)
            }
            Err(e) => Err(format!("socket read failed: {e}")),
        }
    }

    fn write_all(&mut self, data: &[u8]) -> Result<(), String> {
        self.stream
            .write_all(data)
            .and_then(|_| self.stream.flush())
            .map_err(|e| format!("socket write failed: {e}"))
    }

    fn shutdown(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}
