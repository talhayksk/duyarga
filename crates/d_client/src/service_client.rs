//! Real NDJSON client for the D service local IPC (architecture §13.4):
//! Windows named pipe `\\.\pipe\duyarga-d-ipc` or Unix `{data_dir}/d_ipc.sock`,
//! first line `{"v":1,"type":"auth","token":"<64 hex>"}`, one JSON object per
//! line, hard 256 KiB line limit. No TCP/UDP port is ever opened.

use duyarga_contract::d_ipc::{
    DIpcAuth, DIpcAuthOk, DIpcEmptyParams, DIpcError, DIpcEvents, DIpcMethod, DIpcReq, DIpcRes,
    DIpcSetConfigParams, DIpcStartPeriodParams, DIpcStartPeriodResult, DIpcStatusPush,
    DIpcStatusResult, DIpcStopResult, DMsgAuth, DMsgReq, D_IPC_MAX_LINE_BYTES,
    D_IPC_PIPE_NAME, D_IPC_PROTOCOL_VERSION, D_IPC_TOKEN_FILE,
};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceClientErrorKind {
    /// The service is not running / pipe or socket could not be opened.
    Unavailable,
    /// The service rejected the IPC token or closed the connection at auth.
    AuthFailed,
    /// The service answered with an unexpected or malformed message.
    Protocol,
    /// I/O failure while talking to the service.
    Io,
    /// The service did not answer in time.
    Timeout,
    /// The service answered `ok:false` with an error code.
    Remote,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceClientError {
    pub kind: ServiceClientErrorKind,
    pub message: String,
    /// Remote error code (e.g. `D_SERVICE_UNAVAILABLE`) when `kind = Remote`.
    pub code: Option<String>,
}

impl ServiceClientError {
    pub fn new(kind: ServiceClientErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            code: None,
        }
    }

    fn remote(code: String, message: String) -> Self {
        Self {
            kind: ServiceClientErrorKind::Remote,
            message,
            code: Some(code),
        }
    }
}

/// Client side of the frozen D service IPC verbs (D5: `status`, `start_period`,
/// `stop`, `set_config`, `ping` — no delete/purge verbs).
pub trait DServiceClient: Send + Sync {
    fn status(&self) -> Result<DIpcStatusResult, ServiceClientError>;
    fn start_period(
        &self,
        period_id: &str,
        agent_version: &str,
    ) -> Result<DIpcStartPeriodResult, ServiceClientError>;
    fn stop(&self) -> Result<DIpcStopResult, ServiceClientError>;
    fn set_config(
        &self,
        retention_days: u32,
        retention_max_events: u32,
    ) -> Result<(), ServiceClientError>;
    fn ping(&self) -> Result<(), ServiceClientError>;
}

/// Production client: opens a fresh local connection per call and reads the
/// token file on every connection (the core rotates it on each start, D9).
pub struct IpcServiceClient {
    data_dir: PathBuf,
    timeout: Duration,
    /// Windows named-pipe name; the production value is `D_IPC_PIPE_NAME`.
    /// Tests override it to avoid the real service pipe; ignored on Unix
    /// (the socket is always `{data_dir}/d_ipc.sock`).
    pipe_name: String,
}

impl IpcServiceClient {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            timeout: Duration::from_secs(10),
            pipe_name: D_IPC_PIPE_NAME.to_string(),
        }
    }

    pub fn with_timeout(data_dir: impl Into<PathBuf>, timeout: Duration) -> Self {
        Self {
            data_dir: data_dir.into(),
            timeout,
            pipe_name: D_IPC_PIPE_NAME.to_string(),
        }
    }

    /// Client with a non-default Windows pipe name (tests never touch the
    /// production pipe; Unix uses `{data_dir}/d_ipc.sock`).
    pub fn with_pipe_name(
        data_dir: impl Into<PathBuf>,
        pipe_name: impl Into<String>,
        timeout: Duration,
    ) -> Self {
        Self {
            data_dir: data_dir.into(),
            timeout,
            pipe_name: pipe_name.into(),
        }
    }

    fn request(
        &self,
        method: DIpcMethod,
        params: Value,
    ) -> Result<Value, ServiceClientError> {
        let token = read_token(&self.data_dir)?;
        let mut stream = connect_verified(
            &self.data_dir,
            self.timeout,
            &self.pipe_name,
            &expected_service_images(),
        )?;
        let id = uuid::Uuid::now_v7().to_string();
        request_on_stream(&mut stream, &token, &id, method, params)
    }

    /// Opens a long-lived authenticated subscription for server pushes
    /// (`events` / `status`, architecture §13.4). The caller keeps reading
    /// [`IpcPushSubscription::next_push`] until the connection closes.
    pub fn subscribe(&self) -> Result<IpcPushSubscription, ServiceClientError> {
        let token = read_token(&self.data_dir)?;
        let stream = connect_verified(
            &self.data_dir,
            self.timeout,
            &self.pipe_name,
            &expected_service_images(),
        )?;
        subscribe_on_stream(stream, &token)
    }
}

