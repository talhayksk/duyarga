-- 0009_generated_tests_and_fixes.sql  (schema 9, tickets #14/#16)
--
--  * new `generated_tests` table (architecture §4.4): AI-generated .NET test
--    proposals, their write approval, snapshot, auto-run link and state
--    (`proposed | approved_written | rejected | failed`);
--  * `ai_calls.purpose` CHECK gains `generate_tests` (`test_fix` already exists
--    from 0004). SQLite cannot ALTER a CHECK, so `ai_calls` is rebuilt with the
--    12-step method (same columns/FKs/indexes as 0006; `fixes.ai_call_id` and
--    `finding_decisions.ai_call_id` stay intact because the migration runner
--    disables foreign keys and runs `PRAGMA foreign_key_check` before COMMIT);
--  * `approvals.kind` CHECK gains `test_write` (existing values including the
--    0007 `active_run` spelling are kept); `approvals` is rebuilt likewise;
--  * `test_runs.trigger` column (`manual | generated_tests | fix_rerun |
--    update_verification`, architecture §4.4), existing rows default `manual`;
--  * `test_results.is_generated` flag (results of a generated-tests run);
--  * `fixes` columns for test fixes: `root_cause`, `rerun_run_id`,
--    `rerun_outcome` (`passed | failed | skipped`), `rerun_note`.
--    `snapshots.purpose` already accepts `test_write` and `test_fix_apply`
--    (0004), no change needed.
--
-- Additive deviations from the §4.4 listing for `generated_tests` (documented
-- in .team/07-build-be.md §19): `workspace_id`, `run_id`,
-- `test_expectation_changed`, `expectation_change_files_json`, `guard_result`;
-- `files_json` entries also carry the exact `content` and `base_sha256` so the
-- approved write can write and re-verify the proposed bytes without re-calling
-- the model.

-- Rebuild `ai_calls` with the additive `generate_tests` purpose.
CREATE TABLE ai_calls_new (
  id                     TEXT PRIMARY KEY,
  session_id             TEXT REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id           TEXT REFERENCES workspaces(id) ON DELETE RESTRICT,
  provider               TEXT NOT NULL CHECK (
                           provider IN ('openai','anthropic','google','gemini','azure_openai','openai_compatible')
                           OR provider GLOB 'cli:*'
                           OR provider GLOB 'local:http://127.0.0.1:*'),
  model                  TEXT NOT NULL,
  base_url               TEXT,
  purpose                TEXT NOT NULL CHECK (purpose IN (
                           'key_verify','finding_fix','own_proposal_to_diff','generate_tests',
                           'test_generate','test_fix','update_error_fix')),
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

INSERT INTO ai_calls_new (id, session_id, workspace_id, provider, model, base_url, purpose,
                          linked_entity_type, linked_entity_id, context_manifest_json, context_hash,
                          context_bytes, status, decided_at, decided_by, started_at, finished_at,
                          http_status, error_code, error_message, prompt_tokens, completion_tokens,
                          response_sha256, client_request_id, created_at)
  SELECT id, session_id, workspace_id, provider, model, base_url, purpose,
         linked_entity_type, linked_entity_id, context_manifest_json, context_hash,
         context_bytes, status, decided_at, decided_by, started_at, finished_at,
         http_status, error_code, error_message, prompt_tokens, completion_tokens,
         response_sha256, client_request_id, created_at FROM ai_calls;

DROP TABLE ai_calls;
ALTER TABLE ai_calls_new RENAME TO ai_calls;

CREATE INDEX idx_ai_calls_session ON ai_calls(session_id, status);
CREATE UNIQUE INDEX idx_ai_calls_client_req ON ai_calls(client_request_id)
  WHERE client_request_id IS NOT NULL;

-- Rebuild `approvals` with the additive `test_write` kind.
CREATE TABLE approvals_new (
  id                 TEXT PRIMARY KEY,
  session_id         TEXT REFERENCES sessions(id) ON DELETE CASCADE,
  kind               TEXT NOT NULL CHECK (kind IN (
                       'fix_apply','test_fix_apply','test_generate_write','test_write','package_update',
                       'active_run','active_test_run','commit','push','pr_create','auto_plan_step',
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

INSERT INTO approvals_new (id, session_id, kind, subject_type, subject_id, status, payload_json,
                           payload_hash, confirmations_json, client_request_id, requested_at,
                           decided_at, decided_by, executed_at, invalidated_reason, result_json)
  SELECT id, session_id, kind, subject_type, subject_id, status, payload_json,
         payload_hash, confirmations_json, client_request_id, requested_at,
         decided_at, decided_by, executed_at, invalidated_reason, result_json FROM approvals;

DROP TABLE approvals;
ALTER TABLE approvals_new RENAME TO approvals;

CREATE INDEX idx_approvals_session_status ON approvals(session_id, status);

-- Trigger + generated-result flag on the existing test tables.
ALTER TABLE test_runs ADD COLUMN trigger TEXT NOT NULL DEFAULT 'manual'
  CHECK (trigger IN ('manual','generated_tests','fix_rerun','update_verification'));
ALTER TABLE test_results ADD COLUMN is_generated INTEGER NOT NULL DEFAULT 0
  CHECK (is_generated IN (0,1));

-- Test-fix columns on `fixes` (existing finding fixes keep NULLs / `manual`).
ALTER TABLE fixes ADD COLUMN root_cause TEXT;
ALTER TABLE fixes ADD COLUMN rerun_run_id TEXT REFERENCES test_runs(id) ON DELETE SET NULL;
ALTER TABLE fixes ADD COLUMN rerun_outcome TEXT
  CHECK (rerun_outcome IS NULL OR rerun_outcome IN ('passed','failed','skipped'));
ALTER TABLE fixes ADD COLUMN rerun_note TEXT;

CREATE TABLE generated_tests (
  id                           TEXT PRIMARY KEY,
  session_id                   TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id                 TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
  target                       TEXT NOT NULL CHECK (target IN ('dotnet','angular_e2e')),
  ai_call_id                   TEXT REFERENCES ai_calls(id) ON DELETE SET NULL,
  selection_json               TEXT NOT NULL CHECK (json_valid(selection_json)),
  files_json                   TEXT NOT NULL CHECK (json_valid(files_json)),
  state                        TEXT NOT NULL CHECK (state IN ('proposed','approved_written','rejected','failed')),
  approval_id                  TEXT REFERENCES approvals(id) ON DELETE SET NULL,
  snapshot_id                  TEXT REFERENCES snapshots(id) ON DELETE SET NULL,
  run_id                       TEXT REFERENCES test_runs(id) ON DELETE SET NULL,
  guard_result                 TEXT NOT NULL DEFAULT 'ok' CHECK (guard_result IN (
                                 'ok','expectation_requires_confirm','blocked_test_removal_or_skip',
                                 'blocked_only_directive','blocked_binary')),
  test_expectation_changed     INTEGER NOT NULL DEFAULT 0 CHECK (test_expectation_changed IN (0,1)),
  expectation_change_files_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(expectation_change_files_json)),
  created_at                   TEXT NOT NULL,
  written_at                   TEXT
);
CREATE INDEX idx_generated_tests_session ON generated_tests(session_id, created_at ASC);
