use crate::error::StoreError;
use crate::rows::{KbSnapshotRow, NewUpdateRun, RulePackRow, UpdateRunRow, UPDATE_RUN_COLUMNS};
use rusqlite::{params, Connection, OptionalExtension};

pub fn upsert_snapshot(conn: &Connection, s: &KbSnapshotRow) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO kb_snapshots (id, version, built_at, activated_at, state, origin, source_manifest_json,
                                   ecosystems_json, counts_json, manifest_sha256, signature_status, db_path)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(version) DO UPDATE SET
           built_at = excluded.built_at,
           activated_at = excluded.activated_at,
           state = excluded.state,
           origin = excluded.origin,
           source_manifest_json = excluded.source_manifest_json,
           ecosystems_json = excluded.ecosystems_json,
           counts_json = excluded.counts_json,
           manifest_sha256 = excluded.manifest_sha256,
           signature_status = excluded.signature_status,
           db_path = excluded.db_path",
        params![
            s.id,
            s.version,
            s.built_at,
            s.activated_at,
            s.state,
            s.origin,
            s.source_manifest_json,
            s.ecosystems_json,
            s.counts_json,
            s.manifest_sha256,
            s.signature_status,
            s.db_path,
        ],
    )?;
    Ok(())
}

pub fn get_active_snapshot(conn: &Connection) -> Result<Option<KbSnapshotRow>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT id, version, built_at, activated_at, state, origin, source_manifest_json, ecosystems_json,
                    counts_json, manifest_sha256, signature_status, db_path
             FROM kb_snapshots WHERE state = 'active' ORDER BY activated_at DESC, version DESC LIMIT 1",
            [],
            |row| {
                Ok(KbSnapshotRow {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    built_at: row.get(2)?,
                    activated_at: row.get(3)?,
                    state: row.get(4)?,
                    origin: row.get(5)?,
                    source_manifest_json: row.get(6)?,
                    ecosystems_json: row.get(7)?,
                    counts_json: row.get(8)?,
                    manifest_sha256: row.get(9)?,
                    signature_status: row.get(10)?,
                    db_path: row.get(11)?,
                })
            },
        )
        .optional()?)
}

pub fn upsert_rule_pack(conn: &Connection, p: &RulePackRow) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO rule_packs (id, pack_id, version, language, engine_min_version, rule_count, sha256,
                                 signature_status, signer_key_id, installed_at, activated_at, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(pack_id, version) DO UPDATE SET
           language = excluded.language,
           engine_min_version = excluded.engine_min_version,
           rule_count = excluded.rule_count,
           sha256 = excluded.sha256,
           signature_status = excluded.signature_status,
           signer_key_id = excluded.signer_key_id,
           installed_at = excluded.installed_at,
           activated_at = excluded.activated_at,
           state = excluded.state",
        params![
            p.id,
            p.pack_id,
            p.version,
            p.language,
            p.engine_min_version,
            p.rule_count as i64,
            p.sha256,
            p.signature_status,
            p.signer_key_id,
            p.installed_at,
            p.activated_at,
            p.state,
        ],
    )?;
    Ok(())
}

/// Marks every active snapshot except `except_version` as superseded.
pub fn mark_snapshots_superseded_except(conn: &Connection, except_version: &str) -> Result<usize, StoreError> {
    let changed = conn.execute(
        "UPDATE kb_snapshots SET state = 'superseded' WHERE state = 'active' AND version != ?1",
        params![except_version],
    )?;
    Ok(changed)
}

/// Marks every active rule pack of `pack_id` except `except_version` as superseded.
pub fn mark_rule_packs_superseded_except(
    conn: &Connection,
    pack_id: &str,
    except_version: &str,
) -> Result<usize, StoreError> {
    let changed = conn.execute(
        "UPDATE rule_packs SET state = 'superseded' WHERE state = 'active' AND pack_id = ?1 AND version != ?2",
        params![pack_id, except_version],
    )?;
    Ok(changed)
}