/// Server images the D service pipe is allowed to belong to (S3-02):
/// - the protected installed service binary `%ProgramFiles%\Duyarga\duyarga-d-service.exe`;
/// - debug builds only: the current process image (in-process test servers)
///   and the sibling `duyarga-d-service.exe` of the current executable
///   (`run --foreground` from the build directory during development).
/// A release build trusts only the protected Program Files path.
pub fn expected_service_images() -> Vec<PathBuf> {
    let mut expected: Vec<PathBuf> = Vec::new();
    #[cfg(windows)]
    {
        if let Some(protected) =
            duyarga_d_agent::ipc::transport_windows::protected_service_image()
        {
            expected.push(protected);
        }
    }
    if cfg!(debug_assertions) {
        if let Ok(exe) = std::env::current_exe() {
            expected.push(exe.clone());
            if let Some(dir) = exe.parent() {
                expected.push(dir.join("duyarga-d-service.exe"));
            }
        }
    }
    expected
}

/// One server push frame on the D service IPC subscription.
#[derive(Debug, Clone, PartialEq)]
pub enum DIpcPush {
    Events(DIpcEvents),
    Status(DIpcStatusPush),
}

/// Authenticated push-reading side of a long-lived D service connection.
pub struct IpcPushSubscription {
    reader: BufReader<Box<dyn ReadWrite>>,
}

impl IpcPushSubscription {
    /// Blocks until the next push frame; `Ok(None)` when the service closed
    /// the connection. Malformed frames, unknown message types and lines over
    /// 256 KiB are protocol errors (the caller reconnects).
    pub fn next_push(&mut self) -> Result<Option<DIpcPush>, ServiceClientError> {
        loop {
            let Some(line) = read_line_limited(&mut self.reader)? else {
                return Ok(None);
            };
            if line.is_empty() {
                continue;
            }
            let value: Value = serde_json::from_slice(&line).map_err(|e| {
                ServiceClientError::new(ServiceClientErrorKind::Protocol, format!("invalid IPC push line: {e}"))
            })?;
            match value.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "events" => {
                    let message: DIpcEvents = serde_json::from_value(value).map_err(|e| {
                        ServiceClientError::new(
                            ServiceClientErrorKind::Protocol,
                            format!("invalid events push: {e}"),
                        )
                    })?;
                    if message.v != D_IPC_PROTOCOL_VERSION {
                        return Err(ServiceClientError::new(
                            ServiceClientErrorKind::Protocol,
                            format!("unsupported D IPC protocol version {}", message.v),
                        ));
                    }
                    return Ok(Some(DIpcPush::Events(message)));
                }
                "status" => {
                    let message: DIpcStatusPush = serde_json::from_value(value).map_err(|e| {
                        ServiceClientError::new(
                            ServiceClientErrorKind::Protocol,
                            format!("invalid status push: {e}"),
                        )
                    })?;
                    if message.v != D_IPC_PROTOCOL_VERSION {
                        return Err(ServiceClientError::new(
                            ServiceClientErrorKind::Protocol,
                            format!("unsupported D IPC protocol version {}", message.v),
                        ));
                    }
                    return Ok(Some(DIpcPush::Status(message)));
                }
                "auth_ok" => continue,
                other => {
                    return Err(ServiceClientError::new(
                        ServiceClientErrorKind::Protocol,
                        format!("unexpected IPC push message type '{other}'"),
                    ));
                }
            }
        }
    }
}

