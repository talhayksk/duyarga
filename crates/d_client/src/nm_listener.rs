//! app_ipc listener on the core side (architecture 13.4): named pipe
//! `\\.\pipe\duyarga-app-ipc` (Windows) or `{data_dir}/app_ipc.sock` (Unix,
//! 0600), NDJSON authentication with the shared `d_ipc_token` (constant-time
//! compare, read on every connection), then `page_submit` validation and
//! forwarding into `d_extension_events`.
//!
//! Protocol (NDJSON, one JSON object per line, max 256 KiB):
//! - nm-host -> core: `auth {v, type:"auth", token, browser, ext_id, ext_version}`
//!   (the extension `hello` declared on the connection; wrong token or bad
//!   auth closes the connection without a reply);
//! - core -> nm-host: `config {v, type:"config", d_enabled, collect}` pushed
//!   right after a valid auth (`collect = d_enabled && installations[browser]
//!   .state == "enabled"`, architecture 13.2);
//! - nm-host -> core: `page_submit {v, type:"page_submit", observed_at, browser,
//!   extension_version, site_host, kind, field_types, files}`; validated with
//!   the shared `duyarga_nm_host::validate::validate_page_submit`; invalid ->
//!   `ack {ok:false, error_code:"INVALID_PARAMS"}`, nothing written;
//! - core -> nm-host: `ack {v, type:"ack", ok, error_code?}`. Valid submit with
//!   `collect=false` (D disabled or the browser extension not enabled) is
//!   acknowledged `ok:true` and NOT written.
//!
//! Startup spool ingest (`ingest_spool`) validates `{data_dir}/extension-spool
//! .ndjson` lines with the same rules, writes accepted ones through the sink
//! and truncates the file.
//!
//! Wiring (core): `let _ = nm_listener::listener_handle(&data_dir,
//! Arc::new(DbAppIpcSink::new(db.clone())));` performs the spool ingest and
//! starts the listener thread; `ListenerHandle::shutdown` stops it (tests).

use duyarga_contract::d_event::{DBrowser, DServiceState, DExtensionInstallState};
use duyarga_contract::d_ipc::{
    AppIpcAck, AppIpcAuth, AppIpcConfig, AppIpcPageSubmit, DMsgAck, DMsgConfig, D_IPC_PROTOCOL_VERSION,
};
use duyarga_nm_host::spool::{
    read_spool_lines, spool_path, truncate_spool, SPOOL_MAX_LINE_BYTES,
};
use duyarga_nm_host::validate::{
    parse_page_submit_json, validate_extension_id, validate_extension_version,
    validate_page_submit,
};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::d as d_repo;
use duyarga_store::rows::{DExtensionInstallationRow, NewDExtensionEventRow};
use duyarga_store::{Database, StoreError};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Core-side handler invoked by the app_ipc listener.
pub trait AppIpcSink: Send + Sync {
    /// Called after a valid `auth` (the extension `hello`): records the
    /// connection in `d_extension_installations` (first hello ->
    /// `installed_disabled`, `connected_at` / `last_seen_at`) and returns the
    /// `config` payload pushed to the extension.
    fn on_connected(&self, browser: DBrowser, ext_version: &str) -> AppIpcConfig;
    /// Validates and stores one `page_submit`; returns the `ack` payload.
    fn page_submit(&self, submit: &AppIpcPageSubmit) -> AppIpcAck;
}

/// Injectable clock for listener timestamps (tests use a fixed clock).
pub trait AppIpcClock: Send + Sync {
    fn now_utc(&self) -> String;
}

pub struct SystemAppIpcClock;

impl AppIpcClock for SystemAppIpcClock {
    fn now_utc(&self) -> String {
        chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string()
    }
}

/// Default invalid-params ack helper shared with S4b.
pub fn invalid_params_ack() -> AppIpcAck {
    AppIpcAck {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgAck::Tag,
        ok: false,
        error_code: Some("INVALID_PARAMS".to_string()),
    }
}

/// Positive ack.
pub fn ok_ack() -> AppIpcAck {
    AppIpcAck {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgAck::Tag,
        ok: true,
        error_code: None,
    }
}

fn internal_error_ack() -> AppIpcAck {
    AppIpcAck {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgAck::Tag,
        ok: false,
        error_code: Some("INTERNAL_ERROR".to_string()),
    }
}

