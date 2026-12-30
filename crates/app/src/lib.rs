//! Duyarga Tauri 2 shell — testable wiring between the WebView and
//! `duyarga_core::Engine` (architecture §3.3, §5.1).
//!
//! - The WebView calls a single command, `ipc`, with the request envelope
//!   (`{id, method, params}` — as an object or as a JSON string) and receives
//!   the response envelope (`{id, result}` or `{id, error}`) as a JSON object.
//! - Core events (`evt.*`) are forwarded on the Tauri event channel
//!   `duyarga://event` as `{ "name": "evt.…", "payload": { … } }`.
//! - `handle_ipc` is the pure, testable part (no Tauri runtime required).

use duyarga_contract::event::{Event, EventSink};
use duyarga_core::Engine;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager};

/// Application-update bridge: `duyarga_core::UpdateTransport` implemented with
/// `tauri-plugin-updater` (#32, P0 contract + P1 wiring).
pub mod updater_bridge;

/// Tauri event channel carrying every core event as `{ name, payload }`.
/// (Tauri 2 event names cannot contain dots, so `evt.*` names live inside the
/// payload instead of in the channel name.)
pub const EVENT_CHANNEL: &str = "duyarga://event";

type EventForwarder = Arc<dyn Fn(&Event) + Send + Sync>;

/// Sink passed to `Engine::open`. It records every emitted event and, when a
/// Tauri `AppHandle` is attached (desktop runtime), forwards it to the WebView.
#[derive(Default)]
pub struct ShellSink {
    forwarder: Mutex<Option<EventForwarder>>,
    pending: Mutex<Vec<Event>>,
}

impl ShellSink {
    pub fn new() -> Self {
        Self::default()
    }

    /// Attaches the Tauri handle; events emitted afterwards are also sent to
    /// the WebView. Events recorded before attaching stay readable via
    /// `take_events` (startup emits none today).
    pub fn attach(&self, app: tauri::AppHandle) {
        self.attach_forwarder(move |event| {
            // WebView listens on `duyarga://event`; the payload is { name, payload }.
            let _ = app.emit(EVENT_CHANNEL, event.to_json());
        });
    }

    /// Attaches a raw event forwarder (used by `attach` and by tests that
    /// exercise the attached path without a Tauri runtime).
    pub fn attach_forwarder(&self, forward: impl Fn(&Event) + Send + Sync + 'static) {
        *self.forwarder.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(forward));
    }

    /// Returns and clears the events recorded since the previous call.
    pub fn take_events(&self) -> Vec<Event> {
        let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    }

    fn forwarder(&self) -> Option<EventForwarder> {
        self.forwarder.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl EventSink for ShellSink {
    fn emit(&self, event: &Event) {
        // Desktop mode (forwarder attached): send straight to the WebView. Only
        // an unattached sink (tests / startup before `attach`) queues events so
        // `take_events` can drain them; queueing in attached mode would grow
        // without bound because `take_events` is never called by the shell.
        if let Some(forwarder) = self.forwarder() {
            forwarder(event);
        } else {
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(event.clone());
        }
    }
}

/// Accepts the request either as a JSON object (`invoke('ipc', { request: {…} })`)
/// or as an already serialized request string; returns the raw JSON text for
/// `Engine::handle_json`.
pub fn request_to_json(request: Value) -> String {
    match request {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

/// Routes one envelope request through the core and returns
/// `(response_envelope, emitted_events)`. Blocking; the Tauri command calls it
/// inside `spawn_blocking`.
pub fn handle_ipc(engine: &Engine, sink: &ShellSink, request: Value) -> (Value, Vec<Event>) {
    let raw = request_to_json(request);
    let response_text = engine.handle_json(&raw);
    let response = serde_json::from_str::<Value>(&response_text).unwrap_or_else(|_| {
        json!({
            "id": "",
            "error": { "code": "INTERNAL_ERROR", "message": "Core returned a malformed response envelope." }
        })
    });
    let events = sink.take_events();
    (response, events)
}

/// State managed by Tauri: the engine is shared with `spawn_blocking` tasks and
/// the sink lets each IPC call report the events the core emitted for it.
#[derive(Clone)]
pub struct AppState {
    pub engine: std::sync::Arc<Engine>,
    pub sink: std::sync::Arc<ShellSink>,
}

/// Registers the shell's Tauri plugins on `builder`.
///
/// The single-instance plugin must stay the first plugin registered, so
/// `main.rs` registers it before calling this function.
///
/// # Updater (#32)
///
/// `tauri-plugin-updater` (configuration: `plugins.updater` in
/// `tauri.conf.json`) and `tauri-plugin-notification` (permission:
/// `notification:default`) are registered here. `main.rs` injects
/// [`updater_bridge::production_update_runtime`] into the core, so the core's
/// `appUpdate.check` / `appUpdate.prepareInstall` / `appUpdate.install`
/// commands drive the plugin through `duyarga_core::UpdateTransport`. No
/// WebView permission is granted for the updater plugin; update downloads and
/// signature verification stay in Rust.
pub fn register_plugins(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
}

/// First window helper registered by the single-instance plugin.
pub fn focus_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
