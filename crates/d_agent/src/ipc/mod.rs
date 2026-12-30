//! Service side of the D local IPC protocol (architecture §13.4, §13.2 D5).
//!
//! NDJSON lines, one JSON object per line, hard 256 KiB line limit:
//! ```text
//! client -> service  {"v":1,"type":"auth","token":"<64 hex>"}
//! service -> client  {"v":1,"type":"auth_ok","service_version":"..."}
//! client -> service  {"v":1,"type":"req","id":"<uuid>","method":"status|start_period|stop|set_config|ping","params":{...}}
//! service -> client  {"v":1,"type":"res","id":"...","ok":true,"result":{...}} | {"ok":false,"error":{"code","message"}}
//! service -> client  {"v":1,"type":"events","period_id":"...","events":[...<=200],"lost_events":N}
//! service -> client  {"v":1,"type":"status","state":"...","lost_events":N,"last_event_at":"..."}
//! ```
//! The token is compared in constant time against the fresh value read from
//! `{data_dir}/d_ipc_token` on every connection; a wrong token closes the
//! connection without an answer. Pushes are capped at 200 events per message
//! per subscriber; overload keeps the newest 200 events and reports the
//! dropped count in `lost_events`.

pub mod transport;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod transport_windows;
#[cfg(unix)]
pub mod transport_unix;

use crate::token::{constant_time_eq, read_token_file};
use duyarga_contract::d_event::DEvent;
use duyarga_contract::d_ipc::{
    DIpcAuth, DIpcAuthOk, DIpcEmptyParams, DIpcError, DIpcEvents, DIpcMethod, DIpcPingResult,
    DIpcReq, DIpcRes, DIpcSetConfigParams, DIpcSetConfigResult, DIpcStartPeriodParams,
    DIpcStartPeriodResult, DIpcStatusPush, DIpcStatusResult, DIpcStopResult, DMsgAuthOk, DMsgEvents,
    DMsgRes, D_IPC_MAX_LINE_BYTES, D_IPC_PROTOCOL_VERSION,
};
use serde_json::Value;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use transport::{IpcListener, IpcStream, ReadOutcome};

/// Error code for malformed requests/params.
pub const IPC_ERR_INVALID_PARAMS: &str = "INVALID_PARAMS";
/// Error code for internal service failures.
pub const IPC_ERR_INTERNAL: &str = "INTERNAL_ERROR";
/// Maximum events in one push message and in one subscriber outbox.
pub const MAX_EVENTS_PER_PUSH: usize = 200;
/// Maximum bytes read from the transport per read call.
const READ_BUFFER_BYTES: usize = 8 * 1024;
/// Read poll interval of a connection thread (drives push delivery + stop).
const CONNECTION_READ_TIMEOUT: Duration = Duration::from_millis(50);
/// Maximum concurrent IPC connections served at once (S3-09); extra
/// connections are closed immediately. The Windows pipe instance cap mirrors
/// this (`transport_windows::PIPE_INSTANCE_LIMIT`).
pub const MAX_CONCURRENT_CONNECTIONS: usize = 8;
/// Time a connection may take to send a valid auth line (S3-09).
pub const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
/// Total bytes accepted from a connection before it authenticates (S3-09).
pub const AUTH_MAX_BYTES: usize = 8 * 1024;
/// Bounds accepted for `set_config` (mirrors core settings validation).
pub const RETENTION_DAYS_RANGE: (u32, u32) = (1, 3_650);
pub const RETENTION_MAX_EVENTS_RANGE: (u32, u32) = (1, 100_000_000);

/// Typed error returned by the service handler; serialized as `DIpcError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpcError {
    pub code: String,
    pub message: String,
}

impl IpcError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(IPC_ERR_INVALID_PARAMS, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(IPC_ERR_INTERNAL, message)
    }
}

/// Service behavior behind the frozen IPC verb catalogue (D5).
pub trait IpcService: Send + Sync {
    fn status(&self) -> DIpcStatusResult;
    fn start_period(&self, period_id: &str, agent_version: &str) -> Result<DIpcStartPeriodResult, IpcError>;
    fn stop(&self) -> Result<DIpcStopResult, IpcError>;
    fn set_config(&self, retention_days: u32, retention_max_events: u32) -> Result<(), IpcError>;
    fn ping(&self) -> Result<(), IpcError>;
}

/// Supplies the current token for each authentication attempt.
pub trait TokenSource: Send + Sync {
    fn current_token(&self) -> Option<String>;
}

/// Reads `{data_dir}/d_ipc_token` on every call (the core rotates the file).
pub struct FileTokenSource {
    data_dir: PathBuf,
}

impl FileTokenSource {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
        }
    }
}

impl TokenSource for FileTokenSource {
    fn current_token(&self) -> Option<String> {
        read_token_file(&self.data_dir)
    }
}

/// Fixed token source for tests.
pub struct StaticTokenSource(pub String);

impl TokenSource for StaticTokenSource {
    fn current_token(&self) -> Option<String> {
        Some(self.0.clone())
    }
}

#[derive(Default)]
struct Outbox {
    events: VecDeque<DEvent>,
    period_id: String,
    last_lost: u32,
    dropped: u32,
    status: Option<DIpcStatusPush>,
}

/// Per-connection push queue (bounded to 200 events; the newest survive).
#[derive(Default)]
struct Subscriber {
    outbox: Mutex<Outbox>,
}

impl Subscriber {
    fn push_events(&self, period_id: &str, events: &[DEvent], lost_events: u32) {
        if events.is_empty() {
            return;
        }
        let mut outbox = self.outbox.lock().unwrap_or_else(|e| e.into_inner());
        outbox.period_id = period_id.to_string();
        outbox.last_lost = lost_events;
        for event in events {
            while outbox.events.len() >= MAX_EVENTS_PER_PUSH {
                outbox.events.pop_front();
                outbox.dropped = outbox.dropped.saturating_add(1);
            }
            outbox.events.push_back(event.clone());
        }
    }

    fn push_status(&self, push: DIpcStatusPush) {
        let mut outbox = self.outbox.lock().unwrap_or_else(|e| e.into_inner());
        outbox.status = Some(push);
    }

    /// Takes the next push message (a status push first, then an events batch).
    fn take_message(&self) -> Option<Value> {
        let mut outbox = self.outbox.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(status) = outbox.status.take() {
            return serde_json::to_value(status).ok();
        }
        if outbox.events.is_empty() && outbox.dropped == 0 {
            return None;
        }
        let events: Vec<DEvent> = outbox.events.drain(..).collect();
        let message = DIpcEvents {
            v: D_IPC_PROTOCOL_VERSION,
            kind: DMsgEvents::Tag,
            period_id: outbox.period_id.clone(),
            events,
            lost_events: outbox.last_lost.saturating_add(outbox.dropped),
        };
        outbox.dropped = 0;
        serde_json::to_value(message).ok()
    }
}

/// Shared subscriber registry (push fan-out).
#[derive(Default)]
pub struct PushRegistry {
    subscribers: Mutex<Vec<Arc<Subscriber>>>,
}

impl PushRegistry {
    fn add(&self, subscriber: &Arc<Subscriber>) {
        self.subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(subscriber.clone());
    }

