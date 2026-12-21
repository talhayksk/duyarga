use crate::error::StoreError;
use crate::rows::ConsentRow;
use duyarga_contract::vocab::ConsentKind;
use rusqlite::{params, Connection, OptionalExtension};

pub struct NewConsent<'a> {
    pub id: &'a str,
    pub kind: ConsentKind,
    pub text_id: &'a str,
    pub text_version: &'a str,
    pub text_sha256: &'a str,
    pub subject_label: &'a str,
    pub granted_at: &'a str,
    pub related_session_id: Option<&'a str>,
}

const COLUMNS: &str =
    "id, kind, text_id, text_version, text_sha256, subject_label, granted, granted_at, revoked_at, related_session_id";

pub fn insert(conn: &Connection, c: &NewConsent<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO consents (id, kind, text_id, text_version, text_sha256, subject_label, granted, granted_at, revoked_at, related_session_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, NULL, ?8)",
        params![
            c.id,
            c.kind.as_str(),
            c.text_id,
            c.text_version,
            c.text_sha256,
            c.subject_label,
            c.granted_at,
            c.related_session_id,
        ],
    )?;
    Ok(())
}

pub fn list(conn: &Connection) -> Result<Vec<ConsentRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM consents ORDER BY granted_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map([], ConsentRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<ConsentRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM consents WHERE id = ?1"),
            params![id],
            ConsentRow::from_row,
        )
        .optional()?)
}

/// Active (granted, not revoked) consent for the same kind and statement version.
pub fn find_active(
    conn: &Connection,
    kind: ConsentKind,
    text_id: &str,
    text_version: &str,
) -> Result<Option<ConsentRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM consents
                 WHERE kind = ?1 AND text_id = ?2 AND text_version = ?3 AND granted = 1 AND revoked_at IS NULL
                 ORDER BY granted_at DESC, id DESC LIMIT 1"
            ),
            params![kind.as_str(), text_id, text_version],
            ConsentRow::from_row,
        )
        .optional()?)
}

/// Latest granted (not revoked) consent of `kind`, regardless of statement version.
pub fn latest_granted(conn: &Connection, kind: ConsentKind) -> Result<Option<ConsentRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM consents
                 WHERE kind = ?1 AND granted = 1 AND revoked_at IS NULL
                 ORDER BY granted_at DESC, id DESC LIMIT 1"
            ),
            params![kind.as_str()],
            ConsentRow::from_row,
        )
        .optional()?)
}

/// Marks a granted consent as revoked. Returns false when no granted row exists.
pub fn revoke(conn: &Connection, id: &str, now: &str) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE consents SET granted = 0, revoked_at = ?2 WHERE id = ?1 AND granted = 1",
        params![id, now],
    )?;
    Ok(changed > 0)
}