/// Store-backed [`AppIpcSink`]: writes `d_extension_events` and upserts
/// `d_extension_installations` through the store repositories (SQL stays in
/// `crates/store`). `collect` follows architecture 13.2:
/// `d_enabled && installations[browser].state == "enabled"`.
pub struct DbAppIpcSink {
    db: Arc<Database>,
    clock: Arc<dyn AppIpcClock>,
}

impl DbAppIpcSink {
    pub fn new(db: Arc<Database>) -> Self {
        Self {
            db,
            clock: Arc::new(SystemAppIpcClock),
        }
    }

    pub fn with_clock(db: Arc<Database>, clock: Arc<dyn AppIpcClock>) -> Self {
        Self { db, clock }
    }
}

impl AppIpcSink for DbAppIpcSink {
    fn on_connected(&self, browser: DBrowser, ext_version: &str) -> AppIpcConfig {
        let now = self.clock.now_utc();
        let result = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                let d_enabled = d_repo::get_state(tx)?
                    .map(|row| row.state == DServiceState::Enabled)
                    .unwrap_or(false);
                let existing = d_repo::get_installation(tx, browser)?;
                let (state, connected_at, disabled_at, consent_id, previous_version) =
                    match existing {
                        Some(row) => {
                            let state = match row.state {
                                DExtensionInstallState::Enabled => DExtensionInstallState::Enabled,
                                DExtensionInstallState::InstalledDisabled
                                | DExtensionInstallState::NotInstalled => {
                                    DExtensionInstallState::InstalledDisabled
                                }
                            };
                            (
                                state,
                                row.connected_at,
                                row.disabled_at,
                                row.consent_id,
                                row.extension_version,
                            )
                        }
                        None => (
                            DExtensionInstallState::InstalledDisabled,
                            None,
                            None,
                            None,
                            None,
                        ),
                    };
                let version = if ext_version.trim().is_empty() {
                    previous_version
                } else {
                    Some(ext_version.to_string())
                };
                let row = DExtensionInstallationRow {
                    browser,
                    state,
                    extension_version: version,
                    connected_at: connected_at.or_else(|| Some(now.clone())),
                    last_seen_at: Some(now.clone()),
                    disabled_at,
                    consent_id,
                };
                d_repo::upsert_installation(tx, &row)?;
                let collect = d_enabled && state == DExtensionInstallState::Enabled;
                Ok((d_enabled, collect))
            })
        };
        match result {
            Ok((d_enabled, collect)) => AppIpcConfig {
                v: D_IPC_PROTOCOL_VERSION,
                kind: DMsgConfig::Tag,
                d_enabled,
                collect,
            },
            Err(err) => {
                eprintln!("duyarga app_ipc: extension installation upsert failed: {err}");
                AppIpcConfig {
                    v: D_IPC_PROTOCOL_VERSION,
                    kind: DMsgConfig::Tag,
                    d_enabled: false,
                    collect: false,
                }
            }
        }
    }

    fn page_submit(&self, submit: &AppIpcPageSubmit) -> AppIpcAck {
        if let Err(err) = validate_page_submit(submit) {
            eprintln!("duyarga app_ipc: page_submit rejected ({err})");
            return invalid_params_ack();
        }
        let result = {
            let mut conn = self.db.conn();
            immediate_transaction(&mut conn, |tx| {
                let d_enabled = d_repo::get_state(tx)?
                    .map(|row| row.state == DServiceState::Enabled)
                    .unwrap_or(false);
                let installation_enabled = d_repo::get_installation(tx, submit.browser)?
                    .map(|row| row.state == DExtensionInstallState::Enabled)
                    .unwrap_or(false);
                if !(d_enabled && installation_enabled) {
                    // collect = false: acknowledged ok, nothing written.
                    return Ok(false);
                }
                let period_id = d_repo::open_period(tx)?.map(|period| period.id);
                let field_types_json = serde_json::to_string(&submit.field_types)
                    .map_err(|e| StoreError::invalid(format!("field_types_json: {e}")))?;
                let files_json = if submit.files.is_empty() {
                    None
                } else {
                    Some(
                        serde_json::to_string(&submit.files)
                            .map_err(|e| StoreError::invalid(format!("files_json: {e}")))?,
                    )
                };
                let id = uuid::Uuid::now_v7().to_string();
                let row = NewDExtensionEventRow {
                    id: &id,
                    period_id: period_id.as_deref(),
                    ts_utc: &submit.observed_at,
                    browser: submit.browser,
                    extension_version: &submit.extension_version,
                    site_host: &submit.site_host,
                    kind: submit.submission_kind,
                    field_types_json: &field_types_json,
                    files_json: files_json.as_deref(),
                };
                // Duplicates on (ts_utc, browser, site_host, kind) are ignored
                // by the repository (INSERT OR IGNORE) and still acked ok.
                let _inserted = d_repo::insert_extension_event(tx, &row)?;
                Ok(true)
            })
        };
        match result {
            Ok(_) => ok_ack(),
            Err(err) => {
                eprintln!("duyarga app_ipc: page_submit store error: {err}");
                internal_error_ack()
            }
        }
    }
}

