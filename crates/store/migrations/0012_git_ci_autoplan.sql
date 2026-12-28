-- 0012_git_ci_autoplan.sql  (schema 12, tickets #21/#22/#23)
--
-- Module C foundations: GitHub connection + approved branch/commit/push (#21),
-- approved PR + CI watching (#22) and the deterministic "auto select" plan (#23).
--
--  * new tables per architecture �4.5: `git_actions`, `auto_plans`,
--    `auto_plan_steps`, `pr_records`, `ci_polls`;
--  * additive columns on `auto_plan_steps` (`error_message`, `result_summary`)
--    so `autoPlan.get` needs no extra join;
--  * `approvals.kind` CHECK gains the four git approval kinds
--    (`git_branch_create`, `git_commit`, `git_push`, `git_pr_create`) - SQLite
--    cannot ALTER a CHECK, so `approvals` is rebuilt; the migration runner
--    disables foreign keys and runs `PRAGMA foreign_key_check` before COMMIT,
--    so every existing approval row and its references stay intact.
--
-- Note: the module D tables of architecture �4.5 (`d_service_state`, ...) move
-- to migration 0013; see the build report for this deliberate renumbering.

CREATE TABLE git_actions (
  id             TEXT PRIMARY KEY,
  session_id     TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  approval_id    TEXT REFERENCES approvals(id) ON DELETE SET NULL,
  kind           TEXT NOT NULL CHECK (kind IN ('branch_create','commit','push','pr_create')),
  status         TEXT NOT NULL CHECK (status IN ('succeeded','failed','blocked','cancelled')),
  files_json     TEXT CHECK (files_json IS NULL OR json_valid(files_json)),
  branch         TEXT,
  remote         TEXT,
  remote_url     TEXT,
  commit_sha     TEXT,
  pr_number      INTEGER,
  pr_url         TEXT,
  output_summary TEXT,
  error_code     TEXT,
  error_message  TEXT,
  started_at     TEXT NOT NULL,
  finished_at    TEXT
);
CREATE INDEX idx_git_actions_session ON git_actions(session_id, started_at DESC);
CREATE INDEX idx_git_actions_approval ON git_actions(approval_id);

CREATE TABLE auto_plans (
  id            TEXT PRIMARY KEY,
  session_id    TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  state         TEXT NOT NULL CHECK (state IN ('proposed','in_progress','completed','stopped_failed','rejected','closed')),
  base_head_sha TEXT NOT NULL,
  created_at    TEXT NOT NULL,
  closed_at     TEXT,
  close_reason  TEXT
);
CREATE INDEX idx_auto_plans_session ON auto_plans(session_id, created_at DESC);
CREATE INDEX idx_auto_plans_state ON auto_plans(state);

CREATE TABLE auto_plan_steps (
  id             TEXT PRIMARY KEY,
  plan_id        TEXT NOT NULL REFERENCES auto_plans(id) ON DELETE CASCADE,
  ord            INTEGER NOT NULL,
  kind           TEXT NOT NULL CHECK (kind IN ('branch_create','commit','push','pr_create','ci_watch')),
  params_json    TEXT NOT NULL CHECK (json_valid(params_json)),
  params_edited  INTEGER NOT NULL DEFAULT 0 CHECK (params_edited IN (0,1)),
  state          TEXT NOT NULL CHECK (state IN ('awaiting_approval','approved','running','succeeded','failed','stopped','rejected','skipped')),
  approval_id    TEXT REFERENCES approvals(id) ON DELETE SET NULL,
  git_action_id  TEXT REFERENCES git_actions(id) ON DELETE SET NULL,
  error_message  TEXT,
  result_summary TEXT,
  UNIQUE (plan_id, ord)
);
CREATE INDEX idx_auto_plan_steps_plan ON auto_plan_steps(plan_id, ord);
CREATE INDEX idx_auto_plan_steps_state ON auto_plan_steps(state);

CREATE TABLE pr_records (
  id                   TEXT PRIMARY KEY,
  session_id           TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id         TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
  git_action_id        TEXT REFERENCES git_actions(id) ON DELETE SET NULL,
  number               INTEGER NOT NULL,
  url                  TEXT NOT NULL,
  title                TEXT NOT NULL,
  head_branch          TEXT NOT NULL,
  base_branch          TEXT NOT NULL,
  -- Additive (#22): where to poll CI for this PR without re-reading the workspace.
  repo_owner           TEXT,
  repo_name            TEXT,
  remote_name          TEXT,
  head_sha             TEXT,
  state                TEXT NOT NULL CHECK (state IN ('open','closed','merged')),
  last_ci_status       TEXT NOT NULL DEFAULT 'unknown' CHECK (last_ci_status IN ('pending','passed','failed','unknown')),
  last_ci_checked_at   TEXT,
  last_ci_summary_json TEXT CHECK (last_ci_summary_json IS NULL OR json_valid(last_ci_summary_json)),
  UNIQUE (workspace_id, number)
);
CREATE INDEX idx_pr_records_workspace ON pr_records(workspace_id, number);
CREATE INDEX idx_pr_records_session ON pr_records(session_id);

CREATE TABLE ci_polls (
  id                  TEXT PRIMARY KEY,
  pr_id               TEXT NOT NULL REFERENCES pr_records(id) ON DELETE CASCADE,
  polled_at           TEXT NOT NULL,
  overall             TEXT NOT NULL CHECK (overall IN ('pending','passed','failed','unknown')),
  failed_step_name    TEXT,
  failed_step_url     TEXT,
  failed_step_summary TEXT,
  checks_json         TEXT CHECK (checks_json IS NULL OR json_valid(checks_json)),
  error               TEXT
);
CREATE INDEX idx_ci_polls_pr ON ci_polls(pr_id, polled_at DESC);

-- Rebuild `approvals` with the four git approval kinds (existing rows kept as-is).
CREATE TABLE approvals_new (
  id                 TEXT PRIMARY KEY,
  session_id         TEXT REFERENCES sessions(id) ON DELETE CASCADE,
  kind               TEXT NOT NULL CHECK (kind IN (
                       'fix_apply','test_fix_apply','test_generate_write','test_write','package_update',
                       'update_fix_apply','active_run','active_test_run','commit','push','pr_create',
                       'auto_plan_step','d_activate','d_extension_activate',
                       'git_branch_create','git_commit','git_push','git_pr_create')),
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
