//! NDJSON client for the core `app_ipc` endpoint (architecture 13.4):
//! Windows named pipe `\\.\pipe\duyarga-app-ipc` or Unix
//! `{data_dir}/app_ipc.sock`. The token is read from `{data_dir}/d_ipc_token`
//! on every connection; the first line is the `auth` message that also carries
//! the browser `hello` declaration. A background reader thread turns core lines
//! into [`CoreEvent`]s so the host loop can wait with a timeout and still stay
//! responsive.

use duyarga_contract::d_ipc::{
    AppIpcAck, AppIpcAuth, AppIpcConfig, DMsgAuth, D_APP_IPC_PIPE_NAME, D_IPC_MAX_LINE_BYTES,
    D_IPC_PROTOCOL_VERSION, D_IPC_TOKEN_FILE,
};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

/// How long the host waits for the core `config` right after `auth`.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the host waits for the core `ack` of one `page_submit`.
pub const ACK_TIMEOUT: Duration = Duration::from_secs(10);

/// One parsed core -> host line.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreEvent {
    Config(AppIpcConfig),
    Ack(AppIpcAck),
    /// The core closed the connection or the stream failed.
    Closed,
}

/// One open `app_ipc` connection (line based).
pub trait CoreSession: Send {
    fn send_line(&mut self, line: &str) -> Result<(), String>;
    /// Next event; `None` when `timeout` elapsed without a line.
    fn next_event(&mut self, timeout: Duration) -> Option<CoreEvent>;
}

/// Creates a new `app_ipc` connection (injectable for tests).
pub trait CoreConnector: Send + Sync {
    fn connect(&self, data_dir: &Path) -> Result<Box<dyn CoreSession>, String>;
}

/// Reads `{data_dir}/d_ipc_token` (64 hex chars, newline tolerated).
pub fn read_ipc_token(data_dir: &Path) -> Result<String, String> {
    let path = data_dir.join(D_IPC_TOKEN_FILE);
    // S3-03: never follow a symbolic link / reparse point planted at the token path.
    let meta = std::fs::symlink_metadata(&path)
        .map_err(|e| format!("cannot read app IPC token file {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err("app IPC token path is a symbolic link or not a regular file".to_string());
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "cannot read app IPC token file {}: {e}",
            path.display()
        )
    })?;
    let token = raw.trim().to_string();
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("app IPC token file does not hold a 64-character hex token".to_string());
    }
    Ok(token)
}

/// Transport endpoint of the core `app_ipc` listener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppIpcEndpoint {
    /// Platform default: named pipe on Windows, `{data_dir}/app_ipc.sock` on Unix.
    Default,
    /// Named pipe name (Windows); used by tests with a unique name.
    Pipe(String),
    /// Unix socket path; used by tests with a private path.
    Socket(PathBuf),
}

/// Production connector to the core `app_ipc` endpoint.
pub struct AppIpcConnector {
    endpoint: AppIpcEndpoint,
}

impl AppIpcConnector {
    pub fn production() -> Self {
        Self {
            endpoint: AppIpcEndpoint::Default,
        }
    }

    pub fn with_pipe(pipe_name: impl Into<String>) -> Self {
        Self {
            endpoint: AppIpcEndpoint::Pipe(pipe_name.into()),
        }
    }

    pub fn with_socket(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            endpoint: AppIpcEndpoint::Socket(socket_path.into()),
        }
    }
}

impl CoreConnector for AppIpcConnector {
    fn connect(&self, data_dir: &Path) -> Result<Box<dyn CoreSession>, String> {
        let (reader, writer) = open_stream(&self.endpoint, data_dir)?;
        Ok(Box::new(StreamSession::start(reader, writer)))
    }
}

