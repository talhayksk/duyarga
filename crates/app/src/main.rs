//! Duyarga desktop shell entry point (Tauri 2).
//!
//! Wiring:
//!  - single instance: a second launch focuses the existing `main` window;
//!  - dialog plugin: native folder picker for E-02 (`open({ directory: true })`);
//!  - `ipc` command: runs `Engine::handle_json` inside `spawn_blocking` so a
//!    `scan.cancel` / `runtime.stopAll` call can run concurrently while
//!    `scan.start` is scanning;
//!  - `ShellSink` forwards `evt.*` events on `duyarga://event` as `{name, payload}`.

use duyarga_app::{focus_main_window, handle_ipc, AppState, ShellSink};
use duyarga_core::Engine;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{Manager, State};

/// Single IPC entry point. `request` may be the envelope object
/// (`{id, method, params}`) or a JSON string of it; the response is always the
/// response envelope object (`{id, result}` or `{id, error}`).
#[tauri::command]
async fn ipc(request: Value, state: State<'_, AppState>) -> Result<Value, String> {
    let engine = state.engine.clone();
    let sink = state.sink.clone();
    // The pipeline runs synchronously inside the core; keeping it off the async
    // runtime threads lets a concurrent `scan.cancel` / `runtime.stopAll` IPC
    // call reach the engine while `scan.start` is still scanning.
    let response = tauri::async_runtime::spawn_blocking(move || handle_ipc(&engine, &sink, request).0)
        .await
        .unwrap_or_else(|e| {
            json!({
                "id": "",
                "error": { "code": "INTERNAL_ERROR", "message": format!("IPC task failed: {e}") }
            })
        });
    Ok(response)
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            focus_main_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let sink = Arc::new(ShellSink::new());
            let engine = Engine::open(&data_dir, sink.clone()).map_err(|e| -> Box<dyn std::error::Error> {
                format!("core init failed: {e}").into()
            })?;
            // Events emitted after this point are pushed to the WebView on `duyarga://event`.
            sink.attach(app.handle().clone());
            app.manage(AppState {
                engine: Arc::new(engine),
                sink,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![ipc])
        .run(tauri::generate_context!())
        .expect("error while running Duyarga");
}