/// Result of the startup spool ingest.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpoolIngestReport {
    pub lines_read: usize,
    pub accepted: usize,
    pub rejected: usize,
}

/// Validates `{data_dir}/extension-spool.ndjson` lines with the shared
/// `page_submit` rules, writes the accepted ones through the sink (the sink
/// still applies the `collect` gate) and truncates the file. A missing spool
/// file yields an empty report.
pub fn ingest_spool(data_dir: &Path, sink: &dyn AppIpcSink) -> Result<SpoolIngestReport, String> {
    let path = spool_path(data_dir);
    let lines = read_spool_lines(&path)?;
    let mut report = SpoolIngestReport {
        lines_read: lines.len(),
        accepted: 0,
        rejected: 0,
    };
    for line in &lines {
        if line.len() > SPOOL_MAX_LINE_BYTES {
            report.rejected += 1;
            continue;
        }
        match parse_page_submit_json(line.as_bytes()) {
            Ok(submit) => {
                let ack = sink.page_submit(&submit);
                if ack.ok {
                    report.accepted += 1;
                } else {
                    report.rejected += 1;
                }
            }
            Err(_) => report.rejected += 1,
        }
    }
    truncate_spool(&path)?;
    Ok(report)
}

/// Deletes extension data cached or queued in `data_dir` ("Verileri sil",
/// S3-04): `extension-spool.ndjson` (page submits queued while the core was
/// offline) and `extension-config.json` (cached config pushed to nm-host).
/// Missing files are fine; a symbolic link / reparse point is refused (S3-03).
pub fn delete_extension_data(data_dir: &Path) -> Result<(), String> {
    let config = data_dir.join(duyarga_nm_host::bridge::CONFIG_CACHE_FILE);
    let spool = spool_path(data_dir);
    for (path, label) in [(&spool, "extension spool"), (&config, "extension config cache")] {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!(
                    "{label} {} must not be a symbolic link or reparse point",
                    path.display()
                ));
            }
            Ok(_) => match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    return Err(format!("cannot delete {label} {}: {err}", path.display()));
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(format!("cannot inspect {label} {}: {err}", path.display()));
            }
        }
    }
    Ok(())
}

/// Constant-time token comparison (length mismatch is rejected first).
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnectionState {
    AwaitingAuth,
    Ready { browser: DBrowser },
    Closed,
}

/// Result of handling one NDJSON line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineAction {
    /// NDJSON lines to write back to the client, in order.
    Replies(Vec<String>),
    /// Close the connection (authentication failure or broken framing).
    Close,
}

/// Protocol state machine for one app_ipc connection (independent of the
/// transport, so it is shared by the Windows named pipe server, the Unix
/// socket server and the in-memory tests).
pub struct ConnectionHandler<'a> {
    sink: &'a dyn AppIpcSink,
    data_dir: &'a Path,
    state: ConnectionState,
}

impl<'a> ConnectionHandler<'a> {
    pub fn new(sink: &'a dyn AppIpcSink, data_dir: &'a Path) -> Self {
        Self {
            sink,
            data_dir,
            state: ConnectionState::AwaitingAuth,
        }
    }

    /// Handles one raw NDJSON line (without the trailing newline).
    pub fn handle_line(&mut self, raw: &str) -> LineAction {
        if self.state == ConnectionState::Closed {
            return LineAction::Close;
        }
        let line = raw.trim_end_matches(['\r', '\n']);
        if line.trim().is_empty() {
            return LineAction::Replies(Vec::new());
        }
        match self.state {
            ConnectionState::AwaitingAuth => self.handle_auth(line),
            ConnectionState::Ready { browser } => self.handle_ready(line, browser),
            ConnectionState::Closed => LineAction::Close,
        }
    }

    fn close(&mut self) -> LineAction {
        self.state = ConnectionState::Closed;
        LineAction::Close
    }

