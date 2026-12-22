# UI ↔ core IPC contract

Version 0.1.0, `contract_version: 1`. This document describes the commands implemented in tickets #01 (onboarding) and #02 (passive scan). Commands listed in the product plan for later increments (fixes, AI, active testing, tests, packages, Git/CI, egress monitoring, reports, app updates) do not exist yet; calling them returns `UNKNOWN_METHOD`.

The single owner of every wire type is the Rust crate `crates/contract`; the TypeScript types the UI imports are generated from it (see [Generated types](#generated-types)).

## Transport

When the UI runs inside the Tauri 2 shell (`crates/app`):

| Direction | How | Shape |
| --- | --- | --- |
| UI → core | Tauri command `ipc`: `invoke('ipc', { request })` | `request` is an envelope object `{id, method, params}` or the same envelope as a JSON string |
| core → UI (reply) | resolved value of the `ipc` command | response envelope object `{id, result}` or `{id, error: {code, message, details}}`; protocol errors are resolved as an error envelope, not rejected |
| core → UI (events) | Tauri event `duyarga://event` | `{ name, payload }` where `name` is `evt.scan.progress`, `evt.scan.updated` or `evt.findings.updated` (Tauri 2 event names cannot contain dots, so the `evt.*` name travels inside the payload) |

The `ipc` command runs the core on a blocking worker, so `scan.cancel` and `runtime.stopAll` can be invoked while `scan.start` is still scanning.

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
- `method` is `<area>.<action>` (for example `findings.list`).
- `params` is a JSON object. For commands without parameters it may be `{}`, `null` or omitted. A non-object value other than `null` (for example an array or number) is `INVALID_PARAMS` with `details.field = "params"`.
- Unknown fields in `params` are rejected with `INVALID_PARAMS` (`details.field = "params"`; the diagnostic message names the offending field). Field names are `snake_case`.
- `error.code` is a stable `SCREAMING_SNAKE_CASE` value from the list below. `error.message` is an English diagnostic for developers and is never shown to users; the UI derives its Turkish message from `code` and `details`. `error.details` is omitted when absent.

## Commands

Implemented commands (22). "Gate" marks commands that fail with `CONSENT_REQUIRED` until the privacy onboarding consent has been granted.

| Method | Params (main fields) | Result (main fields) | Gate | Notes |
| --- | --- | --- | --- | --- |
| `app.info` | — | `app_version`, `contract_version`, `db_schema`, `platform` | no | `contract_version` is `1`, `db_schema` is `2`, `platform` is the OS name (for example `windows`). |
| `app.bootstrap` | — | `app` (`AppInfo`), `consent_required`, `privacy_consent` (`Consent` \| `null`), `active_workspace` (`Workspace` \| `null`), `kb` (`KbStatus`), `ai` `{connected, provider}`, `d` `{state, available, reason_code}`, `privacy_text_id`, `privacy_text_version` | no | Single call at startup. `privacy_text_id` is `privacy.v1`, `privacy_text_version` is `1.0`. AI is `connected: false`; D is `state: "disabled"`, `available: false`, `reason_code: "device_level_disabled_by_default"`. |
| `consents.list` | — | `items`: `Consent[]` | no | `Consent`: `id`, `kind`, `text_id`, `text_version`, `text_sha256`, `subject_label`, `granted`, `granted_at`, `revoked_at` (UTC ISO-8601 strings). |
| `consents.grant` | `kind`, `text_id`, `text_version`, `text_sha256`, `subject_label` | `Consent` | no | `kind`: `privacy_onboarding` \| `d_activation` \| `d_institution_statement` \| `extension_activation` (only `privacy_onboarding` is used in this version). `text_sha256` must be 64 hex characters (normalised to lower case); `subject_label` is trimmed and 1–200 characters. Idempotent for the same consent. |
| `consents.revoke` | `id` | `Consent` | no | Idempotent. Unknown id → `CONSENT_NOT_FOUND`. Revoking the privacy consent re-enables the gate. |
| `workspace.detect` | `path` | `WorkspaceDetection`: `path`, `name`, `kind`, `signals`, `dotnet`, `angular`, `counts`, `unsupported`, `notes`, `skipped`, `is_git_repo`, `git_remote_url`, `git_remote_provider`, `git_default_branch`, `modules`, `saved_workspace_id` | yes | Read-only inspection. `kind`: `dotnet` \| `angular` \| `dotnet_angular` \| `unsupported`. `modules` has cards `a`, `b`, `c`, `d` (`status`: `ready` \| `unavailable` \| `not_connected` \| `device_level`, optional `detail`). Credentials are stripped from `git_remote_url`. Unreadable path → `WORKSPACE_UNREADABLE`. |
| `workspace.choose` | `path` | `workspace` (`Workspace`), `detection` (`WorkspaceDetection`) | yes | Stores or updates the workspace and makes it active. `Workspace`: `id`, `name`, `path`, `kind`, `dotnet_tfm`, `dotnet_sdk_pin`, `angular_version`, `is_git_repo`, `git_remote_url`, `git_remote_provider`, `git_default_branch`, `last_opened_at`, `created_at`, `updated_at`. |
| `workspace.setActive` | `id` | `Workspace` | yes | Unknown id → `WORKSPACE_NOT_FOUND`. |
| `workspace.getActive` | — | `workspace` (`Workspace` \| `null`) | yes | |
| `settings.get` | `keys?` (string array) | `values` (object) | no | Returns known settings merged with their defaults. Keys starting with `internal.` are never returned and are not settable; asking for an unknown key → `SETTING_UNKNOWN`. Known keys: `auto_update_kb` (default `true`), `auto_update_rules` (`true`), `system_notifications_enabled` (`false`), `telemetry_enabled` (`false`), `active_test_default_budget` (200), `active_test_default_rate` (5), `active_test_max_budget` (1000), `active_test_max_rate` (20), `d_retention_days` (30), `d_retention_max_events` (1000000), `update_channel` (`"stable"`), `auto_select_enabled` (`false`). |
| `settings.set` | `key`, `value` | `key`, `value`, `updated_at` | no | Unknown key → `SETTING_UNKNOWN`. Wrong type or out of range → `INVALID_PARAMS` with `details: {field: "value", key, expected}`. |
| `settings.setMany` | `values` (object) | `keys`, `updated_at` | no | Validates every key before writing. |
| `kb.status` | — | `active_version`, `built_at`, `origin`, `signature_status`, `source_label`, `ecosystems`, `counts` `{advisories, kev, epss}`, `rule_packs[]` | no | Bundled seed: `active_version` `2026.12.21`, `origin` and `signature_status` `bundled_seed`, ecosystems `NuGet` and `npm`, counts `advisories: 2`, `kev: 0`, `epss: 1`. Each rule pack: `pack_id`, `version`, `language`, `rule_count`, `sha256`, `signature_status`, `state`, `installed_at`, `activated_at`. |
| `scan.start` | `kind?`, `session_id?`, `parents?` | `scan_id`, `session_id`, `status` | yes | Only passive scans: `kind` must be `passive` or omitted/`null`; `rescan` and non-empty `parents` → `INVALID_PARAMS`. Uses the active workspace (`NO_ACTIVE_WORKSPACE` if none). An optional `session_id` must be an active session of the active workspace (`SESSION_NOT_FOUND`, `INVALID_PARAMS`). Only one scan can run at a time (`SCAN_ALREADY_RUNNING`). The call performs the scan and returns when it finishes with `status: "completed"` (or `"cancelled"` if cancelled before results were committed); progress arrives through events. |
| `scan.cancel` | `scan_id` | `scan_id`, `cancelled`, `status` | no | Signals a running scan to stop and marks it `cancelled`; no partial findings are saved. Cancelling a completed scan returns `cancelled: false` with its current status. Unknown id → `SCAN_NOT_FOUND`. |
| `scan.get` | `scan_id` | `ScanSummary` | yes | Unknown id → `SCAN_NOT_FOUND`. |
| `scan.summary` | `scan_id` | `ScanSummary` | yes | Identical to `scan.get`. |
| `scan.list` | `limit?`, `cursor?` | `items`: `ScanSummary[]`, `next_cursor` | yes | Newest first (`started_at DESC, id DESC`). |
| `findings.list` | `session_id`, `filter?`, `sort?`, `limit?`, `cursor?` | `items`: `FindingListItem[]`, `next_cursor`, `total` | yes | `filter`: `severity?`, `origin?`, `status?` (arrays of enum values), `file?` (exact relative path or package). `sort` accepts only `severity_rank:desc` (the default) in this version; anything else → `INVALID_PARAMS` (`details.field = "sort"`). Unknown session → `SESSION_NOT_FOUND`. |
| `findings.get` | `finding_id` | `FindingDetail` | yes | `FindingDetail` is `FindingListItem` plus `why`, `fingerprint`, `first_seen_at`, `last_seen_at`, `verified_at`, `fixed_at`, `first_scan_id`, `last_scan_id`, `created_at`, `updated_at`. Unknown id → `FINDING_NOT_FOUND`. |
| `findings.counts` | `session_id` | `total`, `by_status`, `by_severity`, `by_origin` | yes | Every key of each map is always present (5 statuses, 6 severities, 4 origins) with `0` where empty. Unknown session → `SESSION_NOT_FOUND`. |
| `runtime.stopAll` | — | `cancelled_scan_ids`: string[] | no | Stops all running work in one call (the top-bar "Durdur" button / `Ctrl+Shift+X`). Emits `evt.scan.updated` (`cancelled`) for each cancelled scan. |

### Shared result shapes

`ScanSummary`: `scan_id`, `session_id`, `workspace_id`, `kind`, `trigger`, `status`, `started_at`, `finished_at`, `duration_ms`, `files_total`, `files_scanned`, `files_skipped[]` (`path`, `reason`, optional `bytes`), `kb_snapshot_version`, `rule_pack_versions` (map of `pack_id` → version), `findings_total`, `by_class` (map keyed by origin), `by_severity` (all six severity keys), `unsupported_files`, `skipped_rules[]`, `secret_scan_skipped_files`, `error_code`, `error_message`.

`FindingListItem`: `finding_id`, `origin`, `title`, `description`, `cwe_id`, `cwe_title`, `severity`, `severity_source`, `confidence`, `location`, `snippet_masked`, `status`, `status_note`, `rule_id`, `rule_pack_version`, `category`, `fix_guidance` (`summary`, `steps[]`, optional `safe_example`), `dependency`, `decision_history[]`.

- `location` is either `{file, start_line, end_line, start_col?, end_col?}` or `{package, ecosystem, version}`.
- `dependency`: `ecosystem`, `name`, `installed_version`, `osv_id`, `aliases[]`, `cve_ids[]`, `kev` (`true` \| `false` \| `null` = unknown), `kev_due_date`, `epss` (`number` \| `null` = unknown), `epss_percentile`, `fixed_versions[]`, `recommended_version`, `summary`, `cvss_score`, `cvss_vector`.
- `decision_history` is always empty in this version.

### Fixed values

| Vocabulary | Values |
| --- | --- |
| `FindingStatus` | `open`, `untouched_user_decision`, `risk_accepted`, `fixed_unverified`, `verified` |
| `Severity` | `critical`, `high`, `medium`, `low`, `info`, `unknown` |
| `Origin` | `code`, `secret`, `dependency`, `active` (`active` is not produced in this version) |
| `Confidence` | `high`, `medium`, `low` |
| `WorkspaceKind` | `dotnet`, `angular`, `dotnet_angular`, `unsupported` |
| `ScanKind` | `passive`, `rescan` (`rescan` is rejected by `scan.start` in this version) |
| `ScanTrigger` | `user`, `verification` |
| `ScanStatus` | `running`, `completed`, `cancelled`, `failed`, `interrupted` |
| `ScanStep` | `detect`, `dotnet_rules`, `angular_rules`, `secrets`, `dependencies`, `report` |

## Pagination

- `findings.list` and `scan.list` accept `limit` and an opaque `cursor`.
- `limit` defaults to `50`, is clamped to `1..200` (a value of `0` is treated as `1`, a value above `200` as `200`).
- The response contains `items` and `next_cursor`; `next_cursor: null` means the last page. Pass `next_cursor` back unchanged as `cursor` for the next page.
- A malformed cursor returns `INVALID_PARAMS` with `details.field = "cursor"`. Cursors are base64 JSON and are not signed; they only carry the paging position.
- `findings.list` also returns `total`; `scan.list` does not.

## Consent gate

Before a privacy onboarding consent exists (no active `privacy_onboarding` record), these commands fail with `CONSENT_REQUIRED` and touch nothing: `workspace.detect`, `workspace.choose`, `workspace.setActive`, `workspace.getActive`, `scan.start`, `scan.get`, `scan.summary`, `scan.list`, `findings.list`, `findings.get`, `findings.counts`.

`app.info`, `app.bootstrap`, `consents.list`, `consents.grant`, `consents.revoke`, `settings.get`, `settings.set`, `settings.setMany`, `kb.status`, `scan.cancel` and `runtime.stopAll` are allowed before consent because they do not process workspace data (or only undo work).

## Events

Events are emitted by the core and delivered through the Tauri event `duyarga://event` as `{name, payload}`. They carry invalidations and counters, not bulk data; the UI refetches queries when needed.

| Event name | Payload | When |
| --- | --- | --- |
| `evt.scan.progress` | `{scan_id, step, current, total}` | During a scan. `step` is a `ScanStep`; `current` is the step number (`1..6`) and `total` is `6`. |
| `evt.scan.updated` | `{scan_id, status}` | When a scan changes status (`running`, `completed`, `cancelled`, `failed`, `interrupted`). |
| `evt.findings.updated` | `{session_id}` | After findings for a session were committed. |

Event order for a completed scan: `evt.scan.updated` (`running`), six `evt.scan.progress` events, `evt.findings.updated`, `evt.scan.updated` (`completed`).

## Error codes

All 23 canonical values of `ErrorCode` (see `crates/contract/src/error.rs`, `packages/ui/src/generated/ErrorCode.ts`):

| Code | Meaning | Typical `details` |
| --- | --- | --- |
| `INVALID_REQUEST` | The request could not be parsed into the envelope | — (reply has `id: ""`) |
| `INVALID_PARAMS` | Params missing, malformed, unknown field or unsupported value | `{field}` (also `key`, `expected`, `reason`) |
| `UNKNOWN_METHOD` | No command handler for `method` | `{method}` |
| `INTERNAL_ERROR` | Unexpected internal failure | — |
| `DB_ERROR` | SQLite failure while reading or writing | — |
| `DB_WRITE_FAILED` | SQLite refused a write | — |
| `SCHEMA_MIGRATION_FAILED` | A schema migration failed; the app must not continue | — |
| `SCHEMA_TOO_NEW` | The database schema is newer than this build understands | — |
| `CONSENT_REQUIRED` | Privacy onboarding consent has not been granted | `{consent_kind: "privacy_onboarding"}` |
| `WORKSPACE_UNREADABLE` | Workspace path cannot be read (missing, not a directory, denied) | `{reason}` |
| `WORKSPACE_NOT_FOUND` | No workspace with this id | `{workspace_id}` |
| `NO_ACTIVE_WORKSPACE` | The command needs an active workspace and none is selected | — |
| `SCAN_NOT_FOUND` | No scan with this id | `{scan_id}` |
| `SCAN_ALREADY_RUNNING` | Another scan is running | — |
| `SESSION_NOT_FOUND` | No session with this id | `{session_id}` |
| `FINDING_NOT_FOUND` | No finding with this id | `{finding_id}` |
| `CONSENT_NOT_FOUND` | No consent record with this id | `{consent_id}` |
| `NOT_FOUND` | A generic record was not found | — |
| `SETTING_UNKNOWN` | Setting key is not a known setting | `{key}` |
| `KB_UNAVAILABLE` | Bundled knowledge base could not be opened or is invalid | — |
| `RULE_PACK_BAD_FORMAT` | Rule pack violates `duyarga.rulepack/v1` | — |
| `OFFLINE` | Operation needs network access, which is unavailable | — |
| `UNSUPPORTED` | Operation is recognised but not supported by this build | — |

## Examples

Shapes and values below come from `crates/contract` and the contract tests in `crates/core/tests/e2e.rs`; ids are shortened for readability.

**Success — `app.info`**

```json
→ { "id": "0b7f3c1e-2a5f-4a8e-9d1c-6b4d2f9a7e10", "method": "app.info", "params": {} }

← { "id": "0b7f3c1e-2a5f-4a8e-9d1c-6b4d2f9a7e10",
    "result": { "app_version": "0.1.0", "contract_version": 1, "db_schema": 2, "platform": "windows" } }
```

**Success — `scan.start` (passive scan, after consent and workspace selection)**

```json
→ { "id": "7a1c2d3e-4b5f-4a6e-8c7d-9e0f1a2b3c4d", "method": "scan.start", "params": { "kind": "passive" } }

← { "id": "7a1c2d3e-4b5f-4a6e-8c7d-9e0f1a2b3c4d",
    "result": { "scan_id": "0193b7c4-9a01-7d52-b7c3-2f1e0a9d8c44",
                "session_id": "0193b7c4-8f2a-7c31-9a11-5e0d7b6c4a21",
                "status": "completed" } }
```

**Error — `scan.start` before privacy consent**

```json
→ { "id": "6d1e8f02-3c4b-4f7a-9e55-0a1b2c3d4e5f", "method": "scan.start", "params": { "kind": "passive" } }

← { "id": "6d1e8f02-3c4b-4f7a-9e55-0a1b2c3d4e5f",
    "error": { "code": "CONSENT_REQUIRED",
               "message": "Privacy onboarding consent has not been granted.",
               "details": { "consent_kind": "privacy_onboarding" } } }
```

**Error — unsupported `sort` value (`findings.list`, after consent)**

```json
→ { "id": "9f8e7d6c-5b4a-4c3d-8e2f-1a0b9c8d7e6f", "method": "findings.list",
    "params": { "session_id": "0193b7c4-8f2a-7c31-9a11-5e0d7b6c4a21", "sort": "title:asc" } }

← { "id": "9f8e7d6c-5b4a-4c3d-8e2f-1a0b9c8d7e6f",
    "error": { "code": "INVALID_PARAMS",
               "message": "only 'severity_rank:desc' is supported in this build",
               "details": { "field": "sort" } } }
```

Other field-level invalid values use the same shape: `details.field` is `"path"`, `"kind"`, `"parents"`, `"session_id"`, `"cursor"`, `"params"` or `"value"`, depending on the command.

## Generated types

- Run `cargo test -p duyarga-contract` to regenerate the TypeScript wire types into `packages/ui/src/generated/` (71 type files plus an `index.ts`). `TS_RS_EXPORT_DIR` in `.cargo/config.toml` points there. The output is deterministic; do not edit the generated files by hand.
- The UI re-exports them from `packages/ui/src/ipc/contract.ts`. UI-only view models live in `packages/ui/src/ipc/adapters.ts`.
- Contract evolution: within `contract_version: 1` only additive changes are allowed (new commands, optional fields, new enum values). Removing a value or changing a field's meaning requires a new major version.

## Planned protocols (not implemented yet)

Later increments add a Node/Playwright test sidecar over stdio JSON-RPC 2.0 (NDJSON) and a browser extension over native messaging; neither exists in this version and neither is part of the Tauri IPC envelope above.
