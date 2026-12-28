-- 0011_packages_updates.sql  (schema 11, tickets #18/#19/#20)
--
-- Package inventory/advisories (#18), approved update with verification and
-- revert (#19) and post-update AI error analysis + fix (#20).
--
--  * new tables per architecture §4.4: `package_inventories`, `inventory_items`,
--    `package_advisories`, `update_plans`, `update_plan_items`, `updates`;
--  * `inventory_items.knowledge` additive column (`known | partial | unknown`);
--  * `updates` stores the plan items / recorded steps / changed files / diff /
--    build+test results as JSON columns so `packages.update.get` needs no join
--    across steps;
--  * `ai_calls.purpose` CHECK gains `update_fix` (SQLite cannot ALTER a CHECK →
--    `ai_calls` is rebuilt; the migration runner disables foreign keys and runs
--    `PRAGMA foreign_key_check` before COMMIT, so `fixes.ai_call_id` and
--    `finding_decisions.ai_call_id` stay intact);
--  * `approvals.kind` CHECK gains `update_fix_apply` (`package_update` already
--    exists since 0004); `approvals` is rebuilt likewise;
--  * `snapshots.purpose` already accepts `package_update` and `update_fix_apply`
--    (0004), `fixes.origin` already accepts `ai_update_fix` (0004) and
--    `fixes.update_id` already exists (0004) — only an index is added.

CREATE TABLE package_inventories (
  id                 TEXT PRIMARY KEY,
  session_id         TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id       TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
  state              TEXT NOT NULL CHECK (state IN ('complete','partial','failed')),
  dotnet_tfm_json    TEXT CHECK (dotnet_tfm_json IS NULL OR json_valid(dotnet_tfm_json)),
  dotnet_sdk_json    TEXT CHECK (dotnet_sdk_json IS NULL OR json_valid(dotnet_sdk_json)),
  sdk_guidance_json  TEXT CHECK (sdk_guidance_json IS NULL OR json_valid(sdk_guidance_json)),
  angular_version    TEXT,
  lockfiles_json     TEXT CHECK (lockfiles_json IS NULL OR json_valid(lockfiles_json)),
  summary_json       TEXT CHECK (summary_json IS NULL OR json_valid(summary_json)),
  notes_json         TEXT CHECK (notes_json IS NULL OR json_valid(notes_json)),
  created_at         TEXT NOT NULL
);
CREATE INDEX idx_package_inventories_session ON package_inventories(session_id, created_at DESC);
CREATE INDEX idx_package_inventories_workspace ON package_inventories(workspace_id, created_at DESC);

CREATE TABLE inventory_items (
  id                TEXT PRIMARY KEY,
  inventory_id      TEXT NOT NULL REFERENCES package_inventories(id) ON DELETE CASCADE,
  ecosystem         TEXT NOT NULL CHECK (ecosystem IN ('nuget','npm')),
  name              TEXT NOT NULL,
  installed_version TEXT,
  requested_range   TEXT,
  is_direct         INTEGER NOT NULL DEFAULT 1 CHECK (is_direct IN (0,1)),
  is_dev            INTEGER NOT NULL DEFAULT 0 CHECK (is_dev IN (0,1)),
  latest_version    TEXT,
  latest_source     TEXT NOT NULL DEFAULT 'unknown' CHECK (latest_source IN ('registry','kb','unknown')),
  proposed_version  TEXT,
  update_type       TEXT NOT NULL DEFAULT 'unknown' CHECK (update_type IN ('none','patch','minor','major','unknown')),
  is_outdated       INTEGER NOT NULL DEFAULT 0 CHECK (is_outdated IN (0,1)),
  advisory_count    INTEGER NOT NULL DEFAULT 0,
  source_file       TEXT,
  dependency_kind   TEXT,
  knowledge         TEXT NOT NULL DEFAULT 'unknown' CHECK (knowledge IN ('known','partial','unknown')),
  seq               INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_inventory_items_inventory ON inventory_items(inventory_id, seq);

CREATE TABLE package_advisories (
  id                  TEXT PRIMARY KEY,
  inventory_item_id   TEXT NOT NULL REFERENCES inventory_items(id) ON DELETE CASCADE,
  osv_id              TEXT NOT NULL,
  aliases_json        TEXT NOT NULL CHECK (json_valid(aliases_json)),
  cve_ids_json        TEXT NOT NULL CHECK (json_valid(cve_ids_json)),
  summary             TEXT,
  severity            TEXT NOT NULL CHECK (severity IN ('critical','high','medium','low','info','unknown')),
  severity_source     TEXT,
  cvss_score          REAL,
  cvss_vector         TEXT,
  kev                 INTEGER CHECK (kev IS NULL OR kev IN (0,1)),
  kev_due_date        TEXT,
  epss_score          REAL,
  epss_percentile     REAL,
  fixed_versions_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(fixed_versions_json)),
  kb_snapshot_version TEXT NOT NULL,
  knowledge           TEXT NOT NULL CHECK (knowledge IN ('known','partial','unknown'))
);
CREATE INDEX idx_package_advisories_item ON package_advisories(inventory_item_id);

CREATE TABLE update_plans (
  id            TEXT PRIMARY KEY,
  session_id    TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  inventory_id  TEXT NOT NULL REFERENCES package_inventories(id) ON DELETE CASCADE,
  state         TEXT NOT NULL CHECK (state IN ('proposed','approved','running','applied','verified',
                          'unverified','reverted','cancelled','failed')),
  has_major     INTEGER NOT NULL DEFAULT 0 CHECK (has_major IN (0,1)),
  files_json    TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(files_json)),
  created_at    TEXT NOT NULL,
  decided_at    TEXT
);
CREATE INDEX idx_update_plans_inventory ON update_plans(inventory_id);

CREATE TABLE update_plan_items (
  id                TEXT PRIMARY KEY,
  plan_id           TEXT NOT NULL REFERENCES update_plans(id) ON DELETE CASCADE,
  inventory_item_id TEXT NOT NULL REFERENCES inventory_items(id) ON DELETE CASCADE,
  package           TEXT NOT NULL,
  ecosystem         TEXT NOT NULL CHECK (ecosystem IN ('nuget','npm')),
  from_version      TEXT NOT NULL,
  to_version        TEXT NOT NULL,
  update_type       TEXT NOT NULL CHECK (update_type IN ('patch','minor','major'))
);
CREATE INDEX idx_update_plan_items_plan ON update_plan_items(plan_id);

CREATE TABLE updates (
  id                    TEXT PRIMARY KEY,
  plan_id               TEXT NOT NULL REFERENCES update_plans(id) ON DELETE CASCADE,
  session_id            TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  inventory_id          TEXT NOT NULL REFERENCES package_inventories(id) ON DELETE CASCADE,
  approval_id           TEXT REFERENCES approvals(id) ON DELETE SET NULL,
  snapshot_id           TEXT REFERENCES snapshots(id) ON DELETE SET NULL,
  state                 TEXT NOT NULL CHECK (state IN ('proposed','approved','running','applied','verified',
                          'unverified','reverted','cancelled','failed')),
  has_major             INTEGER NOT NULL DEFAULT 0 CHECK (has_major IN (0,1)),
  items_json            TEXT NOT NULL CHECK (json_valid(items_json)),
  files_json            TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(files_json)),
  steps_json            TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(steps_json)),
  diff                  TEXT,
  build_ok              INTEGER CHECK (build_ok IS NULL OR build_ok IN (0,1)),
  test_summary_json     TEXT CHECK (test_summary_json IS NULL OR json_valid(test_summary_json)),
  error_code            TEXT,
  error_message         TEXT,
  guidance              TEXT,
  dotnet_test_run_id    TEXT REFERENCES test_runs(id) ON DELETE SET NULL,
  angular_test_run_id   TEXT REFERENCES test_runs(id) ON DELETE SET NULL,
  created_at            TEXT NOT NULL,
  started_at            TEXT,
  finished_at           TEXT,
  reverted_at           TEXT
);
CREATE INDEX idx_updates_session ON updates(session_id, created_at DESC);
CREATE INDEX idx_updates_inventory ON updates(inventory_id);
CREATE INDEX idx_updates_state ON updates(state);
CREATE INDEX idx_fixes_update ON fixes(update_id);

-- Rebuild `ai_calls` with the additive `update_fix` purpose.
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
                           'test_generate','test_fix','update_error_fix','update_fix')),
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

-- Rebuild `approvals` with the additive `update_fix_apply` kind.
CREATE TABLE approvals_new (
  id                 TEXT PRIMARY KEY,
  session_id         TEXT REFERENCES sessions(id) ON DELETE CASCADE,
  kind               TEXT NOT NULL CHECK (kind IN (
                       'fix_apply','test_fix_apply','test_generate_write','test_write','package_update',
                       'update_fix_apply','active_run','active_test_run','commit','push','pr_create',
                       'auto_plan_step','d_activate','d_extension_activate')),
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