#[cfg(windows)]
fn open_stream(
    endpoint: &AppIpcEndpoint,
    _data_dir: &Path,
) -> Result<(Box<dyn Read + Send>, Box<dyn Write + Send>), String> {
    let pipe_name = match endpoint {
        AppIpcEndpoint::Pipe(name) => name.clone(),
        AppIpcEndpoint::Default => D_APP_IPC_PIPE_NAME.to_string(),
        AppIpcEndpoint::Socket(_) => {
            return Err("a Unix socket endpoint is not supported on Windows".to_string())
        }
    };
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&pipe_name)
        .map_err(|e| format!("core app_ipc pipe is not available: {e}"))?;
    // S3-02: verify the pipe server is the core application binary before the
    // host sends the shared token; a squatter on the pipe name gets nothing.
    let expected = expected_core_images();
    duyarga_d_agent::ipc::transport_windows::verify_pipe_server(&file, &expected).map_err(
        |e| format!("core app_ipc pipe server verification failed: {e}"),
    )?;
    let reader = file
        .try_clone()
        .map_err(|e| format!("cannot clone core app_ipc handle: {e}"))?;
    Ok((Box::new(reader), Box::new(file)))
}

/// Images allowed to serve the core `app_ipc` pipe (S3-02): the core
/// application `duyarga.exe` installed next to the host, plus (debug builds
/// only) the current process image for in-process test servers.
#[cfg(windows)]
fn expected_core_images() -> Vec<PathBuf> {
    let mut expected = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            expected.push(dir.join("duyarga.exe"));
        }
        if cfg!(debug_assertions) {
            expected.push(exe);
        }
    }
    expected
}

#[cfg(unix)]
fn open_stream(
    endpoint: &AppIpcEndpoint,
    data_dir: &Path,
) -> Result<(Box<dyn Read + Send>, Box<dyn Write + Send>), String> {
    use duyarga_contract::d_ipc::D_APP_IPC_SOCKET_FILE;
    use std::os::unix::net::UnixStream;
    let path = match endpoint {
        AppIpcEndpoint::Socket(path) => path.clone(),
        AppIpcEndpoint::Default => data_dir.join(D_APP_IPC_SOCKET_FILE),
        AppIpcEndpoint::Pipe(_) => {
            return Err("a named pipe endpoint is not supported on this platform".to_string())
        }
    };
    let stream = UnixStream::connect(&path)
        .map_err(|e| format!("core app_ipc socket {} is not available: {e}", path.display()))?;
    let reader = stream
        .try_clone()
        .map_err(|e| format!("cannot clone core app_ipc socket: {e}"))?;
    Ok((Box::new(reader), Box::new(stream)))
}

#[cfg(not(any(windows, unix)))]
fn open_stream(
    _endpoint: &AppIpcEndpoint,
    _data_dir: &Path,
) -> Result<(Box<dyn Read + Send>, Box<dyn Write + Send>), String> {
    Err("core app_ipc is not supported on this platform".to_string())
}

/// Client session over a blocking pipe / socket stream.
///
/// Windows note: synchronous reads and writes on duplicated handles of the
/// same pipe share one file object, so a pending blocking read blocks a
/// concurrent write. The session therefore reads on demand: a reader thread
/// only issues a read after `next_event` asks for the next line, and the
/// caller never writes while a read is pending. A timed-out read marks the
/// session broken and the connection is dropped (the host then falls back to
/// the spool).
struct StreamSession {
    writer: Box<dyn Write + Send>,
    line_request: mpsc::Sender<()>,
    line_response: Receiver<Result<String, String>>,
    broken: bool,
}

impl StreamSession {
    fn start(reader: Box<dyn Read + Send>, writer: Box<dyn Write + Send>) -> Self {
        let (line_request, request_rx) = mpsc::channel::<()>();
        let (response_tx, line_response) = mpsc::channel::<Result<String, String>>();
        let spawn = std::thread::Builder::new()
            .name("duyarga-nm-core-reader".to_string())
            .spawn(move || {
                let mut buffer = BufReader::new(reader);
                while request_rx.recv().is_ok() {
                    let result = match read_core_line(&mut buffer) {
                        Ok(Some(line)) => Ok(line),
                        Ok(None) => Err("core app_ipc closed the connection".to_string()),
                        Err(err) => Err(err),
                    };
                    let failed = result.is_err();
                    if response_tx.send(result).is_err() || failed {
                        break;
                    }
                }
            });
        if spawn.is_err() {
            // Without a reader thread the connection is unusable; dropping the
            // sender makes `next_event` report `Closed`.
        }
        Self {
            writer,
            line_request,
            line_response,
            broken: false,
        }
    }