    fn remove(&self, subscriber: &Arc<Subscriber>) {
        let mut subscribers = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
        subscribers.retain(|s| !Arc::ptr_eq(s, subscriber));
    }

    fn snapshot(&self) -> Vec<Arc<Subscriber>> {
        self.subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// Handle used by the service loop to broadcast pushes to authenticated
/// connections. Cloning is cheap; sends are non-blocking.
#[derive(Clone, Default)]
pub struct PushHandle {
    registry: Arc<PushRegistry>,
}

impl PushHandle {
    /// Broadcasts one writer batch (at most 200 events) to all subscribers.
    pub fn events(&self, period_id: &str, events: &[DEvent], lost_events: u32) {
        for subscriber in self.registry.snapshot() {
            subscriber.push_events(period_id, events, lost_events);
        }
    }

    /// Broadcasts a service state push to all subscribers.
    pub fn status(&self, push: DIpcStatusPush) {
        for subscriber in self.registry.snapshot() {
            subscriber.push_status(push.clone());
        }
    }

    pub fn subscriber_count(&self) -> usize {
        self.registry.snapshot().len()
    }
}

/// The IPC accept loop. Run it on its own thread; stop it via the shared stop
/// flag (the listener's `accept` polls the flag).
pub struct IpcServer {
    listener: Box<dyn IpcListener>,
    handler: Arc<dyn IpcService>,
    token: Arc<dyn TokenSource>,
    service_version: String,
    stop: Arc<AtomicBool>,
    push: PushHandle,
}

impl IpcServer {
    pub fn new(
        listener: Box<dyn IpcListener>,
        handler: Arc<dyn IpcService>,
        token: Arc<dyn TokenSource>,
        service_version: impl Into<String>,
        stop: Arc<AtomicBool>,
    ) -> (IpcServer, PushHandle) {
        let push = PushHandle::default();
        (
            IpcServer {
                listener,
                handler,
                token,
                service_version: service_version.into(),
                stop,
                push: push.clone(),
            },
            push,
        )
    }

    pub fn run(mut self) {
        let mut connections: Vec<thread::JoinHandle<()>> = Vec::new();
        while !self.stop.load(Ordering::SeqCst) {
            match self.listener.accept(&self.stop) {
                Ok(stream) => {
                    connections.retain(|handle| !handle.is_finished());
                    if connections.len() >= MAX_CONCURRENT_CONNECTIONS {
                        // S3-09: connection limit reached; close the extra
                        // connection without spawning a thread.
                        drop(stream);
                        continue;
                    }
                    let handler = self.handler.clone();
                    let token = self.token.clone();
                    let version = self.service_version.clone();
                    let stop = self.stop.clone();
                    let registry = self.push.registry.clone();
                    // One thread per connection; a failing connection never
                    // tears down the listener.
                    if let Ok(handle) = thread::Builder::new()
                        .name("duyarga-d-ipc-conn".to_string())
                        .spawn(move || {
                            let _ = serve_connection(stream, handler, token, version, registry, stop);
                        })
                    {
                        connections.push(handle);
                    }
                }
                Err(_) => break,
            }
        }
        self.listener.close();
        // Let connection threads finish (a stop response is written by its
        // connection thread before it notices the stop flag). Bounded wait so
        // a non-reading peer can never block shutdown.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            connections.retain(|handle| !handle.is_finished());
            if connections.is_empty() || std::time::Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

enum AuthOutcome {
    Accepted,
    Rejected,
}

fn handle_auth_line(line: &[u8], token_source: &dyn TokenSource) -> AuthOutcome {
    let Ok(auth) = serde_json::from_slice::<DIpcAuth>(line) else {
        return AuthOutcome::Rejected;
    };
    if auth.v != D_IPC_PROTOCOL_VERSION {
        return AuthOutcome::Rejected;
    }
    let Some(expected) = token_source.current_token() else {
        return AuthOutcome::Rejected;
    };
    if constant_time_eq(&auth.token, &expected) {
        AuthOutcome::Accepted
    } else {
        AuthOutcome::Rejected
    }
}

fn write_json(stream: &mut dyn IpcStream, value: &impl serde::Serialize) -> Result<(), String> {
    let mut line = serde_json::to_vec(value).map_err(|e| format!("serialize failed: {e}"))?;
    line.push(b'\n');
    if line.len() > D_IPC_MAX_LINE_BYTES {
        return Err("IPC message exceeds 256 KiB".to_string());
    }
    stream.write_all(&line)
}

fn error_response(id: &str, code: &str, message: &str) -> DIpcRes {
    DIpcRes {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgRes::Tag,
        id: id.to_string(),
        ok: false,
        result: None,
        error: Some(DIpcError {
            code: code.to_string(),
            message: message.to_string(),
        }),
    }
}

fn parse_empty_params(params: &Value) -> Result<(), IpcError> {
    if params.is_null() {
        return Ok(());
    }
    let parsed: Result<DIpcEmptyParams, _> = serde_json::from_value(params.clone());
    parsed
        .map(|_| ())
        .map_err(|e| IpcError::invalid_params(format!("unexpected params: {e}")))
}

fn parse_params<T: serde::de::DeserializeOwned>(params: &Value) -> Result<T, IpcError> {
    serde_json::from_value(params.clone())
        .map_err(|e| IpcError::invalid_params(format!("invalid params: {e}")))
}

fn dispatch_request(request: &DIpcReq, handler: &dyn IpcService) -> DIpcRes {
    let id = request.id.clone();
    if request.v != D_IPC_PROTOCOL_VERSION {
        return error_response(&id, IPC_ERR_INVALID_PARAMS, "unsupported IPC protocol version");
    }
    let result: Result<Value, IpcError> = match request.method {
        DIpcMethod::Status => parse_empty_params(&request.params)
            .map(|_| handler.status())
            .and_then(|status| {
                serde_json::to_value(status).map_err(|e| IpcError::internal(e.to_string()))
            }),
        DIpcMethod::Ping => parse_empty_params(&request.params)
            .and_then(|_| handler.ping())
            .and_then(|_| {
                serde_json::to_value(DIpcPingResult::default())
                    .map_err(|e| IpcError::internal(e.to_string()))
            }),
        DIpcMethod::Stop => parse_empty_params(&request.params)
            .and_then(|_| handler.stop())
            .and_then(|stop| serde_json::to_value(stop).map_err(|e| IpcError::internal(e.to_string()))),
        DIpcMethod::StartPeriod => parse_params::<DIpcStartPeriodParams>(&request.params)
            .and_then(|params| {
                if params.period_id.is_empty() || params.period_id.len() > 128 {
                    return Err(IpcError::invalid_params("period_id must be 1..=128 characters"));
                }
                if params.agent_version.is_empty() || params.agent_version.len() > 64 {
                    return Err(IpcError::invalid_params("agent_version must be 1..=64 characters"));
                }
                handler.start_period(&params.period_id, &params.agent_version)
            })
            .and_then(|result| {
                serde_json::to_value(result).map_err(|e| IpcError::internal(e.to_string()))
            }),
        DIpcMethod::SetConfig => parse_params::<DIpcSetConfigParams>(&request.params)
            .and_then(|params| {
                let (dmin, dmax) = RETENTION_DAYS_RANGE;
                if params.retention_days < dmin || params.retention_days > dmax {
                    return Err(IpcError::invalid_params(format!(
                        "retention_days must be {dmin}..={dmax}"
                    )));
                }
                let (mmin, mmax) = RETENTION_MAX_EVENTS_RANGE;
                if params.retention_max_events < mmin || params.retention_max_events > mmax {
                    return Err(IpcError::invalid_params(format!(
                        "retention_max_events must be {mmin}..={mmax}"
                    )));
                }
                handler.set_config(params.retention_days, params.retention_max_events)
            })
            .and_then(|_| {
                serde_json::to_value(DIpcSetConfigResult::default())
                    .map_err(|e| IpcError::internal(e.to_string()))
            }),
    };
    match result {
        Ok(value) => DIpcRes {
            v: D_IPC_PROTOCOL_VERSION,
            kind: DMsgRes::Tag,
            id,
            ok: true,
            result: Some(value),
            error: None,
        },
        Err(err) => error_response(&id, &err.code, &err.message),
    }
}

/// Handles one post-auth request line. Returns `true` when the connection must
/// be closed (malformed JSON without a usable request id).
fn handle_request_line(
    line: &[u8],
    handler: &dyn IpcService,
    stream: &mut dyn IpcStream,
) -> Result<bool, String> {
    let request = match serde_json::from_slice::<DIpcReq>(line) {
        Ok(request) => request,
        Err(parse_err) => {
            // Answer with an error only when the line exposes a request id;
            // anything else is a protocol violation and closes the connection.
            if let Ok(value) = serde_json::from_slice::<Value>(line) {
                if let Some(id) = value.get("id").and_then(|v| v.as_str()) {
                    let res = error_response(
                        id,
                        IPC_ERR_INVALID_PARAMS,
                        &format!("invalid IPC request: {parse_err}"),
                    );
                    write_json(stream, &res)?;
                    return Ok(false);
                }
            }
            return Ok(true);
        }
    };
    let response = dispatch_request(&request, handler);
    write_json(stream, &response)?;
    Ok(false)
}

fn serve_connection(
    stream: Box<dyn IpcStream>,
    handler: Arc<dyn IpcService>,
    token: Arc<dyn TokenSource>,
    service_version: String,
    registry: Arc<PushRegistry>,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    serve_connection_with_limits(
        stream,
        handler,
        token,
        service_version,
        registry,
        stop,
        AUTH_TIMEOUT,
        AUTH_MAX_BYTES,
    )
}

#[allow(clippy::too_many_arguments)]
fn serve_connection_with_limits(
    mut stream: Box<dyn IpcStream>,
    handler: Arc<dyn IpcService>,
    token: Arc<dyn TokenSource>,
    service_version: String,
    registry: Arc<PushRegistry>,
    stop: Arc<AtomicBool>,
    auth_timeout: Duration,
    max_auth_bytes: usize,
) -> Result<(), String> {
    let mut line_buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; READ_BUFFER_BYTES];
    let mut subscriber: Option<Arc<Subscriber>> = None;
    let auth_deadline = std::time::Instant::now() + auth_timeout;
    let mut pre_auth_bytes = 0usize;
    'connection: loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        if subscriber.is_none()
            && (std::time::Instant::now() >= auth_deadline || pre_auth_bytes > max_auth_bytes)
        {
            // S3-09: an unauthenticated connection may not idle or send
            // unbounded bytes before the auth line.
            break;
        }
        if let Some(sub) = &subscriber {
            while let Some(message) = sub.take_message() {
                if write_json(&mut *stream, &message).is_err() {
                    break 'connection;
                }
            }
        }
        match stream.read_chunk(&mut chunk, CONNECTION_READ_TIMEOUT) {
            Ok(ReadOutcome::Timeout) => continue,
            Ok(ReadOutcome::Eof) => break,
            Err(_) => break,
            Ok(ReadOutcome::Data(n)) => {
                if subscriber.is_none() {
                    pre_auth_bytes = pre_auth_bytes.saturating_add(n);
                    if pre_auth_bytes > max_auth_bytes {
                        break 'connection;
                    }
                }
                line_buffer.extend_from_slice(&chunk[..n]);
                loop {
                    let Some(newline) = line_buffer.iter().position(|b| *b == b'\n') else {
                        break;
                    };
                    let mut line: Vec<u8> = line_buffer.drain(..=newline).collect();
                    line.pop();
                    while line.last().is_some_and(|b| *b == b'\r') {
                        line.pop();
                    }
                    if line.is_empty() {
                        continue;
                    }
                    if line.len() > D_IPC_MAX_LINE_BYTES {
                        break 'connection;
                    }
                    if subscriber.is_none() {
                        match handle_auth_line(&line, &*token) {
                            AuthOutcome::Accepted => {
                                // Register the subscriber BEFORE writing auth_ok so
                                // that a push sent by the peer immediately after it
                                // reads `auth_ok` can never miss this subscriber (the
                                // client may observe auth_ok as soon as the bytes
                                // reach the pipe, before this thread resumes).
                                let sub = Arc::new(Subscriber::default());
                                registry.add(&sub);
                                subscriber = Some(sub);
                                let auth_ok = DIpcAuthOk {
                                    v: D_IPC_PROTOCOL_VERSION,
                                    kind: DMsgAuthOk::Tag,
                                    service_version: service_version.clone(),
                                };
                                if write_json(&mut *stream, &auth_ok).is_err() {
                                    break 'connection;
                                }
                            }
                            AuthOutcome::Rejected => break 'connection,
                        }
                    } else {
                        match handle_request_line(&line, &*handler, &mut *stream) {
                            Ok(true) => break 'connection,
                            Ok(false) => {}
                            Err(_) => break 'connection,
                        }
                    }
                }
                if line_buffer.len() > D_IPC_MAX_LINE_BYTES {
                    // A single line without a newline exceeded the hard limit.
                    break;
                }
            }
        }
    }
    if let Some(sub) = subscriber {
        registry.remove(&sub);
    }
    stream.shutdown();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use duyarga_contract::d_event::{DMonitoringPeriod, DRecordsAction, DServiceState};
    use duyarga_contract::d_ipc::{
        DIpcEmptyParams, DIpcSetConfigParams, DIpcStartPeriodParams, DMsgAuth, DMsgReq, DMsgStatus,
    };
    use serde_json::json;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Condvar;

    // Server-side stream: reads from `inbound` (client wrote there), writes
    /// to `outbound` (client reads from there).
    struct MemoryStream {
        inbound: Arc<Mutex<VecDeque<u8>>>,
        inbound_closed: Arc<AtomicBool>,
        inbound_cond: Arc<Condvar>,
        outbound: Arc<Mutex<VecDeque<u8>>>,
        outbound_closed: Arc<AtomicBool>,
        outbound_cond: Arc<Condvar>,
    }

    impl IpcStream for MemoryStream {
        fn read_chunk(&mut self, buf: &mut [u8], timeout: Duration) -> Result<ReadOutcome, String> {
            let deadline = std::time::Instant::now() + timeout;
            let mut queue = self.inbound.lock().unwrap();
            loop {
                if !queue.is_empty() {
                    let n = buf.len().min(queue.len());
                    for slot in buf.iter_mut().take(n) {
                        *slot = queue.pop_front().unwrap();
                    }
                    return Ok(ReadOutcome::Data(n));
                }
                if self.inbound_closed.load(Ordering::SeqCst) {
                    return Ok(ReadOutcome::Eof);
                }
                let now = std::time::Instant::now();
                if now >= deadline {
                    return Ok(ReadOutcome::Timeout);
                }
                let (guard, _) = self
                    .inbound_cond
                    .wait_timeout(queue, deadline - now)
                    .unwrap_or_else(|e| e.into_inner());
                queue = guard;
            }
        }

        fn write_all(&mut self, data: &[u8]) -> Result<(), String> {
            if self.outbound_closed.load(Ordering::SeqCst) {
                return Err("connection closed".to_string());
            }
            let mut queue = self.outbound.lock().unwrap();
            queue.extend(data.iter().copied());
            self.outbound_cond.notify_all();
            Ok(())
        }

        fn shutdown(&mut self) {
            self.outbound_closed.store(true, Ordering::SeqCst);
            self.outbound_cond.notify_all();
        }
    }

    /// Client side handle used by the tests.
    struct TestClient {
        to_server: Arc<Mutex<VecDeque<u8>>>,
        _to_server_closed: Arc<AtomicBool>,
        to_server_cond: Arc<Condvar>,
        from_server: Arc<Mutex<VecDeque<u8>>>,
        from_server_closed: Arc<AtomicBool>,
        from_server_cond: Arc<Condvar>,
        read_buf: Vec<u8>,
    }

    fn connection_pair() -> (Box<dyn IpcStream>, TestClient) {
        let to_server = Arc::new(Mutex::new(VecDeque::new()));
        let to_server_closed = Arc::new(AtomicBool::new(false));
        let to_server_cond = Arc::new(Condvar::new());
        let from_server = Arc::new(Mutex::new(VecDeque::new()));
        let from_server_closed = Arc::new(AtomicBool::new(false));
        let from_server_cond = Arc::new(Condvar::new());
        let stream = MemoryStream {
            inbound: to_server.clone(),
            inbound_closed: to_server_closed.clone(),
            inbound_cond: to_server_cond.clone(),
            outbound: from_server.clone(),
            outbound_closed: from_server_closed.clone(),
            outbound_cond: from_server_cond.clone(),
        };
        let client = TestClient {
            to_server,
            _to_server_closed: to_server_closed,
            to_server_cond,
            from_server,
            from_server_closed,
            from_server_cond,
            read_buf: Vec::new(),
        };
        (Box::new(stream), client)
    }

    impl TestClient {
        fn send_raw(&self, bytes: &[u8]) {
            let mut q = self.to_server.lock().unwrap();
            q.extend(bytes.iter().copied());
            self.to_server_cond.notify_all();
        }

        fn send_json(&self, value: &Value) {
            let mut line = serde_json::to_vec(value).unwrap();
            line.push(b'\n');
            self.send_raw(&line);
        }

        /// Reads one line (or returns None on closed connection).
        fn read_line(&mut self, timeout: Duration) -> Option<Value> {
            let deadline = std::time::Instant::now() + timeout;
            loop {
                if let Some(pos) = self.read_buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = self.read_buf.drain(..=pos).collect();
                    let text = String::from_utf8_lossy(&line[..line.len() - 1]);
                    return Some(serde_json::from_str(&text).unwrap());
                }
                let mut queue = self.from_server.lock().unwrap();
                let now = std::time::Instant::now();
                if queue.is_empty() {
                    if self.from_server_closed.load(Ordering::SeqCst) {
                        return None;
                    }
                    if now >= deadline {
                        return None;
                    }
                    let (guard, _) = self
                        .from_server_cond
                        .wait_timeout(queue, deadline - now)
                        .unwrap_or_else(|e| e.into_inner());
                    queue = guard;
                }
                while let Some(b) = queue.pop_front() {
                    self.read_buf.push(b);
                }
            }
        }
    }

    /// Listener serving a fixed list of pre-built streams.
    struct QueueListener {
        pending: Mutex<VecDeque<Box<dyn IpcStream>>>,
        closed: AtomicBool,
    }

    impl IpcListener for QueueListener {
        fn accept(&mut self, stop: &AtomicBool) -> Result<Box<dyn IpcStream>, String> {
            loop {
                if stop.load(Ordering::SeqCst) || self.closed.load(Ordering::SeqCst) {
                    return Err("stopped".to_string());
                }
                if let Some(stream) = self.pending.lock().unwrap().pop_front() {
                    return Ok(stream);
                }
                thread::sleep(Duration::from_millis(5));
            }
        }

        fn close(&mut self) {
            self.closed.store(true, Ordering::SeqCst);
        }
    }

    // ---------------------------------------------------------------------
    // Fake service handler
    // ---------------------------------------------------------------------

    #[derive(Default)]
    struct FakeService {
        status_calls: AtomicUsize,
        stop_calls: AtomicUsize,
        start_period_calls: AtomicUsize,
        last_config: Mutex<Option<(u32, u32)>>,
        fail_stop: AtomicBool,
    }

    impl FakeService {
        fn new(_token: &str) -> Arc<Self> {
            Arc::new(Self::default())
        }
    }

    impl IpcService for FakeService {
        fn status(&self) -> DIpcStatusResult {
            self.status_calls.fetch_add(1, Ordering::SeqCst);
            DIpcStatusResult {
                state: DServiceState::Enabled,
                running: true,
                service_version: "9.9.9".to_string(),
                active_period: Some(DMonitoringPeriod {
                    id: "period-1".to_string(),
                    started_at: "2026-12-29T10:00:00.000Z".to_string(),
                    ended_at: None,
                    stop_reason: None,
                    records_action: DRecordsAction::Pending,
                    event_count: 3,
                }),
                lost_events: 2,
                last_event_at: Some("2026-12-29T10:00:05.000Z".to_string()),
            }
        }

        fn start_period(
            &self,
            period_id: &str,
            _agent_version: &str,
        ) -> Result<DIpcStartPeriodResult, IpcError> {
            self.start_period_calls.fetch_add(1, Ordering::SeqCst);
            Ok(DIpcStartPeriodResult {
                period_id: period_id.to_string(),
            })
        }

        fn stop(&self) -> Result<DIpcStopResult, IpcError> {
            self.stop_calls.fetch_add(1, Ordering::SeqCst);
            if self.fail_stop.load(Ordering::SeqCst) {
                return Err(IpcError::internal("stop failed"));
            }
            Ok(DIpcStopResult {
                period_id: Some("period-1".to_string()),
                ended_at: Some("2026-12-29T10:05:00.000Z".to_string()),
                event_count: 3,
            })
        }

        fn set_config(
            &self,
            retention_days: u32,
            retention_max_events: u32,
        ) -> Result<(), IpcError> {
            *self.last_config.lock().unwrap() = Some((retention_days, retention_max_events));
            Ok(())
        }

        fn ping(&self) -> Result<(), IpcError> {
            Ok(())
        }
    }

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    struct Harness {
        client: TestClient,
        push: PushHandle,
        service: Arc<FakeService>,
        stop: Arc<AtomicBool>,
        join: Option<thread::JoinHandle<()>>,
    }

    impl Harness {
        fn start() -> Harness {
            let (stream, client) = connection_pair();
            let listener = QueueListener {
                pending: Mutex::new(VecDeque::from(vec![stream])),
                closed: AtomicBool::new(false),
            };
            let service = FakeService::new(TOKEN);
            let stop = Arc::new(AtomicBool::new(false));
            let (server, push) = IpcServer::new(
                Box::new(listener),
                service.clone(),
                Arc::new(StaticTokenSource(TOKEN.to_string())),
                "0.1.0",
                stop.clone(),
            );
            let join = thread::spawn(move || server.run());
            Harness {
                client,
                push,
                service,
                stop,
                join: Some(join),
            }
        }

        fn authenticate(&mut self) {
            self.client.send_json(&json!({"v":1,"type":"auth","token":TOKEN}));
            let line = self.client.read_line(Duration::from_secs(2)).expect("auth_ok");
            assert_eq!(line["type"], "auth_ok");
            assert_eq!(line["service_version"], "0.1.0");
            assert_eq!(line["v"], 1);
        }

        fn request(&mut self, id: &str, method: &str, params: Value) -> Value {
            self.client.send_json(&json!({"v":1,"type":"req","id":id,"method":method,"params":params}));
            let line = self.client.read_line(Duration::from_secs(2)).expect("response");
            assert_eq!(line["type"], "res");
            assert_eq!(line["id"], id);
            line
        }

        fn shutdown(mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
    }

    #[test]
    fn authenticates_and_dispatches_every_frozen_verb() {
        let mut h = Harness::start();
        h.authenticate();

        let res = h.request("r1", "ping", json!({}));
        assert_eq!(res["ok"], true);
        assert_eq!(res["result"], json!({}));

        let res = h.request("r2", "status", json!({}));
        assert_eq!(res["ok"], true);
        assert_eq!(res["result"]["state"], "enabled");
        assert_eq!(res["result"]["running"], true);
        assert_eq!(res["result"]["service_version"], "9.9.9");
        assert_eq!(res["result"]["lost_events"], 2);
        assert_eq!(res["result"]["active_period"]["id"], "period-1");
        assert_eq!(res["result"]["last_event_at"], "2026-12-29T10:00:05.000Z");

        let res = h.request("r3", "start_period", json!({"period_id":"period-2","agent_version":"0.1.0"}));
        assert_eq!(res["ok"], true);
        assert_eq!(res["result"], json!({"period_id":"period-2"}));
        assert_eq!(h.service.start_period_calls.load(Ordering::SeqCst), 1);

        let res = h.request("r4", "set_config", json!({"retention_days": 45, "retention_max_events": 500000}));
        assert_eq!(res["ok"], true);
        assert_eq!(res["result"], json!({}));
        assert_eq!(*h.service.last_config.lock().unwrap(), Some((45, 500_000)));

        let res = h.request("r5", "stop", json!({}));
        assert_eq!(res["ok"], true);
        assert_eq!(res["result"]["period_id"], "period-1");
        assert_eq!(res["result"]["event_count"], 3);
        assert_eq!(h.service.stop_calls.load(Ordering::SeqCst), 1);
        assert_eq!(h.service.status_calls.load(Ordering::SeqCst), 1);
        h.shutdown();
    }

    #[test]
    fn wrong_or_missing_token_closes_the_connection_without_an_answer() {
        let mut h = Harness::start();
        let wrong = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
        h.client.send_json(&json!({"v":1,"type":"auth","token":wrong}));
        assert_eq!(h.client.read_line(Duration::from_millis(600)), None);
        assert_eq!(h.service.status_calls.load(Ordering::SeqCst), 0);
        h.shutdown();

        let mut h = Harness::start();
        h.client.send_json(&json!({"v":1,"type":"auth","token":"short"}));
        assert_eq!(h.client.read_line(Duration::from_millis(600)), None);
        h.shutdown();

        let mut h = Harness::start();
        // v2 auth is rejected.
        h.client.send_json(&json!({"v":2,"type":"auth","token":TOKEN}));
        assert_eq!(h.client.read_line(Duration::from_millis(600)), None);
        h.shutdown();
    }

    #[test]
    fn requests_before_auth_are_never_served() {
        let mut h = Harness::start();
        h.client.send_json(&json!({"v":1,"type":"req","id":"r1","method":"status","params":{}}));
        assert_eq!(h.client.read_line(Duration::from_millis(600)), None);
        assert_eq!(h.service.status_calls.load(Ordering::SeqCst), 0);
        h.shutdown();
    }

    #[test]
    fn invalid_params_and_unknown_methods_answer_with_typed_errors() {
        let mut h = Harness::start();
        h.authenticate();

        // status with unexpected params -> INVALID_PARAMS (unknown field).
        let res = h.request("r1", "status", json!({"extra": 1}));
        assert_eq!(res["ok"], false);
        assert_eq!(res["error"]["code"], "INVALID_PARAMS");

        // start_period with an empty period id -> INVALID_PARAMS.
        let res = h.request("r2", "start_period", json!({"period_id":"","agent_version":"0.1.0"}));
        assert_eq!(res["ok"], false);
        assert_eq!(res["error"]["code"], "INVALID_PARAMS");
        assert_eq!(h.service.start_period_calls.load(Ordering::SeqCst), 0);

        // retention out of range -> INVALID_PARAMS.
        let res = h.request("r3", "set_config", json!({"retention_days": 0, "retention_max_events": 10}));
        assert_eq!(res["ok"], false);
        assert_eq!(res["error"]["code"], "INVALID_PARAMS");
        let res = h.request("r4", "set_config", json!({"retention_days": 30, "retention_max_events": 0}));
        assert_eq!(res["ok"], false);
        assert_eq!(res["error"]["code"], "INVALID_PARAMS");

        // Unknown method with an id -> INVALID_PARAMS, connection stays open.
        h.client.send_json(&json!({"v":1,"type":"req","id":"r5","method":"delete_all","params":{}}));
        let line = h.client.read_line(Duration::from_secs(2)).unwrap();
        assert_eq!(line["id"], "r5");
        assert_eq!(line["ok"], false);
        assert_eq!(line["error"]["code"], "INVALID_PARAMS");

        // The connection still serves a valid request afterwards.
        let res = h.request("r6", "ping", json!({}));
        assert_eq!(res["ok"], true);
        h.shutdown();
    }

    #[test]
    fn handler_failure_is_reported_as_ok_false_with_code() {
        let mut h = Harness::start();
        h.authenticate();
        h.service.fail_stop.store(true, Ordering::SeqCst);
        let res = h.request("r1", "stop", json!({}));
        assert_eq!(res["ok"], false);
        assert_eq!(res["error"]["code"], "INTERNAL_ERROR");
        assert!(res["error"]["message"].as_str().unwrap().contains("stop failed"));
        h.shutdown();
    }

    #[test]
    fn malformed_line_without_an_id_closes_the_connection() {
        let mut h = Harness::start();
        h.authenticate();
        h.client.send_raw(b"this is not json\n");
        assert_eq!(h.client.read_line(Duration::from_millis(600)), None);
        h.shutdown();
    }

    #[test]
    fn oversized_line_is_rejected_and_closes_the_connection() {
        let mut h = Harness::start();
        h.authenticate();
        let mut huge = vec![b'x'; D_IPC_MAX_LINE_BYTES + 16];
        huge.push(b'\n');
        // The server closes as soon as the buffered partial line crosses the limit.
        h.client.send_raw(&huge);
        // Drain whatever the server writes before closing (no answer expected).
        let mut closed = false;
        for _ in 0..40 {
            if h.client.read_line(Duration::from_millis(100)).is_none() {
                closed = true;
                break;
            }
        }
        assert!(closed, "connection must close on an oversized line");
        h.shutdown();
    }

    #[test]
    fn pushes_are_capped_at_two_hundred_events_and_report_dropped_events() {
        let mut h = Harness::start();
        h.authenticate();
        let events: Vec<DEvent> = (0..300).map(|i| crate::queue::test_support::event(&format!("e{i:03}"))).collect();
        h.push.events("period-1", &events, 5);
        let push = h.client.read_line(Duration::from_secs(2)).expect("events push");
        assert_eq!(push["type"], "events");
        assert_eq!(push["v"], 1);
        assert_eq!(push["period_id"], "period-1");
        let pushed = push["events"].as_array().unwrap();
        assert_eq!(pushed.len(), 200);
        assert_eq!(pushed[0]["event_uuid"], "e100", "the newest 200 survive");
        assert_eq!(pushed[199]["event_uuid"], "e299");
        assert_eq!(push["lost_events"], 5 + 100);

        // A batch of exactly 200 goes out in full with the base lost count.
        let batch: Vec<DEvent> = (0..200).map(|i| crate::queue::test_support::event(&format!("b{i:03}"))).collect();
        h.push.events("period-1", &batch, 5);
        let push = h.client.read_line(Duration::from_secs(2)).expect("second push");
        assert_eq!(push["events"].as_array().unwrap().len(), 200);
        assert_eq!(push["lost_events"], 5);

        // Requests keep working while pushes flow.
        let res = h.request("r1", "ping", json!({}));
        assert_eq!(res["ok"], true);
        h.shutdown();
    }

    #[test]
    fn status_push_is_delivered_with_the_frozen_shape() {
        let mut h = Harness::start();
        h.authenticate();
        h.push.status(DIpcStatusPush {
            v: 1,
            kind: DMsgStatus::Tag,
            state: DServiceState::Enabled,
            lost_events: 4,
            last_event_at: Some("2026-12-29T10:00:05.000Z".to_string()),
        });
        let push = h.client.read_line(Duration::from_secs(2)).expect("status push");
        assert_eq!(push["type"], "status");
        assert_eq!(push["state"], "enabled");
        assert_eq!(push["lost_events"], 4);
        assert_eq!(push["last_event_at"], "2026-12-29T10:00:05.000Z");
        h.shutdown();
    }

    #[test]
    fn token_source_is_queried_per_connection_so_rotation_is_honored() {
        struct Rotating {
            token: Mutex<String>,
        }
        impl TokenSource for Rotating {
            fn current_token(&self) -> Option<String> {
                Some(self.token.lock().unwrap().clone())
            }
        }
        let token_source = Arc::new(Rotating {
            token: Mutex::new(TOKEN.to_string()),
        });
        let (s1, mut c1) = connection_pair();
        let (s2, mut c2) = connection_pair();
        let listener = QueueListener {
            pending: Mutex::new(VecDeque::from(vec![s1, s2])),
            closed: AtomicBool::new(false),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (server, _push) = IpcServer::new(
            Box::new(listener),
            FakeService::new(TOKEN),
            token_source.clone(),
            "0.1.0",
            stop.clone(),
        );
        let join = thread::spawn(move || server.run());

        c1.send_json(&json!({"v":1,"type":"auth","token":TOKEN}));
        assert_eq!(c1.read_line(Duration::from_secs(2)).unwrap()["type"], "auth_ok");

        // Rotate the token: the old token is rejected, the new one accepted.
        let new_token = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        *token_source.token.lock().unwrap() = new_token.to_string();
        c1.send_json(&json!({"v":1,"type":"req","id":"r1","method":"ping","params":{}}));
        assert_eq!(c1.read_line(Duration::from_secs(2)).unwrap()["ok"], true);

        c2.send_json(&json!({"v":1,"type":"auth","token":TOKEN}));
        assert_eq!(c2.read_line(Duration::from_millis(600)), None, "old token rejected");

        stop.store(true, Ordering::SeqCst);
        let _ = join.join();
    }

    #[test]
    fn auth_line_uses_documented_struct_shapes() {
        // Compile-time use of the contract types keeps the wire test honest:
        // a serialized auth line deserializes into DIpcAuth, a request into
        // DIpcReq, and empty params into DIpcEmptyParams.
        let auth: DIpcAuth = serde_json::from_value(json!({"v":1,"type":"auth","token":TOKEN})).unwrap();
        assert_eq!(auth.kind, DMsgAuth::Tag);
        let req: DIpcReq =
            serde_json::from_value(json!({"v":1,"type":"req","id":"x","method":"start_period",
                "params":{"period_id":"p","agent_version":"1"}}))
            .unwrap();
        assert_eq!(req.kind, DMsgReq::Tag);
        assert_eq!(req.method, DIpcMethod::StartPeriod);
        let _: DIpcStartPeriodParams = serde_json::from_value(req.params.clone()).unwrap();
        let _: DIpcEmptyParams = serde_json::from_value(json!({})).unwrap();
        let cfg: DIpcSetConfigParams =
            serde_json::from_value(json!({"retention_days": 30, "retention_max_events": 1000})).unwrap();
        assert_eq!(cfg.retention_days, 30);
    }

    #[cfg(windows)]
    mod windows_pipe {
        //! Real Windows named-pipe integration: creates the production SDDL
        //! pipe (no elevation needed for a pipe created by the current user),
        //! authenticates and exchanges a request over `std::fs::File` - the
        //! same path `IpcServiceClient` uses.

        use super::*;
        use std::io::{BufRead, BufReader, Write};
        use std::sync::atomic::AtomicU32;

        static NEXT_PIPE: AtomicU32 = AtomicU32::new(0);

        fn unique_pipe_name() -> String {
            let n = NEXT_PIPE.fetch_add(1, Ordering::SeqCst);
            format!(r"\\.\pipe\duyarga-d-ipc-test-{}-{n}", std::process::id())
        }

        fn connect_retry(pipe_name: &str) -> std::fs::File {
            // The server creates the next pipe instance when `accept` runs, so
            // a client may briefly see "not found" right after the listener
            // opens; retry like a real client would.
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            loop {
                match std::fs::OpenOptions::new().read(true).write(true).open(pipe_name) {
                    Ok(file) => return file,
                    Err(err) if std::time::Instant::now() < deadline => {
                        let _ = err;
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(err) => panic!("connect to the named pipe failed: {err}"),
                }
            }
        }

        #[test]
        fn serves_a_real_named_pipe_with_the_production_sddl() {
            let pipe_name = unique_pipe_name();
            let listener = transport::open_listener(std::path::Path::new("."), Some(&pipe_name))
                .expect("named pipe listener opens with the production SDDL");
            let service = FakeService::new(TOKEN);
            let stop = Arc::new(AtomicBool::new(false));
            let (server, push) = IpcServer::new(
                listener,
                service.clone(),
                Arc::new(StaticTokenSource(TOKEN.to_string())),
                "0.1.0",
                stop.clone(),
            );
            let (server_done_tx, server_done_rx) = std::sync::mpsc::channel::<()>();
            let server_thread = thread::spawn(move || {
                server.run();
                let _ = server_done_tx.send(());
            });

            // All client I/O runs on a helper thread so the test can bound the
            // wait: a blocked pipe read can never hang the test binary; a
            // timeout fails the test instead (the S3 regression guard).
            let (client_tx, client_rx) = std::sync::mpsc::channel::<Result<(), String>>();
            let client_pipe = pipe_name.clone();
            let client_push = push;
            let client_thread = thread::spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || -> Result<(), String> {
                        // Client 1: wrong token -> connection closed without an answer.
                        {
                            let file = connect_retry(&client_pipe);
                            let mut writer = file.try_clone().map_err(|e| e.to_string())?;
                            let mut reader = BufReader::new(file);
                            let line = format!(
                                "{{\"v\":1,\"type\":\"auth\",\"token\":\"{}\"}}\n",
                                "0".repeat(64)
                            );
                            writer.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
                            writer.flush().map_err(|e| e.to_string())?;
                            let mut answer = String::new();
                            let read = reader.read_line(&mut answer).unwrap_or(0);
                            if read != 0 {
                                return Err(format!(
                                    "rejected auth closes the pipe without an answer (got {read} bytes)"
                                ));
                            }
                        }

                        // Client 2: valid token, push + request/response exchange.
                        let file = connect_retry(&client_pipe);
                        let mut writer = file.try_clone().map_err(|e| e.to_string())?;
                        let mut reader = BufReader::new(file);
                        writeln!(writer, "{{\"v\":1,\"type\":\"auth\",\"token\":\"{TOKEN}\"}}")
                            .map_err(|e| e.to_string())?;
                        writer.flush().map_err(|e| e.to_string())?;
                        let mut line = String::new();
                        reader.read_line(&mut line).map_err(|e| e.to_string())?;
                        let auth_ok: Value = serde_json::from_str(line.trim())
                            .map_err(|e| format!("invalid auth_ok: {e}"))?;
                        if auth_ok["type"] != "auth_ok" {
                            return Err(format!("expected auth_ok, got {auth_ok}"));
                        }
                        if auth_ok["service_version"] != "0.1.0" {
                            return Err(format!("unexpected service_version: {auth_ok}"));
                        }

                        // A push emitted right after auth_ok must reach this
                        // connection (the subscriber is registered before auth_ok).
                        client_push.status(DIpcStatusPush {
                            v: 1,
                            kind: DMsgStatus::Tag,
                            state: DServiceState::Enabled,
                            lost_events: 1,
                            last_event_at: None,
                        });
                        let mut status_line = String::new();
                        reader
                            .read_line(&mut status_line)
                            .map_err(|e| e.to_string())?;
                        let status_push: Value = serde_json::from_str(status_line.trim())
                            .map_err(|e| format!("invalid status push: {e}"))?;
                        if status_push["type"] != "status" || status_push["lost_events"] != 1 {
                            return Err(format!("unexpected status push: {status_push}"));
                        }

                        writeln!(
                            writer,
                            "{{\"v\":1,\"type\":\"req\",\"id\":\"req-1\",\"method\":\"status\",\"params\":{{}}}}"
                        )
                        .map_err(|e| e.to_string())?;
                        writer.flush().map_err(|e| e.to_string())?;
                        let mut res_line = String::new();
                        reader.read_line(&mut res_line).map_err(|e| e.to_string())?;
                        let res: Value = serde_json::from_str(res_line.trim())
                            .map_err(|e| format!("invalid response: {e}"))?;
                        if res["type"] != "res"
                            || res["id"] != "req-1"
                            || res["ok"] != true
                            || res["result"]["state"] != "enabled"
                            || res["result"]["service_version"] != "9.9.9"
                        {
                            return Err(format!("unexpected response: {res}"));
                        }
                        Ok(())
                    },
                ));
                let outcome = match outcome {
                    Ok(inner) => inner,
                    Err(_) => Err("client exchange panicked".to_string()),
                };
                let _ = client_tx.send(outcome);
            });

            let outcome = client_rx
                .recv_timeout(Duration::from_secs(20))
                .expect("real named pipe exchange timed out");
            if let Err(err) = outcome {
                panic!("real named pipe exchange failed: {err}");
            }
            let _ = client_thread.join();

            // Client disconnects; the server keeps accepting and stops cleanly.
            stop.store(true, Ordering::SeqCst);
            server_done_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("the IPC server did not stop after the stop flag");
            let _ = server_thread.join();
            assert_eq!(service.status_calls.load(Ordering::SeqCst), 1);
        }

        #[test]
        fn a_second_listener_cannot_claim_an_existing_pipe_name() {
            let pipe_name = unique_pipe_name();
            let first = transport::open_listener(std::path::Path::new("."), Some(&pipe_name))
                .expect("first listener claims the name");
            // A squatter (or a second service) trying the same name fails:
            // FILE_FLAG_FIRST_PIPE_INSTANCE rejects the duplicate first instance.
            let err = transport::open_listener(std::path::Path::new("."), Some(&pipe_name))
                .err()
                .expect("a second listener with the same name must be rejected");
            assert!(err.contains("another pipe with this name exists"), "{err}");
            drop(first);
            // Once the owner is gone the name can be claimed again.
            let again = transport::open_listener(std::path::Path::new("."), Some(&pipe_name));
            assert!(again.is_ok(), "name is free after the owner dropped");
        }

        #[test]
        fn pipe_server_identity_verification_matches_the_server_image() {
            let pipe_name = unique_pipe_name();
            let listener = transport::open_listener(std::path::Path::new("."), Some(&pipe_name))
                .expect("named pipe listener opens");
            let service = FakeService::new(TOKEN);
            let stop = Arc::new(AtomicBool::new(false));
            let (server, _push) = IpcServer::new(
                listener,
                service,
                Arc::new(StaticTokenSource(TOKEN.to_string())),
                "0.1.0",
                stop.clone(),
            );
            let join = thread::spawn(move || server.run());

            let file = connect_retry(&pipe_name);
            let own_exe = std::env::current_exe().unwrap();
            // The server is this test process: its own image is accepted...
            assert_eq!(
                transport_windows::verify_pipe_server(&file, &[own_exe]),
                Ok(())
            );
            // ...while the production service image is rejected (different path).
            let protected = std::path::PathBuf::from(
                r"C:\Program Files\Duyarga\duyarga-d-service.exe",
            );
            let err = transport_windows::verify_pipe_server(&file, &[protected]).unwrap_err();
            assert!(err.contains("not an allowed server"), "{err}");
            drop(file);
            stop.store(true, Ordering::SeqCst);
            let _ = join.join();
        }
    }

