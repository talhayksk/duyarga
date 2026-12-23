//! `ai_calls` and the single local `ai_connections` row (#07/#08).

use crate::error::StoreError;
use crate::rows::{AiCallRow, AiConnectionRow, NewAiCallRow, AI_CALL_COLUMNS};
use rusqlite::{params, Connection, OptionalExtension};

pub fn insert_call(conn: &Connection, c: &NewAiCallRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO ai_calls (id, session_id, workspace_id, provider, model, base_url, purpose,
                               linked_entity_type, linked_entity_id, context_manifest_json, context_hash,
                               context_bytes, status, decided_at, decided_by, client_request_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            c.id,
            c.session_id,
            c.workspace_id,
            c.provider,
            c.model,
            c.base_url,
            c.purpose,
            c.linked_entity_type,
            c.linked_entity_id,
            c.context_manifest_json,
            c.context_hash,
            c.context_bytes,
            c.status,
            c.decided_at,
            c.decided_by,
            c.client_request_id,
            c.created_at,
        ],
    )?;
    Ok(())
}

pub fn get_call(conn: &Connection, id: &str) -> Result<Option<AiCallRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {AI_CALL_COLUMNS} FROM ai_calls WHERE id = ?1"),
            params![id],
            AiCallRow::from_row,
        )
        .optional()?)
}

pub fn call_by_client_request(
    conn: &Connection,
    client_request_id: &str,
) -> Result<Option<AiCallRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {AI_CALL_COLUMNS} FROM ai_calls WHERE client_request_id = ?1"),
            params![client_request_id],
            AiCallRow::from_row,
        )
        .optional()?)
}

/// Newest `awaiting_approval` call of a linked entity (e.g. a finding).
pub fn pending_call_for_entity(
    conn: &Connection,
    linked_entity_type: &str,
    linked_entity_id: &str,
) -> Result<Option<AiCallRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {AI_CALL_COLUMNS} FROM ai_calls
                 WHERE linked_entity_type = ?1 AND linked_entity_id = ?2 AND status = 'awaiting_approval'
                 ORDER BY created_at DESC, id DESC LIMIT 1"
            ),
            params![linked_entity_type, linked_entity_id],
            AiCallRow::from_row,
        )
        .optional()?)
}

/// `awaiting_approval → approved`; false when the row was no longer awaiting.
pub fn mark_approved(conn: &Connection, id: &str, decided_at: &str, decided_by: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE ai_calls SET status = 'approved', decided_at = ?2, decided_by = ?3
         WHERE id = ?1 AND status = 'awaiting_approval'",
        params![id, decided_at, decided_by],
    )?;
    Ok(changed == 1)
}

/// `awaiting_approval → denied`; false when the row was no longer awaiting.
pub fn mark_denied(conn: &Connection, id: &str, decided_at: &str, decided_by: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE ai_calls SET status = 'denied', decided_at = ?2, decided_by = ?3
         WHERE id = ?1 AND status = 'awaiting_approval'",
        params![id, decided_at, decided_by],
    )?;
    Ok(changed == 1)
}

/// `approved → sent`; false when the row was not approved.
pub fn mark_sent(conn: &Connection, id: &str, started_at: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE ai_calls SET status = 'sent', started_at = ?2 WHERE id = ?1 AND status = 'approved'",
        params![id, started_at],
    )?;
    Ok(changed == 1)
}

/// `approved | sent → succeeded`.
pub fn mark_succeeded(
    conn: &Connection,
    id: &str,
    finished_at: &str,
    http_status: Option<i64>,
    response_sha256: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE ai_calls SET status = 'succeeded', finished_at = ?2, http_status = ?3, response_sha256 = ?4
         WHERE id = ?1 AND status IN ('approved','sent')",
        params![id, finished_at, http_status, response_sha256],
    )?;
    Ok(changed == 1)
}

/// `awaiting_approval | approved | sent → failed`, recording the canonical
/// error code and a redacted message. Used for transport failures and for a
/// context-hash mismatch that consumes the pending approval.
pub fn mark_failed(
    conn: &Connection,
    id: &str,
    finished_at: &str,
    http_status: Option<i64>,
    error_code: &str,
    error_message: &str,
    response_sha256: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE ai_calls SET status = 'failed', finished_at = ?2, http_status = ?3, error_code = ?4,
                error_message = ?5, response_sha256 = COALESCE(?6, response_sha256)
         WHERE id = ?1 AND status IN ('awaiting_approval','approved','sent')",
        params![id, finished_at, http_status, error_code, error_message, response_sha256],
    )?;
    Ok(changed == 1)
}

// ---------------------------------------------------------------------------
// ai_connections (single row, id = 1)
// ---------------------------------------------------------------------------

/// Startup recovery (architecture §8.3-4/§5.3-2): `ai_calls` rows that were
/// still awaiting approval / in flight become `cancelled` — they are never
/// approved automatically after a restart.
pub fn cancel_pending_on_restart(conn: &Connection, now: &str) -> Result<u64, StoreError> {
    let changed = conn.execute(
        "UPDATE ai_calls SET status = 'cancelled', finished_at = ?1, error_code = 'APP_RESTARTED'
         WHERE status IN ('awaiting_approval','approved','sent')",
        params![now],
    )?;
    Ok(changed as u64)
}

pub fn get_connection(conn: &Connection) -> Result<Option<AiConnectionRow>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT provider, model, base_url, masked_hint, connected_at, last_used_at
             FROM ai_connections WHERE id = 1",
            [],
            AiConnectionRow::from_row,
        )
        .optional()?)
}

pub fn upsert_connection(
    conn: &Connection,
    provider: &str,
    model: &str,
    base_url: Option<&str>,
    masked_hint: Option<&str>,
    connected_at: &str,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO ai_connections (id, provider, model, base_url, masked_hint, connected_at, last_used_at)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?5)
         ON CONFLICT(id) DO UPDATE SET provider = excluded.provider, model = excluded.model,
           base_url = excluded.base_url, masked_hint = excluded.masked_hint,
           connected_at = excluded.connected_at, last_used_at = excluded.last_used_at",
        params![provider, model, base_url, masked_hint, connected_at],
    )?;
    Ok(())
}

pub fn delete_connection(conn: &Connection) -> Result<bool, StoreError> {
    let changed = conn.execute("DELETE FROM ai_connections WHERE id = 1", [])?;
    Ok(changed == 1)
}

pub fn touch_last_used(conn: &Connection, used_at: &str) -> Result<(), StoreError> {
    conn.execute("UPDATE ai_connections SET last_used_at = ?1 WHERE id = 1", params![used_at])?;
    Ok(())
}
