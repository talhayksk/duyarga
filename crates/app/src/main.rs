//! Duyarga desktop shell entry point (Tauri 2).
//!
//! Wiring:
//!  - single instance: a second launch focuses the existing `main` window;
//!  - shell plugins (registered by `duyarga_app::register_plugins`): dialog
//!    (native folder picker for E-02), notification (D finding alerts) and
//!    updater (configuration only; the core-driven bridge is pending P0, #32);
//!  - `ipc` command: runs `Engine::handle_json` inside `spawn_blocking` so a
//!    `scan.cancel` / `runtime.stopAll` call can run concurrently while
//!    `scan.start` is scanning;
//!  - `ShellSink` forwards `evt.*` events on `duyarga://event` as `{name, payload}`.

use duyarga_app::updater_bridge::production_update_runtime;
use duyarga_app::{focus_main_window, handle_ipc, register_plugins, AppState, ShellSink};
use duyarga_core::{
    ActiveRuntime, AiRuntime, DRuntime, Engine, EngineConfig, ForgeRuntime, PackageRuntime,
    TestRuntime,
};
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
    // Single-instance must stay the first plugin registered.
    let builder = tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
        focus_main_window(app);
    }));
    register_plugins(builder)
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let sink = Arc::new(ShellSink::new());
            // #32: the core's update state machine reaches `tauri-plugin-updater`
            // through this transport (endpoint/pubkey come from `plugins.updater`
            // in tauri.conf.json); all other runtimes are the production defaults.
            let update_runtime = production_update_runtime(app.handle().clone());
            let engine = Arc::new(
                Engine::open_with_update_runtime(
                    &data_dir,
                    sink.clone(),
                    EngineConfig::default(),
                    AiRuntime::production(),
                    Arc::new(ActiveRuntime::production()),
                    Arc::new(TestRuntime::production()),
                    Arc::new(PackageRuntime::production()),
                    Arc::new(ForgeRuntime::production()),
                    Arc::new(DRuntime::production(&data_dir)),
                    update_runtime,
                )
                .map_err(|e| -> Box<dyn std::error::Error> {
                    format!("core init failed: {e}").into()
                })?,
            );
            // Events emitted after this point are pushed to the WebView on `duyarga://event`.
            sink.attach(app.handle().clone());
            // Background KB/rule-pack update scheduler (#05): wakes once a minute;
            // the engine decides whether the 10-minute initial delay / 24-hour
            // interval is due, whether privacy consent has been granted and which
            // auto-update settings are enabled. It never blocks the IPC path.
            let scheduler_engine = engine.clone();
            std::thread::Builder::new()
                .name("duyarga-kb-scheduler".into())
                .spawn(move || loop {
                    std::thread::sleep(std::time::Duration::from_secs(60));
                    let _ = scheduler_engine.auto_update_tick_now();
                })
                .map_err(|e| -> Box<dyn std::error::Error> {
                    format!("scheduler init failed: {e}").into()
                })?;
            // #32 hourly application update check (the core performs one
            // read-only `latest.json` GET per call and only reports; nothing is
            // downloaded or installed without the user's confirmation token).
            // Without privacy consent the core answers with an error envelope,
            // which is ignored here.
            let update_engine = engine.clone();
            std::thread::Builder::new()
                .name("duyarga-app-update-scheduler".into())
                .spawn(move || loop {
                    std::thread::sleep(std::time::Duration::from_secs(60 * 60));
                    let _ = update_engine.handle_json(
                        r#"{"id":"app-update-scheduler","method":"appUpdate.check","params":{}}"#,
                    );
                })
                .map_err(|e| -> Box<dyn std::error::Error> {
                    format!("update scheduler init failed: {e}").into()
                })?;
            app.manage(AppState { engine, sink });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![ipc])
        .run(tauri::generate_context!())
        .expect("error while running Duyarga");
}
