use crate::error::StoreError;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::collections::BTreeMap;

pub fn get(conn: &Connection, key: &str) -> Result<Option<Value>, StoreError> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?;
    match raw {
        Some(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| StoreError::invalid(format!("settings.{key} is not valid JSON: {e}"))),
        None => Ok(None),
    }
}

pub fn get_all(conn: &Connection) -> Result<BTreeMap<String, Value>, StoreError> {
    let mut stmt = conn.prepare("SELECT key, value_json FROM settings ORDER BY key")?;
    let rows = stmt.query_map([], |row| {
        let key: String = row.get(0)?;
        let raw: String = row.get(1)?;
        Ok((key, raw))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (key, raw) = row?;
        let value: Value = serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid(format!("settings.{key} is not valid JSON: {e}")))?;
        out.insert(key, value);
    }
    Ok(out)
}

pub fn set(conn: &Connection, key: &str, value: &Value, now: &str) -> Result<(), StoreError> {
    let raw = serde_json::to_string(value)
        .map_err(|e| StoreError::invalid(format!("cannot serialize setting {key}: {e}")))?;
    conn.execute(
        "INSERT INTO settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        params![key, raw, now],
    )?;
    Ok(())
}
