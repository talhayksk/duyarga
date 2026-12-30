//! Module D IPC push subscription (architecture §13.2/§13.4): while D is
//! `enabled` the core keeps one long-lived authenticated connection to the D
//! service and forwards its `events` / `status` pushes to the UI as
//! `evt.d.events` / `evt.d.status`.
//!
//! - The loop runs on its own thread; it starts on engine open when the stored
//!   state is `enabled` and on a successful `d_activate`, and it is stopped on
//!   `d.stop` (user stop, `runtime.stopAll`, app update pre-stop).
//! - A dropped/errored connection is retried a bounded number of times with a
//!   short backoff; the retry budget resets once a push was delivered. When it
//!   is exhausted the loop exits and waits for the next state transition.
//! - The core never writes `d_events`: push events are resolved against the
//!   rows the service writer persisted (SELECT only). An event whose uuid is
//!   not in `d_events` (write failed or already deleted) is not invented with
//!   `id: 0`; it is skipped and counted in `dropped`. This keeps every emitted
//!   `DEventItem.id` a real row id (same data as `d.events.list`/`d.events.get`).
//! - `DIpcPush` frames arrive on [`DPushSource`] / [`DPushConnection`], so
//!   tests inject a scripted fake; production uses [`IpcPushSource`] over
//!   `IpcServiceClient::subscribe`.

use crate::d_cmd::DControlError;
use duyarga_contract::d_event::DServiceState;
use duyarga_contract::d_ipc::DIpcEvents;
use duyarga_contract::event::{DEventsEvent, DStatusEvent, Event};
use duyarga_contract::EventSink;
use duyarga_d_client::service_client::{IpcPushSubscription, IpcServiceClient};
pub use duyarga_d_client::service_client::DIpcPush;
use duyarga_store::repos::d as d_repo;
use duyarga_store::Database;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Maximum `DEventItem` entries emitted in one `evt.d.events` event
/// (architecture §13.2: `events` <= 200). Excess events are dropped from the
/// front (the newest survive) and counted in `dropped`.
pub const MAX_EVENTS_PER_EVENT_BATCH: usize = 200;
/// Maximum connection attempts without a delivered push before the loop stops.
pub const MAX_SUBSCRIBE_ATTEMPTS: u32 = 5;
/// Backoff before retry N (index `attempts - 1`); one failed session = attempt 1.
pub const RETRY_BACKOFF_MS: [u64; 5] = [50, 100, 200, 400, 800];
/// Poll slice while waiting in a retry backoff so a stop request exits quickly.
const RETRY_WAIT_SLICE_MS: u64 = 10;

/// One authenticated push connection to the D service.
pub trait DPushConnection: Send {
    /// Blocks until the next frame; `Ok(None)` when the service closed the
    /// connection; `Err` on I/O or protocol failure (both trigger a reconnect).
    fn next_push(&mut self) -> Result<Option<DIpcPush>, DControlError>;
}

/// Opens push connections (production wraps `IpcServiceClient`; tests inject a
/// scripted fake).
pub trait DPushSource: Send + Sync {
    /// Opens a new authenticated subscription. `stop` is flipped when the loop
    /// is asked to exit; blocking fakes may use it to return promptly.
    fn connect(&self, stop: &Arc<AtomicBool>) -> Result<Box<dyn DPushConnection>, DControlError>;
}

/// Production push source: `IpcServiceClient::subscribe` (fresh connection per
/// call; the service fans out pushes to every authenticated connection).
pub struct IpcPushSource {
    client: IpcServiceClient,
}

impl IpcPushSource {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            client: IpcServiceClient::new(data_dir),
        }
    }

    /// Push source over an explicitly configured client (tests use a custom
    /// pipe name so the production pipe is never touched).
    pub fn from_client(client: IpcServiceClient) -> Self {
        Self { client }
    }
}

struct IpcPushConnection {
    subscription: IpcPushSubscription,
}

impl DPushConnection for IpcPushConnection {
    fn next_push(&mut self) -> Result<Option<DIpcPush>, DControlError> {
        self.subscription
            .next_push()
            .map_err(|e| DControlError::new(format!("{e:?}: {}", e.message)))
    }
}

impl DPushSource for IpcPushSource {
    fn connect(&self, _stop: &Arc<AtomicBool>) -> Result<Box<dyn DPushConnection>, DControlError> {
        let subscription = self
            .client
            .subscribe()
            .map_err(|e| DControlError::new(format!("{e:?}: {}", e.message)))?;
        Ok(Box::new(IpcPushConnection { subscription }))
    }
}

/// Test/runtime placeholder source that never connects (existing tests that do
/// not exercise push behaviour give the runtime this source).
pub struct DisabledPushSource;

impl DPushSource for DisabledPushSource {
    fn connect(&self, _stop: &Arc<AtomicBool>) -> Result<Box<dyn DPushConnection>, DControlError> {
        Err(DControlError::new("push subscription is disabled for this runtime"))
    }
}

struct Running {
    stop: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

/// Owns the at-most-one push subscription thread of an engine.
pub struct DPushController {
    inner: Mutex<Option<Running>>,
    db: Arc<Database>,
    sink: Arc<dyn EventSink>,
    source: Arc<dyn DPushSource>,
}

impl DPushController {
    pub fn new(db: Arc<Database>, sink: Arc<dyn EventSink>, source: Arc<dyn DPushSource>) -> Self {
        Self {
            inner: Mutex::new(None),
            db,
            sink,
            source,
        }
    }

