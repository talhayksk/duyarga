# crates/app — Duyarga Tauri 2 shell

Status after the integration round (2026-12-21): **in the Cargo workspace and
builds on this machine** (`cargo build -p duyarga-app` → `target/debug/duyarga.exe`).
A GUI/WebView smoke run was **not** executed in this environment (no automated
desktop session); the ipc wiring is covered by `cargo test -p duyarga-app`.

## Build / run

Prerequisites: MSVC toolchain environment from the repository root (see the
toolchain notes in `.team/07-build-be.md`) and a built frontend at
`packages/ui/dist` (`npm run build` in `packages/ui`).

```powershell
cargo build -p duyarga-app          # debug binary: target/debug/duyarga.exe
cargo test  -p duyarga-app          # ipc wiring tests (no WebView needed)
target\debug\duyarga.exe            # desktop app (opens the window; not run in CI)
```

`tauri-build` validates `tauri.conf.json` and `capabilities/default.json` at
build time and generates `gen/schemas/` (git-ignored).

## WebView ⇄ core contract

| Direction | Name | Shape |
| --- | --- | --- |
| UI → core | Tauri command `ipc` | `invoke('ipc', { request })` where `request` is the envelope `{id, method, params}` (object; a JSON string is accepted too). |
| core → UI | command result | Response envelope object `{id, result}` or `{id, error:{code,message,details}}` — always resolved (never rejected) for protocol errors. |
| core → UI | Tauri event `duyarga://event` | `{ name: 'evt.scan.progress' \| 'evt.scan.updated' \| 'evt.findings.updated' \| 'evt.kb.updated', payload: { … } }`. Tauri 2 event names cannot contain dots, so the `evt.*` name travels inside the payload. |

`crates/app/src/lib.rs` exposes the testable seam: `ShellSink` (an
`EventSink` that records events and forwards `{name, payload}` when a Tauri
`AppHandle` is attached) and `handle_ipc(engine, sink, request) -> (response, events)`.
The `ipc` command runs `handle_ipc` inside `tauri::async_runtime::spawn_blocking`,
so `scan.cancel` / `runtime.stopAll` can be invoked while `scan.start` is
scanning (the core is `Send + Sync`; the pipeline checks its cancel flag between
files).

## Background update scheduler (#05)

`setup` spawns a named thread (`duyarga-kb-scheduler`) that wakes once a minute
and calls `Engine::auto_update_tick_now()`. The engine owns every decision: the
privacy onboarding consent must be granted, `auto_update_kb` /
`auto_update_rules` must be enabled, and the schedule (10-minute initial delay,
then 24-hour interval) must be due. The tick never blocks the IPC path; a failed
attempt emits `evt.kb.updated` with an error code and keeps the last good
snapshot and rule packs active.

## Capabilities (`capabilities/default.json`, window `main`)

| Permission | Why |
| --- | --- |
| `core:default` | Core IPC plumbing; includes `core:event:default` (`listen`/`unlisten`/`emit`), `core:window:default`, `core:app/path/webview/...:default`. |
| `core:window:allow-close` | `getCurrentWindow().close()` for “Kabul etmiyorum, çık” / window close. |
| `dialog:default` | Dialog plugin defaults — resolves to `dialog:allow-message`, `dialog:allow-save`, `dialog:allow-open`. |
| `dialog:allow-open` | Listed explicitly for the E-02 folder picker `open({ directory: true })`. |

No `shell:*`, `fs:*`, `http:*` or `process:*` permissions are granted to the
WebView (`tauri-plugin-dialog` depends on `tauri-plugin-fs` internally, but no
fs permission is exposed to the frontend). Plugins registered on the Rust side:
`tauri-plugin-single-instance` (second launch focuses the existing `main`
window) and `tauri-plugin-dialog` (native folder picker).

## CSP and offline notes

- CSP: `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline';
  img-src 'self' data:; font-src 'self'; connect-src 'self' ipc: http://ipc.localhost;
  object-src 'none'; base-uri 'self'; frame-ancestors 'none'`.
  `connect-src` allows only the local Tauri IPC endpoints (`ipc:` /
  `http://ipc.localhost`, injected by Tauri on Windows); remote fetch/XHR/WS
  stay blocked (`connect-src` has no remote origin). `style-src
  'unsafe-inline'` is required by React Aria's runtime style attributes.
- Engine data lives in the OS app-data dir (`app.path().app_data_dir()`);
  `Engine::open` materialises the embedded seed KB (or loads the active
  downloaded snapshot / verified rule packs) and opens `duyarga.db` there. The
  shell registers no Tauri HTTP/updater plugin and grants no network permission
  to the WebView. The only network path in the product is the core knowledge
  updater (`crates/knowledge/src/feeds.rs`: HTTPS GET only, host allowlist,
  size/time limits, no redirects), reachable exclusively from
  `crates/core/src/kb_cmd.rs` and gated by privacy consent. `cargo tree -p
  duyarga-app -i reqwest` now shows `reqwest` through `duyarga-knowledge`; the
  offline invariant is checked at manifest/source level and by counting fetcher
  calls in `crates/core/tests/e2e.rs::kb_status_and_offline_guarantee` and
  `crates/core/tests/kb_update.rs`.
