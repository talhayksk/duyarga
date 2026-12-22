-- 0005_reports.sql
-- Evidence report export log (ticket #10, architecture §4.5 `reports`). The
-- columns follow the round-4 contract: id, session_id, format, target_path,
-- bytes, sha256, created_at. Rows are deleted with their session (CASCADE).

CREATE TABLE reports (
  id          TEXT PRIMARY KEY,
  session_id  TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  format      TEXT NOT NULL CHECK (format IN ('pdf','html','markdown')),
  target_path TEXT NOT NULL,
  bytes       INTEGER NOT NULL,
  sha256      TEXT NOT NULL,
  created_at  TEXT NOT NULL
);
CREATE INDEX idx_reports_session ON reports(session_id, created_at DESC, id DESC);