/// Writes the `auth` line, requires `auth_ok` and returns the subscription.
fn subscribe_on_stream(
    mut stream: Box<dyn ReadWrite>,
    token: &str,
) -> Result<IpcPushSubscription, ServiceClientError> {
    let auth = DIpcAuth {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgAuth::Tag,
        token: token.to_string(),
    };
    write_line(&mut stream, &auth)?;
    let mut reader = BufReader::new(stream);
    let Some(line) = read_line_limited(&mut reader)? else {
        return Err(ServiceClientError::new(
            ServiceClientErrorKind::AuthFailed,
            "the D service closed the connection before authentication",
        ));
    };
    let value: Value = serde_json::from_slice(&line)
        .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, format!("invalid auth answer: {e}")))?;
    if value.get("type").and_then(|v| v.as_str()) != Some("auth_ok") {
        return Err(ServiceClientError::new(
            ServiceClientErrorKind::AuthFailed,
            "the D service rejected the IPC token",
        ));
    }
    let auth_ok: DIpcAuthOk = serde_json::from_value(value)
        .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, format!("invalid auth_ok: {e}")))?;
    if auth_ok.v != D_IPC_PROTOCOL_VERSION {
        return Err(ServiceClientError::new(
            ServiceClientErrorKind::Protocol,
            format!("unsupported D IPC protocol version {}", auth_ok.v),
        ));
    }
    Ok(IpcPushSubscription { reader })
}

/// Reads `{data_dir}/d_ipc_token` (64 hex chars, newline tolerated).
pub fn read_token(data_dir: &Path) -> Result<String, ServiceClientError> {
    let path = data_dir.join(D_IPC_TOKEN_FILE);
    // S3-03: never follow a symbolic link / reparse point planted at the token path.
    let meta = std::fs::symlink_metadata(&path).map_err(|e| {
        ServiceClientError::new(
            ServiceClientErrorKind::Unavailable,
            format!("cannot read D IPC token file {}: {e}", path.display()),
        )
    })?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(ServiceClientError::new(
            ServiceClientErrorKind::AuthFailed,
            "D IPC token path is a symbolic link or not a regular file",
        ));
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| {
        ServiceClientError::new(
            ServiceClientErrorKind::Unavailable,
            format!("cannot read D IPC token file {}: {e}", path.display()),
        )
    })?;
    let token = raw.trim().to_string();
    if token.len() != 64 || !token.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ServiceClientError::new(
            ServiceClientErrorKind::AuthFailed,
            "D IPC token file does not contain a 64-character hex token",
        ));
    }
    Ok(token)
}

#[cfg(any(windows, unix))]
fn connect_verified(
    data_dir: &Path,
    timeout: Duration,
    pipe_name: &str,
    expected_images: &[PathBuf],
) -> Result<Box<dyn ReadWrite>, ServiceClientError> {
    #[cfg(windows)]
    {
        let _ = (data_dir, timeout);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_name)
            .map_err(|e| {
                ServiceClientError::new(
                    ServiceClientErrorKind::Unavailable,
                    format!("D service pipe is not available: {e}"),
                )
            })?;
        // S3-02: verify the pipe server is the expected service binary before
        // sending the token; a squatter gets no auth line at all.
        duyarga_d_agent::ipc::transport_windows::verify_pipe_server(&file, expected_images)
            .map_err(|e| {
                ServiceClientError::new(
                    ServiceClientErrorKind::Unavailable,
                    format!("D service pipe server verification failed: {e}"),
                )
            })?;
        Ok(Box::new(file))
    }
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let _ = (pipe_name, expected_images);
        let path = data_dir.join(duyarga_contract::d_ipc::D_IPC_SOCKET_FILE);
        let stream = UnixStream::connect(&path).map_err(|e| {
            ServiceClientError::new(
                ServiceClientErrorKind::Unavailable,
                format!("D service socket {} is not available: {e}", path.display()),
            )
        })?;
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        Ok(Box::new(stream))
    }
}

#[cfg(not(any(windows, unix)))]
fn connect_verified(
    _data_dir: &Path,
    _timeout: Duration,
    _pipe_name: &str,
    _expected_images: &[PathBuf],
) -> Result<Box<dyn ReadWrite>, ServiceClientError> {
    Err(ServiceClientError::new(
        ServiceClientErrorKind::Unavailable,
        "D service IPC is not supported on this platform",
    ))
}

/// Byte stream used by the client (both platform pipes and the in-memory test
/// stream are `Send`, so the subscription can move to a core worker thread).
pub trait ReadWrite: Read + Write + Send {}
impl<T: Read + Write + Send> ReadWrite for T {}

