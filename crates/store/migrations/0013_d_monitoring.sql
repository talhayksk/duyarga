-- Migration 0013 (schema 13): module D (outbound data monitoring) — service
-- state, monitoring periods, captured outbound events, browser-extension
-- submissions and extension installations (architecture §4.5, §4.6, §13.3).
-- `approvals` / `consents` are not rebuilt (`d_activate` is already allowed).
-- No `d_ipc_token` table: the token is the file `{data_dir}/d_ipc_token` (D9).

CREATE TABLE d_service_state (
  id                 INTEGER PRIMARY KEY CHECK (id = 1),
  state              TEXT NOT NULL CHECK (state IN ('disabled','enabling','enabled','stopping','error')),
  consent_id         TEXT REFERENCES consents(id) ON DELETE RESTRICT,
  platform           TEXT NOT NULL CHECK (platform IN ('windows','macos','linux')),
  service_version    TEXT,
  permissions_json   TEXT CHECK (permissions_json IS NULL OR json_valid(permissions_json)),
  enabled_at         TEXT,
  started_at         TEXT,
  stopped_at         TEXT,
  last_event_at      TEXT,
  lost_events        INTEGER NOT NULL DEFAULT 0,
  last_error_code    TEXT,
  last_error_message TEXT
);

CREATE TABLE d_monitoring_periods (
  id             TEXT PRIMARY KEY,
  started_at     TEXT NOT NULL,
  ended_at       TEXT,
  stop_reason    TEXT CHECK (stop_reason IN ('user_stop','uninstall','upgrade','crash','permission_revoked')),
  records_action TEXT NOT NULL DEFAULT 'pending' CHECK (records_action IN ('pending','kept','deleted')),
  event_count    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE d_events (
  id                 INTEGER PRIMARY KEY AUTOINCREMENT,
  event_uuid         TEXT NOT NULL UNIQUE,
  period_id          TEXT REFERENCES d_monitoring_periods(id) ON DELETE SET NULL,
  ts_utc             TEXT NOT NULL,
  app_name           TEXT NOT NULL,
  app_path           TEXT,
  app_signer         TEXT,
  app_bundle_id      TEXT,
  pid                INTEGER,
  dest_host          TEXT,
  dest_host_source   TEXT NOT NULL DEFAULT 'unknown' CHECK (dest_host_source IN ('dns','sni','flow_hostname','unknown')),
  dest_sni           TEXT,
  dest_ip            TEXT,
  dest_port          INTEGER,
  protocol           TEXT NOT NULL DEFAULT 'unknown' CHECK (protocol IN ('tcp','udp','quic','unknown')),
  direction          TEXT NOT NULL DEFAULT 'outbound' CHECK (direction IN ('outbound')),
  bytes_out          INTEGER NOT NULL DEFAULT 0,
  bytes_quality      TEXT NOT NULL CHECK (bytes_quality IN ('exact','approximate','unavailable')),
  capture_backend    TEXT NOT NULL CHECK (capture_backend IN ('win_etw_kernel_network','macos_ne_filter','linux_ebpf','unknown')),
  content_visibility TEXT NOT NULL DEFAULT 'not_visible' CHECK (content_visibility IN ('not_visible')),
  agent_version      TEXT NOT NULL,
  created_at         TEXT NOT NULL
);

CREATE TABLE d_extension_events (
  id                TEXT PRIMARY KEY,
  period_id         TEXT REFERENCES d_monitoring_periods(id) ON DELETE SET NULL,
  ts_utc            TEXT NOT NULL,
  browser           TEXT NOT NULL CHECK (browser IN ('chrome','edge','firefox')),
  extension_version TEXT NOT NULL,
  site_host         TEXT NOT NULL,
  kind              TEXT NOT NULL CHECK (kind IN ('form_submit','xhr_submit')),
  field_types_json  TEXT NOT NULL CHECK (json_valid(field_types_json)),
  files_json        TEXT CHECK (files_json IS NULL OR json_valid(files_json)),
  UNIQUE (ts_utc, browser, site_host, kind)
);

CREATE TABLE d_extension_installations (
  browser           TEXT PRIMARY KEY CHECK (browser IN ('chrome','edge','firefox')),
  state             TEXT NOT NULL CHECK (state IN ('not_installed','installed_disabled','enabled')),
  extension_version TEXT,
  connected_at      TEXT,
  last_seen_at      TEXT,
  disabled_at       TEXT,
  consent_id        TEXT REFERENCES consents(id) ON DELETE SET NULL
);

CREATE INDEX idx_d_events_ts          ON d_events(ts_utc DESC);
CREATE INDEX idx_d_events_app_ts      ON d_events(app_name, ts_utc DESC);
CREATE INDEX idx_d_events_host_ts     ON d_events(dest_host, ts_utc DESC);
CREATE INDEX idx_d_events_ip_ts       ON d_events(dest_ip, ts_utc DESC);
CREATE INDEX idx_d_events_period      ON d_events(period_id);
CREATE INDEX idx_d_events_period_ts   ON d_events(period_id, ts_utc);
CREATE INDEX idx_d_ext_events_ts      ON d_extension_events(ts_utc DESC);
CREATE INDEX idx_d_ext_events_period  ON d_extension_events(period_id);
