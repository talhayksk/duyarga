# Duyarga

Duyarga is a local-first software assurance desktop app: security review, tests, Git/CI and egress monitoring in one app. Version 0.1.0 ships the first increment: onboarding (privacy consent, workspace selection, project detection) and a passive security scan for .NET/C# and Angular/TypeScript projects, with a summary and a read-only finding report.

> **Status: early work in progress (0.1.0).** Only tickets #01 and #02 of the plan are implemented. There is no test module, no Git/CI module, no egress monitoring, no browser extension, no packaging or updater, no AI integration, no active testing, no package updates and no evidence report export yet. See [Roadmap](#roadmap).

## Requirements

| Component | Version | Notes |
| --- | --- | --- |
| OS | Windows 10/11 x64 | Built and tested on Windows 11 x64 only. macOS/Linux builds are not verified yet. |
| WebView2 runtime | Evergreen | Shipped with current Windows 10/11; required by the Tauri 2 shell. |
| Rust | 1.99 (stable) | Verified with `rustc 1.99.1` on `stable-x86_64-pc-windows-msvc`. |
| MSVC C++ Build Tools + Windows SDK | VS 2019 Build Tools or newer | Needed for bundled SQLite and tree-sitter C sources; see [Toolchain note](#toolchain-note). |
| Node.js + npm | Node 22, npm 11 | Verified with Node v22.24.0 and npm 11.4.2. Only needed to build the UI. |

No AI key and no internet connection are needed at runtime.

## Build & run

From the repository root (PowerShell 7 / Windows PowerShell). On Windows the Rust commands go through `scripts\cargo-msvc.cmd`, which loads the Visual Studio C++ Build Tools environment for you (see [Toolchain note](#toolchain-note)); in a VS Developer PowerShell you can run the same cargo commands with `cargo +stable-x86_64-pc-windows-msvc`:

```powershell
cd packages/ui
npm ci
npm run build
cd ../..
scripts\cargo-msvc.cmd build -p duyarga-app
target\debug\duyarga.exe
```

The shell embeds the built UI from `packages/ui/dist`, so run `npm run build` again after UI changes and before rebuilding `duyarga-app`. Close a running `duyarga.exe` before rebuilding (Windows locks the binary).

### Browser-only mock preview

To click through the UI without Rust or the desktop shell (in-memory mock backend, sample data):

```powershell
cd packages/ui
npm run dev
```

Then open the URL printed by Vite (default `http://localhost:5173`). The mock answers with sample data for these folder paths:

- `C:\Projeler\SiparisYonetimi` — .NET/C# + Angular/TypeScript sample with findings in all three classes
- `C:\Projeler\KutuphaneApi` — clean .NET/C# sample (no findings)
- `C:\Projeler\PythonAraci` — unsupported project (only Python files)

The mock is in memory; the folders do not need to exist on disk, and mock state resets on page reload.

## Test

All commands below were run on 2026-12-22 in this repository; counts are the actual results.

```powershell
# Rust (the script loads the MSVC build environment; see Toolchain note)
scripts\cargo-msvc.cmd test --workspace  # Rust: 189 tests passed, 0 failed, 0 ignored
scripts\cargo-msvc.cmd test -p duyarga-app  # shell: 7 tests (IPC 5 + event bridge 2)
cd packages/ui
npm test                          # UI: 19 test files, 140 tests passed
npm run typecheck                 # tsc --noEmit, clean
npm run build                     # tsc --noEmit && vite build (545.78 kB JS / 167.30 kB gzip)
cd ../..
scripts\cargo-msvc.cmd run -p kbgen   # rewrites kb/seed/kb.db and kb/seed/manifest.json
```

Notes:

- `scripts\cargo-msvc.cmd test -p duyarga-contract` regenerates the TypeScript wire types into `packages/ui/src/generated/` (71 type files + `index.ts`). Output is deterministic; do not edit that directory by hand.
- `scripts\cargo-msvc.cmd run -p kbgen` is deterministic. It reports `kb/seed/kb.db (49152 bytes …) — advisories=2 kev=0 epss=1` and updates the checksum in `kb/seed/manifest.json`.
- `scripts\cargo-msvc.cmd test --workspace` includes `duyarga-app`, so the first run compiles the Tauri shell and takes longer.

### Toolchain note

`.cargo/config.toml` only sets `TS_RS_EXPORT_DIR` (where `ts-rs` writes the generated TypeScript types). It carries no compiler paths, so the same checkout works on any machine.

On Windows the build needs the MSVC toolchain and the Visual Studio C++ Build Tools environment (`INCLUDE`/`LIB`/`PATH` as set by `vcvars64.bat`): bundled SQLite and the tree-sitter grammars are compiled from C, and some crates link via raw-dylib. In a plain PowerShell a bare `cargo test` fails with `Cannot open include file: 'stdbool.h'`; use one of:

- `scripts\cargo-msvc.cmd <cargo args>` — for example `scripts\cargo-msvc.cmd test --workspace` or `scripts\cargo-msvc.cmd build -p duyarga-app`. The script finds the Visual Studio installation that has the C++ build tools with `vswhere` (fixed VS 2019/2022 paths are the fallback), loads its `vcvars64.bat`, and runs `cargo +stable-x86_64-pc-windows-msvc` with the arguments you pass;
- a **Developer PowerShell for VS** (or "x64 Native Tools Command Prompt"), then `cargo +stable-x86_64-pc-windows-msvc <cargo args>`;
- optionally run `rustup override set stable-x86_64-pc-windows-msvc` once in the repository to drop the `+stable-x86_64-pc-windows-msvc` part in a Developer prompt. The GNU toolchain cannot build the bundled C sources without MinGW.

macOS and Linux builds are not verified yet.

## Project structure

```
crates/
  contract/   wire types, error codes, fixed vocabularies, ts-rs export (single type owner)
  store/      SQLite schema, migrations, backups and repositories (all SQL lives here)
  knowledge/  rule-pack validator, read-only kb.db reader, embedded seed packs
  scan/       project detection, tree-sitter C#/TS rules, secret rules, dependency matching
  core/       command handlers, privacy consent gate, scan pipeline, event emission
  app/        Tauri 2 shell: `ipc` command and events on `duyarga://event`
  kbgen/      generator for the seed knowledge base
packages/ui/  React 19 + TypeScript + Vite UI (src/generated/ is produced by ts-rs)
kb/seed/      embedded seed kb.db, manifest, rule packs, source snapshots
fixtures/     sample .NET / Angular / unsupported / clean projects, contract fixture
brand/        brand kit (logo, icons, colour, guide)
scripts/      cargo-msvc.cmd helper
docs/         usage guide, IPC contract, architecture notes
```

## How it works

- **Local-first, one process.** The Rust core and the React UI run in one Tauri 2 desktop process. No component listens on a network port, and this increment contains no HTTP client in the core crate graph (asserted by tests). The UI talks to the core only through the `ipc` Tauri command described in [docs/ipc-contract.md](docs/ipc-contract.md).
- **Local data.** Everything is stored under `%APPDATA%\app.duyarga.desktop`: `duyarga.db` (SQLite, WAL, foreign keys, secure delete, forward migrations with a pre-migration backup) and the materialised seed knowledge base `kb\seed\2026.12.21\kb.db`. Secrets for later features are planned for the OS credential store; no secret is stored in this increment.
- **Consent gate.** Nothing is processed until the privacy onboarding consent is recorded. Workspace, scan and finding commands fail with `CONSENT_REQUIRED` before that. Telemetry is off by default. See [docs/usage.md](docs/usage.md).
- **Passive scanning.** A scan only reads the selected workspace: 7 tree-sitter/pattern code rules for C# and TypeScript (Tickets #03/#04 will add more), 8 secret rules with masking, and dependency matching against the seed knowledge base (2 OSV advisories for NuGet/npm, 1 EPSS score, no KEV data). Project code is never executed. Raw secret values are never stored or returned.
- **Fixed vocabulary.** Every finding starts as `open`; the five statuses are `open`, `untouched_user_decision`, `risk_accepted`, `fixed_unverified`, `verified` (the UI shows Turkish labels). Severities: `critical`, `high`, `medium`, `low`, `info`, `unknown`. Origins: `code`, `secret`, `dependency` (`active` is reserved for active testing).
- **Versions on every scan.** `contract_version` is `1`. Scans record the knowledge-base snapshot (`2026.12.21`) and rule-pack versions (`dotnet_csharp` 2026.12.1, `angular_ts` 2026.12.1) in the summary.

## Documentation

- [docs/usage.md](docs/usage.md) — first run, running a scan, reading the summary and finding report, settings, data location, current limitations
- [docs/ipc-contract.md](docs/ipc-contract.md) — UI ↔ core envelope, implemented commands, error codes, events, generated TypeScript types
- [docs/architecture.md](docs/architecture.md) — the main architecture decisions and their consequences

## Roadmap

Planned increments after 0.1.0 (tickets from the product backlog; none of these is built yet):

| Tickets | Scope |
| --- | --- |
| #03–#05 | more .NET/C# and Angular/TypeScript CWE rules; knowledge-base and signed rule-pack updates |
| #06–#10 | finding decisions and history, BYOK AI key with per-call context approval, approved AI fixes with rescan verification and revert, user-written fix proposals, evidence report export |
| #11–#12 | authorized active testing (scope, written authorization, approval, budget/rate, evidence) |
| #13–#17 | tests module: run existing .NET/Angular tests, AI test generation, failure explanation and approved fixes |
| #18–#20 | package inventory, approved package updates with rollback, post-update AI fix |
| #21–#23 | GitHub connection, approved commit/push/PR, CI status, "auto select" next-step plan |
| #24–#28 | egress monitoring agents (Windows/macOS/Linux), live alerts and event explorer, browser extension (Chrome/Edge/Firefox) |
| #29–#32 | installers, clean uninstall, approved app updates (Windows/macOS/Linux) |

## Contributing

Issues and pull requests are welcome. This is an early-stage project: please run the tests listed under [Test](#test) before opening a pull request. A code of conduct has not been defined yet.

Continuous integration is not enabled yet. A proposed GitHub Actions workflow for `windows-latest` lives in `.github/workflows/ci.yml.example`; GitHub ignores it because of the `.example` suffix. It builds and tests the UI and the Rust workspace without secrets; it does not package, sign or publish. See [`CHANGELOG.md`](CHANGELOG.md) for released changes (0.1.0 is not tagged or published yet).

## License

MIT — see [LICENSE](LICENSE).
