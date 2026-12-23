-- 0006_ai_local_connections.sql  (schema 6, #33 local AI discovery)
--
-- Extends the provider CHECK of `ai_connections` and `ai_calls` with the two
-- new connection families (`cli:<agent>` and `local:http://127.0.0.1:<port>/v1`)
-- and makes `ai_connections.masked_hint` nullable (cli/local connections have
-- no key). SQLite cannot ALTER a CHECK constraint, so both tables are rebuilt
-- with the 12-step method. `fixes.ai_call_id` and `finding_decisions.ai_call_id`
-- reference `ai_calls(id) ON DELETE SET NULL`: the migration runner runs this
-- migration with `PRAGMA foreign_keys=OFF` (Migration.foreign_keys_off) so
-- DROP TABLE ai_calls performs no implicit DELETE and never nulls those links;
-- `PRAGMA foreign_key_check` verifies the result before COMMIT.
--
-- Column names, FKs, CHECK vocabularies and indexes of `ai_calls` are identical
-- to 0004; only the provider CHECK is extended.

CREATE TABLE ai_connections_new (
  id            INTEGER PRIMARY KEY CHECK (id = 1),
  provider      TEXT NOT NULL CHECK (
                  provider IN ('openai','anthropic','google','gemini','azure_openai','openai_compatible')
                  OR provider GLOB 'cli:*'
                  OR provider GLOB 'local:http://127.0.0.1:*'),
  model         TEXT NOT NULL,
  base_url      TEXT,
  masked_hint   TEXT,
  connected_at  TEXT NOT NULL,
  last_used_at  TEXT
);

INSERT INTO ai_connections_new (id, provider, model, base_url, masked_hint, connected_at, last_used_at)
  SELECT id, provider, model, base_url, masked_hint, connected_at, last_used_at FROM ai_connections;

DROP TABLE ai_connections;
ALTER TABLE ai_connections_new RENAME TO ai_connections;

CREATE TABLE ai_calls_new (
  id                     TEXT PRIMARY KEY,
  session_id             TEXT REFERENCES sessions(id) ON DELETE CASCADE,
  workspace_id           TEXT REFERENCES workspaces(id) ON DELETE RESTRICT,
  provider               TEXT NOT NULL CHECK (
                           provider IN ('openai','anthropic','google','gemini','azure_openai','openai_compatible')
                           OR provider GLOB 'cli:*'
                           OR provider GLOB 'local:http://127.0.0.1:*'),
  model                  TEXT NOT NULL,
  base_url               TEXT,
  purpose                TEXT NOT NULL CHECK (purpose IN (
                           'key_verify','finding_fix','own_proposal_to_diff','test_generate','test_fix','update_error_fix')),
  linked_entity_type     TEXT,
  linked_entity_id       TEXT,
  context_manifest_json  TEXT NOT NULL CHECK (json_valid(context_manifest_json)),
  context_hash           TEXT NOT NULL,
  context_bytes          INTEGER NOT NULL,
  status                 TEXT NOT NULL DEFAULT 'awaiting_approval' CHECK (status IN (
                           'awaiting_approval','approved','denied','sent','succeeded','failed','cancelled','timeout')),
  decided_at             TEXT,
  decided_by             TEXT,
  started_at             TEXT,
  finished_at            TEXT,
  http_status            INTEGER,
  error_code             TEXT,
  error_message          TEXT,
  prompt_tokens          INTEGER,
  completion_tokens      INTEGER,
  response_sha256        TEXT,
  client_request_id      TEXT,
  created_at             TEXT NOT NULL,
  CHECK (session_id IS NOT NULL OR purpose = 'key_verify'),
  CHECK (workspace_id IS NOT NULL OR purpose = 'key_verify')
);

INSERT INTO ai_calls_new (id, session_id, workspace_id, provider, model, base_url, purpose,
                          linked_entity_type, linked_entity_id, context_manifest_json, context_hash,
                          context_bytes, status, decided_at, decided_by, started_at, finished_at,
                          http_status, error_code, error_message, prompt_tokens, completion_tokens,
                          response_sha256, client_request_id, created_at)
  SELECT id, session_id, workspace_id, provider, model, base_url, purpose,
         linked_entity_type, linked_entity_id, context_manifest_json, context_hash,
         context_bytes, status, decided_at, decided_by, started_at, finished_at,
         http_status, error_code, error_message, prompt_tokens, completion_tokens,
         response_sha256, client_request_id, created_at FROM ai_calls;

DROP TABLE ai_calls;
ALTER TABLE ai_calls_new RENAME TO ai_calls;

CREATE INDEX idx_ai_calls_session ON ai_calls(session_id, status);
CREATE UNIQUE INDEX idx_ai_calls_client_req ON ai_calls(client_request_id)
  WHERE client_request_id IS NOT NULL;