    fn close(&mut self) {
        self.broken = true;
    }
}

impl CoreSession for StreamSession {
    fn send_line(&mut self, line: &str) -> Result<(), String> {
        if self.broken {
            return Err("core app_ipc session is closed".to_string());
        }
        let result = self
            .writer
            .write_all(line.as_bytes())
            .and_then(|_| self.writer.write_all(b"\n"))
            .and_then(|_| self.writer.flush());
        if let Err(err) = &result {
            self.close();
            return Err(format!("core app_ipc write failed: {err}"));
        }
        Ok(())
    }

    fn next_event(&mut self, timeout: Duration) -> Option<CoreEvent> {
        if timeout.is_zero() || self.broken {
            return if self.broken { Some(CoreEvent::Closed) } else { None };
        }
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if self.line_request.send(()).is_err() {
                self.close();
                return Some(CoreEvent::Closed);
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            match self.line_response.recv_timeout(remaining) {
                Ok(Ok(line)) => match parse_core_line(&line) {
                    Some(event) => return Some(event),
                    None => {
                        if std::time::Instant::now() >= deadline {
                            self.close();
                            return None;
                        }
                    }
                },
                Ok(Err(_)) => {
                    self.close();
                    return Some(CoreEvent::Closed);
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.close();
                    return None;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.close();
                    return Some(CoreEvent::Closed);
                }
            }
        }
    }
}
fn parse_core_line(line: &str) -> Option<CoreEvent> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    match value.get("type").and_then(|v| v.as_str()) {
        Some("config") => serde_json::from_value::<AppIpcConfig>(value)
            .ok()
            .map(CoreEvent::Config),
        Some("ack") => serde_json::from_value::<AppIpcAck>(value)
            .ok()
            .map(CoreEvent::Ack),
        _ => None,
    }
}

/// Reads one NDJSON line (without the trailing newline) under the 256 KiB line
/// cap; `Ok(None)` on a clean EOF at a line boundary.
fn read_core_line<R: BufRead>(reader: &mut R) -> Result<Option<String>, String> {
    let mut buffer: Vec<u8> = Vec::new();
    loop {
        let (consumed, finished) = {
            let available = reader
                .fill_buf()
                .map_err(|e| format!("core app_ipc read failed: {e}"))?;
            if available.is_empty() {
                if buffer.is_empty() {
                    return Ok(None);
                }
                return Err("core app_ipc closed mid-line".to_string());
            }
            match available.iter().position(|b| *b == b'\n') {
                Some(pos) => {
                    buffer.extend_from_slice(&available[..=pos]);
                    (pos + 1, true)
                }
                None => {
                    buffer.extend_from_slice(available);
                    (available.len(), false)
                }
            }
        };
        reader.consume(consumed);
        if buffer.len() > D_IPC_MAX_LINE_BYTES {
            return Err(format!(
                "core app_ipc line exceeds the {D_IPC_MAX_LINE_BYTES} byte limit"
            ));
        }
        if finished {
            break;
        }
    }
    while buffer
        .last()
        .is_some_and(|b| *b == b'\n' || *b == b'\r')
    {
        buffer.pop();
    }
    String::from_utf8(buffer)
        .map(Some)
        .map_err(|e| format!("core app_ipc line is not UTF-8: {e}"))
}

/// Builds the first `auth` line for one core connection (carries the `hello`
/// declaration: browser, extension id and version).
pub fn auth_line(token: &str, browser: duyarga_contract::d_event::DBrowser, ext_id: &str, ext_version: &str) -> Result<String, String> {
    let auth = AppIpcAuth {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgAuth::Tag,
        token: token.to_string(),
        browser,
        ext_id: ext_id.to_string(),
        ext_version: ext_version.to_string(),
    };
    serde_json::to_string(&auth).map_err(|e| format!("cannot serialize app_ipc auth: {e}"))
}
