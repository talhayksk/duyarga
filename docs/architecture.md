# Architecture notes

ADR-style record of the decisions that shape Duyarga, plus the current structure: crate map, data flows, local IPC topology, security boundaries, packaging and limits. Status: **2026-12-30**, version 0.1.0, `contract_version: 1`, database schema 14. Code, comments and technical documents are English; the UI and fixed vocabularies are Turkish.

## 1. Native desktop app: Rust core + Tauri 2 + React 19/TypeScript, single process for the app

**Context.** Duyarga is one application with four modules: security review, tests, Git/CI and egress monitoring. It needs file system access, OS network hooks (ETW, Network Extension, eBPF) and an accessible UI for many screens and tables. All work should run on the user's machine without a local server.

**Decision.** A Tauri 2 shell (WebView2 on Windows, WKWebView on macOS, WebKitGTK on Linux) hosts the Rust core in the same process as the React 19 + TypeScript UI (Vite, React Aria Components, TanStack Query, Zustand, CSS Modules). The UI reaches the core only through one Tauri command, `ipc`, carrying a JSON envelope, and receives events through the Tauri event `duyarga://event`. No component opens a listening TCP/UDP port. Small helper processes exist beside the app: a Node 22 test runner sidecar (stdio JSON-RPC), the D service `duyarga-d-service`, and the native-messaging host `duyarga-nm-host`.

**Alternatives.** Electron (100+ MB, Chromium + Node attack surface); egui/gpui (accessible forms and tables would need a lot of custom work); Flutter; a local HTTP server for the UI (adds a port, a session token, CORS and firewall prompts).

**Consequences.** One UI/core process, a small binary, no port to attack, one IPC boundary with a `'self'` CSP and no file-system/shell/http capability for the WebView. The cost is platform WebView differences and per-OS helper binaries; only the Windows build is actually verified so far.

## 2. Local-first data: SQLite in the OS app-data directory, OS credential store for secrets, no backend

**Context.** Scan results, decisions, approvals, test runs, Git actions, D events, consent records and settings must work offline and stay on the user's device.

**Decision.** Persistent data lives in a single SQLite database (`duyarga.db`, WAL, foreign keys on, secure delete, `busy_timeout`) under the OS app-data directory (`%APPDATA%\app.duyarga.desktop` on Windows, `~/Library/Application Support/app.duyarga.desktop` on macOS, `~/.local/share/app.duyarga.desktop` on Linux), with forward migrations 0001–0014 and a pre-migration backup. The knowledge base is a separate read-only SQLite file (`kb/snapshots/<version>/kb.db`). Secrets (AI keys, GitHub tokens) live only in the OS credential store (Windows Credential Manager, macOS Keychain, Linux Secret Service; AI keys under service `app.duyarga.desktop`, account `ai:<provider>`; GitHub accounts `duyarga.github.token` and `duyarga.github.refresh`); the database, logs, errors, reports and IPC responses never contain raw secrets. There is no backend server. Snapshots (byte-exact file copies for revert) and test-run logs/screenshots live under `{data_dir}/snapshots/` and `{data_dir}/runs/`.

**Alternatives.** Cloud backend (violates local-first and the privacy promise); JSON files; DuckDB/LMDB; an encrypted file next to the data instead of the OS credential store.

**Consequences.** Offline scanning, local deletion, no server to secure. Disk encryption is left to the OS, and the local user profile is the trust boundary. Network use is limited to explicit, user-initiated actions (KB/rule updates, AI calls, registry lookups, GitHub, active tests, app updates). Uninstalling does not remove credential-store entries.

## 3. Approval-first and evidence rules

**Context.** Two product invariants: nothing changes without explicit consent, and "verified" may only be claimed on evidence.

**Decision.** Every action that changes files, packages, Git state, OS state or the app is two-step: a `prepare*` command computes a payload and an approval record with `payload_hash` (SHA-256 over canonical JSON) plus the statements the UI shows; `approvals.decide` approves or rejects. Before executing, the context is re-validated (file hashes, branch/HEAD, inventory, test state, D consents); if anything changed the approval is `invalidated` and `APPROVAL_CONTEXT_CHANGED` is returned. Execution goes through a single write gate (`wsops`) with filename/content guards and snapshots; revert restores byte-identical content. Finding statuses are a fixed vocabulary enforced in the schema: `open`, `untouched_user_decision`, `risk_accepted`, `fixed_unverified`, `verified`; `verified` requires a re-scan or re-run that no longer produces the finding (and a test run with zero failed **and zero skipped** tests). Approval rows have seven statuses (`pending`, `approved`, `rejected`, `invalidated`, `executed`, `failed`, `cancelled`), `client_request_id` for idempotency, and `confirmations` for explicit acknowledgements (`major_risk`, `test_expectation_change`, `major_ack`). Consents are separate records (`privacy_onboarding` gates workspace data; `d_activation` + `d_institution_statement` gate D).

**Alternatives.** Apply changes directly with undo; auto-fix and review afterwards; free-form status text.

**Consequences.** More states and screens, but every change is auditable and revertible. Context-hash validation adds friction (for example, editing a file between prepare and approve invalidates the approval). "Apply" approvals are re-checked against the current state rather than trusted from prepare time.

## 4. Own tree-sitter rule engine and signed JSON rule packs instead of Semgrep/Opengrep

**Context.** The first language set is .NET/C# and Angular/TypeScript. Every rule must carry a CWE mapping, severity and deterministic fix guidance in our own schema, work offline and be redistributable.

