-- 0003_kb_update_runs.sql
-- Update history for the knowledge-base / rule-pack updater (ticket #05,
-- architecture §4.3 `update_runs`). `trigger` is a keyword, so it is quoted.

CREATE TABLE update_runs (
  id            TEXT PRIMARY KEY,
  kind          TEXT NOT NULL CHECK (kind IN ('kb','rule_pack','version_metadata','app')),
  "trigger"     TEXT NOT NULL CHECK ("trigger" IN ('auto','manual')),
  started_at    TEXT NOT NULL,
  finished_at   TEXT,
  status        TEXT NOT NULL CHECK (status IN ('running','succeeded','failed','no_update','offline')),
  from_version  TEXT,
  to_version    TEXT,
  source        TEXT,
  bytes_in      INTEGER DEFAULT 0,
  error_code    TEXT,
  error_message TEXT
);

CREATE INDEX idx_update_runs_started ON update_runs(started_at DESC, id DESC);