    #[test]
    fn push_handle_counts_only_authenticated_subscribers() {
        let mut h = Harness::start();
        assert_eq!(h.push.subscriber_count(), 0);
        h.authenticate();
        // The subscriber is registered before auth_ok is written; a request
        // round-trip confirms the connection is fully authenticated.
        let res = h.request("r1", "ping", json!({}));
        assert_eq!(res["ok"], true);
        assert_eq!(h.push.subscriber_count(), 1);
        h.shutdown();
    }

    #[test]
    fn subscriber_is_registered_before_auth_ok_is_written() {
        // Regression guard for the real-pipe push race (S3 follow-up): a push
        // emitted by the peer as soon as it reads `auth_ok` must reach the
        // connection, so the subscriber has to be in the registry BEFORE the
        // auth_ok bytes are written to the stream.
        struct OrderProbeStream {
            inner: Box<dyn IpcStream>,
            push: Arc<std::sync::OnceLock<PushHandle>>,
            subscribers_at_auth_ok: Arc<AtomicUsize>,
        }
        impl IpcStream for OrderProbeStream {
            fn read_chunk(
                &mut self,
                buf: &mut [u8],
                timeout: Duration,
            ) -> Result<ReadOutcome, String> {
                self.inner.read_chunk(buf, timeout)
            }
            fn write_all(&mut self, data: &[u8]) -> Result<(), String> {
                if let Ok(value) = serde_json::from_slice::<Value>(data) {
                    if value.get("type").and_then(|v| v.as_str()) == Some("auth_ok") {
                        let count = self
                            .push
                            .get()
                            .map(|push| push.subscriber_count())
                            .unwrap_or(usize::MAX);
                        self.subscribers_at_auth_ok.store(count, Ordering::SeqCst);
                    }
                }
                self.inner.write_all(data)
            }
            fn shutdown(&mut self) {
                self.inner.shutdown();
            }
        }

        let (stream, client) = connection_pair();
        let seen = Arc::new(AtomicUsize::new(usize::MAX));
        let push_slot: Arc<std::sync::OnceLock<PushHandle>> =
            Arc::new(std::sync::OnceLock::new());
        let probe = OrderProbeStream {
            inner: stream,
            push: push_slot.clone(),
            subscribers_at_auth_ok: seen.clone(),
        };
        let listener = QueueListener {
            pending: Mutex::new(VecDeque::from(vec![Box::new(probe) as Box<dyn IpcStream>])),
            closed: AtomicBool::new(false),
        };
        let service = FakeService::new(TOKEN);
        let stop = Arc::new(AtomicBool::new(false));
        let (server, push) = IpcServer::new(
            Box::new(listener),
            service,
            Arc::new(StaticTokenSource(TOKEN.to_string())),
            "0.1.0",
            stop.clone(),
        );
        let _ = push_slot.set(push.clone());
        let join = thread::spawn(move || server.run());
        let mut client = client;
        client.send_json(&json!({"v":1,"type":"auth","token":TOKEN}));
        let line = client.read_line(Duration::from_secs(2)).expect("auth_ok");
        assert_eq!(line["type"], "auth_ok");
        assert_eq!(
            seen.load(Ordering::SeqCst),
            1,
            "the subscriber must be registered before auth_ok is written"
        );
        stop.store(true, Ordering::SeqCst);
        let _ = join.join();
    }