**Decision.** A rule engine built on tree-sitter (MIT) with the C# and TypeScript grammars. Code rules are tree-sitter queries (with one raw-file text-match rule for Razor markup); secret rules use regex with Shannon-entropy checks and masking in the same JSON schema (`duyarga.rulepack/v1`, `class: code` or `secret`). Installed packs are tracked by version and SHA-256; validation is strict, unknown predicates are rejected, rules that fail to compile are skipped and reported in the scan summary. Downloaded rule channels are Ed25519-signed (`duyarga.rulechannel/v1`); an invalid signature, hash or identity rejects the whole rule step. The seed ships two packs: `dotnet_csharp` 2026.12.2 (14 rules: 6 code + 8 secret) and `angular_ts` 2026.12.2 (5 code rules). The channel base URL is a placeholder (`https://rules.duyarga.invalid/v1`) and the embedded key is a development key.

**Alternatives.** Semgrep CE or Opengrep and their rule sets (licences do not fit; LGPL engines add a second runtime); gitleaks/TruffleHog rules (do not map to fix guidance).

**Consequences.** Full control of the finding model, licences and offline behavior; rule coverage grows incrementally and the user's real rule channel is still a configuration task.

## 5. Knowledge base from OSV (NuGet + npm) + CISA KEV + FIRST EPSS, with an offline seed

**Context.** Dependency findings must work offline and contain package, version, advisory id, severity and exploitation signals.

**Decision.** A read-only SQLite knowledge base (`kb.db`, schema v2) is produced by `crates/kbgen` from an OSV subset (NuGet and npm, including GHSA records), CISA KEV and FIRST EPSS. A small seed (2 advisories, 0 KEV, 1 EPSS) is embedded and materialized under `kb/snapshots/2026.12.21/` on first open; each scan records the KB snapshot version and rule-pack versions. Unknown KEV or EPSS values stay `NULL` and are shown as unknown ("bilinmiyor"), never as false/0. Updates are one-way HTTPS GETs (`crates/knowledge/src/feeds.rs`, host allowlist, no redirects, size/time limits, injected fetcher in tests) to OSV bulk, KEV, EPSS API and `modified_id.csv`, with a staging→validate→swap sequence (`kb/active.json`, tmp+fsync+rename) and `update_runs` history. The KB snapshot is not signed; integrity relies on HTTPS, host allowlist and the SHA-256 manifest. The product does not use the NVD API or RustSec (RustSec audits this repository itself via `cargo audit`).

**Alternatives.** Querying NVD/OSV live on each scan; GitHub Advisory API alone; RustSec in the product.

**Consequences.** Deterministic, offline, reproducible scans; freshness depends on the update pipeline. Data licences require attribution (OSV/GHSA CC-BY-4.0, FIRST EPSS). CVSS v4 is not computed.

## 6. Test runner sidecar: Node 22 + Angular CLI/Vitest + Playwright