pub fn get_snapshot(conn: &Connection, version: &str) -> Result<Option<KbSnapshotRow>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT id, version, built_at, activated_at, state, origin, source_manifest_json, ecosystems_json,
                    counts_json, manifest_sha256, signature_status, db_path
             FROM kb_snapshots WHERE version = ?1",
            params![version],
            |row| {
                Ok(KbSnapshotRow {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    built_at: row.get(2)?,
                    activated_at: row.get(3)?,
                    state: row.get(4)?,
                    origin: row.get(5)?,
                    source_manifest_json: row.get(6)?,
                    ecosystems_json: row.get(7)?,
                    counts_json: row.get(8)?,
                    manifest_sha256: row.get(9)?,
                    signature_status: row.get(10)?,
                    db_path: row.get(11)?,
                })
            },
        )
        .optional()?)
}

// ---------------------------------------------------------------------------
// update_runs
// ---------------------------------------------------------------------------

pub fn insert_update_run(conn: &Connection, run: &NewUpdateRun<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO update_runs (id, kind, \"trigger\", started_at, finished_at, status, from_version, to_version, source, bytes_in, error_code, error_message)
         VALUES (?1, ?2, ?3, ?4, NULL, 'running', ?5, NULL, NULL, 0, NULL, NULL)",
        params![run.id, run.kind, run.trigger, run.started_at, run.from_version],
    )?;
    Ok(())
}

/// Finishes a running update run. Returns false when the run is no longer `running`.
#[allow(clippy::too_many_arguments)]
pub fn finish_update_run(
    conn: &Connection,
    id: &str,
    status: &str,
    finished_at: &str,
    to_version: Option<&str>,
    source: Option<&str>,
    bytes_in: u64,
    error_code: Option<&str>,
    error_message: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE update_runs SET status = ?2, finished_at = ?3, to_version = COALESCE(?4, to_version),
               source = COALESCE(?5, source), bytes_in = ?6, error_code = ?7, error_message = ?8
         WHERE id = ?1 AND status = 'running'",
        params![
            id,
            status,
            finished_at,
            to_version,
            source,
            bytes_in as i64,
            error_code,
            error_message
        ],
    )?;
    Ok(changed == 1)
}

/// Newest update runs first.
pub fn list_update_runs(conn: &Connection, limit: u32) -> Result<Vec<UpdateRunRow>, StoreError> {
    let limit = limit.clamp(1, 200) as i64;
    let mut stmt = conn.prepare(&format!(
        "SELECT {UPDATE_RUN_COLUMNS} FROM update_runs ORDER BY started_at DESC, id DESC LIMIT ?1"
    ))?;
    let rows = stmt.query_map(params![limit], UpdateRunRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Latest succeeded run of `kind` (used for "last successful update" metadata).
pub fn latest_succeeded_update_run(conn: &Connection, kind: &str) -> Result<Option<UpdateRunRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {UPDATE_RUN_COLUMNS} FROM update_runs WHERE kind = ?1 AND status = 'succeeded'
                 ORDER BY finished_at DESC, id DESC LIMIT 1"
            ),
            params![kind],
            UpdateRunRow::from_row,
        )
        .optional()?)
}

/// Startup recovery: an update run left `running` by a crash/close is failed.
pub fn recover_running_update_runs(conn: &Connection, now: &str) -> Result<u64, StoreError> {
    let changed = conn.execute(
        "UPDATE update_runs SET status = 'failed', finished_at = ?1, error_code = 'APP_RESTARTED',
               error_message = 'The application stopped while the update was running.'
         WHERE status = 'running'",
        params![now],
    )?;
    Ok(changed as u64)
}

pub fn list_active_rule_packs(conn: &Connection) -> Result<Vec<RulePackRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, pack_id, version, language, engine_min_version, rule_count, sha256, signature_status,
                signer_key_id, installed_at, activated_at, state
         FROM rule_packs WHERE state = 'active' ORDER BY pack_id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(RulePackRow {
            id: row.get(0)?,
            pack_id: row.get(1)?,
            version: row.get(2)?,
            language: row.get(3)?,
            engine_min_version: row.get(4)?,
            rule_count: row.get::<_, i64>(5)? as u32,
            sha256: row.get(6)?,
            signature_status: row.get(7)?,
            signer_key_id: row.get(8)?,
            installed_at: row.get(9)?,
            activated_at: row.get(10)?,
            state: row.get(11)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
