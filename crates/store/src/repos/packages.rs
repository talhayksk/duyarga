//! `packages` repositories (#18/#19/#20): inventory snapshots (+ items and
//! advisories), update plans and updates.

use crate::error::StoreError;
use crate::rows::*;
use rusqlite::{params, Connection, OptionalExtension};

// ---------------------------------------------------------------------------
// package_inventories / inventory_items / package_advisories
// ---------------------------------------------------------------------------

pub fn insert_inventory(conn: &Connection, r: &NewPackageInventoryRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO package_inventories (id, session_id, workspace_id, state, dotnet_tfm_json,
            dotnet_sdk_json, sdk_guidance_json, angular_version, lockfiles_json, summary_json,
            notes_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            r.id,
            r.session_id,
            r.workspace_id,
            r.state,
            r.dotnet_tfm_json,
            r.dotnet_sdk_json,
            r.sdk_guidance_json,
            r.angular_version,
            r.lockfiles_json,
            r.summary_json,
            r.notes_json,
            r.created_at,
        ],
    )?;
    Ok(())
}

pub fn get_inventory(conn: &Connection, id: &str) -> Result<Option<PackageInventoryRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {PACKAGE_INVENTORY_COLUMNS} FROM package_inventories WHERE id = ?1"),
            params![id],
            PackageInventoryRow::from_row,
        )
        .optional()?)
}

/// Latest inventory attached to a session.
pub fn latest_inventory_for_session(
    conn: &Connection,
    session_id: &str,
) -> Result<Option<PackageInventoryRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {PACKAGE_INVENTORY_COLUMNS} FROM package_inventories
                 WHERE session_id = ?1 ORDER BY created_at DESC, id DESC LIMIT 1"
            ),
            params![session_id],
            PackageInventoryRow::from_row,
        )
        .optional()?)
}

/// Latest inventory of any session of one workspace.
pub fn latest_inventory_for_workspace(
    conn: &Connection,
    workspace_id: &str,
) -> Result<Option<PackageInventoryRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {PACKAGE_INVENTORY_COLUMNS} FROM package_inventories
                 WHERE workspace_id = ?1 ORDER BY created_at DESC, id DESC LIMIT 1"
            ),
            params![workspace_id],
            PackageInventoryRow::from_row,
        )
        .optional()?)
}

pub fn insert_item(conn: &Connection, r: &NewInventoryItemRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO inventory_items (id, inventory_id, ecosystem, name, installed_version,
            requested_range, is_direct, is_dev, latest_version, latest_source, proposed_version,
            update_type, is_outdated, advisory_count, source_file, dependency_kind, knowledge, seq)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
        params![
            r.id,
            r.inventory_id,
            r.ecosystem,
            r.name,
            r.installed_version,
            r.requested_range,
            if r.is_direct { 1 } else { 0 },
            if r.is_dev { 1 } else { 0 },
            r.latest_version,
            r.latest_source,
            r.proposed_version,
            r.update_type,
            if r.is_outdated { 1 } else { 0 },
            r.advisory_count as i64,
            r.source_file,
            r.dependency_kind,
            r.knowledge,
            r.seq as i64,
        ],
    )?;
    Ok(())
}

pub fn get_item(conn: &Connection, id: &str) -> Result<Option<InventoryItemRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {INVENTORY_ITEM_COLUMNS} FROM inventory_items WHERE id = ?1"),
            params![id],
            InventoryItemRow::from_row,
        )
        .optional()?)
}

pub fn list_items(conn: &Connection, inventory_id: &str) -> Result<Vec<InventoryItemRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {INVENTORY_ITEM_COLUMNS} FROM inventory_items WHERE inventory_id = ?1 ORDER BY seq ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![inventory_id], InventoryItemRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn insert_advisory(conn: &Connection, r: &NewPackageAdvisoryRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO package_advisories (id, inventory_item_id, osv_id, aliases_json, cve_ids_json,
            summary, severity, severity_source, cvss_score, cvss_vector, kev, kev_due_date,
            epss_score, epss_percentile, fixed_versions_json, kb_snapshot_version, knowledge)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            r.id,
            r.inventory_item_id,
            r.osv_id,
            r.aliases_json,
            r.cve_ids_json,
            r.summary,
            r.severity,
            r.severity_source,
            r.cvss_score,
            r.cvss_vector,
            r.kev.map(|v| if v { 1 } else { 0 }),
            r.kev_due_date,
            r.epss_score,
            r.epss_percentile,
            r.fixed_versions_json,
            r.kb_snapshot_version,
            r.knowledge,
        ],
    )?;
    Ok(())
}

