# Architecture notes

Short ADR-style record of the decisions that shape Duyarga. Each entry states the decision, the context, the alternatives that were rejected and the consequences. The planned sections are described here, but the project is at an early stage, and the planned modules are not built yet.

## 1. Native desktop app: Rust core + Tauri 2 + React 19/TypeScript, single process, no listening ports

**Context.** Duyarga is one application with four modules: security review, tests, Git/CI and egress monitoring. It needs access to the local file system, later to OS network hooks (ETW, Network Extension, eBPF), and it needs an accessible UI for many screens and tables. All work should run on the user's machine without a local server.

**Decision.** A Tauri 2 desktop shell (WebView2 on Windows, WKWebView on macOS, WebKitGTK on Linux) hosts a Rust core in the same process as the React 19 + TypeScript UI (Vite, React Aria Components, TanStack Query, Zustand, CSS Modules). The UI reaches the core only through one Tauri command, `ipc`, carrying a JSON request/response envelope, and receives events through the Tauri event `duyarga://event`. No component opens a listening TCP/UDP port.

**Alternatives.** Electron (100+ MB, Chromium + Node attack surface); egui/gpui (accessible forms and tables would need a lot of custom work); Flutter (extra bridge layer); a local HTTP server for the UI (adds a port, a session token, CORS and firewall prompts).

**Consequences.** One process, a small binary, and no port to attack; the IPC boundary is the only entry to the core and the capability file grants the WebView no file-system, shell or HTTP permissions, with a `'self'` CSP. The cost is a dependency on the platform WebView and its rendering differences; only the Windows build is verified so far.

## 2. Local-first data: SQLite in the OS app-data directory, OS credential store for future secrets, no backend

**Context.** Scan results, consent records and settings must work offline and stay on the user's device.

**Decision.** All persistent data lives in a SQLite database (`duyarga.db`, WAL mode, foreign keys on, secure delete, `busy_timeout`) under the OS app-data directory (`%APPDATA%\app.duyarga.desktop` on Windows), with forward migrations and a pre-migration backup. The knowledge base is a separate read-only SQLite file (`kb.db`). Secrets for later features (AI keys, GitHub tokens, extension tokens) are planned for the OS credential store (Windows Credential Manager, macOS Keychain, Linux Secret Service). There is no backend server.

**Alternatives.** A cloud backend (violates local-first and the privacy promise); JSON files (no foreign keys, indexes or transactions); DuckDB/LMDB (analytics/single-writer trade-offs); an encrypted file next to the data instead of the OS credential store (the key would sit next to the data).

**Consequences.** Scans work offline, the user owns the data, and deletion is a local operation. Disk encryption is left to the OS, and the trust boundary is the local user profile. Features that need the network later (knowledge-base updates, AI calls, GitHub) must be explicit, user-initiated and narrow in scope.

## 3. Approval-first and evidence rules

**Context.** Two product invariants: nothing changes without the user's consent, and "verified" may only be claimed on evidence.

**Decision.** Every future command that changes files, packages, git state or OS state is two-step: `*.prepare` computes a payload and an approval record with `payload_hash` (SHA-256 over canonical JSON); the user approves explicitly; execution goes through a single write gate with a snapshot and rollback. If the context changes before approval is decided, the approval is invalidated. Finding statuses are a fixed vocabulary enforced in the database schema: `open`, `untouched_user_decision`, `risk_accepted`, `fixed_unverified`, `verified`; `verified` requires evidence (for example a re-scan that no longer produces the finding). In 0.1.0 only read-only behaviour exists: workspace detection and passive scans change nothing and need no approval, while the privacy consent gate blocks workspace, scan and finding commands until the privacy consent is recorded. The approval plumbing itself arrives with tickets #06–#12.

**Alternatives.** Apply changes directly with undo; auto-fix and review afterwards; free-form status text.

**Consequences.** Slower flows and more states, but every change is auditable and revertible. Hash-bound approvals require storing approvals and computing canonical payloads; the fixed vocabulary keeps the UI, reports and database consistent.

## 4. Own tree-sitter rule engine and signed JSON rule packs instead of Semgrep/Opengrep

**Context.** The first language set is .NET/C# and Angular/TypeScript. Every rule must carry a CWE, severity and deterministic fix guidance in our own schema, work offline, and be redistributable.

**Decision.** A rule engine built on tree-sitter (MIT) with the C# and TypeScript grammars. Code rules are tree-sitter queries (with one raw-file text-match rule for Razor markup); secret rules use regex with Shannon-entropy checks and masking, in the same JSON rule-pack format (`duyarga.rulepack/v1`, `class: code` or `secret`). Each installed rule pack is tracked with its version and SHA-256 and validated strictly; unknown predicates are rejected and rules that fail to compile are skipped and reported in the scan summary. Rule packs are planned to be Ed25519-signed when downloading arrives (#05). The seed ships 15 rules (7 code, 8 secret).

