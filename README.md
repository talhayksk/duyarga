# Duyarga

Duyarga is a local-first software assurance desktop app for small and mid-sized software teams: one application with four modules — security review (A), tests (B), Git/CI (C) and egress monitoring (D). Everything runs on the user's machine; there is no Duyarga cloud and no telemetry sender.

> **Status: early work in progress (0.1.0).** As of **2026-12-30** all four modules — including the D monitoring screens and the update/uninstall UI — exist in code and passed QA round 14 (`.team/08-qa-r13.md`, 0 new product bugs; see [Tests and numbers](#tests-and-numbers)), but the release is not yet tagged or published. Signed Windows builds, a real minisign key and `latest.json`, real macOS/Linux packages, a clean-machine install/uninstall, a real GitHub smoke run and an end-to-end signed update are still open; see [Known limits and unverified items](#known-limits-and-unverified-items).

## Principles

- **Local-first, no provider cloud.** Data lives in a SQLite database under the OS app-data directory; there is no backend server and no component listens on a network port. Telemetry is off by default and no sender exists.
- **Nothing changes without approval.** File edits, package upgrades, Git actions, active tests, service installation and app updates are prepared first, shown to the user, and executed only after an explicit approval bound to a payload hash (`payload_hash`).
- **"Verified" requires evidence.** A finding becomes `verified` only after a re-scan or re-run proves it; skipped tests never count as passed.
- **AI is optional and bounded.** BYOK keys live in the OS credential store; local CLI agents and loopback endpoints are also supported. Every AI call shows exactly what will be sent and requires a separate context approval; secrets are redacted before manifest hash/persistence/transport (`redact_ai_context`).
- **Module D is off by default.** Device-level egress monitoring needs two separate consents, installs a platform service only when the user enables it, and can always be stopped in one action. Traffic is never decrypted, intercepted or blocked.
- **Fixed vocabularies.** Finding statuses are always `open`, `untouched_user_decision`, `risk_accepted`, `fixed_unverified`, `verified` (Turkish labels in the UI: Açık, Dokunulmadı (kullanıcı kararı), Risk kabul edildi, Düzeltildi (doğrulanmadı), Doğrulandı).

## Features

### A — Security review

- **Onboarding and workspace** — privacy consent (`privacy.v1`), folder selection, read-only project detection (.NET/C#, Angular/TypeScript, both, or unsupported).
- **Passive scan** (offline, read-only): 11 code rules (6 .NET/C#: `DUY-NET-001`..`006`; 5 Angular/TypeScript: `DUY-NG-001`..`005`) and 8 secret rules with masking (`DUY-SEC-*`), dependency matching against an embedded knowledge-base seed (2 OSV advisories for NuGet/npm, 1 EPSS score, no KEV data — unknown values are shown as unknown, never as 0/false).
- **Finding decisions** — per-finding or bulk: leave / "Kendi önerimi uygula" / risk accepted, with decision history; files change only through an approved fix.
- **AI-assisted fixes** — BYOK (OpenAI, Anthropic, Gemini, Azure OpenAI, OpenAI-compatible), local CLI agents (opencode, claude, codex, gemini) or local OpenAI-compatible endpoints (ollama, LM Studio, llama.cpp, vLLM on `127.0.0.1`); context approval, diff approval, guarded apply, re-scan verification, byte-identical revert. "Kendi önerimi uygula" also works without AI (own diff editor, files up to 256 KiB).
- **Evidence report** — one report per session, rendered in-app and exported as HTML or Markdown; finding families are grouped with summary counts (PDF is intentionally unsupported and shown as such).
- **Authorized active testing** — written authorization record, explicit run approval, four non-destructive check classes (security headers, TLS basics, auth-required probe, input reflection probe; 14 rules), scope/redirect confinement, request budget (1..=1000, default 200), rate limit (1..=20 rps, default 5), evidence per request, one-click stop.
- **Package inventory and updates** — inventory of NuGet/npm packages with advisories, KEV/EPSS or "unknown", suggested target version (one-way registry GET or offline KB fallback); approved updates with snapshot, build and tests (`verified` only when build succeeds and there are no failed or skipped tests), one-step revert; optional AI fix of an unverified update with its own revert.
- **Knowledge-base and rule-pack updates** — one-way HTTPS downloads (OSV bulk, CISA KEV, FIRST EPSS API), Ed25519-signed rule channel (development key and placeholder channel URL in this build), atomic snapshot swap, history and automatic update settings.

### B — Tests

- **Run existing tests without AI** — .NET (`dotnet test` with TRX parsing) and Angular unit tests (Node 22 sidecar using the project's Angular CLI / Vitest JSON reporter); results screen with passed/failed/skipped, filters, history and per-test detail (message, location, stack, remaining steps, output, screenshot).
- **Angular e2e with Playwright** — run existing Playwright tests and generate new ones; Playwright and headless Chromium can be vendored into the packaged `runner/` directory.
- **AI test generation** — .NET API/unit tests and Angular e2e tests: context approval, file diff approval with guard rules, automatic run after approval.
- **AI fix of a failed .NET test** — root cause, guarded diff, approval, rerun of only that test, `verified` only when it passes, byte-identical revert.

### C — Git and CI

- **GitHub connection** — device flow (requires `DUYARGA_GITHUB_CLIENT_ID`; otherwise `GITHUB_APP_NOT_CONFIGURED`) or Personal Access Token; tokens stay in the OS credential store.
- **Git actions** — status, editable commit message, new branch, commit, push and pull request, each behind its own approval; default/protected branches are blocked, force-push/delete/tag operations are impossible by construction, only `github.com` remotes are supported in v1.0.
- **CI status** — pull-request CI status with failing step name/link and the last known state preserved on errors.
- **Auto-select plan** — optional, deterministic five-step plan (branch → commit → push → PR → CI watch); every step is edited, approved or rejected separately; a failure stops the plan; nothing runs on a schedule.

### D — Egress monitoring

- **Platform capture** — Windows user-mode ETW (`Microsoft-Windows-Kernel-Network` + `DNS-Client`, no kernel driver), macOS Network Extension content filter (Swift system extension, allow-all, flow records only), Linux eBPF kprobes via `aya` (kernel >= 5.8 with BTF). All three feed one platform-independent service core: 50,000-event queue, loopback/self-process/zero-byte filters, DNS mapping, flow aggregation, batched SQLite writes (200 events / 500 ms), retention 30 days / 1,000,000 events by default.
- **Explicit enablement** — two consents (`d_activation` + `d_institution_statement`), service installation only on approval, stop in one action, then keep or delete the recorded events. On Windows the installed service runs from a protected admin-only copy at `%ProgramFiles%\Duyarga\duyarga-d-service.exe` (ACL verified at install, absolute `%SystemRoot%\System32` tools); local IPC is a named pipe (or Unix socket) with a token rotated on every app open and service start, a per-connection server-image check before the token is sent, and hard connection/time/byte limits.
- **Event explorer data** — destinations, byte counts, process identity, signer (Windows), DNS/hostname when available; never payloads.
- **Browser extension** — Chrome/Edge (MV3) and Firefox (MV2) companion reports form submissions: site host, field **types** and file name/MIME metadata only — never field values or file contents. The native-messaging host `duyarga-nm-host` validates and spools submissions while the app is closed.
- **Dedicated screens (E-41–E-48)** — "İzleme" in the navigation (`/monitoring`): closed notice with what is seen / not seen, activation flow (two consents, approval, four install steps), live alert card and event explorer (filters, detail drawer, selection/delete, retention line), stop dialog with keep/delete, browser-extension panel. The Panel card shows the real `d.status` summary (Kapalı / Etkin - N olay / Hata); while monitoring is on, the top bar shows "İzleme etkin - N olay" with [Durdur].

### Application updates

- `appUpdate.check` / `prepareInstall` / `install` in the core, a Tauri updater bridge (minisign signature verification with `requireSignedVersion: true`, real SemVer comparison that rejects downgrades, `latest.json`) and an unsigned NSIS installer produced by `scripts/package-windows.ps1`.
- **Update banner (E-10)** — the Panel shows "Duyarga X hazır (kararlı kanal). Şu anki sürüm: Y." with [İndir ve kur] / [Daha sonra]. [İndir ve kur] only prepares a single-use confirmation token (`prepareInstall`) and opens the approval dialog "Güncelleme kurulsun mu?"; only [Onayla ve kur] calls `install`. Before installing, the package is downloaded and its signature verified; if D is enabled it is stopped next (`stop_reason = upgrade`, records kept) and only then the package is installed. A network or signature failure leaves D enabled with its period open. Progress ("İndiriliyor…", "Kuruluyor… Uygulama yeniden başlatılacak.") cannot be cancelled once started.
- **Settings → Gizlilik → "Uygulama güncellemeleri"** — shows "Sürüm 0.1.0 • kanal: kararlı", the last check state ("Henüz denetlenmedi." / up to date / offline / available / error) and the manual [Güncellemeyi denetle] button (no automatic check on this screen; the Panel checks once per session after a scan). With the placeholder `APP_UPDATE_PUBKEY` the check fails closed without a network request.
- **Uninstall data choice (E-11)** — Settings → Gizlilik → "Kaldırma": "Sakla (varsayılan)" or "Sil" (with a "Geri alınamaz" warning); after [Kaldır] the card states which option to use in the system uninstaller. The app does not uninstall itself (no `app.uninstall` command); the OS uninstaller (NSIS / pkg / deb-rpm scripts) performs the removal.

## Requirements

| Component | Version | Notes |
| --- | --- | --- |
| OS | Windows 10/11 x64 | **Only Windows 11 x64 is verified.** macOS 14+ and Linux (Ubuntu 22.04/24.04, Debian 12+, RHEL/Rocky 9+; kernel >= 5.8 with BTF for D) are documented targets; their packages, entitlements and capture backends have not been built or run yet. |
| WebView2 runtime | Evergreen | Required by the Tauri 2 shell on Windows. |
| Rust | 1.99 (stable) | Verified with `rustc 1.99.1` on `stable-x86_64-pc-windows-msvc`. |
| MSVC C++ Build Tools + Windows SDK | VS 2019 Build Tools or newer | Needed for bundled SQLite, tree-sitter C sources and raw-dylib links; see [Toolchain note](#toolchain-note). |
| Node.js + npm | Node 22, npm 11 | Required to build the UI, for the test runner sidecar and for the browser extension. Node is not bundled in v1.0. |
| .NET SDK / Angular CLI | project-provided | Needed only to run the user's own project tests (B) and package builds/updates; Duyarga never installs SDKs or runtimes. |
| Git CLI | project-provided | Needed for module C (also Windows Git for Windows). |

No AI key and no internet connection are needed for scanning, running existing tests or reviewing findings. Network access is only used by explicit, user-initiated actions (knowledge-base/rule updates, AI calls, package registry lookups, GitHub, active tests) and by the app updater.

## Build and run

From the repository root (PowerShell 7 / Windows PowerShell). On Windows the Rust commands go through `scripts\cargo-msvc.cmd`, which loads the Visual Studio C++ Build Tools environment for you (see [Toolchain note](#toolchain-note)); in a VS Developer PowerShell you can run the same cargo commands with `cargo +stable-x86_64-pc-windows-msvc`.

```powershell
cd packages/ui
npm ci
npm run build
cd ../..
scripts\cargo-msvc.cmd build -p duyarga-app
target\debug\duyarga.exe
```

The shell embeds the built UI from `packages/ui/dist`, so run `npm run build` again after UI changes and before rebuilding `duyarga-app`. Close a running `duyarga.exe` before rebuilding (Windows locks the binary).

Helper executables for module D (the app looks for them next to `duyarga.exe`; the packaged installer ships them in `%LOCALAPPDATA%\Duyarga`):

```powershell
scripts\cargo-msvc.cmd build -p duyarga-nm-host -p duyarga-d-service
```

In development the test runner is resolved from `DUYARGA_RUNNER_PATH`, then `<exe_dir>\..\..\packages\runner\runner.js`, then `<exe_dir>\runner\runner.js`; the packaged installer places it next to `duyarga.exe`.

### Browser-only mock preview

To click through the UI without Rust or the desktop shell (in-memory mock backend, sample data):

```powershell
cd packages/ui
npm run dev
```

Then open the URL printed by Vite (default `http://localhost:5173`). The mock answers with sample data for these folder paths:

- `C:\Projeler\SiparisYonetimi` — .NET/C# + Angular/TypeScript sample with findings in all classes
- `C:\Projeler\KutuphaneApi` — clean .NET/C# sample (no findings)
- `C:\Projeler\PythonAraci` — unsupported project (only Python files)

The mock is in memory; the folders do not need to exist on disk, and mock state resets on page reload.

## Tests and numbers

**As of 2026-12-30 (QA round 14, `.team/08-qa-r13.md`).** The counts below are the results reported by the build/QA runs on this machine (QA round 14 re-ran the full suites on 2026-12-30); they were not re-run for this documentation pass. Authoritative per-round results live in `.team/07-build*.md`, `.team/08-qa-r*.md` and the logs under `.team/`.

| Suite | Command | Last reported result (QA round 14) |
| --- | --- | --- |
| Rust workspace | `scripts\cargo-msvc.cmd test --workspace --no-fail-fast` | **1269 passed / 4 failed / 0 ignored** — all 4 failures are `duyarga-contract::export_bindings_*` with `os error 1224` (the user's editor language server keeps the generated files memory-mapped; environment flake, not a code failure). The contract re-run with a temporary `TS_RS_EXPORT_DIR` passed **403/403** and the 364 generated type files are byte-identical → **1273/1273 clean total**. |
| Contract / generated types | `scripts\cargo-msvc.cmd test -p duyarga-contract` | 403 passed (364 + 5 + 32 + 2); regenerates `packages/ui/src/generated/` — 365 files (364 types + `index.ts`) |
| Shell (`duyarga-app`) | `scripts\cargo-msvc.cmd test -p duyarga-app` | 11 tests (lib 4 + IPC 5 + QA shell 2) |
| Module D crates | `scripts\cargo-msvc.cmd test -p duyarga-d-agent -p duyarga-d-client -p duyarga-d-service -p duyarga-nm-host` | d_agent 56, d_client 65 + 16 + 8 = 89, d_service 37, nm-host 36; `d_capture_win` 12, `d_capture_linux` 46 (platform-independent logic), `d_capture_macos` 34 |
| UI | `cd packages/ui; npm test` (QA used `npx vitest run --maxWorkers=3`) | **120 files, 1000 tests passed**, 0 skipped; typecheck clean; build JS **1,242.00 kB** (gzip 348.42), CSS **87.02 kB** (gzip 13.47), 10 woff2 |
| Test runner sidecar | `npm --prefix packages/runner test` | **17/17** passed |
| Browser extension | `npm --prefix packages/extension test` | **55/55** passed |
| Dependency audit | `scripts\cargo-msvc.cmd audit` | Exit 0: 0 vulnerabilities, 5 allowed warnings (chrono, zbus_names, zvariant, zvariant_derive unmaintained; field-offset yanked) |
| Shell binary | `scripts\cargo-msvc.cmd build -p duyarga-app` | `target/debug/duyarga.exe` **55,919,616 bytes** (2026-12-30 11:09) |

Notes:

- `scripts\cargo-msvc.cmd test -p duyarga-contract` regenerates the TypeScript wire types into `packages/ui/src/generated/`. Output is deterministic; do not edit generated type files by hand (the `index.ts` barrel is maintained manually). If `export_bindings_*` fails with `os error 1224`, close the editor that has `packages/ui/src/generated/` open or run the crate with a different `TS_RS_EXPORT_DIR`.
- The full UI suite on this machine should be run with `--maxWorkers=3`: the default 6 workers hit memory pressure and one worker aborted once (parallel Rust builds running); no test fails with 3 workers.
- `scripts\cargo-msvc.cmd run -p kbgen` is deterministic and rewrites `kb/seed/kb.db` and `kb/seed/manifest.json` (seed: 2 advisories, 0 KEV, 1 EPSS; rule packs `dotnet_csharp` 2026.12.2 (14 rules) and `angular_ts` 2026.12.2 (5 rules)).
- `npm --prefix packages/extension test` works from the repository root; on Node 22.24 a bare directory argument to `node --test` fails, so use the package script or the glob form shown in `packages/extension/README.md`.
- `scripts\cargo-msvc.cmd test --workspace` includes `duyarga-app`, so the first run compiles the Tauri shell and takes longer.

### Toolchain note

`.cargo/config.toml` only sets `TS_RS_EXPORT_DIR` (where `ts-rs` writes the generated TypeScript types). It carries no compiler paths, so the same checkout works on any machine.

On Windows the build needs the MSVC toolchain and the Visual Studio C++ Build Tools environment (`INCLUDE`/`LIB`/`PATH` as set by `vcvars64.bat`): bundled SQLite and the tree-sitter grammars are compiled from C, and some crates link via raw-dylib. In a plain PowerShell a bare `cargo test` fails with `Cannot open include file: 'stdbool.h'`; use one of:

- `scripts\cargo-msvc.cmd <cargo args>` — for example `scripts\cargo-msvc.cmd test --workspace` or `scripts\cargo-msvc.cmd build -p duyarga-app`. The script finds the Visual Studio installation that has the C++ build tools with `vswhere` (fixed VS 2019/2022 paths are the fallback), loads its `vcvars64.bat`, and runs `cargo +stable-x86_64-pc-windows-msvc` with the arguments you pass;
- a **Developer PowerShell for VS** (or "x64 Native Tools Command Prompt"), then `cargo +stable-x86_64-pc-windows-msvc <cargo args>`;
- optionally run `rustup override set stable-x86_64-pc-windows-msvc` once in the repository to drop the `+stable-x86_64-pc-windows-msvc` part in a Developer prompt. The GNU toolchain cannot build the bundled C sources without MinGW.

macOS and Linux builds are not verified yet.

## Packaging

### Windows (NSIS, per-user)

```powershell
.\scripts\package-windows.ps1                       # UI build + tests + runner/Playwright vendor + NSIS
.\scripts\package-windows.ps1 -WithPlaywright:$false # smaller installer without vendored Chromium
.\scripts\package-windows.ps1 -SkipUiBuild -SkipTests -OutDir dist-release
```

Parameters: `-WithPlaywright` (bool, default `$true`), `-SkipUiBuild`, `-SkipTests`, `-DryRun`, `-OutDir` (default `dist-release`), `-TauriCliVersion` (default `2.13.1`), `-PlaywrightVersion` (default `1.66.1`). Note: use PowerShell syntax (`-WithPlaywright:$false` inside PowerShell); invoking the script with `powershell.exe -File ... -WithPlaywright:$false` passes a string and fails.

What the script does: checks that the four version files agree (`Cargo.toml`, `tauri.conf.json`, `packages/ui/package.json`, `packages/runner/package.json`), runs the preflight (unless `-DryRun`: `WINDOWS_CERTIFICATE` + password, `TAURI_SIGNING_PRIVATE_KEY` and a real non-placeholder `plugins.updater.pubkey` are required; `-DryRun` downgrades these to warnings and the output is **not publishable**), builds the UI, loads the MSVC environment via `vswhere`, runs `cargo test --workspace`, stages `packages/runner` (+ Playwright from `crates/app/bundle/runner-vendor.lock.json` via `npm ci` and the Chromium headless shell when requested) into `crates/app/bundle/runner/`, writes a `SHA256SUMS.txt` manifest for the staged runner tree, builds with `npx -y @tauri-apps/cli@2.13.1 build --bundles nsis`, verifies that `runner\runner.js` is referenced by the generated `installer.nsi`, and writes the installer plus `SHA256SUMS.txt` (and `runner-SHA256SUMS.txt`) to `dist-release/`.

The installer is **per-user** (`installMode: currentUser`, no UAC) and installs to `%LOCALAPPDATA%\Duyarga`. In this build the NSIS template's own uninstall page offers "Uygulama verilerini sil" (unchecked by default; silent uninstall and `/UPDATE` never delete data). `installer-hooks.nsh` stops running `duyarga.exe` processes, warns when `runner\runner.js` is missing, and on uninstall only uses the Windows system tools `%SystemRoot%\System32\taskkill.exe` / `sc.exe` (`query`/`stop`/`delete duyarga-d-service`, with a single `runas` prompt for `sc delete` only in an interactive uninstall when needed); it never runs or elevates a binary from the user-writable install directory and never blocks the uninstall.

When D is enabled, the Windows service is installed from a protected copy at `%ProgramFiles%\Duyarga\duyarga-d-service.exe` (created and ACL-verified — admin/SYSTEM/TrustedInstaller only — by the elevated service installer). The service's own `uninstall` removes that copy best-effort; the NSIS uninstall hook only removes the service registration with `sc.exe delete`, so the protected file can remain after an app uninstall (known gap).

Verified so far: on 2026-12-29 two **unsigned** builds succeeded — 7.70 MiB without Playwright and 112.27 MiB with the vendored Chromium headless shell (+ `SHA256SUMS.txt`, `Get-AuthenticodeSignature` → `NotSigned`). Those builds predate the security round 3 script/hook changes and the S5b/P3 UI; the `dist-release/Duyarga_0.1.0_x64-setup.exe` present now (117,724,577 bytes, 29.12.2026 17:01, hash matches its `SHA256SUMS.txt`) is that earlier build and is **stale** relative to the current tree. A fresh NSIS build with the new hook, vendor lock and `requireSignedVersion` is done in the release round (not yet verified at the time of writing).

### macOS and Linux (files only, not built)

`crates/app/tauri.macos.conf.json` and `crates/app/tauri.linux.conf.json` plus `crates/app/bundle/macos/` and `crates/app/bundle/linux/` hold scripts and package metadata:

- macOS: `.app`/`.dmg` (optional `.pkg`), Developer ID signing, notarization, Network Extension embedding (`platform/macos/duyarga-ne/`), `uninstall-macos.sh` with keep-data default.
- Linux: `.deb`/`.rpm`, GPG signing steps, systemd unit written only when D is enabled, `DUYARGA_PURGE_DATA=1` opt-in purge, eBPF object expected at `/usr/lib/duyarga/duyarga-ebpf.o` (not produced yet).

Both scripts passed `bash -n` and their JSON/plist files parse; none of the packages has been produced or installed. See `crates/app/bundle/macos/README.md`, `crates/app/bundle/linux/README.md` and `crates/app/bundle/UPDATE.md`.

### App update channel

The Tauri updater plugin is wired (`crates/app/src/updater_bridge.rs`) with `latest.json` from GitHub releases and a minisign public key placeholder (`APP_UPDATE_PUBKEY`). The core only offers a strictly newer SemVer version (downgrade/equal/invalid are rejected — `is_newer_release`); `plugins.updater.requireSignedVersion: true` additionally binds the `.sig` trusted-comment version to the manifest version. `latest.json` itself is unsigned and is treated as a trust boundary (an attacker could delay an update but not install a package without the matching minisign signature and the user's confirmation token). No key has been generated and no `latest.json` has been published, so the update path has not been exercised end to end; with the placeholder public key the Tauri check fails closed before any network request. The publisher procedure is in `crates/app/bundle/UPDATE.md`.

## Project structure

```
crates/
  contract/    wire types, command/event/error catalogues, ts-rs export (single type owner)
  store/       SQLite schema, migrations 0001-0014, backups, repositories (all SQL lives here)
  wsops/       guarded file writes, snapshots, apply/revert
  knowledge/   rule-pack validation, kb.db reader, one-way feed fetching, rule channel
  scan/        project detection, tree-sitter C#/TS rules, secret rules, dependency matching
  ai/          5 BYOK providers, CLI agents, local loopback endpoints, SecretStore, redaction
  fix/         patch parsing, guards, canonical payloads
  report/      one report model -> preview, HTML, Markdown; finding-family grouping
  active/      scoped HTTP client, rate/budget, 14 active-test rules
  testkit/     dotnet test + TRX parsing, Angular/Playwright sidecar client
  packages/    package inventory, registry lookup, approved updates, post-update fix
  forge/       GitHub API client (device flow/PAT) and hardened git CLI wrapper
  core/        command handlers, approval backplane, consent gates, orchestration, D push subscription (`d_push.rs`)
  kbgen/       generator for the seed knowledge base
  app/         Tauri 2 shell: `ipc` command, events, updater bridge, bundle files
  d_agent/     platform-independent D service core (queue, filters, DNS map, writer, IPC)
  d_client/    core-side D client, installers per OS, app_ipc listener, native-messaging install
  d_service/   duyarga-d-service: run loop, Windows service/SCM, Linux systemd, macOS launchd
  d_capture_win/ d_capture_linux/ d_capture_macos/   platform capture backends
  nm-host/     duyarga-nm-host: browser native-messaging bridge (stdio + app_ipc)
packages/
  ui/          React 19 + TypeScript + Vite UI (src/generated/ is produced by ts-rs)
  runner/      Node 22 test sidecar (Angular unit via Angular CLI/Vitest, e2e via Playwright)
  extension/   browser extension for Chrome/Edge/Firefox (MV3/MV2)
platform/macos/duyarga-ne/   Swift Network Extension sources + Info.plist/entitlements
kb/seed/       embedded seed kb.db, manifest, rule packs, source snapshots
fixtures/      sample projects, rule fixtures, contract fixtures, finding-family table
brand/         brand kit (logo, icons, colour, guide)
scripts/       cargo-msvc.cmd, package-windows.ps1
.github/workflows/   ci.yml.example (proposal, inactive) and release.yml (tags, dry-run default)
docs/          usage guide, IPC contract, architecture notes
.team/         team pipeline artifacts and reports
```

## How it works

- **One desktop process + small sidecars.** The Rust core and the React UI run in one Tauri 2 process and talk only through the `ipc` Tauri command and the `duyarga://event` event. The test runner is a short-lived Node sidecar over stdio JSON-RPC; module D adds a per-user service process, a capture backend per OS and the native-messaging host. None of them listens on a TCP/UDP port; local IPC uses Windows named pipes (`\\.\pipe\duyarga-d-ipc`, `\\.\pipe\duyarga-app-ipc`) or Unix domain sockets plus NDJSON. The D pipe token is rotated on every app open and service start, clients verify the server's executable image before sending the token, and the D IPC server enforces 8 concurrent connections, a 5 s authentication timeout and an 8 KiB pre-auth byte limit.
- **Local data.** Everything is stored under the OS app-data directory (`%APPDATA%\app.duyarga.desktop` on Windows). Secrets (AI keys, GitHub tokens) live only in the OS credential store. See [docs/architecture.md](docs/architecture.md) and [docs/usage.md](docs/usage.md).
- **Approvals and consents.** Workspace, scan and finding commands wait for the privacy consent; every mutating action is a `prepare` → `approvals.decide` pair bound to a canonical payload hash and re-validated at decision time; D additionally needs two consents before the service is installed.
- **Network, narrowly and visibly.** Outbound calls exist only in dedicated modules: knowledge feeds (OSV/KEV/EPSS, allowlisted hosts), package registry metadata (`api.nuget.org`, `registry.npmjs.org`), GitHub API, the AI provider/loopback/CLI path, active testing against user-authorized targets, and the Tauri updater. Scanning, secret detection and running the user's existing tests need no network.
- **Human language.** The interface and fixed vocabulary are Turkish; code, comments and these documents are English.

## Known limits and unverified items

Not yet verified (⚠) — the code exists and unit/integration tests pass with injected boundaries, but these paths need hardware, accounts or privileged environments:

- **Signed Windows build / Authenticode**, a real minisign key (`APP_UPDATE_PUBKEY` is a placeholder), a published `latest.json`, and an end-to-end app update (download → verify → install → restart).
- **Clean-machine install / upgrade / uninstall** of the NSIS installer, including the uninstall data checkbox and the `sc.exe` service removal hook; the elevated D install (UAC prompt, `%ProgramFiles%\Duyarga\duyarga-d-service.exe` copy + ACL check, `sc create`/`sc start`, server-image verification of the SYSTEM service).
- **Real GitHub API and Git push** (device flow needs `DUYARGA_GITHUB_CLIENT_ID`; PAT smoke test not run), including `GIT_ASKPASS` behavior on Git for Windows.
- **Live ETW capture in SCM mode** (`DuyargaD` session, Kernel-Network + DNS-Client events), a real `duyarga-d-service run --foreground` smoke, and the `DUYARGA` pipe ACL across accounts (SDDL still grants `AU`; mitigated by token, server-image check and connection limits, not yet narrowed).
- **macOS Network Extension** (Swift build, entitlements, signing, notarization, `systemextensionsctl` activation, app-group socket) and macOS packages.
- **Linux eBPF** (loading via `aya`, BTF, the BPF C object is not compiled or packaged, systemd unit install) and Linux packages.
- **Real browsers**: loading the unpacked extension in Chrome/Edge/Firefox, `connectNative` to a registered host, real native-messaging host registration in the Windows registry (tests use a fake registry writer), a real `duyarga-nm-host` stdio run against the core.
- **Real AI providers, OS keyring and real `dotnet` / `ng` / Playwright runs** in the packaged installer (tests use injected transports, fake runners and memory secret stores; some QA runs covered real `dotnet test` and stub Angular/Playwright CLIs).
- **Screen readers, Windows forced-colors, 480 px layout**, and macOS/Linux builds in general.

Known product limits:

- Only Windows 11 x64 has been built and exercised. Linux/macOS build files are written but untested.
- **Open security/design items (as of 2026-12-30):** consent text/version binding for the D and extension statements is not enforced (S3-12 / S-04); CSP hardening is open (S3-14 / S-07: no `form-action`, `style-src 'unsafe-inline'`); environment hooks in production code (S3-15); D pipe SDDL `AU`; the S3-01 residual TOCTOU closes only with Authenticode signing of the source binary. (`release.yml` third-party actions were pinned to full commit SHAs on 2026-12-30, closing S3-06.) 3 of the 6 #40 design-review criteria are deferred (delta review report, package/Git `ReportGroup`, new-module list pattern).
- **Known gaps in this build:** `AppUpdateCheckResult` has no `notes` field, so the update dialog shows version/channel/current version without a release-notes link; `duyarga-d-service uninstall` has no `--keep-data` flag (keep-by-default decisions live in the packaging scripts); E-11 does not uninstall — it captures the data choice and points to the system uninstaller; the NSIS uninstall hook removes the D service registration but not the protected `%ProgramFiles%\Duyarga\duyarga-d-service.exe` copy; the Panel's automatic update check runs once per session only after the first scan (Settings → Gizlilik always has the manual button); with the placeholder `APP_UPDATE_PUBKEY`, [Güncellemeyi denetle] fails closed without a network request and shows the generic "Güncelleme artık kullanılamıyor…" message; the `dist-release` installer is stale relative to the current tree.
- **Deliberate placeholders still visible in the UI:** the bulk AI "Çöz" action in the E-17 toolbar ("yakında") and the "Genel ve veriler" Settings tab (visibly disabled, "yakında"; its retention/notification settings are readable and settable through `settings.get`/`settings.set`). AI-less test actions show the "AI anahtarı bağla" invite instead.
- The rule channel URL is a placeholder (`rules.duyarga.invalid`) and the embedded signing key is a development key; a real network run returns `RULE_PACK_NETWORK` until a channel is configured.
- The browser extension emits `form_submit` only (no `xhr_submit`, no iframes, no `HTMLFormElement.submit()`); the plugin does not bundle Node 22.
- Egress monitoring sees destinations and byte counts, not content; extension metadata (field types, file names/MIME) is the only content-adjacent signal.
- PDF export is not supported; HTML and Markdown are.
- The UI is Turkish only.

## Documentation

- [docs/usage.md](docs/usage.md) — onboarding, every module's workflow, settings, data locations, troubleshooting, shortcuts, current limits
- [docs/ipc-contract.md](docs/ipc-contract.md) — UI ↔ core envelope, 105 commands, 118 error codes, 20 events, approvals, report grouping, local protocols (D IPC, app IPC, native messaging), data model, generated TypeScript
- [docs/architecture.md](docs/architecture.md) — decisions and consequences, crate map, data flows, security boundaries, packaging, limits
- [packages/extension/README.md](packages/extension/README.md) — browser extension protocol, permissions and privacy guarantees
- [crates/app/bundle/UPDATE.md](crates/app/bundle/UPDATE.md) — release and update channel procedure
- [CHANGELOG.md](CHANGELOG.md) — released changes (0.1.0 is not tagged or published yet)

## Contributing

Issues and pull requests are welcome. This is an early-stage project: please run the tests listed under [Tests and numbers](#tests-and-numbers) before opening a pull request. A code of conduct has not been defined yet.

Continuous integration is not enabled yet. A proposed GitHub Actions workflow lives in `.github/workflows/ci.yml.example` (inactive because of the `.example` suffix). `.github/workflows/release.yml` builds the Windows installer on `v*` tags and creates a release only when `dry_run` is `false`: the workflow defaults to `contents: read` (only the `release` job can write), uses the `release` environment (required reviewers are a repository setting), passes tag/version values through `env:` with a SemVer pattern check, refuses to publish with a placeholder `APP_UPDATE_PUBKEY` or without a `.sig`, verifies `SHA256SUMS.txt` with `sha256sum -c`, and a real (non-dry-run) build requires the Authenticode and updater signing secrets. The third-party actions are pinned to full commit SHAs with the version in a trailing comment (resolved 2026-12-30; re-resolve the SHA when bumping an action). It has not been run on GitHub. Do not commit secrets or real test keys.

## License

MIT — see [LICENSE](LICENSE).