/// Advisories of one inventory item, ordered by OSV id.
pub fn list_advisories(
    conn: &Connection,
    inventory_item_id: &str,
) -> Result<Vec<PackageAdvisoryRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PACKAGE_ADVISORY_COLUMNS} FROM package_advisories
         WHERE inventory_item_id = ?1 ORDER BY osv_id ASC, id ASC"
    ))?;
    let rows = stmt.query_map(params![inventory_item_id], PackageAdvisoryRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// update_plans / update_plan_items / updates
// ---------------------------------------------------------------------------

pub fn insert_plan(conn: &Connection, r: &NewUpdatePlanRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO update_plans (id, session_id, inventory_id, state, has_major, files_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            r.id,
            r.session_id,
            r.inventory_id,
            r.state,
            if r.has_major { 1 } else { 0 },
            r.files_json,
            r.created_at,
        ],
    )?;
    Ok(())
}

pub fn get_plan(conn: &Connection, id: &str) -> Result<Option<UpdatePlanRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {UPDATE_PLAN_COLUMNS} FROM update_plans WHERE id = ?1"),
            params![id],
            UpdatePlanRow::from_row,
        )
        .optional()?)
}

pub fn insert_plan_item(conn: &Connection, r: &NewUpdatePlanItemRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO update_plan_items (id, plan_id, inventory_item_id, package, ecosystem,
            from_version, to_version, update_type)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            r.id,
            r.plan_id,
            r.inventory_item_id,
            r.package,
            r.ecosystem,
            r.from_version,
            r.to_version,
            r.update_type,
        ],
    )?;
    Ok(())
}

pub fn list_plan_items(conn: &Connection, plan_id: &str) -> Result<Vec<UpdatePlanItemRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {UPDATE_PLAN_ITEM_COLUMNS} FROM update_plan_items WHERE plan_id = ?1 ORDER BY rowid ASC"
    ))?;
    let rows = stmt.query_map(params![plan_id], UpdatePlanItemRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn insert_update(conn: &Connection, r: &NewUpdateRow<'_>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO updates (id, plan_id, session_id, inventory_id, approval_id, state, has_major,
            items_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            r.id,
            r.plan_id,
            r.session_id,
            r.inventory_id,
            r.approval_id,
            r.state,
            if r.has_major { 1 } else { 0 },
            r.items_json,
            r.created_at,
        ],
    )?;
    Ok(())
}

pub fn get_update(conn: &Connection, id: &str) -> Result<Option<UpdateRow>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {UPDATE_COLUMNS} FROM updates WHERE id = ?1"),
            params![id],
            UpdateRow::from_row,
        )
        .optional()?)
}

/// `proposed → approved`: the approval was consumed; the run starts next.
pub fn mark_approved(
    conn: &Connection,
    id: &str,
    approval_id: &str,
    decided_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE updates SET state = 'approved', approval_id = ?2
         WHERE id = ?1 AND state = 'proposed'",
        params![id, approval_id],
    )?;
    let _ = decided_at;
    Ok(changed == 1)
}

/// Marks an approved update as running: records the snapshot, the approval and
/// the start time (`approved → running`; false when not approved).
pub fn mark_running(
    conn: &Connection,
    id: &str,
    snapshot_id: &str,
    approval_id: &str,
    started_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE updates SET state = 'running', snapshot_id = ?2, approval_id = ?3, started_at = ?4
         WHERE id = ?1 AND state IN ('proposed','approved')",
        params![id, snapshot_id, approval_id, started_at],
    )?;
    Ok(changed == 1)
}

/// Replaces the recorded steps (and optionally files/diff) while the run is in progress.
pub fn set_steps(
    conn: &Connection,
    id: &str,
    steps_json: &str,
    files_json: Option<&str>,
    diff: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE updates SET steps_json = ?2, files_json = COALESCE(?3, files_json),
                diff = COALESCE(?4, diff)
         WHERE id = ?1 AND state = 'running'",
        params![id, steps_json, files_json, diff],
    )?;
    Ok(changed == 1)
}

