-- 0004_decisions_ai_fixes.sql
-- Ticket #06/#07/#08 tables (architecture §4.2/§4.3): general approvals, AI
-- calls + the single local BYOK connection, snapshots, fixes and per-finding
-- decision history. Column names, CHECK vocabularies, FK behaviours and indexes
-- follow §4.2/§4.3/§4.6. Three documented, additive relaxations for this build:
--   * ai_calls.session_id / workspace_id are nullable for purpose='key_verify'
--     (the key is verified before any scan session/workspace exists);
--   * ai_calls gains `client_request_id`, `base_url` and `created_at`;
--   * fixes.test_result_id has no FK yet (test_results arrives with #13).
-- The provider CHECK also tolerates the architecture's `google` spelling of
-- `gemini`.

CREATE TABLE ai_connections (
  id            INTEGER PRIMARY KEY CHECK (id = 1),
  provider      TEXT NOT NULL CHECK (provider IN (
                  'openai','anthropic','google','gemini','azure_openai','openai_compatible')),
  model         TEXT NOT NULL,
  base_url      TEXT,
  masked_hint   TEXT NOT NULL,
  connected_at  TEXT NOT NULL,
  last_used_at  TEXT
);

CREATE TABLE ai_calls (
  id                     TEXT PRIMARY KEY,
  session_id             TEXT REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id           TEXT REFERENCES workspaces(id) ON DELETE RESTRICT,
  provider               TEXT NOT NULL CHECK (provider IN (
                           'openai','anthropic','google','gemini','azure_openai','openai_compatible')),
  model                  TEXT NOT NULL,
  base_url               TEXT,
  purpose                TEXT NOT NULL CHECK (purpose IN (
                           'key_verify','finding_fix','own_proposal_to_diff','test_generate','test_fix','update_error_fix')),
  linked_entity_type     TEXT,
  linked_entity_id       TEXT,
  context_manifest_json  TEXT NOT NULL CHECK (json_valid(context_manifest_json)),
  context_hash           TEXT NOT NULL,
  context_bytes          INTEGER NOT NULL,
  status                 TEXT NOT NULL DEFAULT 'awaiting_approval' CHECK (status IN (
                           'awaiting_approval','approved','denied','sent','succeeded','failed','cancelled','timeout')),
  decided_at             TEXT,
  decided_by             TEXT,
  started_at             TEXT,
  finished_at            TEXT,
  http_status            INTEGER,
  error_code             TEXT,
  error_message          TEXT,
  prompt_tokens          INTEGER,
  completion_tokens      INTEGER,
  response_sha256        TEXT,
  client_request_id      TEXT,
  created_at             TEXT NOT NULL,
  CHECK (session_id IS NOT NULL OR purpose = 'key_verify'),
  CHECK (workspace_id IS NOT NULL OR purpose = 'key_verify')
);
CREATE INDEX idx_ai_calls_session ON ai_calls(session_id, status);
CREATE UNIQUE INDEX idx_ai_calls_client_req ON ai_calls(client_request_id)
  WHERE client_request_id IS NOT NULL;

CREATE TABLE approvals (
  id                 TEXT PRIMARY KEY,
  session_id         TEXT REFERENCES sessions(id) ON DELETE CASCADE,
  kind               TEXT NOT NULL CHECK (kind IN (
                       'fix_apply','test_fix_apply','test_generate_write','package_update',
                       'active_test_run','commit','push','pr_create','auto_plan_step',
                       'd_activate','d_extension_activate')),
  subject_type       TEXT NOT NULL,
  subject_id         TEXT NOT NULL,
  status             TEXT NOT NULL DEFAULT 'pending' CHECK (status IN (
                       'pending','approved','rejected','invalidated','executed','failed','cancelled')),
  payload_json       TEXT NOT NULL CHECK (json_valid(payload_json)),
  payload_hash       TEXT NOT NULL,
  confirmations_json TEXT CHECK (confirmations_json IS NULL OR json_valid(confirmations_json)),
  client_request_id  TEXT UNIQUE,
  requested_at       TEXT NOT NULL,
  decided_at         TEXT,
  decided_by         TEXT,
  executed_at        TEXT,
  invalidated_reason TEXT,
  result_json        TEXT CHECK (result_json IS NULL OR json_valid(result_json)),
  CHECK (session_id IS NOT NULL OR kind IN ('d_activate','d_extension_activate'))
);
CREATE INDEX idx_approvals_session_status ON approvals(session_id, status);

CREATE TABLE snapshots (
  id             TEXT PRIMARY KEY,
  session_id     TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id   TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
  purpose        TEXT NOT NULL CHECK (purpose IN (
                   'fix_apply','test_fix_apply','package_update','update_fix_apply','test_write')),
  ref_id         TEXT NOT NULL,
  dir_path       TEXT NOT NULL,
  manifest_json  TEXT NOT NULL CHECK (json_valid(manifest_json)),
  file_count     INTEGER NOT NULL,
  bytes          INTEGER NOT NULL,
  state          TEXT NOT NULL CHECK (state IN ('available','restored','pruned','failed')),
  created_at     TEXT NOT NULL,
  restored_at    TEXT,
  pruned_at      TEXT
);

CREATE TABLE fixes (
  id                       TEXT PRIMARY KEY,
  session_id               TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  finding_id               TEXT REFERENCES findings(id) ON DELETE SET NULL,
  test_result_id           TEXT,
  update_id                TEXT,
  origin                   TEXT NOT NULL CHECK (origin IN (
                             'ai_solve','ai_own_proposal','user_edited','ai_test_fix','ai_update_fix')),
  ai_call_id               TEXT REFERENCES ai_calls(id) ON DELETE SET NULL,
  state                    TEXT NOT NULL CHECK (state IN (
                             'proposed','rejected','invalidated','applied','failed','reverted')),
  base_manifest_json       TEXT NOT NULL CHECK (json_valid(base_manifest_json)),
  files_json               TEXT NOT NULL CHECK (json_valid(files_json)),
  diff_json                TEXT NOT NULL CHECK (json_valid(diff_json)),
  summary_added            INTEGER NOT NULL DEFAULT 0,
  summary_removed          INTEGER NOT NULL DEFAULT 0,
  guard_result             TEXT NOT NULL DEFAULT 'ok' CHECK (guard_result IN (
                             'ok','expectation_requires_confirm','blocked_test_removal_or_skip',
                             'blocked_only_directive','blocked_binary')),
  touches_tests            INTEGER NOT NULL DEFAULT 0 CHECK (touches_tests IN (0,1)),
  test_expectation_changed INTEGER NOT NULL DEFAULT 0 CHECK (test_expectation_changed IN (0,1)),
  approval_id              TEXT REFERENCES approvals(id) ON DELETE SET NULL,
  snapshot_id              TEXT REFERENCES snapshots(id) ON DELETE SET NULL,
  applied_at               TEXT,
  rescan_scan_id           TEXT REFERENCES scans(id) ON DELETE SET NULL,
  rescan_outcome           TEXT CHECK (rescan_outcome IS NULL OR rescan_outcome IN ('verified','still_open','unverified')),
  reverted_at              TEXT,
  invalidated_reason       TEXT,
  created_at               TEXT NOT NULL
);
CREATE INDEX idx_fixes_session_state ON fixes(session_id, state);

CREATE TABLE finding_decisions (
  id                   TEXT PRIMARY KEY,
  finding_id           TEXT NOT NULL REFERENCES findings(id) ON DELETE CASCADE,
  session_id           TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  option               TEXT NOT NULL CHECK (option IN ('solve','leave','apply_own','accept_risk','clear_decision')),
  status_before        TEXT NOT NULL CHECK (status_before IN (
                         'open','untouched_user_decision','risk_accepted','fixed_unverified','verified')),
  status_after         TEXT NOT NULL CHECK (status_after IN (
                         'open','untouched_user_decision','risk_accepted','fixed_unverified','verified')),
  user_note            TEXT,
  own_proposal_text    TEXT,
  ai_call_id           TEXT REFERENCES ai_calls(id) ON DELETE SET NULL,
  fix_id               TEXT REFERENCES fixes(id) ON DELETE SET NULL,
  approval_id          TEXT REFERENCES approvals(id) ON DELETE SET NULL,
  rescan_scan_id       TEXT REFERENCES scans(id) ON DELETE SET NULL,
  outcome              TEXT CHECK (outcome IS NULL OR outcome IN (
                         'not_applicable','applied','verified','still_open','unverified','reverted')),
  is_bulk              INTEGER NOT NULL DEFAULT 0 CHECK (is_bulk IN (0,1)),
  decided_by           TEXT NOT NULL,
  decided_at           TEXT NOT NULL,
  client_request_id    TEXT
);
CREATE INDEX idx_decisions_finding ON finding_decisions(finding_id, decided_at);
CREATE INDEX idx_decisions_client_req ON finding_decisions(client_request_id);
