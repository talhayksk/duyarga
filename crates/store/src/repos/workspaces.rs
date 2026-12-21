use crate::error::StoreError;
use crate::rows::WorkspaceRow;
use rusqlite::{params, Connection, OptionalExtension};

pub const WORKSPACE_COLUMNS: &str = "id, name, path, kind, dotnet_tfm, dotnet_sdk_pin, angular_version, is_git_repo, \
git_remote_url, git_remote_provider, git_default_branch, last_opened_at, created_at, updated_at";

pub fn get(conn: &Connection, id: &str) -> Result<Option<WorkspaceRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {WORKSPACE_COLUMNS} FROM workspaces WHERE id = ?1"),
            params![id],
            WorkspaceRow::from_row,
        )
        .optional()?)
}

pub fn get_by_path(conn: &Connection, path: &str) -> Result<Option<WorkspaceRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {WORKSPACE_COLUMNS} FROM workspaces WHERE path = ?1"),
            params![path],
            WorkspaceRow::from_row,
        )
        .optional()?)
}

pub fn insert(conn: &Connection, w: &WorkspaceRow) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO workspaces (id, name, path, kind, dotnet_tfm, dotnet_sdk_pin, angular_version, is_git_repo,
                                 git_remote_url, git_remote_provider, git_default_branch, last_opened_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            w.id,
            w.name,
            w.path,
            w.kind.as_str(),
            w.dotnet_tfm,
            w.dotnet_sdk_pin,
            w.angular_version,
            if w.is_git_repo { 1 } else { 0 },
            w.git_remote_url,
            w.git_remote_provider,
            w.git_default_branch,
            w.last_opened_at,
            w.created_at,
            w.updated_at,
        ],
    )?;
    Ok(())
}

/// Updates the detection snapshot of an existing workspace (keyed by id).
pub fn update(conn: &Connection, w: &WorkspaceRow) -> Result<(), StoreError> {
    let changed = conn.execute(
        "UPDATE workspaces SET name = ?2, path = ?3, kind = ?4, dotnet_tfm = ?5, dotnet_sdk_pin = ?6,
               angular_version = ?7, is_git_repo = ?8, git_remote_url = ?9, git_remote_provider = ?10,
               git_default_branch = ?11, last_opened_at = ?12, updated_at = ?13
         WHERE id = ?1",
        params![
            w.id,
            w.name,
            w.path,
            w.kind.as_str(),
            w.dotnet_tfm,
            w.dotnet_sdk_pin,
            w.angular_version,
            if w.is_git_repo { 1 } else { 0 },
            w.git_remote_url,
            w.git_remote_provider,
            w.git_default_branch,
            w.last_opened_at,
            w.updated_at,
        ],
    )?;
    if changed == 0 {
        return Err(StoreError::new(
            crate::error::StoreErrorKind::NotFound,
            format!("no workspace with id {}", w.id),
        ));
    }
    Ok(())
}

pub fn list(conn: &Connection) -> Result<Vec<WorkspaceRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {WORKSPACE_COLUMNS} FROM workspaces ORDER BY last_opened_at DESC, created_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map([], WorkspaceRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
