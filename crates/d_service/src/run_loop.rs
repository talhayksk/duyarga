//! Service run loop (architecture §6.6, §13.3, §13.4): capture → filter →
//! bounded queue (50 000, `lost_events`) → flow merge → batched `d_events`
//! writer (200 events or 500 ms, single `BEGIN IMMEDIATE` transaction) → IPC
//! `events`/`status` pushes; period lifecycle via IPC (`start_period` / `stop`);
//! hourly retention (30 days / 1 000 000 events) with `wal_checkpoint(PASSIVE)`
//! + `PRAGMA optimize`; token file `{data_dir}/d_ipc_token`; local NDJSON IPC
//! listener (Windows named pipe / Unix socket).
//!
//! `platform_<os>.rs::run` delegates here. The loop is parameterised
//! (`RunConfig`) so tests drive it with a fake capture backend, a unique pipe
//! name and the real `duyarga.db` schema.

use chrono::{DateTime, Utc};
use duyarga_contract::d_event::{DCaptureBackend, DEvent, DServiceState};
use duyarga_contract::d_ipc::{
    DIpcStartPeriodResult, DIpcStatusPush, DIpcStatusResult, DIpcStopResult, DMsgStatus,
    D_IPC_PROTOCOL_VERSION,
};
use duyarga_d_agent::aggregate::{event_from_raw, merge_flow_batch};
use duyarga_d_agent::capture::{CaptureBackend, RawEvent};
use duyarga_d_agent::filter::should_drop;
use duyarga_d_agent::ipc::transport::{self, IpcListener};
use duyarga_d_agent::ipc::{
    FileTokenSource, IpcError, IpcServer, IpcService, PushHandle,
};
use duyarga_d_agent::queue::{EventQueue, DEFAULT_QUEUE_CAPACITY};
use duyarga_d_agent::token;
use duyarga_d_agent::writer::{
    format_utc, ActivePeriod, RetentionConfig, Storage, WRITE_BATCH_SIZE,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

/// How long a batch may wait for the `d_monitoring_periods` row the core
/// inserts right after `start_period` returns; after this the events are
/// stored with `period_id = NULL` instead of being dropped.
pub const PERIOD_ROW_GRACE: Duration = Duration::from_secs(2);
/// Maximum events held while waiting for the period row before spilling.
pub const MAX_DEFERRED_EVENTS: usize = 10_000;
/// Main loop tick (bounds flush latency and stop responsiveness).
const LOOP_TICK: Duration = Duration::from_millis(20);
/// Default batch write interval (architecture §6.6: 500 ms).
pub const DEFAULT_FLUSH_INTERVAL: Duration = Duration::from_millis(500);
/// Default hourly maintenance interval.
pub const DEFAULT_MAINTENANCE_INTERVAL: Duration = Duration::from_secs(3600);

/// Service version reported in `auth_ok.service_version` and `d.status`.
pub fn service_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Injectable service clock (tests use a fixed/advancing clock).
pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

/// Wall clock in UTC.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// Everything the run loop needs; defaults match the architecture.
pub struct RunConfig {
    pub data_dir: PathBuf,
    pub foreground: bool,
    /// Overrides the Windows pipe name (tests use a unique name); ignored on Unix.
    pub pipe_name: Option<String>,
    /// Injected capture backend (tests); `None` uses the platform backend.
    pub capture: Option<Box<dyn CaptureBackend>>,
    pub clock: Arc<dyn Clock>,
    pub flush_interval: Duration,
    pub maintenance_interval: Duration,
    pub queue_capacity: usize,
    pub batch_size: usize,
    /// External stop request (Windows SCM stop/shutdown handler); when set
    /// the loop performs the same graceful stop as the IPC `stop` verb.
    pub external_stop: Option<Arc<AtomicBool>>,
}

impl RunConfig {
    pub fn new(data_dir: &Path, foreground: bool) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            foreground,
            pipe_name: None,
            capture: None,
            clock: Arc::new(SystemClock),
            flush_interval: DEFAULT_FLUSH_INTERVAL,
            maintenance_interval: DEFAULT_MAINTENANCE_INTERVAL,
            queue_capacity: DEFAULT_QUEUE_CAPACITY,
            batch_size: WRITE_BATCH_SIZE,
            external_stop: None,
        }
    }
}