**Alternatives.** Semgrep CE or Opengrep as the engine with their rule sets: their rule licences (Semgrep Rules License v1.0; the archived opengrep-rules with research/testing terms) do not fit this product, and LGPL engines add a second runtime and obligations. gitleaks/TruffleHog rule sets: external rules do not map to our fix-guidance schema.

**Consequences.** Full control of the finding model, licences and offline behaviour; the cost is that rule coverage is written and tested by the project itself. Rule coverage grows incrementally (#03, #04) and the rule-pack signature verification is not implemented yet.

## 5. Knowledge base from OSV (NuGet + npm) + CISA KEV + FIRST EPSS, with an offline seed

**Context.** Dependency findings must work offline and contain package, version, advisory id, severity and exploitation signals.

**Decision.** A read-only SQLite knowledge base (`kb.db`) is produced by `crates/kbgen` from an OSV subset (NuGet and npm, which includes GHSA records), CISA KEV and FIRST EPSS. A small seed is embedded in the binary and copied into the app-data directory on first open; each scan records the knowledge-base version (`2026.12.21`) and rule-pack versions. Unknown KEV or EPSS values stay `NULL` and are shown as unknown ("bilinmiyor"), never as a fake `false` or `0`. The product knowledge base does not use the NVD API or RustSec (RustSec is used only to audit this repository's own Rust dependencies).

**Alternatives.** Querying NVD or OSV live on every scan (breaks offline and hits rate limits); GitHub Advisory API alone (less coverage for NuGet/npm than OSV); RustSec in the product (a Rust ecosystem, not the target projects).

**Consequences.** Deterministic, offline and reproducible scans. Freshness depends on the update pipeline, which is not built yet (#05), and the current seed is deliberately small: 2 advisories, 1 EPSS score, no KEV data. The data licences require attribution (OSV/GHSA CC-BY-4.0, FIRST EPSS).

## 6. Node/Playwright sidecar for Angular tests (planned, not built)

**Context.** The tests module (#13–#17) has to run Angular unit tests and Playwright end-to-end tests; .NET tests run with `dotnet test`.

**Decision.** Angular unit tests (Angular's Vitest-based unit-test builder with a JSON reporter) and Playwright e2e tests run in a short-lived Node 22 sidecar that the core launches and talks to over stdio using JSON-RPC 2.0 (NDJSON). Chromium is bundled for offline e2e runs. .NET tests run directly from the core with `dotnet test` and the TRX logger; Karma is not supported and reports a clear message.

**Alternatives.** Unofficial Rust Playwright wrappers; running the system's installed Chrome; Karma with a custom reporter (would require changing the project's configuration).

**Consequences.** No listening port and no project file writes by the sidecar, but the distribution gains a Node runtime and a browser binary. The sidecar protocol is not implemented in 0.1.0.

## 7. Egress monitoring: OS-native capture behind two explicit consents (planned, not built)

**Context.** Module D (#24–#28) should report which local application sent how many bytes to which destination, without breaking TLS and without acting as a DLP blocker.

**Decision.** A separate privileged background service, installed only after two explicit consent records and disabled by default: Windows uses a user-mode ETW service (Kernel-Network + DNS-Client providers, no kernel driver); macOS uses a Network Extension content filter in a Swift system extension; Linux uses eBPF (`aya`). A browser extension (Chrome, Edge, Firefox; MV3) adds web-submission metadata (field types, file name and MIME type — never field values or page content) over native messaging. The UI can always stop monitoring in one action; nothing leaves the device. The service does not intercept TLS, decrypt content or block connections.

**Alternatives.** Windows WFP callout kernel driver or packet capture (signing cost; cannot reliably attribute bytes to a process); macOS Endpoint Security (no byte counts); a loopback WebSocket between extension and app (adds a listening port and a stored token).

**Consequences.** Platform-specific code in three languages, admin/sudo consent at install time, and a strict off-by-default UX. Capability is intentionally limited: destinations and byte counts, not content, unless the extension supplies metadata. No D code exists in 0.1.0.

## 8. Limits and non-goals

**Context.** Stating what the product will not do is part of its trust model.

**Decision.** Duyarga will not intercept TLS, will not block or cut connections, will not run a cloud backend or collect telemetry (telemetry is off by default and no sender exists), will not change project files, packages, git or OS state without an explicit approval bound to what the user saw, and will not require AI for detection, scanning or running existing tests. "Verified" is only claimed with evidence. No kernel driver is planned for Windows monitoring. The current limits: one local user profile, no disk encryption beyond the OS, no Windows code signing, installers or updater yet, and Windows-only verification.

**Alternatives.** A full DLP agent (blocking and decryption, with legal and trust costs); auto-remediation without prompts (faster but contradicts the approval rule).

**Consequences.** A clear and honest capability boundary; some features are weaker by design (for example egress monitoring sees destinations and byte counts, not content). Users must understand the limits, so the UI states them ("bilinmiyor", "desteklenmiyor", "İçerik görünmüyor").
