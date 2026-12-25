-- 0010_e2e_runs.sql  (schema 10, ticket #17 Angular e2e runs)
--
-- Angular UI/e2e runs (Playwright, generated or existing tests) reuse the
-- existing `test_runs` / `test_results` tables — `remaining_steps_json`,
-- `screenshot_path` and `output_excerpt` already exist from 0008 and
-- `generated_tests.target` already accepts `angular_e2e` from 0009.
-- Only the `framework` CHECKs gain the additive `angular_e2e` value.
-- SQLite cannot ALTER a CHECK, so both tables are rebuilt with the 12-step
-- method; the runner disables foreign keys for this migration and runs
-- `PRAGMA foreign_key_check` before COMMIT so `test_results.run_id`,
-- `generated_tests.run_id` and `fixes.rerun_run_id` links are preserved and
-- every existing row (including `skipped` results and the 0009 columns) is
-- copied unchanged.

CREATE TABLE test_runs_new (
  id                TEXT PRIMARY KEY,
  session_id        TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id      TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
  framework         TEXT NOT NULL CHECK (framework IN ('dotnet','angular','angular_e2e')),
  target            TEXT,
  filter            TEXT,
  trigger           TEXT NOT NULL DEFAULT 'manual'
                    CHECK (trigger IN ('manual','generated_tests','fix_rerun','update_verification')),
  status            TEXT NOT NULL CHECK (status IN (
                      'running','completed','failed','cancelled','build_failed',
                      'runner_missing','unsupported','crashed')),
  totals_passed     INTEGER NOT NULL DEFAULT 0 CHECK (totals_passed >= 0),
  totals_failed     INTEGER NOT NULL DEFAULT 0 CHECK (totals_failed >= 0),
  totals_skipped    INTEGER NOT NULL DEFAULT 0 CHECK (totals_skipped >= 0),
  totals_total      INTEGER NOT NULL DEFAULT 0 CHECK (totals_total >= 0),
  started_at        TEXT NOT NULL,
  finished_at       TEXT,
  duration_ms       INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
  error_code        TEXT,
  error_message     TEXT,
  created_at        TEXT NOT NULL
);

INSERT INTO test_runs_new (id, session_id, workspace_id, framework, target, filter, trigger,
                           status, totals_passed, totals_failed, totals_skipped, totals_total,
                           started_at, finished_at, duration_ms, error_code, error_message, created_at)
  SELECT id, session_id, workspace_id, framework, target, filter, "trigger",
         status, totals_passed, totals_failed, totals_skipped, totals_total,
         started_at, finished_at, duration_ms, error_code, error_message, created_at
  FROM test_runs;

DROP TABLE test_runs;
ALTER TABLE test_runs_new RENAME TO test_runs;

CREATE INDEX idx_test_runs_session ON test_runs(session_id, started_at DESC);
CREATE INDEX idx_test_runs_status  ON test_runs(status);

CREATE TABLE test_results_new (
  id                    TEXT PRIMARY KEY,
  run_id                TEXT NOT NULL REFERENCES test_runs(id) ON DELETE CASCADE,
  test_key              TEXT NOT NULL,
  name                  TEXT NOT NULL,
  framework             TEXT NOT NULL CHECK (framework IN ('dotnet','angular','angular_e2e')),
  status                TEXT NOT NULL CHECK (status IN ('passed','failed','skipped')),
  duration_ms           INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
  failure_message       TEXT,
  location_file         TEXT,
  location_line         INTEGER CHECK (location_line IS NULL OR location_line > 0),
  stack_trace           TEXT,
  remaining_steps_json  TEXT CHECK (remaining_steps_json IS NULL OR json_valid(remaining_steps_json)),
  screenshot_path       TEXT,
  output_excerpt        TEXT,
  created_at            TEXT NOT NULL,
  is_generated          INTEGER NOT NULL DEFAULT 0 CHECK (is_generated IN (0,1)),
  UNIQUE (run_id, test_key)
);

INSERT INTO test_results_new (id, run_id, test_key, name, framework, status, duration_ms,
                              failure_message, location_file, location_line, stack_trace,
                              remaining_steps_json, screenshot_path, output_excerpt, created_at,
                              is_generated)
  SELECT id, run_id, test_key, name, framework, status, duration_ms,
         failure_message, location_file, location_line, stack_trace,
         remaining_steps_json, screenshot_path, output_excerpt, created_at,
         is_generated
  FROM test_results;

DROP TABLE test_results;
ALTER TABLE test_results_new RENAME TO test_results;

CREATE INDEX idx_test_results_run_outcome ON test_results(run_id, status);
CREATE INDEX idx_test_results_run         ON test_results(run_id);
