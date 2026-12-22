# Changelog

All notable changes to Duyarga are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-22

First public increment: privacy onboarding, workspace detection and a passive, offline security scan for .NET/C# and Angular/TypeScript projects. Only backlog tickets #01 and #02 are implemented; see Notes.

### Added

- Duyarga desktop application: a single local process combining the Rust core and the React/TypeScript UI in a Tauri 2 shell. No component listens on a network port, and the core crate graph contains no HTTP client.
- Privacy onboarding: a four-block privacy statement (`privacy.v1`, version `1.0`) with "Kabul ediyorum ve başla" and "Kabul etmiyorum, çık". Accepting records the consent (statement id/version, SHA-256 of the text, subject label `yerel kullanıcı`, UTC timestamp). Nothing is processed before the consent is recorded; the screen is not shown again on later launches and the statement plus consent record can be re-read under Settings → Privacy. Telemetry is off by default and no usage data is sent.
- Workspace selection and read-only project detection: OS folder picker with a labelled path field as fallback; detection of .NET/C#, Angular/TypeScript, both or unsupported projects with file counts and notes (for example unsupported files such as Python); module cards for security (A), tests (B), Git/CI (C) and egress monitoring (D), with only module A usable in this version.
- Passive security scan that needs no AI key and no internet connection and never runs project code. It finds three classes of findings on the scanned workspace: code findings from 7 tree-sitter/pattern rules for C# and TypeScript (with CWE identifiers and deterministic fix guidance), embedded secrets from 8 secret rules (values masked before storage or display), and vulnerable dependencies matched against a bundled seed knowledge base (2 advisories: NuGet `Newtonsoft.Json`, npm `lodash`; 1 EPSS score; no CISA KEV data, unknown KEV/EPSS shown as "bilinmiyor").
- Scan progress with six steps and cancellation ("İptal et", the top-bar "Durdur" button and `Ctrl+Shift+X`/`Cmd+Shift+X`); a cancelled scan saves no partial findings. A scan crashed by an earlier process is recovered as interrupted without results.
- Scan summary: completion status, files scanned, duration, findings by severity and by class, scan scope including skipped and unsupported files, and the versions used (knowledge base `2026.12.21`, rule packs `dotnet_csharp` and `angular_ts` `2026.12.1`).
- Read-only finding report: full-text search, filters by severity, class and file/package, sorting (severity high-to-low by default, severity low-to-high, file A–Z), five status counter chips, and a detail drawer (what, where with masked snippet, why, evidence, how to fix, decision history) that returns focus to the card on `Esc`.
- Fixed finding status vocabulary: `open`, `untouched_user_decision`, `risk_accepted`, `fixed_unverified`, `verified`; every finding in this version starts as `open` ("Açık").
- IPC contract `contract_version: 1`: 22 commands, 23 error codes and 3 events, documented in `docs/ipc-contract.md`, with 71 TypeScript wire types generated from the Rust contract crate.
- Documentation: `README.md`, `docs/usage.md` (usage guide), `docs/ipc-contract.md`, `docs/architecture.md`; MIT `LICENSE`.

### Changed

- UI package version aligned to `0.1.0` to match the Rust workspace and Tauri application version.
- Build configuration is portable: machine-specific MSVC include/library/compiler paths were removed from `.cargo/config.toml`. `scripts/cargo-msvc.cmd` loads the Visual Studio Build Tools environment (located with `vswhere`, with fixed-path fallbacks) and runs `cargo +stable-x86_64-pc-windows-msvc`.

### Fixed

- Bundled SQLite upgraded from 3.53.x to 3.55.0 (`rusqlite` 0.44 / `libsqlite3-sys` 0.41), addressing CVE-2026-119375 / RUSTSEC-2026-0459 (stale memory returned through a crafted database/WAL pair).
- Secret masking now fully masks values shorter than 16 characters instead of showing most of a 9–15 character value.
- Git remote URLs read from `.git/config` have embedded credentials (userinfo) stripped before they are stored or returned; provider and repository path are preserved.

### Security

- All SQL uses bound parameters; the tree-sitter regex engine has a size limit and rule-pack patterns are capped at 512 characters; symlinks/junctions are skipped during workspace walks; raw secret values are not written to the database, WAL, events, IPC responses or the UI.
- WebView CSP restricts content to the local app (`script-src 'self'`, `object-src 'none'`, `frame-ancestors 'none'`; local Tauri IPC origins only), and Tauri capabilities grant only core defaults, window close, `dialog:default` and `dialog:allow-open`.
- No real secret is committed to the repository; test fixtures use clearly fake values.

### Notes

- Early work in progress: only tickets #01 and #02 of the plan are implemented. Finding decisions, AI integration and fixes, authorized active testing, the tests module, package updates, Git/GitHub integration, egress monitoring, the browser extension, evidence report export, installers, the updater and CI are not built yet.
- Rule coverage is limited to 7 code rules and 8 secret rules; the seed knowledge base holds 2 advisories and 0 KEV entries; running a scan again in the same session appends duplicate findings (de-duplication is not implemented yet).
- Only Windows 10/11 x64 has been built and verified; macOS and Linux are untested. The user interface is Turkish only.
- No installers, signed binaries, git tag or GitHub Release are published for 0.1.0 yet. Packaging, signing (Windows Authenticode, Apple Developer ID/notarization, Linux package signing) and release publishing are deferred until all planned features are built. The `v0.1.0` link below resolves once the release is published.

[Unreleased]: https://github.com/talhayksk/duyarga/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/talhayksk/duyarga/releases/tag/v0.1.0
