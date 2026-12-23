-- 0007_active_testing.sql  (schema 7, tickets #11/#12 authorized active testing)
--
-- Tables: the per-workspace written authorization record (`authorizations`),
-- the runs (`active_runs`), every request actually sent (`active_test_requests`)
-- and the evidence rows that tie a finding to the request that proved it
-- (`active_test_evidence`). Column names follow the architect's brief and
-- architecture §4.4 naming conventions (TEXT ids, JSON columns with
-- `json_valid`, FK CASCADE/RESTRICT/SET NULL, indexes on run_id/session_id).
--
-- `approvals.kind` gains the `active_run` value used by `run.prepare` →
-- `approvals.decide`; SQLite cannot ALTER a CHECK constraint, so `approvals` is
-- rebuilt with the 12-step method. `fixes.approval_id` and
-- `finding_decisions.approval_id` reference `approvals(id) ON DELETE SET NULL`,
-- therefore the migration runs with `PRAGMA foreign_keys=OFF` (see
-- `Migration.foreign_keys_off`) and `PRAGMA foreign_key_check` verifies the
-- result before COMMIT. The architecture's `active_test_run` spelling stays
-- accepted so no existing row or fixture becomes invalid.

CREATE TABLE authorizations (
  id                 TEXT PRIMARY KEY,
  workspace_id       TEXT NOT NULL UNIQUE REFERENCES workspaces(id) ON DELETE CASCADE,
  targets_json       TEXT NOT NULL CHECK (json_valid(targets_json)),
  scope_hash         TEXT NOT NULL,
  statement_version  TEXT NOT NULL,
  confirm_ownership  INTEGER NOT NULL CHECK (confirm_ownership = 1),
  confirm_terms      INTEGER NOT NULL CHECK (confirm_terms = 1),
  accepted_by        TEXT NOT NULL,
  accepted_at        TEXT NOT NULL
);

CREATE TABLE active_runs (
  id                      TEXT PRIMARY KEY,
  session_id              TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id            TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
  authorization_id        TEXT NOT NULL REFERENCES authorizations(id) ON DELETE RESTRICT,
  approval_id             TEXT REFERENCES approvals(id) ON DELETE SET NULL,
  scope_hash              TEXT NOT NULL,
  check_classes_json      TEXT NOT NULL CHECK (json_valid(check_classes_json)),
  budget_requests         INTEGER NOT NULL CHECK (budget_requests BETWEEN 1 AND 1000),
  rate_limit_per_sec      INTEGER NOT NULL CHECK (rate_limit_per_sec BETWEEN 1 AND 20),
  protected_paths_json    TEXT NOT NULL CHECK (json_valid(protected_paths_json)),
  reflection_probes_json  TEXT NOT NULL CHECK (json_valid(reflection_probes_json)),
  status                  TEXT NOT NULL CHECK (status IN (
                            'running','completed','stopped','stopped_out_of_scope','failed')),
  stop_reason             TEXT,
  requests_sent           INTEGER NOT NULL DEFAULT 0 CHECK (requests_sent >= 0),
  findings_count          INTEGER NOT NULL DEFAULT 0 CHECK (findings_count >= 0),
  last_request_summary    TEXT,
  started_at              TEXT NOT NULL,
  finished_at             TEXT
);
CREATE INDEX idx_active_runs_session ON active_runs(session_id, started_at DESC);
CREATE INDEX idx_active_runs_status  ON active_runs(status);

CREATE TABLE active_test_requests (
  id                    TEXT PRIMARY KEY,
  run_id                TEXT NOT NULL REFERENCES active_runs(id) ON DELETE CASCADE,
  seq                   INTEGER NOT NULL,
  check_class           TEXT NOT NULL CHECK (check_class IN (
                          'security_headers_config','tls_basics','auth_required_probe','input_reflection_probe')),
  method                TEXT NOT NULL CHECK (method IN ('GET','HEAD','OPTIONS','TLS')),
  url                   TEXT NOT NULL,
  host                  TEXT NOT NULL,
  request_summary_json  TEXT NOT NULL CHECK (json_valid(request_summary_json)),
  response_summary_json TEXT CHECK (response_summary_json IS NULL OR json_valid(response_summary_json)),
  status_code           INTEGER,
  duration_ms           INTEGER,
  created_at            TEXT NOT NULL,
  UNIQUE (run_id, seq)
);
CREATE INDEX idx_active_requests_run ON active_test_requests(run_id, seq);

CREATE TABLE active_test_evidence (
  id                      TEXT PRIMARY KEY,
  run_id                  TEXT NOT NULL REFERENCES active_runs(id) ON DELETE CASCADE,
  request_id              TEXT REFERENCES active_test_requests(id) ON DELETE SET NULL,
  finding_id              TEXT NOT NULL UNIQUE REFERENCES findings(id) ON DELETE CASCADE,
  check_class             TEXT NOT NULL CHECK (check_class IN (
                            'security_headers_config','tls_basics','auth_required_probe','input_reflection_probe')),
  summary                 TEXT NOT NULL,
  reproduction_steps_json TEXT NOT NULL CHECK (json_valid(reproduction_steps_json)),
  created_at              TEXT NOT NULL
);
CREATE INDEX idx_active_evidence_run     ON active_test_evidence(run_id);
CREATE INDEX idx_active_evidence_finding ON active_test_evidence(finding_id);

-- Rebuild `approvals` with the additive `kind` value `active_run`.
CREATE TABLE approvals_new (
  id                 TEXT PRIMARY KEY,
  session_id         TEXT REFERENCES sessions(id) ON DELETE CASCADE,
  kind               TEXT NOT NULL CHECK (kind IN (
                       'fix_apply','test_fix_apply','test_generate_write','package_update',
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