/// Final result of an update run (`running → final_state`).
pub struct CompleteUpdate<'a> {
    pub id: &'a str,
    pub final_state: &'a str,
    pub files_json: &'a str,
    pub steps_json: &'a str,
    pub diff: Option<&'a str>,
    pub build_ok: Option<bool>,
    pub test_summary_json: Option<&'a str>,
    pub error_code: Option<&'a str>,
    pub error_message: Option<&'a str>,
    pub guidance: Option<&'a str>,
    pub dotnet_test_run_id: Option<&'a str>,
    pub angular_test_run_id: Option<&'a str>,
    pub finished_at: &'a str,
}

pub fn complete_run(conn: &Connection, c: &CompleteUpdate<'_>) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE updates SET state = ?2, files_json = ?3, steps_json = ?4, diff = ?5, build_ok = ?6,
                test_summary_json = ?7, error_code = ?8, error_message = ?9, guidance = ?10,
                dotnet_test_run_id = ?11, angular_test_run_id = ?12, finished_at = ?13
         WHERE id = ?1 AND state = 'running'",
        params![
            c.id,
            c.final_state,
            c.files_json,
            c.steps_json,
            c.diff,
            c.build_ok.map(|v| if v { 1 } else { 0 }),
            c.test_summary_json,
            c.error_code,
            c.error_message,
            c.guidance,
            c.dotnet_test_run_id,
            c.angular_test_run_id,
            c.finished_at,
        ],
    )?;
    Ok(changed == 1)
}

/// Mirrors the update state on its plan (`update_plans.state`).
pub fn set_plan_state(
    conn: &Connection,
    plan_id: &str,
    state: &str,
    decided_at: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE update_plans SET state = ?2, decided_at = COALESCE(?3, decided_at) WHERE id = ?1",
        params![plan_id, state, decided_at],
    )?;
    Ok(changed == 1)
}

/// Marks a not-yet-running update as cancelled/failed (rejected, cancelled by
/// user, context changed before approval, or restart recovery).
pub fn abort(
    conn: &Connection,
    id: &str,
    state: &str,
    error_code: Option<&str>,
    error_message: Option<&str>,
    finished_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE updates SET state = ?2, error_code = ?3, error_message = ?4, finished_at = ?5
         WHERE id = ?1 AND state IN ('proposed','approved')",
        params![id, state, error_code, error_message, finished_at],
    )?;
    Ok(changed == 1)
}

/// Failure before the update run marked itself running (`approved → failed`):
/// records the error and the partial steps (e.g. snapshot failed).
pub fn complete_failed_from_approved(
    conn: &Connection,
    id: &str,
    state: &str,
    error_code: &str,
    error_message: &str,
    steps_json: &str,
    finished_at: &str,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE updates SET state = ?2, error_code = ?3, error_message = ?4, steps_json = ?5,
                finished_at = ?6
         WHERE id = ?1 AND state IN ('proposed','approved')",
        params![id, state, error_code, error_message, steps_json, finished_at],
    )?;
    Ok(changed == 1)
}

/// `verified | unverified | applied → reverted`.
pub fn mark_reverted(
    conn: &Connection,
    id: &str,
    reverted_at: &str,
    error_message: Option<&str>,
) -> Result<bool, StoreError> {
    let changed = conn.execute(
        "UPDATE updates SET state = 'reverted', reverted_at = ?2,
                error_message = COALESCE(?3, error_message)
         WHERE id = ?1 AND state IN ('verified','unverified','applied')",
        params![id, reverted_at, error_message],
    )?;
    Ok(changed == 1)
}

/// Startup recovery: updates left `approved`/`running` by a crash become
/// `failed` with `APP_RESTARTED` (never auto-retried; the snapshot stays).
pub fn recover_running(conn: &Connection, now: &str) -> Result<u64, StoreError> {
    let changed = conn.execute(
        "UPDATE updates SET state = 'failed', error_code = 'APP_RESTARTED',
                error_message = COALESCE(error_message, 'Uygulama yeniden başlatıldı; güncelleme yarıda kaldı.'),
                finished_at = COALESCE(finished_at, ?1)
         WHERE state IN ('approved','running')",
        params![now],
    )?;
    conn.execute(
        "UPDATE update_plans SET state = 'failed'
         WHERE state IN ('approved','running')",
        [],
    )?;
    Ok(changed as u64)
}

/// Dependency findings of a session (origin `dependency`), for the revert rule.
pub fn dependency_findings_for_session(
    conn: &Connection,
    session_id: &str,
) -> Result<Vec<FindingRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {FINDING_COLUMNS} FROM findings WHERE session_id = ?1 AND origin = 'dependency' ORDER BY id ASC"
    ))?;
    let rows = stmt.query_map(params![session_id], FindingRow::from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