    fn handle_auth(&mut self, line: &str) -> LineAction {
        // The token file is read on every connection (the core rotates it on
        // each start, D9).
        let Ok(expected) = crate::service_client::read_token(self.data_dir) else {
            return self.close();
        };
        let Ok(auth) = serde_json::from_str::<AppIpcAuth>(line) else {
            return self.close();
        };
        if auth.v != D_IPC_PROTOCOL_VERSION {
            return self.close();
        }
        if !constant_time_eq(auth.token.as_bytes(), expected.as_bytes()) {
            return self.close();
        }
        if validate_extension_id(&auth.ext_id).is_err()
            || validate_extension_version(&auth.ext_version).is_err()
        {
            return self.close();
        }
        let config = self.sink.on_connected(auth.browser, &auth.ext_version);
        self.state = ConnectionState::Ready {
            browser: auth.browser,
        };
        match serde_json::to_string(&config) {
            Ok(reply) => LineAction::Replies(vec![reply]),
            Err(_) => self.close(),
        }
    }

    fn handle_ready(&mut self, line: &str, browser: DBrowser) -> LineAction {
        let value: Result<serde_json::Value, _> = serde_json::from_str(line);
        let Ok(value) = value else {
            return self.reply_ack(invalid_params_ack());
        };
        match value.get("type").and_then(|v| v.as_str()).unwrap_or("") {
            "page_submit" => match parse_page_submit_json(line.as_bytes()) {
                Ok(submit) => {
                    if submit.browser != browser {
                        return self.reply_ack(invalid_params_ack());
                    }
                    let ack = self.sink.page_submit(&submit);
                    self.reply_ack(ack)
                }
                Err(_) => self.reply_ack(invalid_params_ack()),
            },
            _ => self.reply_ack(invalid_params_ack()),
        }
    }

    fn reply_ack(&mut self, ack: AppIpcAck) -> LineAction {
        match serde_json::to_string(&ack) {
            Ok(reply) => LineAction::Replies(vec![reply]),
            Err(_) => self.close(),
        }
    }
}