impl DServiceClient for IpcServiceClient {
    fn status(&self) -> Result<DIpcStatusResult, ServiceClientError> {
        let params = serde_json::to_value(DIpcEmptyParams::default())
            .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, e.to_string()))?;
        let value = self.request(DIpcMethod::Status, params)?;
        serde_json::from_value(value)
            .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, format!("invalid status result: {e}")))
    }

    fn start_period(
        &self,
        period_id: &str,
        agent_version: &str,
    ) -> Result<DIpcStartPeriodResult, ServiceClientError> {
        let params = serde_json::to_value(DIpcStartPeriodParams {
            period_id: period_id.to_string(),
            agent_version: agent_version.to_string(),
        })
        .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, e.to_string()))?;
        let value = self.request(DIpcMethod::StartPeriod, params)?;
        serde_json::from_value(value).map_err(|e| {
            ServiceClientError::new(ServiceClientErrorKind::Protocol, format!("invalid start_period result: {e}"))
        })
    }

    fn stop(&self) -> Result<DIpcStopResult, ServiceClientError> {
        let params = serde_json::to_value(DIpcEmptyParams::default())
            .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, e.to_string()))?;
        let value = self.request(DIpcMethod::Stop, params)?;
        serde_json::from_value(value)
            .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, format!("invalid stop result: {e}")))
    }

    fn set_config(
        &self,
        retention_days: u32,
        retention_max_events: u32,
    ) -> Result<(), ServiceClientError> {
        let params = serde_json::to_value(DIpcSetConfigParams {
            retention_days,
            retention_max_events,
        })
        .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, e.to_string()))?;
        let _ = self.request(DIpcMethod::SetConfig, params)?;
        Ok(())
    }

    fn ping(&self) -> Result<(), ServiceClientError> {
        let params = serde_json::to_value(DIpcEmptyParams::default())
            .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, e.to_string()))?;
        let _ = self.request(DIpcMethod::Ping, params)?;
        Ok(())
    }
}

/// Reads one NDJSON line (without the trailing `\r\n`) under the 256 KiB cap.
fn read_line_limited<R: BufRead>(reader: &mut R) -> Result<Option<Vec<u8>>, ServiceClientError> {
    let mut buf: Vec<u8> = Vec::new();
    let read = reader
        .read_until(b'\n', &mut buf)
        .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Io, format!("IPC read failed: {e}")))?;
    if read == 0 {
        return Ok(None);
    }
    if buf.len() > D_IPC_MAX_LINE_BYTES {
        return Err(ServiceClientError::new(
            ServiceClientErrorKind::Protocol,
            format!("IPC line exceeds the {D_IPC_MAX_LINE_BYTES} byte limit"),
        ));
    }
    while buf.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
        buf.pop();
    }
    Ok(Some(buf))
}

fn write_line<W: Write>(writer: &mut W, value: &impl serde::Serialize) -> Result<(), ServiceClientError> {
    let mut line = serde_json::to_vec(value)
        .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, e.to_string()))?;
    line.push(b'\n');
    if line.len() > D_IPC_MAX_LINE_BYTES {
        return Err(ServiceClientError::new(
            ServiceClientErrorKind::Protocol,
            format!("IPC request exceeds the {D_IPC_MAX_LINE_BYTES} byte limit"),
        ));
    }
    writer
        .write_all(&line)
        .and_then(|_| writer.flush())
        .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Io, format!("IPC write failed: {e}")))
}

