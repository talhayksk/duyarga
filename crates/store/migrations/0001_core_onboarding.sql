-- 0001_core_onboarding.sql
-- Core tables needed by ticket #01 (architecture §4.2): settings, workspaces,
-- sessions, consents. Column names, types, CHECK and FK rules follow §4.2.

CREATE TABLE settings (
  key         TEXT PRIMARY KEY,
  value_json  TEXT NOT NULL CHECK (json_valid(value_json)),
  updated_at  TEXT NOT NULL
);

CREATE TABLE workspaces (
  id                  TEXT PRIMARY KEY,
  name                TEXT NOT NULL,
  path                TEXT NOT NULL UNIQUE,
  kind                TEXT NOT NULL CHECK (kind IN ('dotnet','angular','dotnet_angular','unsupported')),
  dotnet_tfm          TEXT,
  dotnet_sdk_pin      TEXT,
  angular_version     TEXT,
  is_git_repo         INTEGER NOT NULL DEFAULT 0 CHECK (is_git_repo IN (0,1)),
  git_remote_url      TEXT,
  git_remote_provider TEXT CHECK (git_remote_provider IN ('github','other')),
  git_default_branch  TEXT,
  last_opened_at      TEXT,
  created_at          TEXT NOT NULL,
  updated_at          TEXT NOT NULL
);

CREATE TABLE sessions (
  id                      TEXT PRIMARY KEY,
  workspace_id            TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
  title                   TEXT NOT NULL,
  status                  TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','completed','cancelled','interrupted')),
  started_at              TEXT NOT NULL,
  ended_at                TEXT,
  app_version             TEXT NOT NULL,
  kb_snapshot_version     TEXT,
  rule_pack_versions_json TEXT CHECK (rule_pack_versions_json IS NULL OR json_valid(rule_pack_versions_json))
);

CREATE TABLE consents (
  id                 TEXT PRIMARY KEY,
  kind               TEXT NOT NULL CHECK (kind IN ('privacy_onboarding','d_activation','d_institution_statement','extension_activation')),
  text_id            TEXT NOT NULL,
  text_version       TEXT NOT NULL,
  text_sha256        TEXT NOT NULL,
  subject_label      TEXT NOT NULL,
  granted            INTEGER NOT NULL CHECK (granted IN (0,1)),
  granted_at         TEXT NOT NULL,
  revoked_at         TEXT,
  related_session_id TEXT REFERENCES sessions(id) ON DELETE SET NULL
);

CREATE INDEX idx_sessions_workspace ON sessions(workspace_id, started_at DESC);
CREATE INDEX idx_consents_kind ON consents(kind, granted);
