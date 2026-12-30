-- Migration 0014 (schema 14): application update channel state
-- (architecture §4.5, §13.6 P0 / §14.2).
-- Single row (id = 1), not session-scoped: kept on "delete all data" (§4.5).
-- No row is seeded; the core synthesises the defaults until the first check.

CREATE TABLE app_update_state (
  id                INTEGER PRIMARY KEY CHECK (id = 1),
  channel           TEXT NOT NULL DEFAULT 'stable' CHECK (channel IN ('stable','beta')),
  current_version   TEXT NOT NULL,
  latest_version    TEXT,
  last_checked_at   TEXT,
  last_check_status TEXT NOT NULL DEFAULT 'idle' CHECK (last_check_status IN ('idle','up_to_date','available','offline','error')),
  state             TEXT NOT NULL DEFAULT 'idle' CHECK (state IN ('idle','downloading','ready','installing','failed')),
  signature_status  TEXT CHECK (signature_status IN ('pending','verified','rejected')),
  last_error        TEXT
);