/// Authenticates and performs one request/response exchange. Push messages
/// (`events`, `status`) arriving before the response are skipped.
fn request_on_stream<S: Read + Write>(
    stream: &mut S,
    token: &str,
    request_id: &str,
    method: DIpcMethod,
    params: Value,
) -> Result<Value, ServiceClientError> {
    let auth = DIpcAuth {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgAuth::Tag,
        token: token.to_string(),
    };
    write_line(stream, &auth)?;

    let mut reader = BufReader::new(stream);
    let Some(line) = read_line_limited(&mut reader)? else {
        return Err(ServiceClientError::new(
            ServiceClientErrorKind::AuthFailed,
            "the D service closed the connection before authentication",
        ));
    };
    let value: Value = serde_json::from_slice(&line)
        .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, format!("invalid auth answer: {e}")))?;
    if value.get("type").and_then(|v| v.as_str()) != Some("auth_ok") {
        return Err(ServiceClientError::new(
            ServiceClientErrorKind::AuthFailed,
            "the D service rejected the IPC token",
        ));
    }
    let auth_ok: DIpcAuthOk = serde_json::from_value(value)
        .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, format!("invalid auth_ok: {e}")))?;
    if auth_ok.v != D_IPC_PROTOCOL_VERSION {
        return Err(ServiceClientError::new(
            ServiceClientErrorKind::Protocol,
            format!("unsupported D IPC protocol version {}", auth_ok.v),
        ));
    }

    let req = DIpcReq {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgReq::Tag,
        id: request_id.to_string(),
        method,
        params,
    };
    write_line(reader.get_mut(), &req)?;

    loop {
        let Some(line) = read_line_limited(&mut reader)? else {
            return Err(ServiceClientError::new(
                ServiceClientErrorKind::Unavailable,
                "the D service closed the connection before answering",
            ));
        };
        if line.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_slice(&line)
            .map_err(|e| ServiceClientError::new(ServiceClientErrorKind::Protocol, format!("invalid IPC line: {e}")))?;
        let msg_type = value.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match msg_type {
            "events" | "status" => continue,
            "auth_ok" => continue,
            "res" => {
                let res: DIpcRes = serde_json::from_value(value).map_err(|e| {
                    ServiceClientError::new(ServiceClientErrorKind::Protocol, format!("invalid response: {e}"))
                })?;
                if res.v != D_IPC_PROTOCOL_VERSION {
                    return Err(ServiceClientError::new(
                        ServiceClientErrorKind::Protocol,
                        format!("unsupported D IPC protocol version {}", res.v),
                    ));
                }
                if res.id != request_id {
                    return Err(ServiceClientError::new(
                        ServiceClientErrorKind::Protocol,
                        format!("response id mismatch: expected {request_id}, got {}", res.id),
                    ));
                }
                if res.ok {
                    return Ok(res.result.unwrap_or(Value::Null));
                }
                let err = res.error.unwrap_or(DIpcError {
                    code: "UNKNOWN".to_string(),
                    message: "the D service returned ok:false without an error".to_string(),
                });
                return Err(ServiceClientError::remote(err.code, err.message));
            }
            other => {
                return Err(ServiceClientError::new(
                    ServiceClientErrorKind::Protocol,
                    format!("unexpected IPC message type '{other}'"),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct MockStream {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl MockStream {
        fn new(input: &str) -> Self {
            Self {
                input: Cursor::new(input.as_bytes().to_vec()),
                output: Vec::new(),
            }
        }

        fn output_lines(&self) -> Vec<Value> {
            String::from_utf8(self.output.clone())
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str::<Value>(l).unwrap())
                .collect()
        }
    }

    impl Read for MockStream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buf)
        }
    }

    impl Write for MockStream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.output.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn sends_auth_and_request_lines_and_skips_pushes_until_the_matching_response() {
        let input = concat!(
            "{\"v\":1,\"type\":\"auth_ok\",\"service_version\":\"0.1.0\"}\n",
            "{\"v\":1,\"type\":\"events\",\"period_id\":\"p1\",\"events\":[],\"lost_events\":0}\n",
            "{\"v\":1,\"type\":\"status\",\"state\":\"enabled\",\"lost_events\":0}\n",
            "{\"v\":1,\"type\":\"res\",\"id\":\"req-test\",\"ok\":true,\"result\":{\"state\":\"enabled\",\"running\":true,\"service_version\":\"0.1.0\",\"lost_events\":0}}\n"
        );
        let mut stream = MockStream::new(input);
        let result = request_on_stream(
            &mut stream,
            TOKEN,
            "req-test",
            DIpcMethod::Status,
            serde_json::json!({}),
        )
        .unwrap();
        assert_eq!(result["state"], "enabled");
        assert_eq!(result["running"], true);

        let lines = stream.output_lines();
        assert_eq!(lines.len(), 2, "auth + req");
        assert_eq!(lines[0]["type"], "auth");
        assert_eq!(lines[0]["v"], 1);
        assert_eq!(lines[0]["token"], TOKEN);
        assert_eq!(lines[1]["type"], "req");
        assert_eq!(lines[1]["id"], "req-test");
        assert_eq!(lines[1]["method"], "status");
        assert_eq!(lines[1]["params"], serde_json::json!({}));
    }

    #[test]
    fn remote_error_preserves_code_and_message() {
        let input = concat!(
            "{\"v\":1,\"type\":\"auth_ok\",\"service_version\":\"0.1.0\"}\n",
            "{\"v\":1,\"type\":\"res\",\"id\":\"req-err\",\"ok\":false,\"error\":{\"code\":\"D_SERVICE_UNAVAILABLE\",\"message\":\"no period\"}}\n"
        );
        let mut stream = MockStream::new(input);
        let err = request_on_stream(
            &mut stream,
            TOKEN,
            "req-err",
            DIpcMethod::Stop,
            serde_json::json!({}),
        )
        .unwrap_err();
        assert_eq!(err.kind, ServiceClientErrorKind::Remote);
        assert_eq!(err.code.as_deref(), Some("D_SERVICE_UNAVAILABLE"));
        assert_eq!(err.message, "no period");
    }

    #[test]
    fn rejected_or_closed_authentication_is_auth_failed() {
        let mut stream = MockStream::new("");
        let err = request_on_stream(&mut stream, TOKEN, "r1", DIpcMethod::Ping, serde_json::json!({})).unwrap_err();
        assert_eq!(err.kind, ServiceClientErrorKind::AuthFailed);

        let mut stream = MockStream::new("{\"v\":1,\"type\":\"config\",\"d_enabled\":false,\"collect\":false}\n");
        let err = request_on_stream(&mut stream, TOKEN, "r1", DIpcMethod::Ping, serde_json::json!({})).unwrap_err();
        assert_eq!(err.kind, ServiceClientErrorKind::AuthFailed);
    }

    #[test]
    fn protocol_errors_cover_bad_json_id_mismatch_and_oversized_lines() {
        let mut stream = MockStream::new("not-json\n");
        assert_eq!(
            request_on_stream(&mut stream, TOKEN, "r1", DIpcMethod::Ping, serde_json::json!({})).unwrap_err().kind,
            ServiceClientErrorKind::Protocol
        );

        let input = concat!(
            "{\"v\":1,\"type\":\"auth_ok\",\"service_version\":\"0.1.0\"}\n",
            "{\"v\":1,\"type\":\"res\",\"id\":\"other-id\",\"ok\":true,\"result\":{}}\n"
        );
        let mut stream = MockStream::new(input);
        let err = request_on_stream(&mut stream, TOKEN, "req-1", DIpcMethod::Ping, serde_json::json!({})).unwrap_err();
        assert_eq!(err.kind, ServiceClientErrorKind::Protocol);
        assert!(err.message.contains("id mismatch"));

        let big = format!(
            "{{\"v\":1,\"type\":\"auth_ok\",\"service_version\":\"0.1.0\"}}\n{}\n",
            "x".repeat(D_IPC_MAX_LINE_BYTES + 1)
        );
        let mut stream = MockStream::new(&big);
        let err = request_on_stream(&mut stream, TOKEN, "r1", DIpcMethod::Ping, serde_json::json!({})).unwrap_err();
        assert_eq!(err.kind, ServiceClientErrorKind::Protocol);
        assert!(err.message.contains("limit"));
    }

    #[test]
    fn eof_before_response_is_unavailable() {
        let input = "{\"v\":1,\"type\":\"auth_ok\",\"service_version\":\"0.1.0\"}\n";
        let mut stream = MockStream::new(input);
        let err = request_on_stream(&mut stream, TOKEN, "r1", DIpcMethod::Ping, serde_json::json!({})).unwrap_err();
        assert_eq!(err.kind, ServiceClientErrorKind::Unavailable);
    }

    #[cfg(windows)]
    #[test]
    fn client_refuses_a_pipe_server_with_an_unexpected_image_before_sending_the_token() {
        use duyarga_contract::d_event::DServiceState;
        use duyarga_contract::d_ipc::{
            DIpcPingResult, DIpcStartPeriodResult, DIpcStatusResult, DIpcStopResult,
        };
        use duyarga_d_agent::ipc::transport::open_listener;
        use duyarga_d_agent::ipc::{IpcError, IpcServer, IpcService, TokenSource};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        struct CountingToken {
            token: String,
            calls: Arc<AtomicUsize>,
        }
        impl TokenSource for CountingToken {
            fn current_token(&self) -> Option<String> {
                self.calls.fetch_add(1, Ordering::SeqCst);
                Some(self.token.clone())
            }
        }
        struct NeverService;
        impl IpcService for NeverService {
            fn status(&self) -> DIpcStatusResult {
                DIpcStatusResult {
                    state: DServiceState::Enabled,
                    running: true,
                    service_version: "0.1.0".into(),
                    active_period: None,
                    lost_events: 0,
                    last_event_at: None,
                }
            }
            fn start_period(&self, id: &str, _v: &str) -> Result<DIpcStartPeriodResult, IpcError> {
                Ok(DIpcStartPeriodResult { period_id: id.to_string() })
            }
            fn stop(&self) -> Result<DIpcStopResult, IpcError> {
                Ok(DIpcStopResult { period_id: None, ended_at: None, event_count: 0 })
            }
            fn set_config(&self, _d: u32, _m: u32) -> Result<(), IpcError> {
                Ok(())
            }
            fn ping(&self) -> Result<(), IpcError> {
                let _ = DIpcPingResult::default();
                Ok(())
            }
        }

        let n = std::process::id();
        let pipe_name = format!(r"\\.\pipe\duyarga-d-client-verify-test-{n}");
        let listener = open_listener(Path::new("."), Some(&pipe_name)).expect("listener");
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let calls = Arc::new(AtomicUsize::new(0));
        let (server, _push) = IpcServer::new(
            listener,
            Arc::new(NeverService),
            Arc::new(CountingToken { token: TOKEN.to_string(), calls: calls.clone() }),
            "0.1.0",
            stop.clone(),
        );
        let join = std::thread::spawn(move || server.run());

        let dir = std::env::temp_dir().join(format!("duyarga-d-client-verify-{n}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(D_IPC_TOKEN_FILE), format!("{TOKEN}\n")).unwrap();
        // The test server is this test process; expecting a different image must reject.
        let expected = vec![PathBuf::from(r"C:\Program Files\Duyarga\duyarga-d-service.exe")];
        let err = match connect_verified(&dir, Duration::from_secs(2), &pipe_name, &expected) {
            Ok(_) => panic!("a server with an unexpected image must be rejected"),
            Err(err) => err,
        };
        assert_eq!(err.kind, ServiceClientErrorKind::Unavailable);
        assert!(err.message.contains("verification failed"), "{}", err.message);
        // The server never saw an auth line (its token source was never queried).
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "no token was sent to the squatter");
        stop.store(true, Ordering::SeqCst);
        let _ = join.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn token_file_must_hold_64_hex_characters() {
        let dir = std::env::temp_dir().join(format!("duyarga-d-client-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_token(&dir).unwrap_err().kind, ServiceClientErrorKind::Unavailable);
        std::fs::write(dir.join(D_IPC_TOKEN_FILE), format!("{TOKEN}\n")).unwrap();
        assert_eq!(read_token(&dir).unwrap(), TOKEN);
        std::fs::write(dir.join(D_IPC_TOKEN_FILE), "short").unwrap();
        assert_eq!(read_token(&dir).unwrap_err().kind, ServiceClientErrorKind::AuthFailed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn mock_stream(input: String) -> Box<dyn ReadWrite> {
        Box::new(MockStream::new(&input))
    }

    fn sample_event(uuid: &str) -> duyarga_contract::d_event::DEvent {
        use duyarga_contract::d_event::*;
        DEvent {
            event_uuid: uuid.to_string(),
            ts_utc: "2026-12-29T10:00:00.000Z".to_string(),
            app: DApp {
                name: "chrome.exe".to_string(),
                path: None,
                signer: None,
                bundle_id: None,
            },
            pid: Some(1234),
            dest: DDest {
                host: Some("example.com".to_string()),
                host_source: DHostSource::Dns,
                sni: None,
                ip: Some("203.0.113.10".to_string()),
                port: Some(443),
                protocol: DProtocol::Tcp,
            },
            direction: DDirection::Outbound,
            bytes_out: 512,
            bytes_quality: DBytesQuality::Approximate,
            capture_backend: DCaptureBackend::WinEtwKernelNetwork,
            content_visibility: DContentVisibility::NotVisible,
            agent_version: "0.1.0".to_string(),
        }
    }

    #[test]
    fn subscription_authenticates_then_reads_status_and_events_pushes_until_eof() {
        use duyarga_contract::d_event::DServiceState;
        use duyarga_contract::d_ipc::{DMsgEvents, DMsgStatus};
        let status = DIpcStatusPush {
            v: 1,
            kind: DMsgStatus::Tag,
            state: DServiceState::Enabled,
            lost_events: 4,
            last_event_at: Some("2026-12-29T10:00:05.000Z".to_string()),
        };
        let events = DIpcEvents {
            v: 1,
            kind: DMsgEvents::Tag,
            period_id: "period-1".to_string(),
            events: vec![sample_event("e-1"), sample_event("e-2")],
            lost_events: 7,
        };
        let input = format!(
            "{{\"v\":1,\"type\":\"auth_ok\",\"service_version\":\"0.1.0\"}}\n{}\n{}\n",
            serde_json::to_string(&status).unwrap(),
            serde_json::to_string(&events).unwrap()
        );
        let mut sub = subscribe_on_stream(mock_stream(input), TOKEN).unwrap();
        let first = sub.next_push().unwrap().expect("status push");
        match first {
            DIpcPush::Status(p) => {
                assert_eq!(p.state, DServiceState::Enabled);
                assert_eq!(p.lost_events, 4);
                assert_eq!(p.last_event_at.as_deref(), Some("2026-12-29T10:00:05.000Z"));
            }
            other => panic!("expected status push, got {other:?}"),
        }
        let second = sub.next_push().unwrap().expect("events push");
        match second {
            DIpcPush::Events(p) => {
                assert_eq!(p.period_id, "period-1");
                assert_eq!(p.lost_events, 7);
                assert_eq!(p.events.len(), 2);
                assert_eq!(p.events[0].event_uuid, "e-1");
                assert_eq!(p.events[1].event_uuid, "e-2");
            }
            other => panic!("expected events push, got {other:?}"),
        }
        assert!(sub.next_push().unwrap().is_none(), "EOF ends the subscription");
    }

    #[test]
    fn subscription_rejects_failed_handshakes_and_malformed_push_frames() {
        // Closed before auth_ok -> AuthFailed.
        let err = subscribe_on_stream(mock_stream(String::new()), TOKEN).err().unwrap();
        assert_eq!(err.kind, ServiceClientErrorKind::AuthFailed);
        // Non-auth_ok first line (e.g. pushed config) -> AuthFailed.
        let err = subscribe_on_stream(
            mock_stream("{\"v\":1,\"type\":\"config\",\"d_enabled\":false,\"collect\":false}\n".to_string()),
            TOKEN,
        )
        .err()
        .unwrap();
        assert_eq!(err.kind, ServiceClientErrorKind::AuthFailed);
        // Bad protocol version in auth_ok -> Protocol.
        let err = subscribe_on_stream(
            mock_stream("{\"v\":2,\"type\":\"auth_ok\",\"service_version\":\"0.1.0\"}\n".to_string()),
            TOKEN,
        )
        .err()
        .unwrap();
        assert_eq!(err.kind, ServiceClientErrorKind::Protocol);

        // Unknown push type, wrong version and an oversized line are protocol errors.
        let auth_ok = "{\"v\":1,\"type\":\"auth_ok\",\"service_version\":\"0.1.0\"}\n";
        let mut sub = subscribe_on_stream(
            mock_stream(format!("{auth_ok}{{\"v\":1,\"type\":\"res\",\"id\":\"x\",\"ok\":true}}\n")),
            TOKEN,
        )
        .unwrap();
        assert_eq!(sub.next_push().unwrap_err().kind, ServiceClientErrorKind::Protocol);

        let mut sub = subscribe_on_stream(
            mock_stream(format!(
                "{auth_ok}{{\"v\":2,\"type\":\"status\",\"state\":\"enabled\",\"lost_events\":0}}\n"
            )),
            TOKEN,
        )
        .unwrap();
        assert_eq!(sub.next_push().unwrap_err().kind, ServiceClientErrorKind::Protocol);

        let mut sub = subscribe_on_stream(
            mock_stream(format!("{auth_ok}not-json\n")),
            TOKEN,
        )
        .unwrap();
        assert_eq!(sub.next_push().unwrap_err().kind, ServiceClientErrorKind::Protocol);

        let mut sub = subscribe_on_stream(
            mock_stream(format!("{auth_ok}{}\n", "x".repeat(D_IPC_MAX_LINE_BYTES + 1))),
            TOKEN,
        )
        .unwrap();
        let err = sub.next_push().unwrap_err();
        assert_eq!(err.kind, ServiceClientErrorKind::Protocol);
        assert!(err.message.contains("limit"));
    }
}