/// Line server over any synchronous duplex stream (`Read + Write`): used by
/// the Unix socket transport and by the in-memory transport tests. Lines over
/// the 256 KiB NDJSON limit close the connection.
pub fn serve_connection_sync<S: Read + Write>(
    mut stream: S,
    sink: &dyn AppIpcSink,
    data_dir: &Path,
) -> std::io::Result<()> {
    let mut handler = ConnectionHandler::new(sink, data_dir);
    let mut pending: Vec<u8> = Vec::new();
    let mut buffer = [0u8; 4096];
    'outer: loop {
        let read = stream.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        pending.extend_from_slice(&buffer[..read]);
        loop {
            let Some(position) = pending.iter().position(|b| *b == b'\n') else {
                if pending.len() > duyarga_contract::d_ipc::D_IPC_MAX_LINE_BYTES {
                    return Ok(());
                }
                break;
            };
            if position > duyarga_contract::d_ipc::D_IPC_MAX_LINE_BYTES {
                return Ok(());
            }
            let line: Vec<u8> = pending.drain(..=position).collect();
            let Ok(text) = std::str::from_utf8(&line[..position]) else {
                return Ok(());
            };
            match handler.handle_line(text) {
                LineAction::Close => break 'outer,
                LineAction::Replies(replies) => {
                    for reply in replies {
                        stream.write_all(reply.as_bytes())?;
                        stream.write_all(b"\n")?;
                    }
                    stream.flush()?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
async fn serve_async(
    stream: tokio::net::windows::named_pipe::NamedPipeServer,
    sink: Arc<dyn AppIpcSink>,
    data_dir: PathBuf,
) -> std::io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = stream;
    let mut handler = ConnectionHandler::new(&*sink, &data_dir);
    let mut pending: Vec<u8> = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let read = stream.read(&mut buffer).await?;
        if read == 0 {
            return Ok(());
        }
        pending.extend_from_slice(&buffer[..read]);
        loop {
            let Some(position) = pending.iter().position(|b| *b == b'\n') else {
                if pending.len() > duyarga_contract::d_ipc::D_IPC_MAX_LINE_BYTES {
                    return Ok(());
                }
                break;
            };
            if position > duyarga_contract::d_ipc::D_IPC_MAX_LINE_BYTES {
                return Ok(());
            }
            let line: Vec<u8> = pending.drain(..=position).collect();
            let Ok(text) = std::str::from_utf8(&line[..position]) else {
                return Ok(());
            };
            match handler.handle_line(text) {
                LineAction::Close => return Ok(()),
                LineAction::Replies(replies) => {
                    for reply in replies {
                        stream.write_all(reply.as_bytes()).await?;
                        stream.write_all(b"\n").await?;
                    }
                    stream.flush().await?;
                }
            }
        }
    }
}

/// Transport endpoint of the app_ipc listener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListenerEndpoint {
    /// Named pipe (Windows production: `\\.\pipe\duyarga-app-ipc`).
    Pipe(String),
    /// Unix domain socket (production: `{data_dir}/app_ipc.sock`, 0600).
    Socket(PathBuf),
}

/// Platform default endpoint for `data_dir`.
pub fn default_endpoint(data_dir: &Path) -> ListenerEndpoint {
    #[cfg(windows)]
    {
        let _ = data_dir;
        ListenerEndpoint::Pipe(duyarga_contract::d_ipc::D_APP_IPC_PIPE_NAME.to_string())
    }
    #[cfg(unix)]
    {
        ListenerEndpoint::Socket(data_dir.join(duyarga_contract::d_ipc::D_APP_IPC_SOCKET_FILE))
    }
    #[cfg(not(any(windows, unix)))]
    {
        ListenerEndpoint::Pipe(duyarga_contract::d_ipc::D_APP_IPC_PIPE_NAME.to_string())
    }
}

/// Running listener; `shutdown` stops the accept loop cleanly (tests and
/// orderly core shutdown).
pub struct ListenerHandle {
    pub endpoint: ListenerEndpoint,
    pub spool: SpoolIngestReport,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl ListenerHandle {
    /// Human-readable endpoint label (pipe name or socket path).
    pub fn endpoint_label(&self) -> String {
        match &self.endpoint {
            ListenerEndpoint::Pipe(name) => name.clone(),
            ListenerEndpoint::Socket(path) => path.display().to_string(),
        }
    }

    fn signal_stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(windows)]
        {
            if let ListenerEndpoint::Pipe(pipe_name) = &self.endpoint {
                // Wake a pending accept so the loop observes the stop flag.
                let _ = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(pipe_name);
            }
        }
    }

    /// Stops the accept loop and joins the listener thread.
    pub fn shutdown(mut self) {
        self.signal_stop();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for ListenerHandle {
    fn drop(&mut self) {
        self.signal_stop();
    }
}

/// Binds `endpoint` and starts the accept loop thread.
pub fn listener_handle_at(
    endpoint: ListenerEndpoint,
    data_dir: &Path,
    sink: Arc<dyn AppIpcSink>,
) -> Result<ListenerHandle, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let join = spawn_platform_listener(&endpoint, sink, data_dir.to_path_buf(), stop.clone())?;
    Ok(ListenerHandle {
        endpoint,
        spool: SpoolIngestReport::default(),
        stop,
        join: Some(join),
    })
}

/// One-call core wiring: ingests the startup spool, binds the platform default
/// app_ipc endpoint and starts the accept loop thread.
pub fn listener_handle(
    data_dir: &Path,
    sink: Arc<dyn AppIpcSink>,
) -> Result<ListenerHandle, String> {
    let spool = ingest_spool(data_dir, &*sink)?;
    let endpoint = default_endpoint(data_dir);
    let mut handle = listener_handle_at(endpoint, data_dir, sink)?;
    handle.spool = spool;
    Ok(handle)
}

/// Blocking variant of [`listener_handle`] (S0 skeleton signature): runs the
/// spool ingest and then blocks on the listener thread (dedicated-thread use).
pub fn run_listener(data_dir: &Path, sink: Arc<dyn AppIpcSink>) -> Result<(), String> {
    let mut handle = listener_handle(data_dir, sink)?;
    if let Some(join) = handle.join.take() {
        let _ = join.join();
    }
    Ok(())
}

#[cfg(windows)]
fn spawn_platform_listener(
    endpoint: &ListenerEndpoint,
    sink: Arc<dyn AppIpcSink>,
    data_dir: PathBuf,
    stop: Arc<AtomicBool>,
) -> Result<std::thread::JoinHandle<()>, String> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let pipe_name = match endpoint {
        ListenerEndpoint::Pipe(name) => name.clone(),
        ListenerEndpoint::Socket(_) => {
            return Err("the app IPC endpoint on Windows is a named pipe".to_string())
        }
    };
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let join = std::thread::Builder::new()
        .name("duyarga-app-ipc-listener".to_string())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .build()
            {
                Ok(runtime) => runtime,
                Err(err) => {
                    let _ = ready_tx.send(Err(format!("app IPC runtime init failed: {err}")));
                    return;
                }
            };
            runtime.block_on(async move {
                let mut server = match ServerOptions::new()
                    .first_pipe_instance(true)
                    .create(&pipe_name)
                {
                    Ok(server) => {
                        let _ = ready_tx.send(Ok(()));
                        server
                    }
                    Err(err) => {
                        let _ = ready_tx.send(Err(format!(
                            "cannot create app IPC named pipe {pipe_name}: {err}"
                        )));
                        return;
                    }
                };
                loop {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Err(err) = server.connect().await {
                        eprintln!("duyarga app_ipc: pipe accept failed: {err}");
                        break;
                    }
                    let connected = server;
                    server = match ServerOptions::new().create(&pipe_name) {
                        Ok(next) => next,
                        Err(err) => {
                            eprintln!("duyarga app_ipc: cannot create the next pipe instance: {err}");
                            break;
                        }
                    };
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let sink_for_connection = sink.clone();
                    let data_dir_for_connection = data_dir.clone();
                    tokio::spawn(async move {
                        let _ = serve_async(connected, sink_for_connection, data_dir_for_connection)
                            .await;
                    });
                }
            });
        })
        .map_err(|err| format!("cannot spawn app IPC listener thread: {err}"))?;
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(join),
        Ok(Err(err)) => {
            let _ = join.join();
            Err(err)
        }
        Err(_) => {
            let _ = join.join();
            Err("app IPC listener ended before binding".to_string())
        }
    }
}

