# UI ↔ core IPC contract

Version 0.1.0, `contract_version: 1`, database schema 14. **As of 2026-12-30** the core dispatches **105 commands** defined in `crates/core/src/engine.rs`, can return **118 error codes** (`crates/contract/src/error.rs`, `ErrorCode::ALL`) and emits **20 events** (`crates/contract/src/event.rs`). Counts can move while parallel work is in progress; the source files are authoritative.

The single owner of every wire type is the Rust crate `crates/contract`; the TypeScript types the UI imports are generated from it (see [Generated types](#generated-types)). Field names are `snake_case` on the wire. Parameter structs reject unknown fields (`INVALID_PARAMS`, `details.field = "params"` or the field name where noted); absent optional fields are omitted.

## Transport

When the UI runs inside the Tauri 2 shell (`crates/app`):

| Direction | How | Shape |
| --- | --- | --- |
| UI → core | Tauri command `ipc`: `invoke('ipc', { request })` | `request` is an envelope object `{id, method, params}` or the same envelope as a JSON string |
| core → UI (reply) | resolved value of the `ipc` command | `{id, result}` or `{id, error: {code, message, details}}`; protocol errors are resolved as an error envelope, not rejected |
| core → UI (events) | Tauri event `duyarga://event` | `{name, payload}` where `name` is one of the 20 `evt.*` names below (Tauri 2 event names cannot contain dots, so the `evt.*` name travels inside the payload) |

The `ipc` command runs the core on a worker thread, so `scan.cancel`, `tests.cancel`, `run.stop` and `runtime.stopAll` can be invoked while the corresponding work is still running. Long-running operations (active runs, test runs, package updates) report progress through events and store their final state; the UI refetches by query invalidation.

In the browser preview and tests, `MockTransport` answers the same methods with the same shapes; no Tauri runtime is involved.

## Envelope

```json
// request
{ "id": "<uuid>", "method": "<area>.<action>", "params": { } }

// success
{ "id": "<uuid>", "result": { } }

// error
{ "id": "<uuid>", "error": { "code": "INVALID_PARAMS", "message": "…", "details": { "field": "path" } } }
```

- `id` is echoed in every reply. A request that cannot be parsed returns `id: ""` with `INVALID_REQUEST`.
- `method` is `<area>.<action>` (for example `findings.list`). Unknown methods return `UNKNOWN_METHOD` with `details.method`.
- `params` is a JSON object. For commands without parameters it may be `{}`, `null` or omitted. A non-object value other than `null` is `INVALID_PARAMS` with `details.field = "params"`.
- `error.code` is a stable `SCREAMING_SNAKE_CASE` value from the list below. `error.message` is an English diagnostic for developers and is never shown to users; the UI derives its Turkish message from `code` and `details`. `error.details` is omitted when absent.
- Some "results" carry business outcomes instead of errors: `appUpdate.check` returns `{status: "offline" | "error", error_code}` rather than a failure envelope for network/parse problems.

## Consent gate

Before a privacy onboarding consent exists (no active `privacy_onboarding` record), every command that processes workspace data, network, AI, Git, approvals, tests, packages, D or app updates fails with `CONSENT_REQUIRED` (`details.consent_kind = "privacy_onboarding"`) and touches nothing. That includes: `workspace.*`, `scan.start|get|summary|list`, `findings.*`, `ai.*`, `fix.*`, `reports.*`, `authorization.*`, `run.*`, `approvals.*`, `tests.*`, `packages.*`, `git.*`, `autoPlan.*`, `kb.checkNow`, `kb.updateNow`, all ten `d.*` commands (including `d.status`), and `appUpdate.*`.

Allowed before consent (they do not process workspace data or only read system state / undo work): `app.info`, `app.bootstrap`, `consents.*`, `settings.*`, `kb.status`, `kb.history`, `scan.cancel`, `runtime.stopAll`.

Additional gates: D activation requires the two consent records `d_activation` and `d_institution_statement` referenced in `d.prepareActivate` (plus the approval); active testing requires a current `authorization.save` record; enabling a browser extension may pass `extension_activation` as `consent_id`.

## Commands (105)

In the tables below, "Gate" is per section unless stated. Params lists main fields; optional fields are marked `?`. Complete shapes live in `crates/contract/src/{commands,d_cmd}.rs`.

### app, consents, workspace (no gate; workspace has gate)

| Method | Params | Result (main fields) | Gate | Notes |
| --- | --- | --- | --- | --- |
| `app.info` | — | `app_version`, `contract_version` (1), `db_schema` (14), `platform` (`windows`/`macos`/`linux`) | no | |
| `app.bootstrap` | — | `app` (AppInfo), `consent_required`, `privacy_consent` (`Consent` \| null), `active_workspace` (`Workspace` \| null), `kb` (`KbStatus`), `ai` `{connected, provider}`, `d` `{state, available, reason_code}`, `privacy_text_id` (`privacy.v1`), `privacy_text_version` (`1.0`) | no | Single startup call. `d` (`DSummary`): `state` is read from `d_service_state` (`disabled` when no row exists; the open-time recovery runs first); `available` is platform support — `true` on Windows, macOS and Linux (no OS probe at startup: kernel/permission limits are reported by `d.status.supported` and at activation); `reason_code` is the constant `device_level_disabled_by_default`. |
| `consents.list` | — | `items: Consent[]` | no | `Consent`: `id`, `kind`, `text_id`, `text_version`, `text_sha256`, `subject_label`, `granted`, `granted_at`, `revoked_at`. |
| `consents.grant` | `kind`, `text_id`, `text_version`, `text_sha256`, `subject_label` | `Consent` | no | `kind`: `privacy_onboarding` \| `d_activation` \| `d_institution_statement` \| `extension_activation`. `text_sha256` 64 hex (lower-cased); `subject_label` trimmed 1–200 chars. Idempotent for the same consent. |
| `consents.revoke` | `id` | `Consent` | no | Idempotent; unknown id → `CONSENT_NOT_FOUND`. Revoking privacy consent re-enables the gate. |
| `workspace.detect` | `path` | `WorkspaceDetection`: `path`, `name`, `kind`, `signals`, `dotnet`, `angular`, `counts`, `unsupported`, `notes`, `skipped`, `is_git_repo`, `git_remote_url`, `git_remote_provider`, `git_default_branch`, `modules`, `saved_workspace_id` | yes | Read-only. `kind`: `dotnet` \| `angular` \| `dotnet_angular` \| `unsupported`. `modules`: cards `a`, `b`, `c`, `d` (`ready` \| `unavailable` \| `not_connected` \| `device_level`). Credentials are stripped from `git_remote_url`. |
| `workspace.choose` | `path` | `workspace`, `detection` | yes | Stores/updates and activates the workspace. |
| `workspace.setActive` | `id` | `Workspace` | yes | Unknown id → `WORKSPACE_NOT_FOUND`. |
| `workspace.getActive` | — | `workspace` (\| null) | yes | |

### settings, kb (settings no gate; kb.status/history no gate, network updates gate)

| Method | Params | Result (main fields) | Gate | Notes |
| --- | --- | --- | --- | --- |
| `settings.get` | `keys?` (string[]) | `values` (object) | no | Known keys merged with defaults; `internal.*` never returned or settable; unknown key → `SETTING_UNKNOWN`. Keys: `auto_update_kb` (true), `auto_update_rules` (true), `system_notifications_enabled` (false), `telemetry_enabled` (false), `active_test_default_budget` (200), `active_test_default_rate` (5), `active_test_max_budget` (1000), `active_test_max_rate` (20), `d_retention_days` (30), `d_retention_max_events` (1000000), `update_channel` (`stable`), `auto_select_enabled` (false). |
| `settings.set` | `key`, `value` | `key`, `value`, `updated_at` | no | Wrong type/range → `INVALID_PARAMS` with `{field: "value", key, expected}`. Changing D retention pushes `set_config` to a running D service. |
| `settings.setMany` | `values` (object) | `keys`, `updated_at` | no | Validates all keys before writing. |
| `kb.status` | — | `active_version`, `built_at`, `origin`, `signature_status`, `source_label`, `ecosystems`, `counts {advisories, kev, epss}`, `rule_packs[]`, `state`, `update_available`, `last_checked_at`, `last_success_at`, `last_error_code` | no | Seed: `2026.12.21`, `bundled_seed`, NuGet + npm, 2 advisories, 0 KEV, 1 EPSS; rule packs `dotnet_csharp` 2026.12.2 (14 rules) and `angular_ts` 2026.12.2 (5 rules), each with `pack_id`, `version`, `language`, `rule_count`, `sha256`, `signature_status`, `signer_key_id`, `state`, `installed_at`, `activated_at`. |
| `kb.checkNow` | — | `KbCheckResult` | yes | One-way check, applies nothing. `OFFLINE`/`KB_NETWORK`/`KB_HTTP_STATUS`/`KB_BAD_FORMAT`/`RULE_PACK_*`. |
| `kb.updateNow` | — | `KbUpdateResult` | yes | Downloads, validates, atomically swaps snapshot + rule packs; previous snapshot stays active on failure. No cancel. |
| `kb.history` | `limit?` | `items` (`update_runs`) | no | |

### scan and findings (all gate)

| Method | Params | Result (main fields) | Notes |
| --- | --- | --- | --- |
| `scan.start` | `kind?` (`passive` only), `session_id?`, `parents?` (must be empty) | `scan_id`, `session_id`, `status` | Runs synchronously on the worker; progress through events. `rescan`/non-empty `parents` → `INVALID_PARAMS`. One scan at a time (`SCAN_ALREADY_RUNNING`). |
| `scan.cancel` | `scan_id` | `scan_id`, `cancelled`, `status` | No gate. Cancelling a finished scan returns `cancelled: false`. |
| `scan.get` / `scan.summary` | `scan_id` | `ScanSummary` | Identical. |
| `scan.list` | `limit?`, `cursor?` | `items`, `next_cursor` | Newest first. |
| `findings.list` | `session_id`, `filter?` (`severity?`, `origin?`, `status?`, `file?`), `sort?` (`severity_rank:desc`), `limit?`, `cursor?` | `items: FindingListItem[]`, `next_cursor`, `total` | Unknown `sort` → `INVALID_PARAMS` (`details.field = "sort"`). |
| `findings.get` | `finding_id` | `FindingDetail` | List item plus `why`, `fingerprint`, `first_seen_at`, `last_seen_at`, `verified_at`, `fixed_at`, `first_scan_id`, `last_scan_id`, `created_at`, `updated_at`. |
| `findings.counts` | `session_id` | `total`, `by_status`, `by_severity`, `by_origin` | Every key always present with 0 where empty. |
| `findings.decide` | `finding_ids[]`, `option` (`leave` \| `accept_risk`), `note?`, `client_request_id?` | `items`, `finding_id` | `leave` → `untouched_user_decision`; `accept_risk` → `risk_accepted`; no file changes. "Kendi önerimi uygula" is a fix flow (`fix.getUserEditBase` …), not a decision option. `FINDING_NOT_DECIDABLE` for findings that cannot be decided. Records history with local user + time. |
| `findings.clearDecision` | `finding_id` | `FindingDetail` | Clears the current decision (finding returns to `open` unless fixed via a fix with evidence). |

`ScanSummary`: `scan_id`, `session_id`, `workspace_id`, `kind`, `trigger`, `status`, `started_at`, `finished_at`, `duration_ms`, `files_total`, `files_scanned`, `files_skipped[]`, `kb_snapshot_version`, `rule_pack_versions`, `findings_total`, `by_class`, `by_severity`, `unsupported_files`, `skipped_rules[]`, `secret_scan_skipped_files`, `error_code`, `error_message`.

`FindingListItem`: `finding_id`, `origin`, `title`, `description`, `cwe_id`, `cwe_title`, `severity`, `severity_source`, `confidence`, `location` (`{file,start_line,end_line,start_col?,end_col?}` or `{package,ecosystem,version}` or active `{url,host}`), `snippet_masked`, `status`, `status_note`, `rule_id`, `rule_pack_version`, `category`, `fix_guidance` (`summary`, `steps[]`, optional `safe_example`), `dependency`, `decision_history[]`.

### AI connection and AI calls (all gate)

| Method | Params | Result (main fields) | Notes |
| --- | --- | --- | --- |
| `ai.providers.list` | — | `providers: AiProviderInfo[]` | Five providers: `openai`, `anthropic`, `gemini`, `azure_openai`, `openai_compatible`. |
| `ai.discover` | — | `cli_agents: CliAgentInfo[]` (`id`, `display_name`, `found`, `binary_path?`), `local_endpoints: LocalEndpointInfo[]` (`id`, `display_name`, `base_url`, `models`) | PATH lookup for `opencode`, `claude`, `codex`, `gemini` (`.exe`→`.cmd`, `.ps1`/`.bat` rejected); probes four fixed loopback URLs (`127.0.0.1:11434/v1`, `:1234/v1`, `:8080/v1`, `:8000/v1`) `GET /models` (1.5 s, 64 KiB). |
| `ai.keyStatus` | — | `connected`, `provider?`, `connection_kind?` (`byok` \| `cli` \| `local`), `provider_label?`, `display_name?`, `model?`, `base_url?`, `masked_hint?`, `connected_at?`, `last_used_at?` | Never contains the raw key. Only one active connection. |
| `ai.keySet` | `provider`, `api_key`, `model`, `base_url?` | `AiKeyStatusResult` | Stores the key in the OS credential store; replaces any active connection (`AI_KEY_STORE_FAILED` on keyring failure). |
| `ai.keyRemove` | — | `{removed, connected}` | Removes the stored key / disconnects. |
| `ai.connectCli` | `agent_id` (`opencode` \| `claude` \| `codex` \| `gemini`) | `AiKeyStatusResult` | No key stored; `AI_CLI_NOT_FOUND` if not on PATH. |
| `ai.connectLocal` | `base_url` (one of the four fixed URLs), `model` | `AiKeyStatusResult` | `AI_LOCAL_UNAVAILABLE` / `AI_MODEL_NOT_FOUND`; model id validated (1–200 chars; `. _ - : / @` allowed). |
| `ai.decide` | `ai_call_id`, `decision` (`approve` \| `deny`) | `{status, …}` | Only an `approve` sends anything, byte-identical to the approved manifest; a call can be decided once (`AI_CALL_ALREADY_DECIDED`). |

### Fixes and reports (all gate)

| Method | Params | Result (main fields) | Notes |
| --- | --- | --- | --- |
| `fix.prepareAi` | `finding_id`, `mode` (`solve` \| `own_proposal`), `instruction?`, `client_request_id?` | `FixPrepareAiResult` (`fix_id?`, `ai_call_id`, manifest, `provider`, `connection_kind`, `provider_label`, `generated_test_id?`, ...) | Creates an `ai_calls` row with a redacted manifest; no transport yet. `AI_KEY_MISSING` when no connection. `FIX_NOT_APPLICABLE` when not applicable (for example active findings). |
| `fix.getUserEditBase` | `finding_id` | `UserEditBase {finding_id, file_path, content, sha256, byte_len}` | Full current file (≤ 262,144 bytes). `FIX_NO_FILE_LOCATION`, `FIX_FILE_UNREADABLE`, `FIX_UNSUPPORTED_FILE`, `FIX_FILE_TOO_LARGE`. |
| `fix.composeUserEdit` | `finding_id`, `base_sha256`, `edited_content`, `instruction?` | fix proposal | Read-only composition of a user-edited diff; unchanged base returns a validation error. |
| `fix.prepareUserDiff` | `finding_id`, `files: FixUserFileInput[]`, `instruction?` | `FixPrepareResult` | Offline own proposal (origin `user_edited`); guard blocks → `FIX_GUARD_BLOCKED`. |
| `fix.get` | `fix_id` | `FixDetail` (`id`, `finding_id`, `origin`, `state`, `files[]` with redacted preview diff, `root_cause?`, `test_result_id?`, `rerun_run_id?`, `rerun_outcome?`, `rerun_note?`, `update_id?`, `approval_id?`, `rescan_outcome?`) | |
| `fix.reject` | `fix_id` | `FixDetail` | Marks the proposal rejected; no file change. |
| `fix.prepareApply` | `fix_id`, `confirmations?`, `client_request_id?` | `{approval_id, approval, payload}` | Approval kind `fix_apply` (or `test_fix_apply` / `update_fix_apply` for those origins). |
| `fix.revert` | `fix_id` | `FixDetail` | Byte-identical restore; `FIX_REVERT_CONFLICT` if the file changed since. For update fixes, reverts only the fix. |

`approvals.decide` on a fix approval applies via the write gate, snapshots, re-scans, and emits `evt.fix.updated` with `rescan_outcome` (`verified` / `still_open` / `fixed_unverified`).

| Method | Params | Result (main fields) | Notes |
| --- | --- | --- | --- |
| `reports.preview` | `session_id` | `content: ReportContent` (sections with `items`, `tables`, `groups`), `formats[]` (`{format, supported, reason_code?}`) | `pdf` is `supported: false`. |
| `reports.export` | `session_id`, `format` (`html` \| `markdown` \| `pdf`), `target_path` (absolute), `overwrite?` | `report_id`, `session_id`, `format`, `file_name`, `target_path`, `bytes`, ... | Atomic write; existing target without `overwrite` → `REPORT_TARGET_EXISTS`; `pdf` → `REPORT_FORMAT_UNSUPPORTED`; invalid path → `REPORT_TARGET_INVALID`; failure → `REPORT_WRITE_FAILED`. |

### Authorized active testing (all gate)

| Method | Params | Result (main fields) | Notes |
| --- | --- | --- | --- |
| `authorization.save` | `targets[]` (`origin` + path prefix), `statement_version` (`duyarga-active-terms-v1`), `confirm_ownership`, `confirm_terms` | `Authorization` | One row per workspace; scope changes require new confirmations (`AUTHORIZATION_SCOPE_MISMATCH` when used against a different scope). |
| `authorization.get` | `workspace_id` | `{authorization \| null, statement_version}` | |
| `run.prepare` | `authorization_id`, `check_classes[]`, `budget_requests` (1..=1000), `rate_limit_per_sec` (1..=20), `protected_paths?`, `reflection_probes?`, `client_request_id?` | `approval_id`, `payload: ActiveRunApprovalPayload` | Class `auth_required_probe` needs `protected_paths`; `input_reflection_probe` needs `reflection_probes`. Kind `active_run`. |
| `run.get` | `run_id` | `ActiveRun` (`id`, `session_id`, `workspace_id`, `authorization_id`, `scope_hash`, `check_classes`, `budget_requests`, `rate_limit_per_sec`, `requests_sent`, `findings_count`, `status`, `stop_reason?`, `started_at`, `finished_at?`, `last_request_summary?`, ...) | `ACTIVE_RUN_NOT_FOUND`. |
| `run.list` | `session_id` | `items: ActiveRun[]` | |
| `run.stop` | `run_id` | `ActiveRun` | No approval; idempotent; `ACTIVE_STOPPED` where applicable. `runtime.stopAll` also stops active runs. |

Approving via `approvals.decide` returns `active_run_id` and runs the scope-limited client: origin + path prefix, methods `GET`/`HEAD`/`OPTIONS` without body, single DNS resolution pinned to an IP, manual redirects ≤ 3 checked against scope (out-of-scope → no request, stop reason `out_of_scope_redirect`), budget consumed per request including redirect hops and TLS probes, token-bucket rate limit, cancel token. Findings have origin `active`, location `{url, host}` and `ActiveEvidence`; the first status is `open`.

### Approvals and runtime (all gate except runtime.stopAll)

| Method | Params | Result (main fields) | Notes |
| --- | --- | --- | --- |
| `approvals.list` | `session_id`, `status?`, `limit?`, `cursor?` | `items: Approval[]`, `next_cursor`, `total` | |
| `approvals.get` | `approval_id` | `Approval` | |
| `approvals.decide` | `approval_id`, `decision` (`approve` \| `reject`), `confirmations?`, `client_request_id?` | `ApprovalsDecideResult`: `approval`, `active_run_id?`, `generated_test_id?`, `test_run_id?`, `git_action_id?`, `pr_id?`, `commit_sha?`, `pr_number?`, `pr_url?`, `plan_id?`, `step_id?`, `update_id?`, `d_status?` | Re-validates context; on change the approval is `invalidated` → `APPROVAL_CONTEXT_CHANGED`. Missing required confirmation → `APPROVAL_CONFIRMATION_REQUIRED`. Already decided → `APPROVAL_ALREADY_DECIDED`. |
| `approvals.cancel` | `approval_id` | `Approval` | Cancels a pending approval; no side effect runs. |
| `runtime.stopAll` | — | `cancelled_scan_ids[]`, `stopped_active_run_ids[]`, `cancelled_test_run_ids[]`, `d_stopped` | No gate. Top-bar "Durdur" / `Ctrl+Shift+X`. |

### Tests (all gate)

| Method | Params | Result (main fields) | Notes |
| --- | --- | --- | --- |
| `tests.discover` | `framework?` | `TestDiscoveryResult` (projects, `framework`, `runner`, `path`, `supported`, `reason` / `error_code`) | Detects .NET test projects, Angular unit (Vitest) and Playwright e2e projects. |
| `tests.run` | `framework` (`dotnet` \| `angular` \| `angular_e2e`), `target?`, `filter?` | `TestRunDetail` | No approval (runs the user's tests, changes no files). Background run; one run at a time (`TEST_RUN_ALREADY_RUNNING`). |
| `tests.cancel` | `run_id` | cancel result | No approval; idempotent; keeps completed results. |
| `tests.get` | `run_id` | `TestRunDetail` | `TEST_RUN_NOT_FOUND`. |
| `tests.results` | `run_id`, `filter?` (`outcome?`), `limit?`, `cursor?` | `items: TestResultItem[]`, `next_cursor` | |
| `tests.history` | `framework?`, `limit?` | `items: TestRun[]` | |
| `tests.screenshot` | `test_result_id` | `{test_result_id, mime: "image/png", data_url, bytes}` | Only the stored screenshot path under `<runs>/<run_id>/shots/` (no traversal); `TEST_SCREENSHOT_NOT_FOUND` / `TEST_SCREENSHOT_TOO_LARGE` (> 5 MiB). |
| `tests.generate.prepare` | `target` (`dotnet` \| `angular_e2e`), `selection` (`endpoints?`, `modules?`, `project?`, `test_env_url?`, `base_url?`, `flows?`), `client_request_id?` | `TestsGeneratePrepareResult` (E-13 manifest, `ai_call_id`, `provider`, `connection_kind`, `provider_label`) | Purpose `generate_tests`. `test_env_url` required when endpoints are listed (absolute http/https); `angular_e2e` needs `angular.json` and 1..=20 flows. |
| `tests.generate.prepareWrite` | `generated_test_id`, `client_request_id?` | `{approval_id, approval, payload: TestWriteApprovalPayload}` | Verifies target hashes (`TARGET_FILE_CHANGED`); kind `test_write`. |
| `tests.generate.get` | `generated_test_id` | `GeneratedTest` (`id`, `session_id`, `target`, `selection`, `files`, `state`, `approval_id?`, `snapshot_id?`, `run_id?`, `created_at`, `written_at?`) | |
| `tests.fix.prepareAi` | `test_result_id`, `client_request_id?` | `TestsFixPrepareAiResult` | Only failed .NET results (`FIX_NOT_APPLICABLE`: `test_not_failed` / `framework_not_supported`); purpose `test_fix`. |

Approving `test_write` writes the files through the write gate and starts a run (`trigger = generated_tests`, `test_run_id` in the result). Approving `test_fix_apply` applies the fix, reruns that single test (`trigger = fix_rerun`) and sets the fix outcome (`verified` only if it passed).

### Packages (all gate)

| Method | Params | Result (main fields) | Notes |
| --- | --- | --- | --- |
| `packages.inventory.refresh` | `session_id?` | `{inventory: PackageInventory}` (`id`, `session_id`, `status` `complete\|partial\|failed`, `items`, `advisories`, `sdk_guidance`, `dotnet_sdk`, `notes`) | Read-only; online uses the two official registries (one-way GET, no auth, no redirects), offline falls back to KB fixed versions or `unknown`. |
| `packages.inventory.latest` | `session_id?` | `{inventory: PackageInventory \| null}` | |
| `packages.inventory.get` | `inventory_id` | `{inventory: PackageInventory}` | `INVENTORY_NOT_FOUND`. |
| `packages.prepareUpdate` | `inventory_id`, `items: [{inventory_item_id, to_version}]`, `client_request_id?` | `PackagesPrepareUpdateResult` (`approval_id`, `approval`, `payload`, `plan`) | Kind `package_update`; major updates require `confirmations.major_ack`. |
| `packages.update.get` | `update_id` | `PackageUpdate` (state, plan, files, steps, build/test summary, guidance, timestamps) | `UPDATE_NOT_FOUND`. |
| `packages.update.revert` | `update_id` | `PackageUpdate` | No approval; verifies after-state (`UPDATE_REVERT_CONFLICT`); restores files and linked dependency findings to `open`. |
| `packages.fix.prepareAi` | `update_id`, `client_request_id?` | `UpdateFixPrepareAiResult` | Only `unverified` updates (`UPDATE_FIX_NOT_APPLICABLE`); purpose `update_fix`; approval kind `update_fix_apply`; `fix.revert` reverts only the fix. |

Update states include `approved`, `running`, `verified` (build OK, no failed, no skipped; or "build only" with no tests), `unverified`, `failed`, `reverted` (`UPDATE_INVALID_STATE` for wrong-state actions). Steps progress is `snapshot`, `edit`, `restore`, `build`, `test`.

### Git, CI and auto-select plan (all gate)

| Method | Params | Result (main fields) | Notes |
| --- | --- | --- | --- |
| `git.status` | `workspace_id?` | `GitStatus` (`is_repo`, `branch`, `default_branch`, `remote`, `changes[]`, `diff_summary`, `ahead/behind?`, `state`) | `NOT_A_GIT_REPO` only where a repo is required; URL sanitized (userinfo stripped); only `github.com` remotes are `kind = github`. |
| `git.auth.status` | — | `GitAuthStatus` | Connected/account/method, never the token. |
| `git.auth.startDeviceFlow` | — | device-flow start (`user_code`, `verification_uri`, `expires_in`, `interval`, ...) | `GITHUB_APP_NOT_CONFIGURED` without `DUYARGA_GITHUB_CLIENT_ID`; state is in-memory only. |
| `git.auth.pollDeviceFlow` | — | one poll result (`pending`/`slow_down`/`authorized`/`expired`/`denied`/`error`; respects `interval` and `slow_down`) | Token stored in the OS credential store only. |
| `git.auth.setPat` | `token` | `GitAuthStatus` | Validated with `GET /user` (`GITHUB_AUTH_FAILED`). |
| `git.auth.signOut` | — | `GitAuthStatus` | Clears stored tokens. |
| `git.prepareBranch` | `name`, `session_id?`, `workspace_id?`, `client_request_id?` | `GitPrepareResult` (`approval_id`, `approval`, payload, `blocked?`) | Kind `git_branch_create`; `GIT_BRANCH_INVALID`; protected/default branch → `GITHUB_PROTECTED_BRANCH`. |
| `git.prepareCommit` | `files[]`, `message`, `session_id?`, `workspace_id?`, `client_request_id?` | `GitPrepareResult` | Kind `git_commit`; only listed files are added. |
| `git.preparePush` | `session_id?`, `workspace_id?`, `client_request_id?` | `GitPrepareResult` | Kind `git_push`; explicit refspec; no force/delete/tags. |
| `git.preparePr` | `title`, `body`, `include_evidence`, `session_id?`, `workspace_id?`, `client_request_id?` | `GitPrepareResult` | Kind `git_pr_create`; optional evidence-report summary in the PR body. |
| `git.prs.list` | `workspace_id?` | `items: PullRequestRecord[]` | With last CI summary. |
| `git.pr.refreshCi` | `pr_id` | `CiSummary` (`status`: `pending` \| `passed` \| `failed` \| `unknown`, checks, failing check name/url/summary, error?) | On error keeps `last_ci_status` and previous checks, adds `last_ci_summary.error`. |
| `autoPlan.generate` | `session_id?`, `workspace_id?` | `AutoPlan` | `AUTO_SELECT_DISABLED` unless `auto_select_enabled`. Deterministic 5 steps: `branch_create`, `commit`, `push`, `pr_create`, `ci_watch`. |
| `autoPlan.get` | `plan_id` | `AutoPlan` | `AUTO_PLAN_NOT_FOUND`. |
| `autoPlan.editStep` | `plan_id`, `step_id`, edits | `AutoPlan` | Marks `params_edited`; step returns to `awaiting_approval`. |
| `autoPlan.prepareStep` | `plan_id`, `step_id`, `client_request_id?` | `AutoPlanPrepareStepResult` (`approval_id`, `approval`, `payload`) | Creates an approval with `subject_type = auto_plan_step`. |
| `autoPlan.retryStep` | `plan_id`, `step_id` | `AutoPlan` | Only for a `failed` step in a `stopped_failed` plan (`AUTO_PLAN_INVALID_STATE`). |
| `autoPlan.rejectAll` | `plan_id` | `AutoPlan` | Plan `rejected`; new plans only via `autoPlan.generate`. |
| `autoPlan.close` | `plan_id` | `AutoPlan` | Plan `closed`. |

Plan states: `awaiting_approval`, `running`, `completed` (`nothing_to_do`), `stopped_failed` (`step_failed` / `ci_failed` / `app_restarted`), `rejected`, `closed` (`step_rejected`, `superseded_by_new_plan`). Step states: `awaiting_approval`, `approved`, `running`, `succeeded`, `failed`, `skipped`, `stopped`. Failure or context invalidation marks the step `failed`, the remaining steps `stopped`, and the plan `stopped_failed`.

### Module D (all gate)

| Method | Params | Result (main fields) | Notes |
| --- | --- | --- | --- |
| `d.status` | — | `DStatus`: `state` (`disabled` \| `enabling` \| `enabled` \| `stopping` \| `error`), `platform` (`windows` \| `macos` \| `linux`), `supported`, `unsupported_reason_code?`, `service_installed`, `service_running`, `consent_id?`, `service_version?`, `enabled_at?`, `started_at?`, `stopped_at?`, `last_event_at?`, `lost_events`, `active_period?`, `pending_stop_period?`, `extension_installations[chrome,edge,firefox]`, `retention` | Requires privacy consent (`CONSENT_REQUIRED` before it). |
| `d.prepareActivate` | `consent_ids[]` (exactly `[d_activation, d_institution_statement]`), `client_request_id?` | `approval_id`, `approval` (`kind = d_activate`, `subject_type = d_service`) | `D_ALREADY_ENABLED` if enabled; consents must match the exact two kinds and exist/granted. |
| `d.stop` | — | `DStopResult {state, period_id, event_count, records_action}` | `D_NOT_ACTIVATED` when not enabled; drains and closes the period (`user_stop`), sets `records_action = pending`; `D_SERVICE_UNAVAILABLE` if the service stays unreachable (D returns to enabled). |
| `d.resolveStopChoice` | `period_id`, `action` (`keep` \| `delete`) | `period_id`, `records_action`, `deleted_events`, `deleted_extension_events` | `D_STOP_NOT_PENDING` if the period is not pending; deletes that period's events on `delete`. |
| `d.events.list` | `filter` (`app_name?`, `dest_host?`, `dest_ip?`, `from_utc?`, `to_utc?`, `period_id?`), `cursor?`, `limit?` (1..=200) | `items: DEventItem[]`, `next_cursor`, `extension_items?` | Filters ANDed; `ts_utc DESC, id DESC`; deleted cursor rows are skipped naturally. Read-time extension matching ±5 s, ≤ 200 items. |
| `d.events.get` | `event_uuid` | `DEventItem` (with `extension_items`) | Read-time enrichment only. |
| `d.events.delete` | `event_uuids[]` | `{deleted_events, deleted_extension_events}` | Idempotent; unknown ids are not an error. |
| `d.events.deleteAll` | — | `{deleted_events, deleted_extension_events}` | Clears all stored D events; also deletes `extension-spool.ndjson` and `extension-config.json` from the data directory (symlinks rejected; missing files are fine). |
| `d.extension.status` | — | `DExtensionStatusResult {items, d_enabled}` — `items` always three entries in order chrome, edge, firefox (`browser`, `state` `not_installed` \| `installed_disabled` \| `enabled`, `extension_version?`, `connected_at?`, `last_seen_at?`, `disabled_at?`) | |
| `d.extension.setEnabled` | `browser` (`chrome` \| `edge` \| `firefox`), `enabled`, `consent_id?` | `DExtensionStatusResult {items, d_enabled}` | Disabling needs no consent; creates `installed_disabled` if no row exists. `D_EXTENSION_NOT_AVAILABLE` where applicable. |

`DEventItem` / `DEvent`: `event_uuid`, `ts_utc`, `app {name, path?, signer?, bundle_id?}`, `pid?`, `dest {host?, host_source, sni?, ip?, port?, protocol}`, `direction` (`outbound`), `bytes_out`, `bytes_in?`, `bytes_quality` (`exact` \| `approximate` \| `unavailable`), `capture_backend` (`win_etw_kernel_network` \| `macos_ne_filter` \| `linux_ebpf` \| `unknown`), `content_visibility` (`not_visible`), `period_id?`, `app_version?`. `DMonitoringPeriod`: `id`, `started_at`, `ended_at?`, `stop_reason?` (`user_stop` \| `uninstall` \| `upgrade` \| `crash` \| `permission_revoked`), `records_action` (`pending` \| `kept` \| `deleted`), `event_count`, `agent_version`.

### App updates (all gate)

| Method | Params | Result (main fields) | Notes |
| --- | --- | --- | --- |
| `appUpdate.check` | — (unknown fields ignored) | `{current_version, channel, latest_version?, status, error_code?}` | `status`: `idle` \| `up_to_date` \| `available` \| `offline` \| `error`. Network/parse failures are returned as `status: offline|error` with `error_code`, not as an error envelope. Single GET of `latest.json`; semver comparison in the core (the updater bridge also accepts only a strictly newer SemVer 2.0.0 version: downgrade/equal/invalid are rejected, and `requireSignedVersion` binds the `.sig` version to the manifest version). A stale `downloading` row (the in-memory prepared-install token is missing or expired) is normalised back to `idle`, the dead token is dropped and `signature_status` cleared, emitting `evt.appUpdate {state: "idle"}`; with a live token `downloading` is kept. There is no `notes` field in `AppUpdateCheckResult`. |
| `appUpdate.prepareInstall` | `version` | `{confirm_token}` (64 hex) | Requires `latest_version == version`, `last_check_status == available`, `version > current` (`APP_UPDATE_NOT_AVAILABLE` with `details.reason` `version_not_latest` \| `not_available` \| `version_not_newer`); no transport call and no download. Sets `state = downloading` and `signature_status = pending`; the token is stored hashed in memory only (never persisted), expires in 10 minutes, single use; a new prepare invalidates the previous token. |
| `appUpdate.install` | `confirm_token` | `{state, installed_version?}` | Wrong/expired/absent token → `APP_UPDATE_NOT_AVAILABLE` (`details.reason`: `token_mismatch`, `expired_token`, `no_pending_install`, `not_downloading`). Order: `download_and_verify` (minisign + signed version; failure → `APP_UPDATE_SIGNATURE`, `signature_status = rejected`, state `failed`, current version keeps running, **D untouched**) → only if D is enabled: stop D (`stop_reason = upgrade`, records kept; failure aborts with `details.stage = "d_stop"` before installing) → `install`; success `state = installing` (the shell restarts the app); any failure `state = failed`, `last_error`, `evt.appUpdate`. A network/not-available failure before D is stopped leaves D `enabled` with its period open. |

On startup: `installing → idle` (and D restarted once if it was stopped by the upgrade); a `downloading` row left by a crash becomes `failed (APP_UPDATE_FAILED)`. `evt.appUpdate` payload `{state, latest_version?}`. An `install` failure after D was already stopped is recovered at the next `Engine::open` (D starts a new period); `transport.install` is not retried in the same session.

## Approvals

`approvals.kind` CHECK values (18): `fix_apply`, `test_fix_apply`, `test_generate_write`, `test_write`, `package_update`, `update_fix_apply`, `active_run`, `active_test_run`, `commit`, `push`, `pr_create`, `auto_plan_step`, `d_activate`, `d_extension_activate`, `git_branch_create`, `git_commit`, `git_push`, `git_pr_create`. Current commands produce: `fix_apply`, `test_fix_apply`, `test_write`, `package_update`, `update_fix_apply`, `active_run`, `d_activate`, `git_branch_create`, `git_commit`, `git_push`, `git_pr_create`. Older rows may carry `active_test_run`, `commit`, `push`, `pr_create`, `auto_plan_step`, `d_extension_activate`; `test_generate_write` is superseded by `test_write`; `autoPlan` steps now create the `git_*` kinds with `subject_type = "auto_plan_step"`.

`subject_type` values: `fix`, `generated_test`, `active_run` (the kind constant), `update`, `d_service`, `auto_plan_step`.

`Approval`: `approval_id`, `session_id?`, `kind`, `subject_type`, `subject_id`, `status`, `payload` (what the UI showed), `payload_hash` (SHA-256 over canonical JSON of `payload`), `confirmations?`, `client_request_id?`, `requested_at`, `decided_at?`, `decided_by?`, `executed_at?`, `invalidated_reason?`, `result?`, plus optional `generated_test_id?`, `test_run_id?`.

Statuses: `pending`, `approved`, `rejected`, `invalidated`, `executed`, `failed`, `cancelled`. `confirmations`: `major_risk?`, `test_expectation_change?`, `major_ack?` (booleans). Approval decisions are idempotent per `client_request_id`; a decision re-validates the context (file content hashes, added/removed file signature, HEAD SHA, branch, remote URL, inventory, test state, consents) and invalidates the approval when anything changed. Rejection or cancellation runs nothing.

## Fixed vocabularies

| Vocabulary | Values |
| --- | --- |
| `FindingStatus` | `open`, `untouched_user_decision`, `risk_accepted`, `fixed_unverified`, `verified` |
| `Severity` | `critical`, `high`, `medium`, `low`, `info`, `unknown` |
| `Origin` | `code`, `secret`, `dependency`, `active` |
| `Confidence` | `high`, `medium`, `low` |
| `FindingDecisionOption` | `leave`, `accept_risk` |
| `ConsentKind` | `privacy_onboarding`, `d_activation`, `d_institution_statement`, `extension_activation` |
| `WorkspaceKind` | `dotnet`, `angular`, `dotnet_angular`, `unsupported` |
| `ScanKind` / `ScanTrigger` / `ScanStatus` | `passive`, `rescan` / `user`, `verification` / `running`, `completed`, `cancelled`, `failed`, `interrupted` |
| `ScanStep` | `detect`, `dotnet_rules`, `angular_rules`, `secrets`, `dependencies`, `report` |
| `ModuleStatus` | `ready`, `unavailable`, `not_connected`, `device_level` |
| `ReportFormat` | `pdf` (unsupported), `html`, `markdown` |
| `AiProvider` | `openai`, `anthropic`, `gemini`, `azure_openai`, `openai_compatible` |
| `AiConnectionKind` / `CliAgentId` | `byok`, `cli`, `local` / `opencode`, `claude`, `codex`, `gemini` |
| `AiCallDecision` | `approve`, `deny` |
| `FixPrepareMode` (wire) | `solve`, `own_proposal` (internal fix origins also include `ai_own_proposal`, `test_fix`, `update_fix`, `user_edited`) |
| `ActiveCheckClass` | `security_headers_config`, `tls_basics`, `auth_required_probe`, `input_reflection_probe` |
| `TestFramework` / `TestRunner` | `dotnet`, `angular`, `angular_e2e` / `xunit`, `nunit`, `mstest`, `vitest`, `karma`, `playwright`, `other` |
| `TestRunStatus` | `running`, `completed`, `failed`, `cancelled`, `build_failed`, `runner_missing`, `unsupported`, `crashed` |
| `TestOutcome` | `passed`, `failed`, `skipped` |
| `TestGenerationTarget` | `dotnet`, `angular_e2e` |
| `ApprovalDecision` | `approve`, `reject` |
| `GitActionKind` | `branch_create`, `commit`, `push`, `pr_create` |
| `GitAuthMethod` | `app`, `pat` |
| `CiStatus` | `pending`, `passed`, `failed`, `unknown` |
| `AutoPlanState` / `AutoPlanStepState` | see the plan states above |
| D vocabularies | `DServiceState`, `DPlatform`, `DStopReason`, `DRecordsAction`, `DStopChoiceAction`, `DInstallStep`, `DInstallStepStatus`, `DBrowser`, `DExtensionKind`, `DExtensionInstallState`, `DFieldType`, `DHostSource`, `DProtocol`, `DCaptureBackend`, `DBytesQuality`, `DContentVisibility` (see [Module D](#module-d-all-gate)) |
| App update | `AppUpdateChannel` (`stable`, `beta`), `AppUpdateCheckStatus` (`idle`, `up_to_date`, `available`, `offline`, `error`), `AppUpdateState` (`idle`, `downloading`, `ready`, `installing`, `failed`), `AppUpdateSignatureStatus` (`pending`, `verified`, `rejected`, DB only) |

## Report contract and `ReportGroup`

`reports.preview` returns `ReportContent`: `{session_id, session_title, workspace_name, generated_at, suggested_file_name, sections: ReportSection[], summary}`. Section keys are stable and always in this order when data exists: `summary`, `kb_versions`, `findings_decisions`, `approvals_changes`, `rescans`, `active_test`, `test_results`, `package_updates`, `git_ci`, `d_events` (`d_events` is produced from D data; sections without data are omitted). `ReportSection` = `{key, title, items: ReportItem[], tables: ReportTable[], groups: ReportGroup[]}`; `groups` is always serialized (`[]` for ungrouped sections).

`ReportGroup` (added in schema 13 / contract round 14; produced for `findings_decisions` and `active_test`, and drawn generically by the UI for any section that sends groups):

- `key` — stable ASCII slug: `cwe-79`, `dep-nuget-newtonsoft-json-12-0-3`, `active-security-headers-config`, `rule-duy-net-001`, `origin-code` (family rules: dependency package families first, active check classes, secret/CWE-798 "Gömülü sırlar (CWE-798)", 10 known CWEs, any CWE `cwe-<n>`, rule family, origin fallback).
- `title` — family title from the fixed table (`fixtures/finding-families.json` is the single source shared with the UI).
- `count` — number of findings in the group (≥ 1; empty groups are never produced).
- `highest_severity?` — omitted when no finding has a severity.
- `severity_counts` — `ReportSeverityCounts` with all six keys (`critical`, `high`, `medium`, `low`, `info`, `unknown`) always present.
- `status_counts?` — for finding groups: the five status keys always present.
- `summary` — human-readable line (for example `En yüksek: Yüksek · Kritik 0 · Yüksek 4 · … · Durum: 9 açık, 3 doğrulandı`; finding-family summaries include zero counts, status terms only non-zero in UI order).
- `items` / `tables` — only the group's own content.

Group order: highest severity → count descending → title (Turkish collation) → key. In `findings_decisions`, the section keeps `items = []` and two section-level tables (`Bulgu aileleri özeti` with columns Aile · Bulgu · Özet, and `Kararlar` with an Aile column after Bulgu); each group carries its table `Bulgular - <Aile>` with columns Önem · Durum · Bulgu · Konum · Kural · Kanıt (maskeli). In `active_test`, the section keeps the authorization record as item plus `Aktif test çalıştırmaları` table, and groups by check class (items = active findings with evidence, `tables = []`). HTML renders sections in order `items → tables → groups` with `<section class="group" id="grup-<section>-<key>">`, heading anchor `grup-baslik-<section>-<key>` and nested TOC entries, so the same family in two sections no longer collides; Markdown uses `### <title> - <count> bulgu`, italic summary and `####` per item/table. Secrets are masked and output is deterministic.

## Pagination

- List commands with pagination: `scan.list`, `findings.list`, `approvals.list`, `tests.results`, `tests.history`, `packages...` where listed, and `d.events.list`.
- `limit` defaults to 50 and is clamped to `1..=200` for core lists (`d.events.list` defaults/clamps to `1..=200` as well). `next_cursor: null` means the last page; pass `next_cursor` back unchanged as `cursor`.
- Cursors are base64 JSON and are not signed. A malformed cursor → `INVALID_PARAMS` (`details.field = "cursor"`).
- `findings.list` and `approvals.list` return `total`; `scan.list` does not.
- `d.events.list` cursors are `(ts_utc, id)`; a cursor row deleted since the previous page is skipped naturally.

## Events (20)

Events are emitted by the core and delivered through the Tauri event `duyarga://event` as `{name, payload}`. They carry invalidations, counters and small summaries, not bulk data; the UI refetches queries when needed. `EVENT_NAMES` in `packages/ui/src/generated/index.ts` maps the names.

| Event name | Payload | When |
| --- | --- | --- |
| `evt.scan.progress` | `{scan_id, step, current, total}` | During a scan (`step` is a `ScanStep`, `current` 1..6, `total` 6). |
| `evt.scan.updated` | `{scan_id, status}` | Scan status changed. |
| `evt.findings.updated` | `{session_id}` | Findings committed for a session. |
| `evt.kb.updated` | `{state, active_version, error_code?}` | KB/rule update finished, failed or offline. |
| `evt.ai.updated` | `{ai_call_id?, status, fix_id?}` | AI call state changed (decided, succeeded, failed). |
| `evt.fix.updated` | `{fix_id, state, rescan_outcome?}` | Fix applied/reverted/re-scanned. |
| `evt.active.progress` | `{run_id, requests_sent, budget_requests, last_request_summary}` | During an active run. |
| `evt.active.updated` | `{run_id, status}` | Active run status changed. |
| `evt.tests.progress` | `{run_id, passed, failed, skipped, completed, total}` | During a test run. |
| `evt.tests.updated` | `{run_id, status}` | Test run status changed. |
| `evt.packages.updated` | `{inventory_id}` | Inventory or update data changed. |
| `evt.packages.progress` | `{update_id, step, status, inventory_id}` | Update step changed (`snapshot`, `edit`, `restore`, `build`, `test`). |
| `evt.git.updated` | `{workspace_id}` | Git actions/auth/PR list changed. |
| `evt.ci.updated` | `{pr_id, last_ci_status}` | CI status refreshed. |
| `evt.autoPlan.updated` | `{plan_id}` | Plan or step changed. |
| `evt.d.status` | `{state, lost_events, last_event_at?}` | D state, install progress or stop flow changed (also emitted from the service's `status` push; the UI refetches `d.status`). |
| `evt.d.events` | `{events: DEventItem[], dropped}` | Live D events from the service `events` push: ≤ 200 per batch; the core resolves each pushed event against `d_events` (SELECT only, real row id and `period_id`); ids that are not in the table are skipped and counted in `dropped`. |
| `evt.d.install_progress` | `{step, status, error_code?}` | Service installation steps (`elevation`, `register`, `start`, `verify` × `pending`/`ok`/`failed`/`denied`). |
| `evt.d.extension_status` | `{browser, state}` | Browser extension state changed. |
| `evt.appUpdate` | `{state, latest_version?}` | App update state changed (`downloading`, `installing`, `failed`, `available` with `latest_version`, or `idle` when `check()` normalises a stale `downloading`). |

Event order for a completed passive scan: `evt.scan.updated` (`running`), six `evt.scan.progress` events, `evt.findings.updated`, `evt.scan.updated` (`completed`).

## Error codes (118)

All canonical values of `ErrorCode` (`crates/contract/src/error.rs`, `ErrorCode::ALL`, `packages/ui/src/generated/ErrorCode.ts`). `details` keys shown where typical.

**Protocol and storage (8):** `INVALID_REQUEST` (reply `id: ""`), `INVALID_PARAMS` (`field`, also `key`, `expected`, `reason`), `UNKNOWN_METHOD` (`method`), `INTERNAL_ERROR`, `DB_ERROR`, `DB_WRITE_FAILED`, `SCHEMA_MIGRATION_FAILED`, `SCHEMA_TOO_NEW`.

**Consent, workspace, scan, findings, settings (11):** `CONSENT_REQUIRED` (`consent_kind`), `WORKSPACE_UNREADABLE` (`reason`), `WORKSPACE_NOT_FOUND` (`workspace_id`), `NO_ACTIVE_WORKSPACE`, `SCAN_NOT_FOUND` (`scan_id`), `SCAN_ALREADY_RUNNING`, `SESSION_NOT_FOUND` (`session_id`), `FINDING_NOT_FOUND` (`finding_id`), `CONSENT_NOT_FOUND` (`consent_id`), `NOT_FOUND`, `SETTING_UNKNOWN` (`key`).

**Knowledge base and rule packs (7):** `KB_UNAVAILABLE`, `RULE_PACK_BAD_FORMAT`, `KB_NETWORK`, `KB_HTTP_STATUS`, `KB_BAD_FORMAT`, `RULE_PACK_NETWORK`, `RULE_PACK_BAD_SIGNATURE`.

**Generic (2):** `OFFLINE`, `UNSUPPORTED` (often with `reason`, e.g. `unsupported_remote_host`).

**AI (14):** `AI_KEY_MISSING`, `AI_AUTH_FAILED`, `AI_RATE_LIMITED`, `AI_TIMEOUT`, `AI_OFFLINE`, `AI_BAD_RESPONSE`, `AI_CONTENT_FILTER`, `AI_CALL_ALREADY_DECIDED`, `AI_CALL_NOT_FOUND`, `AI_KEY_STORE_FAILED`, `AI_CLI_NOT_FOUND`, `AI_CLI_FAILED`, `AI_LOCAL_UNAVAILABLE`, `AI_MODEL_NOT_FOUND`.

**Approvals, fixes, decisions (16):** `APPROVAL_NOT_FOUND`, `APPROVAL_CONTEXT_CHANGED`, `APPROVAL_CONFIRMATION_REQUIRED` (`required`), `APPROVAL_ALREADY_DECIDED`, `FIX_BAD_RESPONSE`, `FIX_GUARD_BLOCKED`, `FIX_INVALID_STATE`, `FIX_NOT_FOUND`, `FIX_APPLY_FAILED`, `FIX_REVERT_CONFLICT`, `FIX_NOT_APPLICABLE`, `FINDING_NOT_DECIDABLE`, `FIX_NO_FILE_LOCATION`, `FIX_FILE_UNREADABLE`, `FIX_UNSUPPORTED_FILE`, `FIX_FILE_TOO_LARGE`.

**Reports (4):** `REPORT_FORMAT_UNSUPPORTED`, `REPORT_TARGET_INVALID`, `REPORT_TARGET_EXISTS`, `REPORT_WRITE_FAILED`.

**Active testing (7):** `AUTHORIZATION_REQUIRED`, `AUTHORIZATION_SCOPE_MISMATCH`, `ACTIVE_OUT_OF_SCOPE`, `ACTIVE_BUDGET_EXHAUSTED`, `ACTIVE_STOPPED`, `ACTIVE_NETWORK`, `ACTIVE_RUN_NOT_FOUND`.

**Tests (16):** `TEST_FRAMEWORK_UNSUPPORTED` (`supported_frameworks`, `reason`), `DOTNET_SDK_NOT_FOUND`, `KARMA_UNSUPPORTED`, `UNSUPPORTED_RUNNER`, `NPM_DEPS_MISSING`, `NODE_NOT_FOUND`, `RUNNER_MISSING`, `TEST_RUN_NOT_FOUND`, `TEST_RUN_ALREADY_RUNNING`, `GENERATED_TEST_NOT_FOUND`, `TEST_RESULT_NOT_FOUND`, `TARGET_FILE_CHANGED`, `TEST_GENERATION_BAD_RESPONSE`, `PLAYWRIGHT_UNAVAILABLE` (`reason: "NO_PLAYWRIGHT"`), `TEST_SCREENSHOT_NOT_FOUND`, `TEST_SCREENSHOT_TOO_LARGE`.

**Packages (5):** `INVENTORY_NOT_FOUND`, `UPDATE_NOT_FOUND`, `UPDATE_INVALID_STATE`, `UPDATE_REVERT_CONFLICT`, `UPDATE_FIX_NOT_APPLICABLE`.

**Git, CI, auto-select (15):** `GITHUB_NOT_CONNECTED`, `GITHUB_AUTH_FAILED`, `GITHUB_APP_NOT_CONFIGURED`, `GITHUB_API_ERROR` (`reason: network|timeout|bad_response|http_status`), `GITHUB_PROTECTED_BRANCH`, `GITHUB_PR_EXISTS`, `NOT_A_GIT_REPO`, `GIT_BRANCH_INVALID`, `GIT_COMMIT_FAILED`, `GIT_PUSH_FAILED`, `GIT_NOTHING_TO_COMMIT`, `GIT_ACTION_FAILED`, `AUTO_SELECT_DISABLED`, `AUTO_PLAN_NOT_FOUND`, `AUTO_PLAN_INVALID_STATE`.

**Module D (9):** `UNSUPPORTED_KERNEL`, `D_NOT_ACTIVATED`, `D_ALREADY_ENABLED`, `D_INSTALL_FAILED`, `D_ELEVATION_DENIED`, `D_PERMISSION_REQUIRED`, `D_SERVICE_UNAVAILABLE`, `D_EXTENSION_NOT_AVAILABLE`, `D_STOP_NOT_PENDING`.

**App update (4):** `APP_UPDATE_NETWORK`, `APP_UPDATE_SIGNATURE`, `APP_UPDATE_NOT_AVAILABLE`, `APP_UPDATE_FAILED`.

## Local protocols

### D service IPC (`d_ipc`)

Local transport only: Windows named pipe `\\.\pipe\duyarga-d-ipc` (security descriptor `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)`), Unix domain socket `{data_dir}/d_ipc.sock` (0600). Framing is NDJSON: one JSON object per line, maximum 256 KiB per line; a longer line or invalid JSON closes the connection. Message types are tagged with `"v": 1, "type": "…"`.

Server hardening: the Windows listener creates its first instance with `FILE_FLAG_FIRST_PIPE_INSTANCE` (an existing pipe with the same name makes the listener fail), allows at most 9 pipe instances (8 connections + 1 pending), at most 8 concurrent connections (an extra connection is accepted and closed without a thread), a 5 s authentication timeout and at most 8 KiB read before authentication. A subscriber is registered before `auth_ok` is written, so pushes to an authenticated connection are never lost in the handshake race.

Token: `{data_dir}/d_ipc_token` (64 hex) is rotated by the core on every `Engine::open` and by the service on every start; it is written atomically to a random temporary name with `create_new`, `O_NOFOLLOW` and `0600` on Unix, and symlink targets are rejected. Readers re-read it on every connection and compare in constant time.

Client-side server check: before sending the token, both clients verify the pipe server on Windows — `GetNamedPipeServerProcessId` → `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` → `QueryFullProcessImageNameW`, then compare the normalized path with the expected image. The core's service client expects `%ProgramFiles%\Duyarga\duyarga-d-service.exe` (in a debug build also the current executable and a sibling `duyarga-d-service.exe` for `--foreground`/tests); `duyarga-nm-host` expects the sibling `duyarga.exe` (debug: also the current executable). Any mismatch or query failure closes the connection and no token is sent. Unix sockets have no server-identity check and rely on the socket's file permissions (0600).

1. Client sends `auth`: `{"v":1,"type":"auth","token":"<64 hex>"}`; the token comes from `{data_dir}/d_ipc_token`, re-read on every connection and compared in constant time. The service answers `auth_ok {v, type, service_version}` or closes without a reply. No request is served before auth.
2. Requests: `{"v":1,"type":"req","id":"<uuid>","method":"…","params":{…}}`; methods: `status`, `start_period {period_id, agent_version}`, `stop`, `set_config {retention_days, retention_max_events}`, `ping`. There are no delete/purge verbs in the service IPC.
3. Replies: `{"v":1,"type":"res","id":"…","ok":true,"result":{…}}` or `ok:false` with `error {code, message}` (`INVALID_PARAMS` for unknown methods/bad params).
4. Pushes (no request id): `{"v":1,"type":"events","period_id","events":[DEvent],"lost_events"}` — at most 200 events per message, newest kept when overflowing, `lost_events` counts queue loss plus dropped push items; and `{"v":1,"type":"status","state","lost_events","last_event_at?"}` when state changes.

`status` returns `DIpcStatusResult {state, running, service_version, active_period?, lost_events, last_event_at?}`. `stop` drains the queue, closes the open period as `user_stop` with `records_action = pending` and returns `{period_id, ended_at, event_count}`; a `status` push with `state = stopping` follows the reply. An authenticated subscription connection has no idle timeout (it stays open for live pushes).

**Core push subscription (`crates/core/src/d_push.rs`).** While D is `enabled` the core keeps one long-lived authenticated connection to the service (`IpcServiceClient::subscribe`), started on `Engine::open` when the stored state is `enabled` and after a successful `d_activate`, stopped on `d.stop` / `runtime.stopAll` / the pre-update stop. Each `events` push is resolved against the rows the service writer persisted (SELECT only — the core never writes `d_events`): the emitted `evt.d.events` contains at most 200 `DEventItem`s with real row ids; an event id that is not in `d_events` is skipped and counted in `dropped`. `status` pushes become `evt.d.status`. A dropped connection is retried with a short backoff (5 attempts, 50–800 ms) and the loop exits when the budget is exhausted until the next state change.

Windows service location: when installed, `duyarga-d-service.exe` runs from the protected copy `%ProgramFiles%\Duyarga\duyarga-d-service.exe` (the elevated installer copies it, verifies an admin-only ACL and registers `binPath` from that path; it calls only absolute `%SystemRoot%\System32` tools — `sc.exe`, `powershell.exe` with `-EncodedCommand`, no temporary script). `DUYARGA_D_SERVICE_BIN` can override the source binary for development only if it is an absolute path.

### App IPC (`app_ipc`, `duyarga-nm-host` ↔ core)

`duyarga-nm-host` connects as a client to the core's listener: Windows `\\.\pipe\duyarga-app-ipc`, Unix `{data_dir}/app_ipc.sock` (0600). NDJSON lines up to 256 KiB. `Engine::open` starts this listener (first pipe instance only) and ingests the spool on every open; the listener handle lives in the `Engine` for the process lifetime (if the endpoint is already taken, opening still succeeds without a listener).

1. First line from `nm-host`: `auth` `{v:1, type:"auth", token, browser, ext_id, ext_version}`. The core re-reads `d_ipc_token` per connection, compares in constant time; a wrong token, malformed auth, `v != 1` or invalid `ext_id`/`ext_version` closes the connection without any reply. `nm-host` verifies the pipe server image (`duyarga.exe`) before sending this line.
2. Core pushes `config` `{v:1, type:"config", d_enabled, collect}` where `collect = d.state == "enabled" && extension[browser].state == "enabled"`. The host caches the last config per browser in `{data_dir}/extension-config.json` (two booleans) so it can answer `hello` while the core is closed (fail-closed `false/false` when no cache exists). The cache file is symlink-rejected.
3. `nm-host` sends `page_submit` `{v:1, type:"page_submit", observed_at, browser, site_host, kind, field_types, files:[{name,mime}]}`; the core validates against the shared closed schema (unknown fields → `INVALID_PARAMS`), checks the browser matches the auth line, writes the row when collecting and replies `ack` `{v:1, type:"ack", ok:true}`. When `collect` is false it replies `ok:true` and writes nothing. Malformed lines get `ack {ok:false, error_code:"INVALID_PARAMS"}` and the connection stays open.
4. When the core is unreachable or dies mid-request, `nm-host` appends the validated line to `{data_dir}/extension-spool.ndjson` (≤ 8 KiB per line, ≤ 10,000 lines, oldest dropped) and replies `ack {ok:true}`. On core startup and on listener start, the spool is ingested through the same validation and `collect` gate (UNIQUE `(ts_utc, browser, site_host, kind)` makes re-ingest idempotent) and then truncated. `d.events.deleteAll` deletes the spool and `extension-config.json`; reading, truncating and appending the spool reject symlinks.

### Browser native messaging

Browser ↔ `nm-host` over stdio: standard native-messaging framing — 4-byte **little-endian** length prefix + UTF-8 JSON; one message ≤ 8 KiB (8192 accepted, 8193 rejected locally as `MESSAGE_TOO_LARGE` without posting). The host drains oversize frames up to 1 MiB to keep the stream aligned and answers `ack {ok:false, error_code:"INVALID_PARAMS"}`; larger frames are a framing error and the host exits. `stdout` carries only protocol frames; diagnostics go to `stderr`.

Messages (wire shapes `NmHello`, `NmConfig`, `NmPageSubmit`, `NmAck` in `crates/contract/src/d_ipc.rs`):

| Direction | `type` | Fields |
| --- | --- | --- |
| extension → host | `hello` | `v`, `type`, `browser` (`chrome` \| `edge` \| `firefox`), `ext_version`, `ext_id` |
| host → extension | `config` | `v`, `type`, `d_enabled`, `collect` |
| extension → host | `page_submit` | `v`, `type`, `observed_at` (ISO-8601 UTC `YYYY-MM-DDTHH:MM:SS[.f]Z`), `browser`, `site_host` (1..=253, `[a-z0-9.-]`, labels 1..=63, no `..`), `kind` (`form_submit` \| `xhr_submit`), `field_types` (`password` \| `email` \| `tel` \| `number` \| `search` \| `files` \| `text`, ≤ 64), `files` (≤ 20 × `{name 1..=255, mime 1..=100}`) |
| host → extension | `ack` | `v`, `type`, `ok`, `error_code?` |

Extension-side local error codes (not contract codes): `INVALID_PARAMS`, `MESSAGE_TOO_LARGE`, `NOT_COLLECTING`, `EXTENSION_DISABLED`, `HOST_UNAVAILABLE`, `HOST_TIMEOUT`, `HOST_DISCONNECTED`, `HOST_REJECTED`, `INTERNAL`. The host always answers `hello` with `config` and never an `ack`; `config` is waited up to 750 ms before a submission is skipped (fail-closed). Native host name `com.duyarga.bridge`; manifest paths:

| Browser | Windows (manifest + HKCU default value) | macOS | Linux |
| --- | --- | --- | --- |
| Chrome | `{data_dir}/nm-manifests/chrome/com.duyarga.bridge.json` → `HKCU\Software\Google\Chrome\NativeMessagingHosts\com.duyarga.bridge` | `~/Library/Application Support/Google/Chrome/NativeMessagingHosts/com.duyarga.bridge.json` | `~/.config/google-chrome/NativeMessagingHosts/com.duyarga.bridge.json` |
| Edge | `{data_dir}/nm-manifests/edge/com.duyarga.bridge.json` → `HKCU\Software\Microsoft\Edge\NativeMessagingHosts\com.duyarga.bridge` | `~/Library/Application Support/Microsoft Edge/NativeMessagingHosts/com.duyarga.bridge.json` | `~/.config/microsoft-edge/NativeMessagingHosts/com.duyarga.bridge.json` |
| Firefox | `{data_dir}/nm-manifests/firefox/com.duyarga.bridge.json` → `HKCU\Software\Mozilla\NativeMessagingHosts\com.duyarga.bridge` | `~/Library/Application Support/Mozilla/NativeMessagingHosts/com.duyarga.bridge.json` | `~/.mozilla/native-messaging-hosts/com.duyarga.bridge.json` |

The manifest points `path` at the absolute `duyarga-nm-host(.exe)`; Chrome/Edge use `allowed_origins: ["chrome-extension://ocjmidhlcjendanhhifhfbfebmoldoin/"]`, Firefox uses `allowed_extensions: ["duyarga@duyarga.app"]`. These are written when D is enabled (`ensure_host_manifest`), best effort.

### macOS Network Extension socket

Swift NE (`platform/macos/duyarga-ne/`) listens on an app-group Unix socket `duyarga-ne.sock` (default `~/Library/Group Containers/group.app.duyarga.desktop/duyarga-ne.sock`, override `DUYARGA_NE_SOCKET`) and writes NDJSON `flow_closed` records. The socket is `chmod 0600`, accepts at most 4 clients (further connections are closed) and refuses to send a line longer than 256 KiB; the Rust side (`crates/d_capture_macos`) uses a 5 s read timeout and a bounded line reader (256 KiB max, oversize lines dropped) and normalizes the records. Records contain `event`, `ts_utc`, source app identifiers, `pid`, `remote_hostname`, `remote_ip`, `remote_port`, `protocol`, `bytes_out`, `bytes_in` — never content. The Rust side stores `bytes_out` only.

## Data model (schema 14)

`crates/store/migrations/`:

| Migration | Schema | Tables / changes |
| --- | --- | --- |
| `0001_core_onboarding` | 1 | `workspaces`, `sessions`, `consents`, `settings`, schema metadata |
| `0002_module_a_scan` | 2 | `scans`, `findings`, `finding_decisions`, `rule_packs`, `kb_snapshots` |
| `0003_kb_update_runs` | 3 | KB snapshot tracking, `rule_packs` versions/signatures, `update_runs` |
| `0004_decisions_ai_fixes` | 4 | `ai_calls` (manifest, hash, purpose), `fixes`, `approvals`, `snapshots` |
| `0005_reports` | 5 | `reports` (exported files) |
| `0006_ai_local_connections` | 6 | `ai_connections` (single row `id = 1`, kind `byok`/`cli`/`local`) |
| `0007_active_testing` | 7 | `authorizations` (single row per workspace, scope hash), `active_runs`, `active_test_requests`, `active_test_evidence`; approval kind `active_run` |
| `0008_test_runs` | 8 | `test_runs`, `test_results` |
| `0009_generated_tests_and_fixes` | 9 | `generated_tests`; `ai_calls.purpose += generate_tests`; `approvals.kind += test_write`; `fixes` rerun/root-cause columns |
| `0010_e2e_runs` | 10 | `test_runs.framework += angular_e2e` |
| `0011_packages_updates` | 11 | `package_inventories`, `inventory_items`, `package_advisories`, `update_plans`, `update_plan_items`, `updates`; purpose `update_fix`, kind `update_fix_apply` |
| `0012_git_ci_autoplan` | 12 | `git_actions`, `auto_plans`, `auto_plan_steps`, `pr_records`, `ci_polls`; approvals rebuilt with `git_*` kinds |
| `0013_d_monitoring` | 13 | `d_service_state`, `d_monitoring_periods` (open period), `d_events`, `d_extension_events` (`UNIQUE(ts_utc, browser, site_host, kind)`), `d_extension_installations`; 8 indexes |
| `0014_app_update` | 14 | `app_update_state` (single row `id = 1`) |

Key invariants in the schema: fixed finding status CHECK (5 values), severity/origin CHECKs, `approvals.kind` CHECK (18 values) and status CHECK (7 values), `payload_hash` and `client_request_id` UNIQUE on approvals, `generated_tests.state`, `updates.state` (9 states incl. `running`), `test_runs.status` CHECK, `d_service_state.state` CHECK (`disabled`/`enabling`/`enabled`/`stopping`/`error`), `d_monitoring_periods.stop_reason` and `records_action` CHECKs, `app_update_state` CHECKs (`channel`, `last_check_status`, `state`, `signature_status`), JSON validity CHECKs on JSON columns. `PRAGMA user_version` / schema metadata holds the version; `LATEST_SCHEMA_VERSION = 14`. Startup recovery: `test_runs.running → crashed (APP_RESTARTED)`; pending AI calls → `cancelled`; approved-not-executed approvals → `invalidated`; in-flight updates → `failed`; update `installing → idle`; D open periods closed as `crash` and state recovered.

## Generated types

- Run `cargo test -p duyarga-contract` (through `scripts\cargo-msvc.cmd` on Windows) to regenerate `packages/ui/src/generated/`: **365 files** — 364 TypeScript type/enum files plus `index.ts`. `TS_RS_EXPORT_DIR` in `.cargo/config.toml` points there. Type files are deterministic and must not be edited by hand; `index.ts` is the barrel (alphabetical `export type`, `EVENT_NAMES` with all 20 event names) and is maintained manually.
- The UI re-exports types from `packages/ui/src/ipc/contract.ts`; UI-only view models live in `packages/ui/src/ipc/adapters.ts`.
- Contract evolution: within `contract_version: 1` only additive changes are allowed (new commands, optional fields, new enum values, new fields with `serde(default)`). Removing a value or changing a field's meaning requires a new major version. `ErrorCode::ALL` and `tests/d_and_report_groups.rs` / `tests/app_update.rs` assert catalogue completeness and uniqueness.

## Flow examples

Shapes and values follow `crates/contract` and the contract tests; ids are shortened.

**Passive scan (after consent and workspace selection)**

```json
→ { "id": "7a1c2d3e-…", "method": "scan.start", "params": { "kind": "passive" } }
← { "id": "7a1c2d3e-…",
    "result": { "scan_id": "0193b7c4-…", "session_id": "0193b7c4-…", "status": "completed" } }
```

Events: `evt.scan.updated {scan_id, status:"running"}`, six `evt.scan.progress {scan_id, step, current, total:6}`, `evt.findings.updated {session_id}`, `evt.scan.updated {scan_id, status:"completed"}`.

**Error before consent**

```json
→ { "id": "6d1e8f02-…", "method": "d.status", "params": {} }
← { "id": "6d1e8f02-…",
    "error": { "code": "CONSENT_REQUIRED",
               "message": "Privacy onboarding consent has not been granted.",
               "details": { "consent_kind": "privacy_onboarding" } } }
```

**AI fix: prepare → decide → approval → apply**

```json
→ { "id": "a1…", "method": "fix.prepareAi",
    "params": { "finding_id": "f-12", "mode": "solve" } }
← { "id": "a1…", "result": { "fix_id": "fx-3", "ai_call_id": "ai-9", "provider": "openai",
                             "connection_kind": "byok", "provider_label": "OpenAI" } }

→ { "id": "a2…", "method": "ai.decide", "params": { "ai_call_id": "ai-9", "decision": "approve" } }

→ { "id": "a3…", "method": "fix.prepareApply", "params": { "fix_id": "fx-3" } }
← { "id": "a3…", "result": { "approval_id": "ap-4", "approval": { "kind": "fix_apply", "payload_hash": "…" } } }

→ { "id": "a4…", "method": "approvals.decide",
    "params": { "approval_id": "ap-4", "decision": "approve" } }
← { "id": "a4…", "result": { "approval": { "status": "executed", "…": "…" } } }
```

**Active run approval**

```json
→ { "id": "b1…", "method": "run.prepare",
    "params": { "authorization_id": "au-1", "check_classes": ["security_headers_config", "tls_basics"],
                "budget_requests": 200, "rate_limit_per_sec": 5 } }
← { "id": "b1…", "result": { "approval_id": "ap-7", "payload": { "targets": [ … ], "budget_requests": 200 } } }

→ { "id": "b2…", "method": "approvals.decide",
    "params": { "approval_id": "ap-7", "decision": "approve" } }
← { "id": "b2…", "result": { "approval": { "status": "executed" }, "active_run_id": "ar-2" } }
```

**Test generation: prepare → adopt → write approval → auto-run**

```json
→ { "id": "c1…", "method": "tests.generate.prepare",
    "params": { "target": "dotnet",
                "selection": { "endpoints": [{ "method": "POST", "path": "/api/orders" }],
                               "modules": [{ "name": "OrderService" }],
                               "test_env_url": "http://localhost:5080" } } }
← { "id": "c1…", "result": { "ai_call_id": "ai-21", "manifest": { … } } }

→ { "id": "c2…", "method": "ai.decide", "params": { "ai_call_id": "ai-21", "decision": "approve" } }
← { "id": "c2…", "result": { "status": "succeeded", "generated_test_id": "gt-5" } }

→ { "id": "c3…", "method": "tests.generate.prepareWrite", "params": { "generated_test_id": "gt-5" } }
← { "id": "c3…", "result": { "approval_id": "ap-11", "approval": { "kind": "test_write" },
                             "payload": { "generated_test_id": "gt-5", "run_after_approval": true } } }

→ { "id": "c4…", "method": "approvals.decide", "params": { "approval_id": "ap-11", "decision": "approve" } }
← { "id": "c4…", "result": { "approval": { "status": "executed" },
                             "generated_test_id": "gt-5", "test_run_id": "tr-8" } }
```

**Package update approval**

```json
→ { "id": "d1…", "method": "packages.prepareUpdate",
    "params": { "inventory_id": "inv-1",
                "items": [{ "inventory_item_id": "it-3", "to_version": "13.0.3" }] } }
← { "id": "d1…", "result": { "approval_id": "ap-15", "approval": { "kind": "package_update" },
                             "payload": { "items": [ … ] }, "plan": { … } } }

→ { "id": "d2…", "method": "approvals.decide",
    "params": { "approval_id": "ap-15", "decision": "approve",
                "confirmations": { "major_ack": true } } }
← { "id": "d2…", "result": { "approval": { "status": "executed" }, "update_id": "up-4" } }
```

**Git commit approval and CI refresh**

```json
→ { "id": "e1…", "method": "git.prepareCommit",
    "params": { "files": ["src/Api/appsettings.json"], "message": "fix(guvenlik): …" } }
← { "id": "e1…", "result": { "approval_id": "ap-20", "payload": { "files": [ … ], "statements": [ … ] } } }

→ { "id": "e2…", "method": "approvals.decide",
    "params": { "approval_id": "ap-20", "decision": "approve" } }
← { "id": "e2…", "result": { "approval": { "status": "executed" },
                             "git_action_id": "ga-9", "commit_sha": "9f2c…" } }

→ { "id": "e3…", "method": "git.pr.refreshCi", "params": { "pr_id": "pr-2" } }
← { "id": "e3…", "result": { "status": "failed", "checks": [ { "name": "build", "conclusion": "failure" } ] } }
```

**Auto-select plan step**

```json
→ { "id": "f1…", "method": "autoPlan.prepareStep",
    "params": { "plan_id": "pl-1", "step_id": "st-2" } }
← { "id": "f1…", "result": { "approval_id": "ap-31", "approval": { "kind": "git_commit",
                             "subject_type": "auto_plan_step" }, "payload": { … } } }
```

**D activation and stop**

```json
→ { "id": "g1…", "method": "d.prepareActivate",
    "params": { "consent_ids": ["c-d-act", "c-d-inst"] } }
← { "id": "g1…", "result": { "approval_id": "ap-40",
                             "approval": { "kind": "d_activate", "subject_type": "d_service" } } }

→ { "id": "g2…", "method": "approvals.decide", "params": { "approval_id": "ap-40", "decision": "approve" } }
← { "id": "g2…", "result": { "approval": { "status": "executed" },
                             "d_status": { "state": "enabled", "…": "…" } } }

→ { "id": "g3…", "method": "d.stop", "params": {} }
← { "id": "g3…", "result": { "state": "disabled", "period_id": "p-2",
                             "event_count": 1432, "records_action": "pending" } }

→ { "id": "g4…", "method": "d.resolveStopChoice",
    "params": { "period_id": "p-2", "action": "keep" } }
← { "id": "g4…", "result": { "period_id": "p-2", "records_action": "kept",
                             "deleted_events": 0, "deleted_extension_events": 0 } }
```

**App update**

```json
→ { "id": "h1…", "method": "appUpdate.check", "params": {} }
← { "id": "h1…", "result": { "current_version": "0.1.0", "channel": "stable",
                             "latest_version": "0.2.0", "status": "available" } }

→ { "id": "h2…", "method": "appUpdate.prepareInstall", "params": { "version": "0.2.0" } }
← { "id": "h2…", "result": { "confirm_token": "<64 hex>" } }

→ { "id": "h3…", "method": "appUpdate.install", "params": { "confirm_token": "<64 hex>" } }
← { "id": "h3…", "result": { "state": "installing", "installed_version": "0.2.0" } }
```

`install` first downloads and verifies the package; if D is enabled it then stops it (`stop_reason = upgrade`, records kept, `evt.d.status`) and only then installs; the shell then restarts the app. A network or rejected-signature failure yields `APP_UPDATE_SIGNATURE` / `APP_UPDATE_NETWORK` with `signature_status = rejected` (signature case), the current version keeps running and D stays enabled with its period open.

**Browser submission through `nm-host` (stdio)**

```json
→ {"v":1,"type":"hello","browser":"chrome","ext_version":"0.1.0","ext_id":"ocjmidhlcjendanhhifhfbfebmoldoin"}
← {"v":1,"type":"config","d_enabled":true,"collect":true}
→ {"v":1,"type":"page_submit","observed_at":"2026-12-29T14:32:10.123Z","browser":"chrome",
   "site_host":"app.example.com","kind":"form_submit",
   "field_types":["email","text","files"],"files":[{"name":"invoice.pdf","mime":"application/pdf"}]}
← {"v":1,"type":"ack","ok":true}
```

The core then writes `d_extension_events` (only when collecting) and emits `evt.d.extension_status` when installation state changes; `d.events.list` returns the matching `extension_items`.
