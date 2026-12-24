-- 0008_test_runs.sql  (schema 8, tickets #13/#15 existing-test execution)
--
-- Tables: `test_runs` (one execution of the user's existing .NET or Angular
-- tests) and `test_results` (one row per test outcome). Column names follow the
-- orchestrator brief and the §4.4 naming conventions (TEXT ids, UTC ISO-8601 ms
-- timestamps, JSON columns with `json_valid`, FK CASCADE/RESTRICT, indexes on
-- session_id / run_id). Outcomes are the single shared model
-- `passed | failed | skipped`; `skipped` is always separate and never "passed".
--
-- `framework` holds the two frameworks of this round (`dotnet`, `angular`);
-- Angular e2e (#17) adds its own migration later. `test_results.status` is the
-- column name of the outcome (`outcome` in the architecture text).

CREATE TABLE test_runs (
  id                TEXT PRIMARY KEY,
  session_id        TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id      TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
  framework         TEXT NOT NULL CHECK (framework IN ('dotnet','angular')),
  target            TEXT,
  filter            TEXT,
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
CREATE INDEX idx_test_runs_session ON test_runs(session_id, started_at DESC);
CREATE INDEX idx_test_runs_status  ON test_runs(status);

CREATE TABLE test_results (
  id                    TEXT PRIMARY KEY,
  run_id                TEXT NOT NULL REFERENCES test_runs(id) ON DELETE CASCADE,
  test_key              TEXT NOT NULL,
  name                  TEXT NOT NULL,
  framework             TEXT NOT NULL CHECK (framework IN ('dotnet','angular')),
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
  UNIQUE (run_id, test_key)
);
CREATE INDEX idx_test_results_run_outcome ON test_results(run_id, status);
CREATE INDEX idx_test_results_run         ON test_results(run_id);