    /// Starts the subscription loop when it is not already running (idempotent).
    pub fn start(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(running) = guard.as_ref() {
            if !running.finished.load(Ordering::SeqCst) {
                return;
            }
        }
        if let Some(mut previous) = guard.take() {
            if let Some(join) = previous.join.take() {
                let _ = join.join();
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let db = self.db.clone();
        let sink = self.sink.clone();
        let source = self.source.clone();
        let thread_stop = stop.clone();
        let thread_finished = finished.clone();
        let spawned = thread::Builder::new()
            .name("duyarga-d-push".to_string())
            .spawn(move || {
                run_push_loop(&db, sink.as_ref(), source.as_ref(), thread_stop);
                thread_finished.store(true, Ordering::SeqCst);
            });
        if let Ok(join) = spawned {
            *guard = Some(Running {
                stop,
                finished,
                join: Some(join),
            });
        }
    }

    /// Signals the loop to exit and waits for its thread. Called after a
    /// successful `d.stop`: the service has closed the pipe, so a blocked read
    /// returns and the thread exits promptly.
    pub fn stop(&self) {
        let running = self.inner.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(mut running) = running else {
            return;
        };
        running.stop.store(true, Ordering::SeqCst);
        if let Some(join) = running.join.take() {
            let _ = join.join();
        }
    }

    /// True while the subscription thread is alive.
    pub fn is_active(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|running| !running.finished.load(Ordering::SeqCst))
            .unwrap_or(false)
    }
}

impl Drop for DPushController {
    fn drop(&mut self) {
        // Signal the thread and detach: a production read may still be blocked
        // on the pipe until the service closes it or the process exits; the
        // loop never emits again after the flag is set.
        let running = self.inner.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut running) = running {
            running.stop.store(true, Ordering::SeqCst);
            let _ = running.join.take();
        }
    }
}

/// The background loop: connect, read pushes, forward them, reconnect on a
/// closed/errored connection with a bounded retry budget, exit on `stop`.
fn run_push_loop(db: &Arc<Database>, sink: &dyn EventSink, source: &dyn DPushSource, stop: Arc<AtomicBool>) {
    let mut attempts: u32 = 0;
    'outer: loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let mut delivered = false;
        match source.connect(&stop) {
            Ok(mut connection) => loop {
                if stop.load(Ordering::SeqCst) {
                    break 'outer;
                }
                match connection.next_push() {
                    Ok(Some(message)) => {
                        delivered = true;
                        attempts = 0;
                        handle_push(db, sink, message);
                    }
                    Ok(None) => break,
                    Err(_) => break,
                }
            },
            Err(_) => {}
        }
        if stop.load(Ordering::SeqCst) {
            break;
        }
        attempts = if delivered {
            1
        } else {
            attempts.saturating_add(1)
        };
        if attempts >= MAX_SUBSCRIBE_ATTEMPTS {
            break;
        }
        let index = (attempts.saturating_sub(1) as usize).min(RETRY_BACKOFF_MS.len() - 1);
        if !wait_unless_stopped(&stop, RETRY_BACKOFF_MS[index]) {
            break;
        }
    }
}

/// Sleeps up to `total_ms` in small slices; returns false when `stop` was set.
fn wait_unless_stopped(stop: &AtomicBool, total_ms: u64) -> bool {
    let mut remaining = total_ms;
    while remaining > 0 {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        let slice = remaining.min(RETRY_WAIT_SLICE_MS);
        thread::sleep(Duration::from_millis(slice));
        remaining -= slice;
    }
    !stop.load(Ordering::SeqCst)
}

fn handle_push(db: &Database, sink: &dyn EventSink, message: DIpcPush) {
    match message {
        DIpcPush::Events(push) => {
            if let Some(event) = build_events_event(db, &push) {
                sink.emit(&Event::DEvents(event));
            }
        }
        DIpcPush::Status(status) => {
            // State invalidation only: the core remains the writer of the
            // stored D state; the UI refetches `d.status`.
            sink.emit(&Event::DStatus(DStatusEvent {
                state: status.state,
                lost_events: status.lost_events,
                last_event_at: status.last_event_at,
            }));
        }
    }
}

/// Maps one `events` push to the UI payload. Rows are only read (SELECT);
/// events without a persisted `d_events` row are skipped and counted in
/// `dropped`, and more than 200 resolved items keep the newest 200 (the front
/// excess is dropped and counted). An empty batch with nothing dropped emits
/// nothing.
fn build_events_event(db: &Database, push: &DIpcEvents) -> Option<DEventsEvent> {
    let conn = db.conn();
    let mut items = Vec::new();
    let mut skipped: u32 = 0;
    for pushed in &push.events {
        match d_repo::get_event_by_uuid(&conn, &pushed.event_uuid) {
            Ok(Some(row)) => match crate::d_cmd::event_item_for_conn(&conn, &row) {
                Ok(item) => items.push(item),
                Err(_) => skipped = skipped.saturating_add(1),
            },
            _ => skipped = skipped.saturating_add(1),
        }
    }
    let overflow = if items.len() > MAX_EVENTS_PER_EVENT_BATCH {
        let excess = items.len() - MAX_EVENTS_PER_EVENT_BATCH;
        items.drain(..excess);
        excess as u32
    } else {
        0
    };
    let dropped = skipped.saturating_add(overflow);
    if items.is_empty() && dropped == 0 {
        None
    } else {
        Some(DEventsEvent {
            events: items,
            dropped,
        })
    }
}

/// True when the stored D state is `enabled` (the only state that subscribes).
pub(crate) fn d_state_is_enabled(db: &Database) -> bool {
    let conn = db.conn();
    d_repo::get_state(&conn)
        .ok()
        .flatten()
        .map(|row| row.state == DServiceState::Enabled)
        .unwrap_or(false)
}
