-- 0002_module_a_scan.sql
-- Module A tables needed by ticket #02 (architecture §4.3): knowledge base
-- snapshots, rule packs, scans, findings. Column names, types, CHECK, FK rules
-- and indexes follow §4.3 / §4.6.

CREATE TABLE kb_snapshots (
  id                   TEXT PRIMARY KEY,
  version              TEXT NOT NULL UNIQUE,
  built_at             TEXT NOT NULL,
  activated_at         TEXT,
  state                TEXT NOT NULL CHECK (state IN ('staged','active','superseded','failed')),
  origin               TEXT NOT NULL CHECK (origin IN ('bundled_seed','downloaded')),
  source_manifest_json TEXT NOT NULL CHECK (json_valid(source_manifest_json)),
  ecosystems_json      TEXT NOT NULL CHECK (json_valid(ecosystems_json)),
  counts_json          TEXT NOT NULL CHECK (json_valid(counts_json)),
  manifest_sha256      TEXT NOT NULL,
  signature_status     TEXT NOT NULL CHECK (signature_status IN ('bundled_seed','signed_ok','unsigned_https')),
  db_path              TEXT NOT NULL
);

CREATE TABLE rule_packs (
  id                 TEXT PRIMARY KEY,
  pack_id            TEXT NOT NULL CHECK (pack_id IN ('dotnet_csharp','angular_ts')),
  version            TEXT NOT NULL,
  language           TEXT NOT NULL CHECK (language IN ('csharp','typescript')),
  engine_min_version TEXT NOT NULL,
  rule_count         INTEGER NOT NULL,
  sha256             TEXT NOT NULL,
  signature_status   TEXT NOT NULL CHECK (signature_status IN ('bundled_seed','verified','unverified')),
  signer_key_id      TEXT,
  installed_at       TEXT NOT NULL,
  activated_at       TEXT,
  state              TEXT NOT NULL CHECK (state IN ('staged','active','superseded','rejected')),
  UNIQUE (pack_id, version)
);

CREATE TABLE scans (
  id                      TEXT PRIMARY KEY,
  session_id              TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id            TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
  kind                    TEXT NOT NULL CHECK (kind IN ('passive','rescan')),
  trigger                 TEXT NOT NULL CHECK (trigger IN ('user','verification')),
  parents_json            TEXT CHECK (parents_json IS NULL OR json_valid(parents_json)),
  status                  TEXT NOT NULL CHECK (status IN ('running','completed','cancelled','failed','interrupted')),
  started_at              TEXT NOT NULL,
  finished_at             TEXT,
  duration_ms             INTEGER,
  files_total             INTEGER,
  files_scanned           INTEGER,
  files_skipped_json      TEXT CHECK (files_skipped_json IS NULL OR json_valid(files_skipped_json)),
  kb_snapshot_version     TEXT NOT NULL,
  rule_pack_versions_json TEXT NOT NULL CHECK (json_valid(rule_pack_versions_json)),
  summary_json            TEXT CHECK (summary_json IS NULL OR json_valid(summary_json)),
  error_code              TEXT,
  error_message           TEXT
);

CREATE TABLE findings (
  id                    TEXT PRIMARY KEY,
  session_id            TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id          TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
  origin                TEXT NOT NULL CHECK (origin IN ('code','secret','dependency','active')),
  rule_id               TEXT,
  rule_pack_version     TEXT,
  title                 TEXT NOT NULL,
  description           TEXT NOT NULL,
  why                   TEXT,
  fix_guidance_json     TEXT CHECK (fix_guidance_json IS NULL OR json_valid(fix_guidance_json)),
  cwe_id                TEXT,
  cwe_title             TEXT,
  category              TEXT,
  severity              TEXT NOT NULL CHECK (severity IN ('critical','high','medium','low','info','unknown')),
  severity_source       TEXT,
  confidence            TEXT CHECK (confidence IN ('high','medium','low')),
  file_path             TEXT,
  start_line            INTEGER,
  end_line              INTEGER,
  location_json         TEXT NOT NULL CHECK (json_valid(location_json)),
  snippet_masked        TEXT,
  snippet_sha256        TEXT,
  dependency_json       TEXT CHECK (dependency_json IS NULL OR json_valid(dependency_json)),
  fingerprint           TEXT NOT NULL,
  status                TEXT NOT NULL DEFAULT 'open' CHECK (status IN (
                          'open','untouched_user_decision','risk_accepted','fixed_unverified','verified')),
  status_note           TEXT,
  first_scan_id         TEXT REFERENCES scans(id) ON DELETE SET NULL,
  last_scan_id          TEXT REFERENCES scans(id) ON DELETE SET NULL,
  verified_by_scan_id   TEXT REFERENCES scans(id) ON DELETE SET NULL,
  supersedes_finding_id TEXT REFERENCES findings(id) ON DELETE SET NULL,
  first_seen_at         TEXT NOT NULL,
  last_seen_at          TEXT NOT NULL,
  verified_at           TEXT,
  fixed_at              TEXT,
  created_at            TEXT NOT NULL,
  updated_at            TEXT NOT NULL
);

CREATE INDEX idx_findings_session_sev  ON findings(session_id, severity, status);
CREATE INDEX idx_findings_session_file ON findings(session_id, file_path);
CREATE INDEX idx_findings_fingerprint  ON findings(session_id, fingerprint);
CREATE INDEX idx_findings_rule_file    ON findings(session_id, rule_id, file_path);