**Context.** The tests module (#13–#17) must run existing .NET and Angular tests, generate tests with AI, and run Playwright e2e; .NET tests run with `dotnet test`.

**Decision.** .NET tests run directly from the core (`crates/testkit`): `dotnet test <target> --logger trx ...` with TRX parsing, telemetry disabled via clean environment, 600 s timeout, Windows process-tree kill. Angular unit tests run in a short-lived Node 22 sidecar (`packages/runner`, dependency-free) launched as `node <runner.js> --workspace <abs> --run-dir <runs>/<run_id> --protocol 1` and spoken to over stdio JSON-RPC 2.0 (NDJSON): `runner.hello`, `runner.discoverUnit`, `runner.runUnit`, `runner.discoverE2e`, `runner.runE2e`, `runner.cancel`, `runner.shutdown`, with `runner.progress` notifications. The sidecar runs the project's own Angular CLI (`ng test --no-watch --reporters json`) and maps Vitest JSON; Playwright e2e runs the project's or vendored Playwright CLI with `--reporter=json`, extracts remaining steps, screenshots (failed tests only, stored under `<run-dir>/shots/`) and uses the vendored Chromium headless shell offline when present. Karma is not supported and returns `KARMA_UNSUPPORTED`. The runner path is resolved from `DUYARGA_RUNNER_PATH`, then `<exe_dir>/../../packages/runner/runner.js` (development), then `<exe_dir>/runner/runner.js` (packaged).

**Alternatives.** Unofficial Rust Playwright wrappers; the system's installed Chrome; Karma with a custom reporter.

**Consequences.** No listening port and no project file writes by the sidecar, but the distribution needs Node 22 on `PATH` (not bundled in v1.0) and a ~112 MiB installer with vendored Chromium. macOS/Linux resource paths are handled in packaging scripts for now (runner copied to `Contents/MacOS/runner` and `/usr/bin/runner`), pending `resolve_runner_path` support for a Tauri resource directory.

## 7. Egress monitoring: OS-native capture behind two explicit consents, off by default

**Context.** Module D (#24–#28) reports which local application sent how many bytes to which destination, without breaking TLS and without acting as a DLP blocker.

**Decision.** D is disabled by default and needs two consent records (`d_activation` and `d_institution_statement`) plus an explicit approval; enabling installs a privileged service only then. Capture backends:

- **Windows** — user-mode ETW (`duyarga-d-service`, Windows service via `windows-service` 0.8, SCM-hosted): `Microsoft-Windows-Kernel-Network` (TCP send 10/26, UDP send 42/58) + `Microsoft-Windows-DNS-Client` (3006/3008); process path via `QueryFullProcessImageNameW` with PID-reuse guard; signer via `WinVerifyTrust`; no kernel driver.
- **macOS** — Network Extension content filter (`platform/macos/duyarga-ne/`, Swift `NEFilterDataProvider`, allow-all, no blocking/DNS proxy/TLS interception) writing `flow_closed` records with outbound/inbound byte counts and `remoteHostname` when available over an app-group Unix socket; a launchd daemon (`app.duyarga.d-service`) runs the service core.
- **Linux** — eBPF kprobes via `aya` 0.16 (`tcp_connect`, `tcp_sendmsg`, `tcp_recvmsg`, `udp_sendmsg`, `dns_query`) into a ring buffer, loaded by a systemd unit (`User=root`); requires kernel >= 5.8 with BTF and root (or `CAP_BPF`+`CAP_PERFMON`).

All three feed the platform-independent `d_agent` core (50,000-event queue with `lost_events`, loopback/unspecified/self-process/`bytes_out=0` filters, DNS `(pid, ip)` TTL map, per-batch flow aggregation, single writer into `d_events` with 200 events / 500 ms batches, retention 30 days / 1,000,000 events, WAL checkpoint + `PRAGMA optimize`) and talk to the core over a local pipe/socket (`d_ipc`). A browser extension (Chrome/Edge MV3, Firefox MV2) adds web-submission metadata (site host, field types, file name/MIME — never values or content) through the native-messaging host `com.duyarga.bridge` (`duyarga-nm-host`). The UI can stop monitoring in one action (`d.stop`), then keep or delete the recorded events (`d.resolveStopChoice`).

**Alternatives.** Windows WFP callout kernel driver or packet capture; macOS Endpoint Security (no byte counts); a loopback WebSocket between extension and app (adds a listening port and a stored token).

**Consequences.** Platform-specific code in three languages, admin/sudo consent at install time, and a deliberately strict off-by-default UX. Destinations and byte counts only, unless the extension supplies metadata. No TLS interception, no blocking.

## 8. Limits and non-goals

**Context.** Stating what the product will not do is part of its trust model.

**Decision.** Duyarga will not intercept TLS, block or cut connections, run a cloud backend, collect telemetry (off by default, no sender), change project files/packages/git/OS state/app without an approval bound to what the user saw, or require AI for detection, scanning, running existing tests or Git without AI. "Verified" is only claimed with evidence. No kernel driver is planned for Windows monitoring. v1.0 UI is Turkish only.

**Alternatives.** A full DLP agent (blocking and decryption, with legal and trust costs); auto-remediation without prompts.

**Consequences.** A clear capability boundary; some features are weaker by design (egress sees destinations/byte counts, not content). The UI states these limits ("bilinmiyor", "desteklenmiyor", "İçerik görünmüyor").

## 9. Crate map

Workspace members (`Cargo.toml`, 22 crates):

| Crate | Responsibility |
| --- | --- |
| `contract` | Single owner of wire types: command params/results, events, error codes (`ErrorCode::ALL`, 118), fixed vocabularies, D IPC/app IPC/native-messaging types. Every public type derives `ts_rs::TS`; `cargo test -p duyarga-contract` writes 364 TypeScript type files + `index.ts` into `packages/ui/src/generated/`. |
| `store` | SQLite: migrations 0001–0014, row types, repositories (`repos/*`), backups. All SQL lives here. |
| `wsops` | Write gate: guarded file edits, snapshots, apply/revert, guard checks (no deletions, skips, test disabling). |
| `knowledge` | Rule-pack validation, `kb.db` reader, feed fetching (`feeds.rs`, the only KB network code), Ed25519 rule channel, atomic snapshot swap. |
| `scan` | Project detection, tree-sitter C#/TS rules, secret rules with masking, dependency matching, `RuleEngine::redact`. |
| `ai` | Five BYOK providers, CLI agents (`opencode`, `claude`, `codex`, `gemini`; the only `Command` for AI), loopback endpoints (`local.rs`, four fixed `127.0.0.1` URLs), `SecretStore`/keyring, `ai_calls` manifest hashing. |
| `fix` | AI/user fix parsing, patch guards, canonical payloads. |
| `report` | One report model rendered to preview, HTML and Markdown; masking; finding-family grouping (`families.rs`, fixture `fixtures/finding-families.json`). |
| `active` | Scoped HTTP client for active tests (origin + path prefix, method allowlist, single DNS resolution + IP pin, manual redirects <= 3, budget/rate/cancel), 14 rules in 4 classes. |
| `testkit` | `dotnet test` + TRX parsing; sidecar client (NDJSON JSON-RPC), runner resolution. |
| `packages` | Package inventory (csproj/PackageReference/Directory.Packages.props/packages.lock.json/package.json/package-lock.json), registry lookup (`registry.rs`, two allowlisted hosts), update plan/apply/verify/revert, post-update AI fix. |
| `forge` | GitHub API client (`api.github.com` + device flow endpoints), hardened git CLI wrapper (`gitcli.rs`), remote parsing/redaction, CI evaluation. |
| `core` | Engine: command dispatch (105 commands), approval backplane, consent gates, privacy/redaction (`redact_ai_context`), orchestration of all modules, event emission. |
| `kbgen` | Seed knowledge-base generator. |
| `app` | Tauri 2 shell: `ipc` command, event bridge, plugin registration, updater bridge (`UpdateTransport`), hourly `appUpdate.check` thread, bundle files. |
| `d_agent` | Platform-independent D service core: queue, filters, DNS map, aggregation, single `d_events` writer, retention, token, NDJSON IPC server (named pipe / Unix socket). |
| `d_client` | Core-side client: `d_ipc` service client, per-OS installers (`install/{windows,linux,macos}.rs`), `app_ipc` listener (`nm_listener.rs`), native-messaging manifest install (`nm_install.rs`), `DPlatformOps`. |
| `d_service` | `duyarga-d-service`: CLI (`run|install|uninstall|status|version`), run loop, Windows SCM hosting, launchd (macOS), systemd (Linux). |
| `d_capture_win` | ETW session + parsing, process path/signer resolution, `probe` elevation check. |
| `d_capture_linux` | eBPF loader (`aya`, Linux only) + pure DNS/flow/logic/ring parsers tested everywhere; BPF C skeleton (`bpf/duyarga_ebpf.c`, not compiled). |
| `d_capture_macos` | Unix-socket flow reader from the Swift NE + pure normalization/filter logic. |
| `nm-host` | `duyarga-nm-host`: native-messaging framing (4-byte LE, 8 KiB), shared validation, spool, `app_ipc` client, host bridge. |

Other directories: `packages/ui` (React UI), `packages/runner` (Node 22 sidecar), `packages/extension` (browser extension), `platform/macos/duyarga-ne` (Swift NE sources), `kb/seed`, `fixtures`, `scripts`, `.github/workflows`, `.team` (process artifacts).

## 10. Data flows

**A — Security review.**

1. Onboarding: `app.bootstrap` → `consents.grant(privacy_onboarding)` → `workspace.detect` → `workspace.choose`.
2. Passive scan: `scan.start` runs detect → dotnet rules → angular rules → secrets → dependencies → report in the core; emits `evt.scan.progress`/`evt.scan.updated`; findings are written in one transaction with `first_seen`/`last_seen` tracking; `scan.list`/`scan.summary`/`findings.*` read the store. KB/rule updates are separate (`kb.checkNow`/`kb.updateNow`) with `evt.kb.updated`.
3. Decisions: `findings.decide` writes `finding_decisions` (no file change); `fix.prepareAi` builds a redacted manifest (hash, persisted in `ai_calls`), the UI shows it (`E-13`) and calls `ai.decide`; on approval the provider/CLI/loopback transport runs once; the proposal is diffed, guarded, shown for approval (`approvals.decide` `fix_apply`), applied through `wsops` with a snapshot, re-scanned, then `verified` / `still_open` / `fixed_unverified`; `fix.revert` restores bytes. Own proposals go through `fix.getUserEditBase` → `fix.prepareUserDiff`/`composeUserEdit` → the same approval/apply/rescan path.
4. Evidence report: `reports.preview` builds the model from store rows (sections + `ReportGroup`s); `reports.export` writes HTML/Markdown atomically to a user-chosen path (existing file → `REPORT_TARGET_EXISTS`, overwrite requires `overwrite: true`).
5. Active tests: `authorization.save` records scope + statement; `run.prepare` creates an `active_run` approval; `approvals.decide` starts the scoped client; each request/evidence is stored in `active_test_requests`/`active_test_evidence`; findings have origin `active`; `run.stop`/`runtime.stopAll` cancel.
6. Package updates: `packages.inventory.refresh` reads project files and calls the registry when online (KB fallback offline); `packages.prepareUpdate` plans file edits; `approvals.decide` (`package_update`) runs snapshot → edit → restore (dotnet/npm) → build → affected tests in a background task emitting `evt.packages.progress`; `verified` only with build OK, no failed and no skipped tests; `packages.update.revert` restores. `packages.fix.prepareAi` handles unverified updates; `fix.revert` and `packages.update.revert` are separate.

**B — Tests.** `tests.discover` inspects the workspace (`.csproj`/test SDK markers, `angular.json` test target, Playwright config). `tests.run` launches `dotnet test` or the Node sidecar (unit, e2e) in the background; progress via `evt.tests.progress`; results are written at completion; `tests.screenshot` returns PNG data URLs from `<run-dir>/shots/`. `tests.generate.prepare` creates an AI manifest (context approval via `ai.decide`), output files are validated as all-or-nothing (paths inside workspace, only `*.cs`/`*.csproj` or `e2e/*.spec.ts`; guard rules), `tests.generate.prepareWrite` binds target hashes, `approvals.decide` (`test_write`) writes via `wsops` and auto-runs (`trigger = generated_tests`). `tests.fix.prepareAi` creates a fix for one failed .NET result; approval (`test_fix_apply`) applies, reruns exactly that test (`trigger = fix_rerun`) and sets `verified` only when it passes.

**C — Git/CI.** `git.status` reads working tree changes; `git.auth.*` handles device flow/PAT and stores tokens in the OS credential store; `git.prepareBranch|Commit|Push|Pr` create approvals (`git_*` kinds); `approvals.decide` re-validates branch/HEAD/file signatures/remote, runs git (token via temporary `GIT_ASKPASS` file, never argv/env), records `git_actions`, and for PRs creates `pr_records`. `git.pr.refreshCi` evaluates check-runs → legacy statuses → actions runs and appends `ci_polls`. `autoPlan.generate` builds a five-step plan for verified/clean work when `auto_select_enabled` is on; each step uses the same git approval kinds with `subject_type = auto_plan_step`; failures stop the plan. Events: `evt.git.updated`, `evt.ci.updated`, `evt.autoPlan.updated`.

**D — Egress monitoring.** Core commands `d.*` (all behind the privacy consent) control the service over `d_ipc`: `d.prepareActivate({consent_ids:[d_activation,d_institution_statement]})` creates an approval; `approvals.decide` installs/starts the service through `DPlatformOps` (with `evt.d.install_progress`), creates a monitoring period and sends `start_period`; the service's own writer (`d_agent::writer`, the single code path that inserts into `d_events`) stores capture events in 200-event / 500 ms batches in the same `duyarga.db`, and the service pushes `events` (≤200 per message) and `status` messages for a long-lived core subscriber (the subscriber loop in the core is a pending wiring item, see §17). Browser submissions travel extension → `duyarga-nm-host` (stdio) → `app_ipc` → core sink (`DbAppIpcSink`, writes `d_extension_events` behind the `collect` gate), or are spooled to `extension-spool.ndjson` when the core is closed and ingested at next open. `d.stop` asks the service to drain and close the period; the user then chooses keep/delete (`d.resolveStopChoice`). Reading and deleting (`d.events.*`) and extension enablement (`d.extension.*`) stay in the core.

## 11. Local IPC, pipe and socket topology

No component listens on TCP/UDP. Local channels:

| Channel | Endpoints | Framing / auth | Limits |
| --- | --- | --- | --- |
| UI ↔ core | Tauri `ipc` command + `duyarga://event` | JSON envelope `{id, method, params}`, event `{name, payload}` | envelope-level; `params` rejects unknown fields |
| core ↔ D service (`d_ipc`) | Windows `\\.\pipe\duyarga-d-ipc` (SDDL `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)`); Unix `{data_dir}/d_ipc.sock` (0600) | First line `auth` with 64-hex token from `{data_dir}/d_ipc_token` (re-read per connection, constant-time compare); then NDJSON `req`/`res`; pushes `events`, `status` | NDJSON line ≤ 256 KiB; `events` push ≤ 200 events + `lost_events`; methods `status`, `start_period`, `stop`, `set_config`, `ping` only (no delete/purge verbs) |
| `nm-host` ↔ core (`app_ipc`) | Windows `\\.\pipe\duyarga-app-ipc`; Unix `{data_dir}/app_ipc.sock` (0600) | First line `auth {v,type,token,browser,ext_id,ext_version}`; wrong token/boilerplate closes without reply; then `page_submit`/`ack` lines, core pushes `config` | Line ≤ 256 KiB; `collect = d.state=='enabled' && extension[browser].state=='enabled'` |
| Browser ↔ `nm-host` | Browser-managed native messaging stdio | 4-byte **little-endian** length + UTF-8 JSON; `hello`, `config`, `page_submit`, `ack` | Extension message ≤ 8 KiB (8192 accepted, 8193 rejected `MESSAGE_TOO_LARGE`); oversize frames drained up to 1 MiB, then framing error |
| Browser content script ↔ background | `chrome.runtime`/`browser.runtime` ports | Internal messages | Config handshake timeout 750 ms (fail-closed) |
| Swift NE → `d_capture_macos` | `~/Library/Group Containers/group.app.duyarga.desktop/duyarga-ne.sock` (`DUYARGA_NE_SOCKET` override) | NDJSON `flow_closed` records (`FlowRecord`) | 256-record pending buffer in the extension |
| `d_service` ↔ `duyarga-nm-host` | `{data_dir}/d_ipc_token` shared token file | same token file read per connection | token file permissions 0600 on Unix |

Token file lifecycle: the service creates/keeps `d_ipc_token` (64 hex, tmp+rename) if missing; readers re-read it on every connection so rotation takes effect. `app_ipc` is served by `d_client::nm_listener` in the core process (listener handle must be kept alive; wiring into `Engine::open` is a follow-up noted in the build reports).

## 12. Security boundaries

- **Consent gates.** `CONSENT_REQUIRED` before the privacy onboarding consent for anything that processes workspace data, network, AI, Git, approvals, D or app updates (`workspace.*`, `scan.*` read/run, `findings.*`, `fix.*`, `ai.*` except none, `reports.*`, `authorization.*`, `run.*`, `approvals.*`, `tests.*`, `packages.*`, `git.*`, `autoPlan.*`, `kb.checkNow`/`kb.updateNow`, all ten `d.*` commands, `appUpdate.*`). Allowed before consent: `app.info`, `app.bootstrap`, `consents.*`, `settings.*`, `kb.status`, `kb.history`, `scan.cancel`, `runtime.stopAll`. D additionally needs `d_activation` and `d_institution_statement`; browser extension enablement can require `extension_activation`.
- **Approvals.** Kinds present in `approvals.kind` CHECK and handlers: `fix_apply`, `test_fix_apply`, `test_generate_write` (legacy, replaced by `test_write`), `test_write`, `package_update`, `update_fix_apply`, `active_run` (older rows may carry `active_test_run`), `git_branch_create`, `git_commit`, `git_push`, `git_pr_create` (older `commit`/`push`/`pr_create` and `auto_plan_step` remain readable), `d_activate`, `d_extension_activate` (reserved, not produced by current commands). `content-addressed` by `payload_hash` = SHA-256 over canonical JSON; decisions are re-validated at execution; `client_request_id` makes prepare/decide idempotent; `confirmations` (`major_risk`, `test_expectation_change`, `major_ack`) are required where the UI must collect an explicit checkbox. The app update flow adds a single-use 64-hex `confirm_token` (stored hashed, 10-minute expiry) between `prepareInstall` and `install`.
- **SecretStore.** OS keyring via `keyring` 3.6.3: AI keys under service `app.duyarga.desktop` with account `ai:<provider>`, GitHub accounts `duyarga.github.token` and `duyarga.github.refresh`; tests use an in-memory store. Keys never appear in the database, logs, error envelope or IPC results (`ai.keyStatus` returns only `connected`, masked hint, labels). GitHub tokens are passed to git through a temporary askpass script + token file (deleted after; stale cleanup on start), never in argv or environment.
- **Redaction.** `core::engine::redact_ai_context` applies `RuleEngine::redact` + `report::redact` **before** a manifest is hashed, stored or sent; this covers fix solve/own-proposal windows, test generation excerpts, test-fix windows and package-fix windows; `fixes.files_json` preview diffs are redacted while `diff_json.edits` stay raw for byte-exact apply/revert. Reports mask secrets on every render path. Known residual: snapshots are raw file copies by design; a user-edited diff (`fix.prepareUserDiff`) stores the full find/replace text, so a secret in the file can remain raw in `diff_json` (documented, QA OBS-12-04); rows written before the S2-01 fix are not migrated.
- **Git hardening.** `forge/gitcli.rs` is the only git `Command`. Fixed `-c` arguments: `color.ui=false`, `core.pager=cat`, `credential.helper=`, `core.sshCommand=`, `http.https://github.com/.extraheader=`, `core.fsmonitor=false`, `core.editor=true`, `protocol.ext.allow=never`; `GIT_TERMINAL_PROMPT=0`, `LC_ALL=C`, no shell; `--no-textconv --no-ext-diff` for read commands; push uses a temporary empty `core.hooksPath`; `assert_safe_mutation_args` rejects force/delete/tags in production; branch names are validated; default and protected branches are blocked; only `github.com` HTTPS/SSH remotes are accepted. Known residual risks: `git add` still honors repo `filter.*.clean`, `commit` hooks still run (shown on the approval), repo-local `pushurl` is not validated.
- **Network allowlists and egress.** Each outbound path lives in one module with tests: `knowledge/feeds.rs` (OSV, KEV, EPSS hosts), `packages/registry.rs` (`api.nuget.org`, `registry.npmjs.org`, no auth, no redirects), `forge` (`api.github.com`, device-flow endpoints), `ai` providers and `ai/local.rs` (`127.0.0.1` only), `active` (user-authorized origins only; single DNS resolution pinned to an IP; GET/HEAD/OPTIONS without body; budget and rate tokens; stop token), `app/updater_bridge.rs` (Tauri updater; OS TLS via `native-tls`). The core crate has no HTTP client; tests assert the boundary (crate graph + source scan of `reqwest`, `Command`, ports).
- **WebView.** CSP `'self'`, minimal Tauri capabilities (`dialog`, `notification:default` added in P1; no `shell`/`fs`/`http`/`process`/`updater:*` JS permissions). Known open findings: S-04 (consent statement text constant verified client-side only), S-05 (Unix 0700/0600 permissions for data dir/db/backups), S-07 (CSP lacks `form-action`, allows `style-src 'unsafe-inline'`).
- **Module D.** Capture never records payloads, URLs or TLS contents; filters drop loopback, unspecified, self processes (duyarga, duyarga-runner, duyarga-nm-host, duyarga-d-service, app bundle ids) and zero-byte connects; the extension content script reads only attributes and `input.files[i].name/.type`, never values, file content, cookies or storage. Submission payloads are validated against a closed schema (`deny_unknown_fields`) in host and core; spool lines are re-validated on ingest; `collect=false` writes nothing. Windows service install uses a single UAC prompt; Linux unit runs as root (documented shortcut, `AmbientCapabilities` later); macOS requires the user to approve the system extension.
- **AI CLI and local endpoints.** `ai/cli.rs` is the only AI `Command`: fixed argv per allowlisted agent, prompt on stdin, neutral temp cwd, 120 s / 2 MiB kill limits, stderr discarded; `ai/local.rs` accepts only four fixed loopback base URLs and validates model ids. One active connection at a time (switching cleans the keyring).

## 13. Packaging architecture

- **Tauri shell.** `crates/app/tauri.conf.json`: version 0.1.0, CSP `'self'`, `bundle.active: true` with icons, `resources: ./bundle/runner/ → runner/`, `createUpdaterArtifacts: true`, plugins.updater endpoints `https://github.com/talhayksk/duyarga/releases/latest/download/latest.json`, `pubkey: "APP_UPDATE_PUBKEY"` (placeholder), `windows.installMode: "passive"`. Plugins registered: single-instance (first), dialog, notification, updater. The updater plugin uses `native-tls`/`system-proxy`/`zip` (not rustls, to avoid a CryptoProvider clash with `crates/active`'s `aws_lc_rs`).
- **Updater bridge.** `TauriUpdaterTransport` implements `core::UpdateTransport`: `fetch_latest` does a single GET of `latest.json` (existence check; semver comparison stays in the core), `download_and_verify` downloads and checks the minisign signature, `install` triggers the plugin installer on a background thread after 500 ms so the core can persist `state = installing` and emit `evt.appUpdate`. `main.rs` injects the transport with `Engine::open_with_update_runtime` and runs an hourly `appUpdate.check` thread. Before download, `install` stops an enabled D service and closes the period with `stop_reason = upgrade`, `records_action = kept`. On next launch, an interrupted `installing` state is reset to `idle` and D is restarted once if it was stopped by the upgrade.
- **Windows NSIS.** `tauri.windows.conf.json`: targets `nsis`, `installMode: currentUser`, Turkish/English languages, `lzma`, hooks `bundle/windows/installer-hooks.nsh` (`PREINSTALL` taskkill; `POSTINSTALL` warns if `runner\runner.js` missing; `PREUNINSTALL` taskkill + `duyarga-d-service.exe uninstall` in `$INSTDIR` best effort; never blocks). Install location `%LOCALAPPDATA%\Duyarga`. Uninstall data choice uses the Tauri template's built-in checkbox ("Uygulama verilerini sil", unchecked by default; `/UPDATE` and silent uninstall never delete). `scripts/package-windows.ps1` builds UI → tests → runner stage (runner.js, package.json, src, Playwright 1.66.1 ships in `vendor/playwright`, Chromium headless shell in `vendor/ms-playwright`) → NSIS → `dist-release/` + `SHA256SUMS.txt`. Optional Authenticode signing when `WINDOWS_CERTIFICATE` and password are set.
- **macOS.** `tauri.macos.conf.json` (`app`/`dmg`, minimum system 14.0, hardened runtime, entitlements, Info.plist) plus `bundle/macos/scripts/package-macos.sh`: builds UI and runner, builds `duyarga-d-service`/`duyarga-nm-host`, `tauri build --bundles app --no-sign`, places runner in `Contents/MacOS/runner`, helpers in `Contents/MacOS`, the Swift NE in `Contents/Library/SystemExtensions/`, signs inside-out, notarizes and staples `.app`/DMG/optional pkg, emits `.app.tar.gz` + `.sig`. Uninstall script keeps data by default.
- **Linux.** `tauri.linux.conf.json` (`deb`/`rpm`; packages `/usr/bin/duyarga-d-service`, `/usr/bin/duyarga-nm-host`, `/usr/bin/runner`; recommends `nodejs`); `package-linux.sh` builds release helpers and bundles, collects `.sig`, documents GPG signing. `postinst` only runs `systemctl daemon-reload`; the systemd unit (`duyarga-d-service.service`, `User=root`, `run --data-dir <abs>`) is written by the Rust installer only when the user enables D. `prerm`/`%preun` uninstall the service, keep data; `apt purge` deletes data only with `DUYARGA_PURGE_DATA=1`. The eBPF object is not produced or packaged yet.
- **Release workflow.** `.github/workflows/release.yml` (tags `v*` and `workflow_dispatch` with `dry_run` default true; `environment: release`): Windows job builds, audits, packages, produces `SHA256SUMS`, uploads artifacts; release job (dry_run false) creates `latest.json` only when `.sig` files exist and publishes with `gh release`. macOS/Linux jobs are commented out. Not yet run on GitHub.
- **Update manifest.** `latest.json` with per-platform `{signature, url}` (`windows-x86_64`; for future platforms `darwin-aarch64`/`darwin-x86_64` pointing at the `.app.tar.gz`, and separate `linux-x86_64-deb`/`linux-x86_64-rpm` entries). `bundle/UPDATE.md` documents keys, secrets and rollback; its manifest example uses `windows-x86_64`, `darwin-aarch64`/`darwin-x86_64` pointing at `.app.tar.gz`, and separate `linux-x86_64-deb`/`linux-x86_64-rpm` keys.

## 14. Schema migrations

| Migration | Schema | Content |
| --- | --- | --- |
| `0001_core_onboarding.sql` | 1 | workspaces, sessions, consents, settings, schema metadata |
| `0002_module_a_scan.sql` | 2 | scans, findings, finding_decisions, rule packs, KB snapshots |
| `0003_kb_update_runs.sql` | 3 | `kb_snapshots`, `rule_packs` updates, `update_runs` |
| `0004_decisions_ai_fixes.sql` | 4 | `ai_calls`, `fixes`, `approvals`, `snapshots`, decision history |
| `0005_reports.sql` | 5 | exported `reports` |
| `0006_ai_local_connections.sql` | 6 | single-row `ai_connections` for byok/cli/local, keyring references |
| `0007_active_testing.sql` | 7 | `authorizations` (single row per workspace), `active_runs`, `active_test_requests`, `active_test_evidence`, `active_run` approval kind |
| `0008_test_runs.sql` | 8 | `test_runs`, `test_results` (TRX/Vitest details, screenshot path) |
| `0009_generated_tests_and_fixes.sql` | 9 | `generated_tests`, `ai_calls.purpose += generate_tests`, `test_write` kind, fix rerun columns |
| `0010_e2e_runs.sql` | 10 | `test_runs.framework += angular_e2e` |
| `0011_packages_updates.sql` | 11 | `package_inventories`, `inventory_items`, `package_advisories`, `update_plans`, `update_plan_items`, `updates`, `update_fix` purpose / `update_fix_apply` kind |
| `0012_git_ci_autoplan.sql` | 12 | `git_actions`, `auto_plans`, `auto_plan_steps`, `pr_records`, `ci_polls`, `git_*` approval kinds |
| `0013_d_monitoring.sql` | 13 | `d_service_state`, `d_monitoring_periods`, `d_events`, `d_extension_events`, `d_extension_installations` (+ indexes) |
| `0014_app_update.sql` | 14 | `app_update_state` (single row) |

Migrations run forward with a pre-migration backup under `backups/` (two newest kept); `foreign_keys_off` + `foreign_key_check` is used when a table with CHECK constraints is rebuilt (approvals in 0007/0009/0011/0012, `test_runs` in 0010). On startup, interrupted rows are recovered: `test_runs.running → crashed (APP_RESTARTED)`, in-flight fixes/updates/approvals are marked per module, D periods are closed as crash, `app_update_state.installing → idle` (and `downloading → failed`).

## 15. Capacity and limits

| Area | Limit |
| --- | --- |
| `d_events` queue | 50,000 events in memory; overflow drops the oldest and increments a saturating `lost_events` counter (persisted across restarts) |
| D batch write | 200 events or 500 ms; one transaction per batch; retention cleanup hourly plus on open |
| D retention | default 30 days / 1,000,000 events (settings range: 1..=3650 days, 1..=100,000,000 events, pushed to the service via `set_config`) |
| D event push | `events` message ≤ 200 events (newest kept, remainder counted as dropped); `status` push on state change |
| D IPC / app IPC line | ≤ 256 KiB NDJSON; larger lines close the connection |
| Native messaging | message ≤ 8 KiB; oversize frame drained up to 1 MiB; spool ≤ 10,000 lines × 8 KiB; pending NE buffer 256 records |
| D DNS map | Windows/Unix default TTL 300 s (10..=86400 clamp); Linux `(pid, ip)` TTL 60 s, 4096 entries |
| D period-row deferral | events wait up to 2 s or 10,000 events for the period row, then write with `period_id = NULL` |
| Scan secret files | files > 256 KiB are skipped for secret scanning (counted in summary) |
| Non-secret rule inputs | 512-character line/regex bound in the rule engine |
| Fix own-edit editor | file ≤ 256 KiB (`FIX_FILE_TOO_LARGE` otherwise) |
| AI manifests | bounded per-purpose (for example ≤ 64 KiB file windows, ≤ 120-line windows, ≤ 20 failing tests); CLI timeout 120 s, 2 MiB output cap |
| AI test generation | ≤ 10 files, ≤ 128 KiB per file; Angular e2e 1..=20 flows (name ≤ 80, steps ≤ 2000) |
| Active test run | budget 1..=1000 (default 200), rate 1..=20 rps (default 5), redirects ≤ 3, cancel token |
| Test runs | `dotnet test` timeout 600 s; sidecar JSON-RPC limits; screenshot ≤ 5 MiB returned as data URL |
| Package update | per-plan items from inventory; snapshots not pruned; npm transitive lock entries are not edited directly (`failed`) |
| Pagination | `limit` default 50, clamped 1..=200 for list commands; `d.events.list` default/limit 1..=200 |
| App update | `confirm_token` single use, 10-minute expiry; manifest fetched only by `check` |
| Git | at most the explicitly approved files; no force/delete/tags; PR body = user description + optional report markdown |

## 16. Test strategy

- **Contract tests** (`crates/contract/tests`): error-code catalogue completeness/uniqueness (118), round-trip of every DTO and enum wire value, `deny_unknown_fields` on params, event names/payloads, D/app/native-messaging wire shapes. Regenerating types (`cargo test -p duyarga-contract`) must be deterministic (same file hashes across runs).
- **Store tests**: schema assertions, migration upgrade paths (each migration from the previous schema), CHECK/UNIQUE/FK constraints, repository behaviour, recovery on open.
- **Core tests** with injected boundaries (clock, transports, runners, platforms, secret store): e2e command flows (`e2e.rs`, `d_module.rs`, `update_cmd.rs`, `git_flow.rs`, `auto_plan.rs`, `generation.rs`, `test_fix`, `packages`, `active_test`, `kb_update`), plus security regression suites (`sec_hotfix.rs`, `git_hardening.rs` uses a real temporary git repository).
- **Invariant scans** (`e2e.rs::kb_status_and_offline_guarantee`): crate dependency graph (forbidden network crates outside allowlisted modules), `Command`/`Command::new` allowlist, no `TcpListener`/`UdpSocket`/`bind(`/`localhost`/`127.0.0.1` literals in core/scan/D crates, `unsafe` allowlist and `forbid/deny(unsafe_code)`, single `INSERT INTO d_events` site, capability file allowlist.
- **Platform tests runnable on Windows**: pure logic of `d_capture_linux` (46 tests), `d_capture_macos` (30), `d_capture_win` parse (12), `d_agent` (42), `d_service` run loop with real SQLite and a real named pipe (35), `d_client` installers with fake command runners (83), `nm-host` (36), real Windows named-pipe end-to-end app_ipc test. OS-specific paths (ETW session, eBPF load, Swift NE, SCM start, systemd/launchd) are compile-checked or not runnable on the build machine and are listed as ⚠.
- **Node suites**: `packages/runner` (`node --test`, 15 tests, stub Angular/Playwright CLIs); `packages/extension` (55 tests with jsdom and `vm`, privacy getter traps, protocol parity against Rust source).
- **UI tests**: Vitest + jsdom (107 files, 882 tests): screen flows, cross-layer fixtures (`fixtures/qa-contract/fe-r*-requests.json`, `r*-cross-layer.test.tsx`), narrow/320 px static CSS checks, a11y checks, token consistency (`tokens.test.ts`), mock transport matching real shapes.
- **QA rounds**: independent tests plus real WebView2 GUI runs via CDP (`qa-gui-*` artifacts), real `dotnet test` and stub Angular/Playwright runs. Test suites versioned with the code; QA-owned tests are separate files (`qa_r*`).

## 17. Known limits and residual risks (⚠)

- Only Windows 11 x64 has been built and run. macOS NE (Swift compile, entitlements, notarization, system extension approval), Linux eBPF (loader, object compilation, BTF, systemd) and both package scripts are unverified beyond syntax/static checks.
- Real ETW capture, SCM service start (`sc create`/`sc start`), UAC prompt flows, pipe ACL across accounts, and a real `duyarga-d-service run --foreground` smoke have not been run.
- Real browsers, real native-messaging registration (HKCU writes are tested with a fake registry), and a real `duyarga-nm-host` run against the core are unverified; the core `app_ipc` listener and the push-subscription loop for D events are written but not wired into `Engine::open` yet.
- Real AI providers, OS keyring, real GitHub API/device flow/push (PAT smoke), real package registry calls and a real signed app update have not been run.
- Fixed known issues left open: S-04, S-05, S-07; git `filter.*.clean` on `add`, commit hooks, repo-local `pushurl`; raw snapshots and user-edited `diff_json`; old rows written before redaction have no migration; raw secrets could exist in pre-fix database rows; `cargo audit` 5 allowed warnings (chrono, zbus_names, zvariant, zvariant_derive, field-offset).
- D's UI screens and Settings → Monitoring, and the app-update UI, are not connected yet; `ReportGroup` is only produced for `findings_decisions` and `active_test` sections (package/Git/D sections remain flat), and HTML group anchor ids can repeat across sections when the same family appears in both.
- The generator pipeline: `packages/extension` zips, AMO/CWS publishing, an Apple/Windows/Linux signing setup, and a real rule channel remain release tasks.