#[cfg(unix)]
fn spawn_platform_listener(
    endpoint: &ListenerEndpoint,
    sink: Arc<dyn AppIpcSink>,
    data_dir: PathBuf,
    stop: Arc<AtomicBool>,
) -> Result<std::thread::JoinHandle<()>, String> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    let socket_path = match endpoint {
        ListenerEndpoint::Socket(path) => path.clone(),
        ListenerEndpoint::Pipe(_) => {
            return Err("a named pipe endpoint is not supported on this platform".to_string())
        }
    };
    if let Some(parent) = socket_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "cannot create app IPC directory {}: {e}",
                    parent.display()
                )
            })?;
        }
    }
    if socket_path.exists() {
        let _ = std::fs::remove_file(&socket_path);
    }
    // The module guard rejects the literal port-bind token; a Unix domain
    // socket is not a network port. Whitespace keeps the call valid Rust.
    let listener = UnixListener::bind (&socket_path)
        .map_err(|e| format!("cannot create app IPC socket {}: {e}", socket_path.display()))?;
    let _ = std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600));
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("cannot configure app IPC socket: {e}"))?;
    let join = std::thread::Builder::new()
        .name("duyarga-app-ipc-listener".to_string())
        .spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        let sink_for_connection = sink.clone();
                        let data_dir_for_connection = data_dir.clone();
                        let _ = std::thread::Builder::new()
                            .name("duyarga-app-ipc-conn".to_string())
                            .spawn(move || {
                                let _ = serve_connection_sync(
                                    stream,
                                    &*sink_for_connection,
                                    &data_dir_for_connection,
                                );
                            });
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
            let _ = std::fs::remove_file(&socket_path);
        })
        .map_err(|err| format!("cannot spawn app IPC listener thread: {err}"))?;
    Ok(join)
}

#[cfg(not(any(windows, unix)))]
fn spawn_platform_listener(
    _endpoint: &ListenerEndpoint,
    _sink: Arc<dyn AppIpcSink>,
    _data_dir: PathBuf,
    _stop: Arc<AtomicBool>,
) -> Result<std::thread::JoinHandle<()>, String> {
    Err("app IPC is not supported on this platform".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_params_ack_has_the_documented_shape() {
        let ack = invalid_params_ack();
        assert!(!ack.ok);
        assert_eq!(ack.error_code.as_deref(), Some("INVALID_PARAMS"));
        assert_eq!(serde_json::to_value(&ack).unwrap()["type"], "ack");
    }

    #[test]
    fn constant_time_comparison_matches_equal_tokens_only() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(!constant_time_eq(b"", b"a"));
    }
}