    /// Token source that counts how often the auth line reached it.
    struct CountingTokenSource {
        token: String,
        calls: Arc<AtomicUsize>,
    }

    impl TokenSource for CountingTokenSource {
        fn current_token(&self) -> Option<String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Some(self.token.clone())
        }
    }

    #[test]
    fn silent_unauthenticated_connection_is_closed_after_the_auth_timeout() {
        let (stream, client) = connection_pair();
        let service = FakeService::new(TOKEN);
        let stop = Arc::new(AtomicBool::new(false));
        let join = thread::spawn(move || {
            serve_connection_with_limits(
                stream,
                service,
                Arc::new(StaticTokenSource(TOKEN.to_string())),
                "0.1.0".to_string(),
                Arc::new(PushRegistry::default()),
                stop,
                Duration::from_millis(80),
                AUTH_MAX_BYTES,
            )
        });
        let mut client = client;
        let started = std::time::Instant::now();
        assert_eq!(client.read_line(Duration::from_secs(2)), None);
        assert!(started.elapsed() < Duration::from_secs(2), "timeout is bounded by auth_timeout");
        assert!(join.join().unwrap().is_ok());
    }

    #[test]
    fn unauthenticated_connection_sending_too_many_bytes_is_closed_without_auth() {
        let (stream, mut client) = connection_pair();
        let service = FakeService::new(TOKEN);
        let stop = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(AtomicUsize::new(0));
        let token = Arc::new(CountingTokenSource {
            token: TOKEN.to_string(),
            calls: calls.clone(),
        });
        let join = thread::spawn(move || {
            serve_connection_with_limits(
                stream,
                service,
                token,
                "0.1.0".to_string(),
                Arc::new(PushRegistry::default()),
                stop,
                Duration::from_secs(5),
                1024,
            )
        });
        // 4 KiB without a newline: over the 1 KiB pre-auth byte cap.
        client.send_raw(&vec![b'a'; 4096]);
        assert_eq!(client.read_line(Duration::from_secs(2)), None);
        assert_eq!(calls.load(Ordering::SeqCst), 0, "the auth line was never evaluated");
        assert!(join.join().unwrap().is_ok());
    }

    #[test]
    fn extra_connections_beyond_the_concurrency_limit_are_closed_immediately() {
        let mut streams: Vec<Box<dyn IpcStream>> = Vec::new();
        let mut clients = Vec::new();
        for _ in 0..(MAX_CONCURRENT_CONNECTIONS + 1) {
            let (stream, client) = connection_pair();
            streams.push(stream);
            clients.push(client);
        }
        let listener = QueueListener {
            pending: Mutex::new(VecDeque::from(streams)),
            closed: AtomicBool::new(false),
        };
        let service = FakeService::new(TOKEN);
        let stop = Arc::new(AtomicBool::new(false));
        let (server, _push) = IpcServer::new(
            Box::new(listener),
            service.clone(),
            Arc::new(StaticTokenSource(TOKEN.to_string())),
            "0.1.0",
            stop.clone(),
        );
        let join = thread::spawn(move || server.run());

        // The first MAX_CONCURRENT_CONNECTIONS connections authenticate.
        for client in clients.iter_mut().take(MAX_CONCURRENT_CONNECTIONS) {
            client.send_json(&json!({"v":1,"type":"auth","token":TOKEN}));
            let line = client.read_line(Duration::from_secs(2)).expect("auth_ok");
            assert_eq!(line["type"], "auth_ok");
        }
        // The extra connection is closed without an answer.
        let extra = clients.last_mut().unwrap();
        extra.send_json(&json!({"v":1,"type":"auth","token":TOKEN}));
        assert_eq!(
            extra.read_line(Duration::from_millis(800)),
            None,
            "the connection beyond the limit gets no auth_ok"
        );
        stop.store(true, Ordering::SeqCst);
        let _ = join.join();
    }
}
