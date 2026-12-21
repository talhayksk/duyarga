use crate::error::StoreError;
use crate::rows::SessionRow;
use rusqlite::{params, Connection, OptionalExtension};

const COLUMNS: &str = "id, workspace_id, title, status, started_at, ended_at, app_version, kb_snapshot_version, rule_pack_versions_json";

pub struct NewSession<'a> {
    pub id: &'a str,
    pub workspace_id: &'a str,
    pub title: &'a str,
    pub started_at: &'a str,
    pub app_version: &'a str,
    pub kb_snapshot_version: Option<&'a str>,
    pub rule_pack_versions_json: Option<&'a str>,
}

pub fn insert(conn: &Connection, s: &NewSession<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO sessions (id, workspace_id, title, status, started_at, ended_at, app_version, kb_snapshot_version, rule_pack_versions_json)
         VALUES (?1, ?2, ?3, 'active', ?4, NULL, ?5, ?6, ?7)",
        params![
            s.id,
            s.workspace_id,
            s.title,
            s.started_at,
            s.app_version,
            s.kb_snapshot_version,
            s.rule_pack_versions_json,
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<SessionRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM sessions WHERE id = ?1"),
            params![id],
            SessionRow::from_row,
        )
        .optional()?)
}

pub fn find_latest_active(conn: &Connection, workspace_id: &str) -> Result<Option<SessionRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM sessions WHERE workspace_id = ?1 AND status = 'active'
                 ORDER BY started_at DESC, id DESC LIMIT 1"
            ),
            params![workspace_id],
            SessionRow::from_row,
        )
        .optional()?)
}

pub fn list_for_workspace(conn: &Connection, workspace_id: &str) -> Result<Vec<SessionRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM sessions WHERE workspace_id = ?1 ORDER BY started_at DESC, id DESC"
    ))?;
    let rows = stmt.query_map(params![workspace_id], SessionRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