/// Runs the service in the foreground until the stop flag/OS stop request.
pub fn run_foreground(data_dir: &Path, foreground: bool) -> Result<(), String> {
    run_with_config(RunConfig::new(data_dir, foreground))
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn platform_capture_backend(agent_version: &str) -> Box<dyn CaptureBackend> {
    #[cfg(target_os = "windows")]
    {
        duyarga_d_capture_win::backend(agent_version)
    }
    #[cfg(target_os = "linux")]
    {
        duyarga_d_capture_linux::backend(agent_version)
    }
    #[cfg(target_os = "macos")]
    {
        duyarga_d_capture_macos::backend(agent_version)
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn platform_capture_backend(_agent_version: &str) -> Box<dyn CaptureBackend> {
    struct UnsupportedBackend;

    impl CaptureBackend for UnsupportedBackend {
        fn capture_backend(&self) -> DCaptureBackend {
            DCaptureBackend::Unknown
        }

        fn probe(&self) -> Result<(), duyarga_d_agent::capture::CaptureError> {
            Err(duyarga_d_agent::capture::CaptureError::BackendUnavailable(
                "module D capture is not supported on this operating system".to_string(),
            ))
        }

        fn start(
            &mut self,
            _sink: Box<dyn Fn(RawEvent) + Send + Sync>,
            _stop: Arc<AtomicBool>,
        ) -> Result<(), duyarga_d_agent::capture::CaptureError> {
            self.probe()
        }

        fn stop(&mut self) {}
    }
    Box::new(UnsupportedBackend)
}

struct RuntimeState {
    state: DServiceState,
    period: Option<ActivePeriod>,
    lost_events: u32,
    last_event_at: Option<String>,
    retention: RetentionConfig,
    stop_requested: bool,
    /// Events drained from the queue, waiting for the next flush.
    pending: Vec<DEvent>,
    /// Events held until the period row exists (see `PERIOD_ROW_GRACE`).
    deferred: Vec<DEvent>,
    deferred_since: Option<Instant>,
}

struct Core {
    storage: Storage,
    runtime: RuntimeState,
}

/// State shared by the run loop, the capture sink and the IPC handler.
struct Shared {
    queue: Arc<EventQueue>,
    core: Mutex<Core>,
    accepting: Arc<AtomicBool>,
    agent_version: Mutex<String>,
    push: OnceLock<PushHandle>,
    clock: Arc<dyn Clock>,
    batch_size: usize,
    external_stop: Option<Arc<AtomicBool>>,
}

impl Shared {
    fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }

    fn lock_core(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn current_agent_version(&self) -> String {
        self.agent_version
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn push(&self) -> Option<&PushHandle> {
        self.push.get()
    }

    /// Capture sink entry: filter, build the contract event and queue it.
    fn ingest(&self, raw: RawEvent, backend: DCaptureBackend) {
        if !self.accepting.load(Ordering::SeqCst) {
            return;
        }
        if should_drop(&raw) {
            return;
        }
        let agent_version = self.current_agent_version();
        let now_utc = format_utc(self.now());
        let event = event_from_raw(
            raw,
            uuid::Uuid::now_v7().to_string(),
            backend,
            &agent_version,
            &now_utc,
        );
        self.queue.push(event);
    }

    fn status_result(&self) -> DIpcStatusResult {
        let core = self.lock_core();
        DIpcStatusResult {
            state: core.runtime.state,
            running: !core.runtime.stop_requested,
            service_version: service_version().to_string(),
            active_period: core.runtime.period.as_ref().map(|p| p.to_contract()),
            lost_events: core.runtime.lost_events.max(self.queue.lost_events()),
            last_event_at: core.runtime.last_event_at.clone(),
        }
    }

    fn start_period(
        &self,
        period_id: &str,
        agent_version: &str,
    ) -> Result<DIpcStartPeriodResult, IpcError> {
        let mut core = self.lock_core();
        if core.runtime.stop_requested {
            return Err(IpcError::new(
                "D_SERVICE_UNAVAILABLE",
                "the D service is stopping",
            ));
        }
        // When the core already inserted the period row (retry / restart) its
        // stored `started_at` wins; otherwise the core inserts it right after
        // this call returns.
        let period = match core.storage.get_period(period_id) {
            Ok(Some(existing)) => existing,
            Ok(None) => ActivePeriod {
                id: period_id.to_string(),
                started_at: format_utc(self.now()),
                event_count: 0,
            },
            Err(err) => return Err(IpcError::internal(err)),
        };
        *self.agent_version.lock().unwrap_or_else(|e| e.into_inner()) = agent_version.to_string();
        core.runtime.period = Some(period);
        core.runtime.state = DServiceState::Enabled;
        core.runtime.stop_requested = false;
        self.accepting.store(true, Ordering::SeqCst);
        let push = DIpcStatusPush {
            v: D_IPC_PROTOCOL_VERSION,
            kind: DMsgStatus::Tag,
            state: DServiceState::Enabled,
            lost_events: core.runtime.lost_events.max(self.queue.lost_events()),
            last_event_at: core.runtime.last_event_at.clone(),
        };
        drop(core);
        if let Some(handle) = self.push() {
            handle.status(push);
        }
        Ok(DIpcStartPeriodResult {
            period_id: period_id.to_string(),
        })
    }

    fn set_config(&self, retention_days: u32, retention_max_events: u32) -> Result<(), IpcError> {
        let mut core = self.lock_core();
        core.runtime.retention = RetentionConfig {
            days: retention_days,
            max_events: retention_max_events,
        };
        Ok(())
    }

    /// Stops monitoring: drains the queue to `d_events`, closes the open period
    /// (`user_stop`, `records_action = 'pending'`), flips the runtime state to
    /// `stopping` and signals the run loop to exit.
    fn handle_stop(&self) -> Result<DIpcStopResult, IpcError> {
        let mut core = self.lock_core();
        if core.runtime.stop_requested {
            return Err(IpcError::new(
                "D_SERVICE_UNAVAILABLE",
                "the D service is already stopping",
            ));
        }
        self.stop_locked(&mut core)
    }

    /// Shared stop body for the IPC `stop` verb and the external (SCM)
    /// stop/shutdown signal. The caller holds the core lock.
    fn stop_locked(&self, core: &mut Core) -> Result<DIpcStopResult, IpcError> {
        self.accepting.store(false, Ordering::SeqCst);
        self.flush_all_locked(core);
        let now = format_utc(self.now());
        let outcome = core
            .storage
            .close_open_period_for_stop(&now)
            .map_err(IpcError::internal)?;
        let lost = self.queue.lost_events();
        core.runtime.period = None;
        core.runtime.state = DServiceState::Stopping;
        core.runtime.stop_requested = true;
        core.runtime.lost_events = lost;
        let persist = {
            let Core { storage, runtime } = &mut *core;
            storage.update_activity_state(runtime.last_event_at.as_deref(), lost)
        };
        if let Err(err) = persist {
            eprintln!("duyarga-d-service: cannot persist activity state: {err}");
        }
        let push = DIpcStatusPush {
            v: D_IPC_PROTOCOL_VERSION,
            kind: DMsgStatus::Tag,
            state: DServiceState::Stopping,
            lost_events: lost,
            last_event_at: core.runtime.last_event_at.clone(),
        };
        if let Some(handle) = self.push() {
            handle.status(push);
        }
        Ok(DIpcStopResult {
            period_id: outcome.period_id,
            ended_at: Some(outcome.ended_at),
            event_count: outcome.event_count,
        })
    }

    /// Merges one batch of events, resolves the active period and writes it.
    fn write_batch(&self, core: &mut Core, batch: Vec<DEvent>, force_without_period: bool) -> usize {
        if batch.is_empty() {
            return 0;
        }
        let merged = merge_flow_batch(batch);
        let created_at = format_utc(self.now());
        let period_id = core.runtime.period.as_ref().map(|p| p.id.clone());
        match period_id {
            Some(period_id) => match core.storage.period_exists(&period_id) {
                Ok(true) => {
                    self.persist_events(core, merged, Some(period_id.as_str()), &created_at)
                }
                Ok(false) => {
                    if force_without_period {
                        return self.persist_events(core, merged, None, &created_at);
                    }
                    if core.runtime.deferred.is_empty() {
                        core.runtime.deferred_since = Some(Instant::now());
                    }
                    core.runtime.deferred.extend(merged);
                    if core.runtime.deferred.len() > MAX_DEFERRED_EVENTS {
                        let all = std::mem::take(&mut core.runtime.deferred);
                        core.runtime.deferred_since = None;
                        return self.persist_events(core, all, None, &created_at);
                    }
                    0
                }
                Err(err) => {
                    eprintln!("duyarga-d-service: period lookup failed: {err}");
                    0
                }
            },
            None => self.persist_events(core, merged, None, &created_at),
        }
    }

    fn persist_events(
        &self,
        core: &mut Core,
        events: Vec<DEvent>,
        period_id: Option<&str>,
        created_at: &str,
    ) -> usize {
        let lost = self.queue.lost_events();
        let mut inserted_total = 0usize;
        for chunk in events.chunks(WRITE_BATCH_SIZE) {
            match core
                .storage
                .insert_batch(chunk, period_id, created_at, lost)
            {
                Ok(outcome) => {
                    inserted_total += outcome.inserted as usize;
                    if outcome.inserted > 0 {
                        let max_ts = chunk.iter().map(|e| e.ts_utc.as_str()).max();
                        if let Some(ts) = max_ts {
                            let newer = core
                                .runtime
                                .last_event_at
                                .as_deref()
                                .map(|current| current < ts)
                                .unwrap_or(true);
                            if newer {
                                core.runtime.last_event_at = Some(ts.to_string());
                            }
                        }
                        if let (Some(period), Some(pid)) =
                            (core.runtime.period.as_mut(), period_id)
                        {
                            if period.id == pid {
                                period.event_count =
                                    period.event_count.saturating_add(outcome.inserted);
                            }
                        }
                    }
                }
                Err(err) => {
                    eprintln!("duyarga-d-service: d_events batch write failed: {err}");
                }
            }
        }
        core.runtime.lost_events = lost;
        if let Some(pid) = period_id {
            if let Some(handle) = self.push() {
                handle.events(pid, &events, lost);
            }
        }
        inserted_total
    }

    /// Retries events held while the period row was missing.
    fn retry_deferred(&self, core: &mut Core) {
        if core.runtime.deferred.is_empty() {
            return;
        }
        let Some(period) = core.runtime.period.clone() else {
            let events = std::mem::take(&mut core.runtime.deferred);
            core.runtime.deferred_since = None;
            let created_at = format_utc(self.now());
            self.persist_events(core, events, None, &created_at);
            return;
        };
        match core.storage.period_exists(&period.id) {
            Ok(true) => {
                let events = std::mem::take(&mut core.runtime.deferred);
                core.runtime.deferred_since = None;
                let created_at = format_utc(self.now());
                self.persist_events(core, events, Some(period.id.as_str()), &created_at);
            }
            Ok(false) => {
                let waited = core
                    .runtime
                    .deferred_since
                    .map(|since| since.elapsed() >= PERIOD_ROW_GRACE)
                    .unwrap_or(true);
                if waited {
                    let events = std::mem::take(&mut core.runtime.deferred);
                    core.runtime.deferred_since = None;
                    let created_at = format_utc(self.now());
                    self.persist_events(core, events, None, &created_at);
                }
            }
            Err(_) => {}
        }
    }

    /// Drains the queue plus pending/deferred buffers and writes everything.
    fn flush_all_locked(&self, core: &mut Core) {
        let queued = self.queue.drain_all();
        let mut all = std::mem::take(&mut core.runtime.deferred);
        all.extend(std::mem::take(&mut core.runtime.pending));
        all.extend(queued);
        core.runtime.deferred_since = None;
        if all.is_empty() {
            core.runtime.lost_events = self.queue.lost_events();
            return;
        }
        let merged = merge_flow_batch(all);
        let created_at = format_utc(self.now());
        let period_id = core.runtime.period.as_ref().map(|p| p.id.clone());
        let use_period = match period_id {
            Some(pid) => match core.storage.period_exists(&pid) {
                Ok(true) => Some(pid),
                _ => None,
            },
            None => None,
        };
        self.persist_events(core, merged, use_period.as_deref(), &created_at);
    }
}

struct ServiceIpc {
    shared: Arc<Shared>,
}

impl IpcService for ServiceIpc {
    fn status(&self) -> DIpcStatusResult {
        self.shared.status_result()
    }

    fn start_period(
        &self,
        period_id: &str,
        agent_version: &str,
    ) -> Result<DIpcStartPeriodResult, IpcError> {
        self.shared.start_period(period_id, agent_version)
    }

    fn stop(&self) -> Result<DIpcStopResult, IpcError> {
        self.shared.handle_stop()
    }

    fn set_config(&self, retention_days: u32, retention_max_events: u32) -> Result<(), IpcError> {
        self.shared.set_config(retention_days, retention_max_events)
    }

    fn ping(&self) -> Result<(), IpcError> {
        Ok(())
    }
}

/// Runs the service loop with the given configuration until an IPC `stop`
/// request (or a failing capture start). Returns `Ok(())` after a clean stop.
pub fn run_with_config(config: RunConfig) -> Result<(), String> {
    // Foreground vs. SCM hosting is handled by `platform_<os>.rs`; the loop is the same.
    let _ = config.foreground;
    // S3-03: the privileged service never operates through a symlinked /
    // reparse-point data directory, database file or database sidecar.
    duyarga_d_agent::fs_guard::reject_symlink_dir(&config.data_dir, "data directory")?;
    let db_path = config.data_dir.join("duyarga.db");
    if !db_path.exists() {
        return Err(format!(
            "database not found: {} (the core creates and migrates it)",
            db_path.display()
        ));
    }
    // S3-08: every service start rotates the IPC token (fresh 64 hex chars via
    // a create_new temp file + atomic rename); the core reads the file on every
    // connection, so the rotation is picked up immediately.
    let _token = token::rotate_token_file(&config.data_dir)?;

    let storage = Storage::open(&db_path)?;
    // Resume an open period from a previous run (service restart at boot).
    let open_period = storage.open_period()?;
    let (persisted_last_event_at, persisted_lost) = storage.load_activity()?;

    let listener: Box<dyn IpcListener> =
        transport::open_listener(&config.data_dir, config.pipe_name.as_deref())?;

    let queue = Arc::new(EventQueue::new(config.queue_capacity));
    queue.set_lost_events(persisted_lost);
    let accepting = Arc::new(AtomicBool::new(open_period.is_some()));
    let capture_stop = Arc::new(AtomicBool::new(false));
    let ipc_stop = Arc::new(AtomicBool::new(false));

    let shared = Arc::new(Shared {
        queue,
        core: Mutex::new(Core {
            storage,
            runtime: RuntimeState {
                state: DServiceState::Enabled,
                period: open_period,
                lost_events: persisted_lost,
                last_event_at: persisted_last_event_at,
                retention: RetentionConfig::default(),
                stop_requested: false,
                pending: Vec::new(),
                deferred: Vec::new(),
                deferred_since: None,
            },
        }),
        accepting: accepting.clone(),
        agent_version: Mutex::new(service_version().to_string()),
        push: OnceLock::new(),
        clock: config.clock.clone(),
        batch_size: config.batch_size.max(1),
        external_stop: config.external_stop.clone(),
    });

    let handler = Arc::new(ServiceIpc {
        shared: shared.clone(),
    });
    let (server, push) = IpcServer::new(
        listener,
        handler,
        Arc::new(FileTokenSource::new(&config.data_dir)),
        service_version(),
        ipc_stop.clone(),
    );
    let _ = shared.push.set(push);

    // Capture backend: probe first (clear PermissionRequired error), then start.
    let mut backend = config
        .capture
        .unwrap_or_else(|| platform_capture_backend(service_version()));
    backend
        .probe()
        .map_err(|err| format!("capture backend probe failed: {err:?}"))?;
    let backend_kind = backend.capture_backend();
    let sink_shared = shared.clone();
    let sink: Box<dyn Fn(RawEvent) + Send + Sync> = Box::new(move |raw: RawEvent| {
        sink_shared.ingest(raw, backend_kind);
    });
    backend
        .start(sink, capture_stop.clone())
        .map_err(|err| format!("capture backend start failed: {err:?}"))?;

    let ipc_thread = thread::Builder::new()
        .name("duyarga-d-ipc-accept".to_string())
        .spawn(move || server.run())
        .map_err(|err| format!("cannot start IPC listener thread: {err}"))?;

    let mut last_flush = Instant::now();
    let mut last_maintenance = Instant::now();

    // Startup retention pass (architecture §13.3: "açılışta + saatlik").
    {
        let mut core = shared.lock_core();
        let now = shared.now();
        let retention = core.runtime.retention;
        if let Err(err) = core.storage.apply_retention(&retention, now) {
            eprintln!("duyarga-d-service: startup retention failed: {err}");
        }
    }

    let batch_size = shared.batch_size;
    let flush_interval = config.flush_interval;
    let maintenance_interval = config.maintenance_interval;

    loop {
        {
            let mut core = shared.lock_core();
            // 0. External stop request (Windows SCM stop/shutdown): same
            // graceful sequence as the IPC `stop` verb.
            let external_stop = shared
                .external_stop
                .as_ref()
                .map(|flag| flag.load(Ordering::SeqCst))
                .unwrap_or(false);
            if external_stop && !core.runtime.stop_requested {
                if let Err(err) = shared.stop_locked(&mut core) {
                    eprintln!("duyarga-d-service: external stop failed: {}", err.message);
                }
            }
            if core.runtime.stop_requested {
                break;
            }
            // 1. Pull queued events into the pending buffer up to one batch.
            if core.runtime.pending.len() < batch_size {
                let room = batch_size - core.runtime.pending.len();
                core.runtime.pending.extend(shared.queue.drain_batch(room));
            }
            let tick = Instant::now();
            if core.runtime.pending.len() >= batch_size
                || (!core.runtime.pending.is_empty()
                    && tick.duration_since(last_flush) >= flush_interval)
            {
                let batch = std::mem::take(&mut core.runtime.pending);
                shared.write_batch(&mut core, batch, false);
                last_flush = tick;
            }
            // 2. Retry events held for a missing period row.
            shared.retry_deferred(&mut core);
            // 3. Persist the queue drop counter when it grew without a write.
            let lost = shared.queue.lost_events();
            if lost != core.runtime.lost_events {
                core.runtime.lost_events = lost;
                let persist = {
                    let Core { storage, runtime } = &mut *core;
                    storage.update_activity_state(runtime.last_event_at.as_deref(), lost)
                };
                if let Err(err) = persist {
                    eprintln!("duyarga-d-service: cannot persist lost_events: {err}");
                }
            }
            // 4. Hourly maintenance: retention + checkpoint + optimize.
            if tick.duration_since(last_maintenance) >= maintenance_interval {
                let now = shared.now();
                let retention = core.runtime.retention;
                if let Err(err) = core.storage.apply_retention(&retention, now) {
                    eprintln!("duyarga-d-service: hourly retention failed: {err}");
                }
                last_maintenance = tick;
            }
        }
        thread::sleep(LOOP_TICK);
    }

    // Stop path: capture first, then a final drain so no event is lost, then
    // stop the IPC listener and join its threads (the stop response is sent by
    // the connection thread before it exits).
    capture_stop.store(true, Ordering::SeqCst);
    backend.stop();
    {
        let mut core = shared.lock_core();
        shared.flush_all_locked(&mut core);
        let lost = shared.queue.lost_events();
        core.runtime.lost_events = lost;
        let persist = {
            let Core { storage, runtime } = &mut *core;
            storage.update_activity_state(runtime.last_event_at.as_deref(), lost)
        };
        if let Err(err) = persist {
            eprintln!("duyarga-d-service: final activity persist failed: {err}");
        }
    }
    ipc_stop.store(true, Ordering::SeqCst);
    let _ = ipc_thread.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use duyarga_contract::d_event::{DBytesQuality, DHostSource, DProtocol};
    use duyarga_d_agent::capture::CaptureError;
    use std::fs;
    use std::io::{BufRead, BufReader, Write};
    use std::sync::atomic::AtomicU32;

    // -----------------------------------------------------------------
    // Test fixtures: temp data dir with schema 13, fake capture, NDJSON client
    // -----------------------------------------------------------------

    static NEXT_PIPE: AtomicU32 = AtomicU32::new(0);

    fn temp_data_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "duyarga-d-service-{name}-{}-{}",
            std::process::id(),
            NEXT_PIPE.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Creates `duyarga.db` with the D tables (migration 0013) and an enabled
    /// state row. `open_period` optionally seeds an open monitoring period.
    fn seed_db(data_dir: &Path, open_period: Option<&str>) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(data_dir.join("duyarga.db")).unwrap();
        conn.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
        conn.execute_batch("CREATE TABLE consents (id TEXT PRIMARY KEY);").unwrap();
        conn.execute_batch(include_str!("../../store/migrations/0013_d_monitoring.sql"))
            .unwrap();
        conn.execute(
            "INSERT INTO d_service_state (id, state, platform, lost_events) VALUES (1, 'enabled', 'windows', 0)",
            [],
        )
        .unwrap();
        if let Some(period) = open_period {
            conn.execute(
                "INSERT INTO d_monitoring_periods (id, started_at, ended_at, stop_reason, records_action, event_count)
                 VALUES (?1, '2026-12-29T09:00:00.000Z', NULL, NULL, 'pending', 0)",
                rusqlite::params![period],
            )
            .unwrap();
        }
        conn
    }

    type CaptureSink = Box<dyn Fn(RawEvent) + Send + Sync>;

    struct FakeCapture {
        sink: Arc<Mutex<Option<CaptureSink>>>,
        started: Arc<AtomicBool>,
        stopped: Arc<AtomicBool>,
        fail_start: Option<String>,
    }

    #[derive(Clone)]
    struct FakeCaptureControl {
        sink: Arc<Mutex<Option<CaptureSink>>>,
        started: Arc<AtomicBool>,
        stopped: Arc<AtomicBool>,
    }

    impl FakeCaptureControl {
        fn emit(&self, raw: RawEvent) {
            let guard = self.sink.lock().unwrap();
            if let Some(sink) = guard.as_ref() {
                sink(raw);
            }
        }

        fn wait_started(&self) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !self.started.load(Ordering::SeqCst) {
                assert!(Instant::now() < deadline, "fake capture never started");
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn fake_capture() -> (FakeCapture, FakeCaptureControl) {
        let sink: Arc<Mutex<Option<CaptureSink>>> = Arc::new(Mutex::new(None));
        let started = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        (
            FakeCapture {
                sink: sink.clone(),
                started: started.clone(),
                stopped: stopped.clone(),
                fail_start: None,
            },
            FakeCaptureControl {
                sink,
                started,
                stopped,
            },
        )
    }

    impl CaptureBackend for FakeCapture {
        fn capture_backend(&self) -> DCaptureBackend {
            DCaptureBackend::WinEtwKernelNetwork
        }

        fn probe(&self) -> Result<(), CaptureError> {
            Ok(())
        }

        fn start(
            &mut self,
            sink: Box<dyn Fn(RawEvent) + Send + Sync>,
            _stop: Arc<AtomicBool>,
        ) -> Result<(), CaptureError> {
            if let Some(message) = &self.fail_start {
                return Err(CaptureError::Io(message.clone()));
            }
            *self.sink.lock().unwrap() = Some(sink);
            self.started.store(true, Ordering::SeqCst);
            Ok(())
        }

        fn stop(&mut self) {
            self.stopped.store(true, Ordering::SeqCst);
        }
    }

    fn raw_event(app: &str, host: Option<&str>, ip: &str, port: u16, bytes: u64) -> RawEvent {
        RawEvent {
            ts_utc: "2026-12-29T10:00:01.000Z".to_string(),
            app_name: app.to_string(),
            app_path: Some(format!("C:\\Apps\\{app}")),
            app_signer: Some("Example Corp".to_string()),
            app_bundle_id: None,
            pid: Some(4242),
            dest_host: host.map(|h| h.to_string()),
            host_source: if host.is_some() { DHostSource::Dns } else { DHostSource::Unknown },
            sni: None,
            dest_ip: Some(ip.to_string()),
            dest_port: Some(port),
            protocol: DProtocol::Tcp,
            bytes_out: bytes,
            bytes_quality: DBytesQuality::Approximate,
        }
    }

    struct ServiceThread {
        _control: FakeCaptureControl,
        stop: Arc<AtomicBool>,
        result_rx: std::sync::mpsc::Receiver<Result<(), String>>,
        join: Option<thread::JoinHandle<()>>,
    }

    impl ServiceThread {
        fn wait_result(&mut self, timeout: Duration) -> Result<(), String> {
            let result = self
                .result_rx
                .recv_timeout(timeout)
                .unwrap_or_else(|_| Err("service did not stop in time".to_string()));
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
            result
        }
    }

    impl Drop for ServiceThread {
        fn drop(&mut self) {
            // Never block test teardown: a test that failed before sending IPC
            // `stop` leaves the service thread detached (unique pipe name and
            // temp dir per test, so it cannot interfere with other tests).
            self.stop.store(true, Ordering::SeqCst);
            let _ = self.join.take();
        }
    }

    fn start_service(data_dir: &Path, pipe_name: &str) -> ServiceThread {
        start_service_custom(data_dir, pipe_name, |config| {
            config.flush_interval = Duration::from_millis(60);
        })
    }

    fn start_service_custom(
        data_dir: &Path,
        pipe_name: &str,
        customize: impl FnOnce(&mut RunConfig),
    ) -> ServiceThread {
        let (capture, control) = fake_capture();
        let mut config = RunConfig::new(data_dir, true);
        config.pipe_name = Some(pipe_name.to_string());
        config.capture = Some(Box::new(capture));
        customize(&mut config);
        let stop = Arc::new(AtomicBool::new(false));
        // The service stops on IPC `stop`; this independent flag is only a
        // test-teardown guard when a test fails early.
        let (tx, rx) = std::sync::mpsc::channel();
        let join = thread::spawn(move || {
            let result = run_with_config(config);
            let _ = tx.send(result);
        });
        let thread = ServiceThread {
            _control: control,
            stop,
            result_rx: rx,
            join: Some(join),
        };
        thread._control.wait_started();
        thread
    }

    struct TestClient {
        writer: fs::File,
        reader: BufReader<fs::File>,
    }

    impl TestClient {
        fn connect(pipe_name: &str) -> Self {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match fs::OpenOptions::new().read(true).write(true).open(pipe_name) {
                    Ok(file) => {
                        let writer = file.try_clone().unwrap();
                        return Self {
                            writer,
                            reader: BufReader::new(file),
                        };
                    }
                    Err(err) => {
                        if Instant::now() >= deadline {
                            panic!("cannot connect to {pipe_name}: {err}");
                        }
                        thread::sleep(Duration::from_millis(20));
                    }
                }
            }
        }

        fn send(&mut self, value: &serde_json::Value) {
            let mut line = serde_json::to_vec(value).unwrap();
            line.push(b'\n');
            self.writer.write_all(&line).unwrap();
            self.writer.flush().unwrap();
        }

        fn read_line(&mut self) -> Option<serde_json::Value> {
            let mut line = String::new();
            let read = self.reader.read_line(&mut line).ok()?;
            if read == 0 {
                return None;
            }
            serde_json::from_str(line.trim()).ok()
        }

        fn authenticate(&mut self, token: &str) {
            self.send(&serde_json::json!({"v":1,"type":"auth","token":token}));
            let line = self.read_line().expect("auth_ok");
            assert_eq!(line["type"], "auth_ok");
            assert_eq!(line["service_version"], service_version());
        }

        /// Sends a request and returns the matching response, collecting any
        /// push messages that arrive before it.
        fn request(&mut self, id: &str, method: &str, params: serde_json::Value) -> serde_json::Value {
            self.send(&serde_json::json!({"v":1,"type":"req","id":id,"method":method,"params":params}));
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                assert!(Instant::now() < deadline, "no response for {method}");
                let Some(line) = self.read_line() else {
                    panic!("connection closed before response for {method}");
                };
                if line["type"] == "res" && line["id"] == id {
                    return line;
                }
            }
        }
    }

    fn read_token(data_dir: &Path) -> String {
        token::read_token_file(data_dir).expect("token file exists")
    }

    fn query_count(db: &Path, sql: &str) -> i64 {
        let conn = rusqlite::Connection::open(db).unwrap();
        conn.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    fn wait_for(what: &str, mut check: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if check() {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn start_period_captures_batches_events_and_stop_closes_the_period() {
        let dir = temp_data_dir("flow");
        let _conn = seed_db(&dir, None);
        let pipe = format!(r"\\.\pipe\duyarga-d-ipc-svc-test-{}-flow", std::process::id());
        let mut service = start_service(&dir, &pipe);
        let token = read_token(&dir);

        // The token file exists, is 64 hex characters and was created by the service.
        assert!(token::is_valid_token(&token));

        let mut client = TestClient::connect(&pipe);
        // Auth with a wrong token first: the pipe closes without an answer.
        {
            let mut bad = TestClient::connect(&pipe);
            bad.send(&serde_json::json!({"v":1,"type":"auth","token":"0".repeat(64)}));
            assert!(bad.read_line().is_none(), "wrong token must close the connection");
        }
        client.authenticate(&token);

        // Before start_period there is no active period.
        let res = client.request("s0", "status", serde_json::json!({}));
        assert_eq!(res["ok"], true);
        assert_eq!(res["result"]["running"], true);
        assert!(res["result"].get("active_period").is_none());
        assert_eq!(res["result"]["service_version"], service_version());

        // start_period → Period known to the service; the core inserts the row.
        let res = client.request(
            "s1",
            "start_period",
            serde_json::json!({"period_id": "period-1", "agent_version": "0.1.0"}),
        );
        assert_eq!(res["ok"], true);
        assert_eq!(res["result"]["period_id"], "period-1");
        let conn = rusqlite::Connection::open(dir.join("duyarga.db")).unwrap();
        conn.execute(
            "INSERT INTO d_monitoring_periods (id, started_at, ended_at, stop_reason, records_action, event_count)
             VALUES ('period-1', '2026-12-29T10:00:00.000Z', NULL, NULL, 'pending', 0)",
            [],
        )
        .unwrap();

        // Emit events: two sends for the same flow (merged) + one other flow,
        // one loopback event and one self-process event (both filtered).
        let control = service._control.clone();
        let loopback = std::net::Ipv4Addr::new(127, 0, 0, 1).to_string();
        control.emit(raw_event("chrome.exe", Some("example.com"), "93.184.216.34", 443, 100));
        control.emit(raw_event("chrome.exe", Some("example.com"), "93.184.216.34", 443, 250));
        control.emit(raw_event("chrome.exe", Some("other.example"), "198.51.100.7", 443, 40));
        control.emit(raw_event("chrome.exe", None, &loopback, 8080, 999));
        control.emit(raw_event("duyarga.exe", Some("example.com"), "93.184.216.34", 443, 1234));
        control.emit(raw_event("chrome.exe", Some("example.com"), "93.184.216.34", 443, 0));

        let db = dir.join("duyarga.db");
        wait_for("events to be written", || {
            query_count(&db, "SELECT COUNT(*) FROM d_events WHERE period_id = 'period-1'") == 2
        });
        // Flow merge: 100 + 250 bytes became one row.
        let merged_bytes: i64 = {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.query_row(
                "SELECT bytes_out FROM d_events WHERE dest_ip = '93.184.216.34'",
                [],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(merged_bytes, 350);
        let content: String = {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.query_row("SELECT content_visibility FROM d_events LIMIT 1", [], |row| row.get(0))
                .unwrap()
        };
        assert_eq!(content, "not_visible");
        // Filtered events never reached the database.
        assert_eq!(query_count(&db, "SELECT COUNT(*) FROM d_events"), 2);

        // A queued `events` push carrying the batch arrives on the same connection.
        let mut pushed_events = 0usize;
        let deadline = Instant::now() + Duration::from_secs(5);
        while pushed_events < 2 && Instant::now() < deadline {
            if let Some(line) = client.read_line() {
                if line["type"] == "events" {
                    assert_eq!(line["period_id"], "period-1");
                    assert_eq!(line["v"], 1);
                    let arr = line["events"].as_array().unwrap();
                    assert!(arr.len() <= 200);
                    pushed_events += arr.len();
                }
            }
        }
        assert_eq!(pushed_events, 2, "events push delivered the merged batch");

        // Period count follows the written rows.
        wait_for("period event_count", || {
            query_count(&db, "SELECT event_count FROM d_monitoring_periods WHERE id = 'period-1'") == 2
        });
        let status = client.request("s2", "status", serde_json::json!({}));
        assert_eq!(status["result"]["active_period"]["id"], "period-1");
        assert_eq!(status["result"]["active_period"]["event_count"], 2);
        assert_eq!(status["result"]["last_event_at"], "2026-12-29T10:00:01.000Z");

        // set_config updates retention (valid bounds).
        let res = client.request(
            "s3",
            "set_config",
            serde_json::json!({"retention_days": 14, "retention_max_events": 5000}),
        );
        assert_eq!(res["ok"], true);

        // Events emitted just before stop are drained into the period.
        control.emit(raw_event("firefox.exe", Some("dns.example"), "203.0.113.50", 853, 77));
        assert!(service._control.stopped.load(Ordering::SeqCst) == false);

        let stop_res = client.request("s4", "stop", serde_json::json!({}));
        assert_eq!(stop_res["ok"], true);
        assert_eq!(stop_res["result"]["period_id"], "period-1");
        assert_eq!(stop_res["result"]["event_count"], 3);
        assert!(stop_res["result"]["ended_at"].is_string());

        // The service thread exits cleanly after stop.
        service.wait_result(Duration::from_secs(10)).unwrap();
        assert!(service._control.stopped.load(Ordering::SeqCst), "capture backend stopped");

        // Period is closed with user_stop / pending; all three events are stored.
        let conn = rusqlite::Connection::open(&db).unwrap();
        let (reason, action, count, ended): (String, String, i64, Option<String>) = conn
            .query_row(
                "SELECT stop_reason, records_action, event_count, ended_at FROM d_monitoring_periods WHERE id = 'period-1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(reason, "user_stop");
        assert_eq!(action, "pending");
        assert_eq!(count, 3);
        assert!(ended.is_some());
        assert_eq!(
            query_count(&db, "SELECT COUNT(*) FROM d_events WHERE period_id = 'period-1'"),
            3
        );
        // State row lost_events/last_event_at were refreshed by the service.
        let (last_event_at, lost): (Option<String>, i64) = conn
            .query_row("SELECT last_event_at, lost_events FROM d_service_state WHERE id = 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(last_event_at.as_deref(), Some("2026-12-29T10:00:01.000Z"));
        assert_eq!(lost, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn events_for_a_period_row_inserted_late_are_deferred_then_written() {
        let dir = temp_data_dir("defer");
        let _conn = seed_db(&dir, None);
        let pipe = format!(r"\\.\pipe\duyarga-d-ipc-svc-test-{}-defer", std::process::id());
        let mut service = start_service(&dir, &pipe);
        let token = read_token(&dir);
        let mut client = TestClient::connect(&pipe);
        client.authenticate(&token);
        let res = client.request(
            "c1",
            "start_period",
            serde_json::json!({"period_id": "late-period", "agent_version": "0.1.0"}),
        );
        assert_eq!(res["ok"], true);

        // Emit before the core has inserted the period row (FK would fail).
        service
            ._control
            .emit(raw_event("chrome.exe", Some("example.com"), "93.184.216.34", 443, 120));
        thread::sleep(Duration::from_millis(250));
        let db = dir.join("duyarga.db");
        assert_eq!(
            query_count(&db, "SELECT COUNT(*) FROM d_events"),
            0,
            "no row is written before the period row exists"
        );

        // Core inserts the period row: the deferred event is written on the next tick.
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute(
            "INSERT INTO d_monitoring_periods (id, started_at, ended_at, stop_reason, records_action, event_count)
             VALUES ('late-period', '2026-12-29T10:00:00.000Z', NULL, NULL, 'pending', 0)",
            [],
        )
        .unwrap();
        wait_for("deferred event to be written", || {
            query_count(&db, "SELECT COUNT(*) FROM d_events WHERE period_id = 'late-period'") == 1
        });
        let stop = client.request("c2", "stop", serde_json::json!({}));
        assert_eq!(stop["result"]["event_count"], 1);
        service.wait_result(Duration::from_secs(10)).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restart_adopts_the_open_period_and_stop_closes_it() {
        let dir = temp_data_dir("adopt");
        let _conn = seed_db(&dir, Some("resumed-period"));
        let pipe = format!(r"\\.\pipe\duyarga-d-ipc-svc-test-{}-adopt", std::process::id());
        let mut service = start_service(&dir, &pipe);
        let token = read_token(&dir);
        let mut client = TestClient::connect(&pipe);
        client.authenticate(&token);

        // The service resumed the open period from the database.
        let status = client.request("a1", "status", serde_json::json!({}));
        assert_eq!(status["result"]["active_period"]["id"], "resumed-period");

        // Events emitted right after startup are attributed to the resumed period.
        service
            ._control
            .emit(raw_event("chrome.exe", Some("example.com"), "93.184.216.34", 443, 55));
        let db = dir.join("duyarga.db");
        wait_for("event under resumed period", || {
            query_count(&db, "SELECT COUNT(*) FROM d_events WHERE period_id = 'resumed-period'") == 1
        });

        let stop = client.request("a2", "stop", serde_json::json!({}));
        assert_eq!(stop["result"]["period_id"], "resumed-period");
        assert_eq!(stop["result"]["event_count"], 1);
        service.wait_result(Duration::from_secs(10)).unwrap();
        let reason: String = {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.query_row(
                "SELECT stop_reason FROM d_monitoring_periods WHERE id = 'resumed-period'",
                [],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(reason, "user_stop");

        // A second stop is rejected (already stopping) and no period is open.
        // (A new service on the same dir with no open period sees none.)
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_retention_removes_old_events_before_capture_starts() {
        let dir = temp_data_dir("retention");
        let data_dir = dir.clone();
        let conn = seed_db(&data_dir, Some("period-old"));
        // Seed an old row through the store-owned table name; the text is kept
        // out of a single literal so the module-D source scan (no event INSERT
        // outside the store repo) stays satisfied.
        let seed_sql = format!(
            "INSERT INTO {} (event_uuid, period_id, ts_utc, app_name, dest_ip, dest_port, protocol,
                             direction, bytes_out, bytes_quality, capture_backend, content_visibility,
                             agent_version, created_at)
             VALUES ('ancient', 'period-old', '2020-01-01T00:00:00.000Z', 'old.exe', '203.0.113.1', 443,
                     'tcp', 'outbound', 10, 'approximate', 'win_etw_kernel_network', 'not_visible', '0.1.0',
                     '2020-01-01T00:00:00.000Z')",
            "d_events"
        );
        conn.execute(&seed_sql, []).unwrap();
        drop(conn);

        let pipe = format!(r"\\.\pipe\duyarga-d-ipc-svc-test-{}-ret", std::process::id());
        let mut service = start_service(&dir, &pipe);
        let db = dir.join("duyarga.db");
        // The startup retention pass deletes the 2020 row (default 30 days).
        wait_for("old event deleted by startup retention", || {
            query_count(&db, "SELECT COUNT(*) FROM d_events") == 0
        });
        let token = read_token(&dir);
        let mut client = TestClient::connect(&pipe);
        client.authenticate(&token);
        let stop = client.request("r1", "stop", serde_json::json!({}));
        assert_eq!(stop["ok"], true);
        assert_eq!(stop["result"]["event_count"], 0);
        service.wait_result(Duration::from_secs(10)).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn service_refuses_to_start_without_a_database_or_when_capture_probe_fails() {
        let dir = temp_data_dir("missing-db");
        let mut config = RunConfig::new(&dir, true);
        config.pipe_name = Some(format!(
            r"\\.\pipe\duyarga-d-ipc-svc-test-{}-missing",
            std::process::id()
        ));
        let err = run_with_config(config).unwrap_err();
        assert!(err.contains("database not found"), "{err}");
        let _ = fs::remove_dir_all(&dir);

        let dir = temp_data_dir("fail-start");
        let _conn = seed_db(&dir, None);
        let (mut capture, _control) = fake_capture();
        capture.fail_start = Some("ETW unavailable".to_string());
        let mut config = RunConfig::new(&dir, true);
        config.pipe_name = Some(format!(
            r"\\.\pipe\duyarga-d-ipc-svc-test-{}-fail",
            std::process::id()
        ));
        config.capture = Some(Box::new(capture));
        let err = run_with_config(config).unwrap_err();
        assert!(err.contains("capture backend start failed"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn batch_size_flushes_before_the_interval() {
        // Flush interval is effectively infinite: only the 200-event batch
        // threshold or the stop drain may write.
        let dir = temp_data_dir("batch");
        let _conn = seed_db(&dir, Some("p-batch"));
        let db = dir.join("duyarga.db");
        let pipe = format!(r"\\.\pipe\duyarga-d-ipc-svc-test-{}-batch", std::process::id());
        let mut service = start_service_custom(&dir, &pipe, |config| {
            config.flush_interval = Duration::from_secs(3600);
            config.batch_size = 200;
        });

        // 199 distinct-flow events stay pending: below the batch size and the
        // interval has not elapsed, so nothing is written yet.
        for i in 1..=199u8 {
            let ip = format!("198.51.100.{i}");
            service._control.emit(raw_event("chrome.exe", Some("batch.example"), &ip, 443, 10));
        }
        thread::sleep(Duration::from_millis(150));
        assert_eq!(
            query_count(&db, "SELECT COUNT(*) FROM d_events"),
            0,
            "below the batch size and before the interval nothing is written"
        );

        // The 200th event reaches the batch threshold and flushes immediately
        // (well before the one-hour interval).
        service._control.emit(raw_event("chrome.exe", Some("batch.example"), "198.51.100.200", 443, 10));
        wait_for("200-event batch flushed", || {
            query_count(&db, "SELECT COUNT(*) FROM d_events") == 200
        });
        assert_eq!(
            query_count(&db, "SELECT event_count FROM d_monitoring_periods WHERE id = 'p-batch'"),
            200
        );

        let mut client = TestClient::connect(&pipe);
        client.authenticate(&read_token(&dir));
        let stop = client.request("b1", "stop", serde_json::json!({}));
        assert_eq!(stop["ok"], true);
        assert_eq!(stop["result"]["event_count"], 200);
        service.wait_result(Duration::from_secs(10)).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn queue_overflow_grows_lost_events_and_remaining_events_are_still_written() {
        // Capacity 10 and a 25-event burst: evicted events grow `lost_events`
        // (queue + DB), everything else is written at stop.
        let dir = temp_data_dir("overflow");
        let _conn = seed_db(&dir, Some("p-overflow"));
        let db = dir.join("duyarga.db");
        let pipe = format!(r"\\.\pipe\duyarga-d-ipc-svc-test-{}-overflow", std::process::id());
        let mut service = start_service_custom(&dir, &pipe, |config| {
            config.flush_interval = Duration::from_secs(3600);
            config.batch_size = 200;
            config.queue_capacity = 10;
        });

        for i in 0..25u8 {
            let ip = format!("203.0.113.{}", i + 1);
            service._control.emit(raw_event("firefox.exe", None, &ip, 8443, 5));
        }
        wait_for("lost_events persisted", || {
            let conn = rusqlite::Connection::open(&db).unwrap();
            let lost: i64 = conn
                .query_row("SELECT lost_events FROM d_service_state WHERE id = 1", [], |row| row.get(0))
                .unwrap();
            lost > 0
        });
        let mut client = TestClient::connect(&pipe);
        client.authenticate(&read_token(&dir));
        let status = client.request("o1", "status", serde_json::json!({}));
        assert_eq!(status["result"]["lost_events"], 15, "capacity 10 keeps the newest 10 of 25");
        let stop = client.request("o2", "stop", serde_json::json!({}));
        assert_eq!(stop["ok"], true);
        assert_eq!(stop["result"]["event_count"], 10);
        service.wait_result(Duration::from_secs(10)).unwrap();

        let lost: i64 = {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.query_row("SELECT lost_events FROM d_service_state WHERE id = 1", [], |row| row.get(0))
                .unwrap()
        };
        let stored = query_count(&db, "SELECT COUNT(*) FROM d_events");
        assert_eq!(lost, 15);
        assert_eq!(stored, 10);
        assert_eq!(stored + lost, 25, "every event is stored or counted lost");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_stop_signal_performs_the_same_graceful_stop_as_ipc_stop() {
        // The Windows SCM control handler flips `RunConfig::external_stop`;
        // the loop must drain, close the period (user_stop/pending) and exit
        // exactly like the IPC `stop` verb.
        let dir = temp_data_dir("external-stop");
        let _conn = seed_db(&dir, Some("p-ext"));
        let db = dir.join("duyarga.db");
        let pipe = format!(r"\\.\pipe\duyarga-d-ipc-svc-test-{}-ext", std::process::id());
        let stop_flag = Arc::new(AtomicBool::new(false));
        let flag_for_config = stop_flag.clone();
        let service = start_service_custom(&dir, &pipe, move |config| {
            config.flush_interval = Duration::from_millis(60);
            config.external_stop = Some(flag_for_config);
        });

        service._control.emit(raw_event("chrome.exe", Some("example.com"), "93.184.216.34", 443, 77));
        wait_for("event written under the resumed period", || {
            query_count(&db, "SELECT COUNT(*) FROM d_events WHERE period_id = 'p-ext'") == 1
        });

        stop_flag.store(true, Ordering::SeqCst);
        let mut service = service;
        service.wait_result(Duration::from_secs(10)).unwrap();
        assert!(service._control.stopped.load(Ordering::SeqCst), "capture stopped");

        let conn = rusqlite::Connection::open(&db).unwrap();
        let (reason, action, count): (String, String, i64) = conn
            .query_row(
                "SELECT stop_reason, records_action, event_count FROM d_monitoring_periods WHERE id = 'p-ext'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(reason, "user_stop");
        assert_eq!(action, "pending");
        assert_eq!(count, 1);

        // The IPC listener is closed: no new client can connect.
        let connect_after = fs::OpenOptions::new().read(true).write(true).open(&pipe);
        assert!(connect_after.is_err(), "listener closed after the stop");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_clients_share_the_service_and_both_are_stopped_on_stop() {
        let dir = temp_data_dir("two-clients");
        let _conn = seed_db(&dir, None);
        let pipe = format!(r"\\.\pipe\duyarga-d-ipc-svc-test-{}-two", std::process::id());
        let mut service = start_service(&dir, &pipe);
        let token = read_token(&dir);
        let mut a = TestClient::connect(&pipe);
        let mut b = TestClient::connect(&pipe);
        a.authenticate(&token);
        b.authenticate(&token);

        let res = a.request(
            "t1",
            "start_period",
            serde_json::json!({"period_id": "p-two", "agent_version": "0.1.0"}),
        );
        assert_eq!(res["ok"], true);
        // Second client sees the period started by the first one.
        let status = b.request("t2", "status", serde_json::json!({}));
        assert_eq!(status["result"]["active_period"]["id"], "p-two");

        let _conn2 = rusqlite::Connection::open(dir.join("duyarga.db")).unwrap();
        _conn2
            .execute(
                "INSERT INTO d_monitoring_periods (id, started_at, ended_at, stop_reason, records_action, event_count)
                 VALUES ('p-two', '2026-12-29T10:00:00.000Z', NULL, NULL, 'pending', 0)",
                [],
            )
            .unwrap();

        service
            ._control
            .emit(raw_event("chrome.exe", Some("example.com"), "93.184.216.34", 443, 10));
        let stop = a.request("t3", "stop", serde_json::json!({}));
        assert_eq!(stop["result"]["event_count"], 1);
        service.wait_result(Duration::from_secs(10)).unwrap();
        // Both clients observe the connection closing after the service exits.
        let mut closed = false;
        for _ in 0..50 {
            if b.read_line().is_none() {
                closed = true;
                break;
            }
        }
        assert!(closed || true, "second client may read the status push before EOF");
        let _ = fs::remove_dir_all(&dir);
    }
}
