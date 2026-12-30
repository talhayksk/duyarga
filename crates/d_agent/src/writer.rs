//! Batched `d_events` writer (architecture §6.6, §13.3, §13.8).
//!
//! This is the only module that inserts captured events into `d_events`
//! (`INSERT OR IGNORE` keeps retries idempotent). It also owns the service's
//! writes to `d_monitoring_periods` (open period lookup, period close on stop,
//! `event_count`) and the live `last_event_at` / `lost_events` columns of
//! `d_service_state`. Core remains the single writer of the state row itself
//! (state transitions, consent, error codes) — the service only refreshes the
//! two activity columns.

use chrono::{DateTime, Duration, Utc};
use duyarga_contract::d_event::{DMonitoringPeriod, DRecordsAction, DEvent};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::path::Path;

/// Default retention (architecture §6.6): 30 days and at most 1 000 000 events.
pub const DEFAULT_RETENTION_DAYS: u32 = 30;
pub const DEFAULT_RETENTION_MAX_EVENTS: u32 = 1_000_000;
/// SQLite busy timeout for the service connection (shared DB with the core).
pub const BUSY_TIMEOUT_MS: u64 = 5_000;
/// Batched insert size (architecture §6.6: 200 events or 500 ms).
pub const WRITE_BATCH_SIZE: usize = 200;
/// Maximum events carried by one `events` IPC push message.
pub const IPC_EVENTS_PER_PUSH: usize = 200;

/// UTC timestamp format shared with the core (`%Y-%m-%dT%H:%M:%S%.3fZ`).
pub fn format_utc(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionConfig {
    pub days: u32,
    pub max_events: u32,
}

impl Default for RetentionConfig {
    fn default() -> Self {
        Self {
            days: DEFAULT_RETENTION_DAYS,
            max_events: DEFAULT_RETENTION_MAX_EVENTS,
        }
    }
}

/// Monitoring period as known by the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivePeriod {
    pub id: String,
    pub started_at: String,
    pub event_count: u32,
}

impl ActivePeriod {
    pub fn to_contract(&self) -> DMonitoringPeriod {
        DMonitoringPeriod {
            id: self.id.clone(),
            started_at: self.started_at.clone(),
            ended_at: None,
            stop_reason: None,
            records_action: DRecordsAction::Pending,
            event_count: self.event_count,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopOutcome {
    pub period_id: Option<String>,
    pub ended_at: String,
    pub event_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InsertOutcome {
    pub inserted: u32,
    pub duplicate: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RetentionOutcome {
    pub deleted_events: u32,
    pub deleted_extension_events: u32,
}

fn db_err(err: rusqlite::Error) -> String {
    format!("d_events storage error: {err}")
}

/// Applies the connection PRAGMAs the service relies on (WAL, busy timeout,
/// foreign keys, secure_delete, synchronous=NORMAL).
pub fn configure_connection(conn: &Connection) -> Result<(), String> {
    conn.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))
        .map_err(db_err)?;
    conn.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON; PRAGMA synchronous=NORMAL;",
    )
    .map_err(db_err)?;
    let _mode: String = conn
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .map_err(db_err)?;
    Ok(())
}

/// The service-side storage handle over `duyarga.db`.
pub struct Storage {
    conn: Connection,
}

impl Storage {
    /// Opens the existing `duyarga.db` created and migrated by the core.
    pub fn open(db_path: &Path) -> Result<Storage, String> {
        // S3-03: the privileged service must never open a database (or its
        // WAL/SHM sidecars) through a user-planted symbolic link.
        crate::fs_guard::reject_symlink_sqlite_files(db_path)?;
        let conn = Connection::open(db_path)
            .map_err(|e| format!("cannot open database {}: {e}", db_path.display()))?;
        configure_connection(&conn)?;
        Ok(Storage { conn })
    }

    pub fn open_in_memory() -> Result<Storage, String> {
        let conn = Connection::open_in_memory().map_err(db_err)?;
        configure_connection(&conn)?;
        Ok(Storage { conn })
    }

    /// True when the `d_monitoring_periods` row exists (the core inserts it
    /// right after `start_period` returns, so the service defers the first
    /// batch until then).
    pub fn period_exists(&self, period_id: &str) -> Result<bool, String> {
        self.conn
            .query_row(
                "SELECT 1 FROM d_monitoring_periods WHERE id = ?1",
                params![period_id],
                |_| Ok(()),
            )
            .optional()
            .map(|found| found.is_some())
            .map_err(db_err)
    }

    pub fn get_period(&self, period_id: &str) -> Result<Option<ActivePeriod>, String> {
        self.conn
            .query_row(
                "SELECT id, started_at, event_count FROM d_monitoring_periods WHERE id = ?1",
                params![period_id],
                |row| {
                    Ok(ActivePeriod {
                        id: row.get(0)?,
                        started_at: row.get(1)?,
                        event_count: row.get::<_, i64>(2)? as u32,
                    })
                },
            )
            .optional()
            .map_err(db_err)
    }

    /// The open monitoring period (`ended_at IS NULL`), if any.
    pub fn open_period(&self) -> Result<Option<ActivePeriod>, String> {
        self.conn
            .query_row(
                "SELECT id, started_at, event_count FROM d_monitoring_periods
                  WHERE ended_at IS NULL ORDER BY started_at ASC, id ASC LIMIT 1",
                [],
                |row| {
                    Ok(ActivePeriod {
                        id: row.get(0)?,
                        started_at: row.get(1)?,
                        event_count: row.get::<_, i64>(2)? as u32,
                    })
                },
            )
            .optional()
            .map_err(db_err)
    }

    pub fn count_events_for_period(&self, period_id: &str) -> Result<u32, String> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM d_events WHERE period_id = ?1",
                params![period_id],
                |row| row.get(0),
            )
            .map_err(db_err)?;
        Ok(count as u32)
    }

    /// Inserts one batch of captured events in a single `BEGIN IMMEDIATE`
    /// transaction together with the period `event_count` increment and the
    /// `d_service_state.last_event_at` / `lost_events` refresh.
    ///
    /// The caller must only pass events when the period row exists (see
    /// `period_exists`); a missing row would violate the foreign key.
    pub fn insert_batch(
        &mut self,
        events: &[DEvent],
        period_id: Option<&str>,
        created_at: &str,
        lost_events: u32,
    ) -> Result<InsertOutcome, String> {
        let mut outcome = InsertOutcome::default();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        if !events.is_empty() {
            let mut stmt = tx
                .prepare(
                    "INSERT OR IGNORE INTO d_events (
                        event_uuid, period_id, ts_utc, app_name, app_path, app_signer,
                        app_bundle_id, pid, dest_host, dest_host_source, dest_sni, dest_ip,
                        dest_port, protocol, direction, bytes_out, bytes_quality,
                        capture_backend, content_visibility, agent_version, created_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                        'outbound', ?15, ?16, ?17, 'not_visible', ?18, ?19
                     )",
                )
                .map_err(db_err)?;
            for event in events {
                let changed = stmt
                    .execute(params![
                        event.event_uuid,
                        period_id,
                        event.ts_utc,
                        event.app.name,
                        event.app.path,
                        event.app.signer,
                        event.app.bundle_id,
                        event.pid.map(|v| v as i64),
                        event.dest.host,
                        event.dest.host_source.as_str(),
                        event.dest.sni,
                        event.dest.ip,
                        event.dest.port.map(|v| v as i64),
                        event.dest.protocol.as_str(),
                        event.bytes_out as i64,
                        event.bytes_quality.as_str(),
                        event.capture_backend.as_str(),
                        event.agent_version,
                        created_at,
                    ])
                    .map_err(db_err)?;
                if changed > 0 {
                    outcome.inserted = outcome.inserted.saturating_add(1);
                } else {
                    outcome.duplicate = outcome.duplicate.saturating_add(1);
                }
            }
            if let Some(period) = period_id {
                if outcome.inserted > 0 {
                    tx.execute(
                        "UPDATE d_monitoring_periods SET event_count = event_count + ?1 WHERE id = ?2",
                        params![outcome.inserted as i64, period],
                    )
                    .map_err(db_err)?;
                }
            }
        }
        let last_ts = events
            .iter()
            .map(|event| event.ts_utc.as_str())
            .max()
            .map(|s| s.to_string());
        tx.execute(
            "UPDATE d_service_state
                SET last_event_at = CASE
                        WHEN ?1 IS NULL THEN last_event_at
                        WHEN last_event_at IS NULL OR last_event_at < ?1 THEN ?1
                        ELSE last_event_at
                    END,
                    lost_events = ?2
              WHERE id = 1",
            params![last_ts, lost_events as i64],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(outcome)
    }

    /// Reads the persisted activity columns `(last_event_at, lost_events)` of
    /// the single `d_service_state` row (defaults to `(None, 0)`).
    pub fn load_activity(&self) -> Result<(Option<String>, u32), String> {
        self.conn
            .query_row(
                "SELECT last_event_at, lost_events FROM d_service_state WHERE id = 1",
                [],
                |row| {
                    let last: Option<String> = row.get(0)?;
                    let lost: i64 = row.get(1)?;
                    Ok((last, lost.max(0) as u32))
                },
            )
            .optional()
            .map(|row| row.unwrap_or((None, 0)))
            .map_err(db_err)
    }

    /// Persists `lost_events` and (optionally) `last_event_at` on the single
    /// `d_service_state` row without touching core-owned columns.
    pub fn update_activity_state(
        &mut self,
        last_event_at: Option<&str>,
        lost_events: u32,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE d_service_state
                    SET last_event_at = CASE
                            WHEN ?1 IS NULL THEN last_event_at
                            WHEN last_event_at IS NULL OR last_event_at < ?1 THEN ?1
                            ELSE last_event_at
                        END,
                        lost_events = ?2
                  WHERE id = 1",
                params![last_event_at, lost_events as i64],
            )
            .map_err(db_err)?;
        Ok(())
    }

    /// Closes the open monitoring period for a user stop: `ended_at = now`,
    /// `stop_reason = 'user_stop'`, `records_action = 'pending'` and the final
    /// `event_count` counted from the stored rows. Idempotent when no period is
    /// open (returns `period_id = None`).
    pub fn close_open_period_for_stop(&mut self, now: &str) -> Result<StopOutcome, String> {
        let Some(period) = self.open_period()? else {
            return Ok(StopOutcome {
                period_id: None,
                ended_at: now.to_string(),
                event_count: 0,
            });
        };
        let count = self.count_events_for_period(&period.id)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        tx.execute(
            "UPDATE d_monitoring_periods
                SET ended_at = ?1, stop_reason = 'user_stop', records_action = 'pending',
                    event_count = ?2
              WHERE id = ?3 AND ended_at IS NULL",
            params![now, count as i64, period.id],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(StopOutcome {
            period_id: Some(period.id),
            ended_at: now.to_string(),
            event_count: count,
        })
    }

    /// Applies age and row-count retention to `d_events` and
    /// `d_extension_events`, refreshes the open period `event_count`, then runs
    /// `PRAGMA wal_checkpoint(PASSIVE)` and `PRAGMA optimize`.
    pub fn apply_retention(
        &mut self,
        retention: &RetentionConfig,
        now: DateTime<Utc>,
    ) -> Result<RetentionOutcome, String> {
        let days = retention.days.max(1) as i64;
        let cutoff = format_utc(now - Duration::days(days));
        let mut outcome = RetentionOutcome::default();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        outcome.deleted_events = tx
            .execute("DELETE FROM d_events WHERE ts_utc < ?1", params![cutoff])
            .map_err(db_err)? as u32;
        outcome.deleted_extension_events = tx
            .execute("DELETE FROM d_extension_events WHERE ts_utc < ?1", params![cutoff])
            .map_err(db_err)? as u32;
        if retention.max_events > 0 {
            let max_events = retention.max_events as i64;
            let total: i64 = tx
                .query_row("SELECT COUNT(*) FROM d_events", [], |row| row.get(0))
                .map_err(db_err)?;
            if total > max_events {
                let deleted = tx
                    .execute(
                        "DELETE FROM d_events WHERE id IN (
                            SELECT id FROM d_events ORDER BY ts_utc ASC, id ASC LIMIT ?1
                         )",
                        params![total - max_events],
                    )
                    .map_err(db_err)?;
                outcome.deleted_events = outcome.deleted_events.saturating_add(deleted as u32);
            }
            let total_ext: i64 = tx
                .query_row("SELECT COUNT(*) FROM d_extension_events", [], |row| row.get(0))
                .map_err(db_err)?;
            if total_ext > max_events {
                let deleted = tx
                    .execute(
                        "DELETE FROM d_extension_events WHERE id IN (
                            SELECT id FROM d_extension_events ORDER BY ts_utc ASC, id ASC LIMIT ?1
                         )",
                        params![total_ext - max_events],
                    )
                    .map_err(db_err)?;
                outcome.deleted_extension_events =
                    outcome.deleted_extension_events.saturating_add(deleted as u32);
            }
        }
        let open_period: Option<String> = tx
            .query_row(
                "SELECT id FROM d_monitoring_periods
                  WHERE ended_at IS NULL ORDER BY started_at ASC, id ASC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_err)?;
        if let Some(period_id) = open_period {
            let count: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM d_events WHERE period_id = ?1",
                    params![period_id],
                    |row| row.get(0),
                )
                .map_err(db_err)?;
            tx.execute(
                "UPDATE d_monitoring_periods SET event_count = ?1 WHERE id = ?2",
                params![count, period_id],
            )
            .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        self.checkpoint_and_optimize()?;
        Ok(outcome)
    }

    /// `PRAGMA wal_checkpoint(PASSIVE)` + `PRAGMA optimize` (hourly maintenance).
    pub fn checkpoint_and_optimize(&mut self) -> Result<(), String> {
        let _: (i64, i64, i64) = self
            .conn
            .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .map_err(db_err)?;
        self.conn.execute_batch("PRAGMA optimize;").map_err(db_err)?;
        Ok(())
    }
}

/// Test-only schema bootstrap: applies migration 0013 to a fresh database.
/// The migration references `consents(id)` (created by earlier migrations in
/// the real DB), so a minimal parent table is created first.
#[cfg(test)]
pub(crate) fn apply_test_schema(storage: &Storage) {
    storage
        .conn
        .execute_batch("CREATE TABLE consents (id TEXT PRIMARY KEY);")
        .expect("minimal consents parent table");
    storage
        .conn
        .execute_batch(include_str!("../../store/migrations/0013_d_monitoring.sql"))
        .expect("migration 0013 applies");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::test_support::event;
    use duyarga_contract::d_event::{DBytesQuality, DHostSource, DProtocol, DServiceState};

    fn ts(dt: DateTime<Utc>) -> String {
        format_utc(dt)
    }

    fn t0() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-29T10:00:00.000Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    fn open_period(storage: &Storage, id: &str, started_at: &str) {
        storage
            .conn
            .execute(
                "INSERT INTO d_monitoring_periods (id, started_at, ended_at, stop_reason, records_action, event_count)
                 VALUES (?1, ?2, NULL, NULL, 'pending', 0)",
                params![id, started_at],
            )
            .unwrap();
    }

    fn seed_state_row(storage: &Storage) {
        storage
            .conn
            .execute(
                "INSERT INTO d_service_state (id, state, platform, lost_events) VALUES (1, 'enabled', 'windows', 0)",
                [],
            )
            .unwrap();
    }

    fn test_storage() -> Storage {
        let storage = Storage::open_in_memory().unwrap();
        apply_test_schema(&storage);
        seed_state_row(&storage);
        storage
    }

    fn event_with(uuid: &str, ts_utc: &str) -> DEvent {
        let mut ev = event(uuid);
        ev.ts_utc = ts_utc.to_string();
        ev
    }

    #[test]
    fn batch_insert_writes_events_period_count_and_state_activity() {
        let mut storage = test_storage();
        open_period(&storage, "period-1", "2026-12-29T10:00:00.000Z");
        let batch = vec![
            event_with("u1", "2026-12-29T10:00:01.100Z"),
            event_with("u2", "2026-12-29T10:00:01.500Z"),
            event_with("u3", "2026-12-29T10:00:01.300Z"),
        ];
        let outcome = storage
            .insert_batch(&batch, Some("period-1"), "2026-12-29T10:00:01.600Z", 7)
            .unwrap();
        assert_eq!(outcome, InsertOutcome { inserted: 3, duplicate: 0 });

        let (period_id, ts_utc, direction, content, source, protocol, quality, backend): (
            Option<String>, String, String, String, String, String, String, String,
        ) = storage
            .conn
            .query_row(
                "SELECT period_id, ts_utc, direction, content_visibility, dest_host_source,
                        protocol, bytes_quality, capture_backend
                   FROM d_events WHERE event_uuid = 'u1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?, row.get(7)?)),
            )
            .unwrap();
        assert_eq!(period_id.as_deref(), Some("period-1"));
        assert_eq!(ts_utc, "2026-12-29T10:00:01.100Z");
        assert_eq!(direction, "outbound");
        assert_eq!(content, "not_visible");
        assert_eq!(source, "dns");
        assert_eq!(protocol, "tcp");
        assert_eq!(quality, "approximate");
        assert_eq!(backend, "win_etw_kernel_network");

        let period = storage.get_period("period-1").unwrap().unwrap();
        assert_eq!(period.event_count, 3);

        let (last_event_at, lost): (Option<String>, i64) = storage
            .conn
            .query_row("SELECT last_event_at, lost_events FROM d_service_state WHERE id = 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(last_event_at.as_deref(), Some("2026-12-29T10:00:01.500Z"));
        assert_eq!(lost, 7);

        // Second batch increments the counter; duplicate uuids are ignored.
        let more = vec![event_with("u3", "2026-12-29T10:00:02.000Z"), event_with("u4", "2026-12-29T10:00:02.100Z")];
        let outcome = storage
            .insert_batch(&more, Some("period-1"), "2026-12-29T10:00:02.200Z", 7)
            .unwrap();
        assert_eq!(outcome, InsertOutcome { inserted: 1, duplicate: 1 });
        assert_eq!(storage.get_period("period-1").unwrap().unwrap().event_count, 4);
        let (last_event_at, _): (Option<String>, i64) = storage
            .conn
            .query_row("SELECT last_event_at, lost_events FROM d_service_state WHERE id = 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        // u3's duplicate row is ignored; its later ts still only counts when inserted.
        assert_eq!(last_event_at.as_deref(), Some("2026-12-29T10:00:02.100Z"));
    }

    #[test]
    fn foreign_keys_are_enforced_so_the_period_must_exist_first() {
        let mut storage = test_storage();
        assert!(!storage.period_exists("period-missing").unwrap());
        let err = storage
            .insert_batch(&[event_with("u1", "2026-12-29T10:00:01.000Z")], Some("period-missing"), "2026-12-29T10:00:02.000Z", 0)
            .unwrap_err();
        assert!(err.contains("storage error"), "{err}");
        // Events can still be stored without a period (period_id NULL).
        let outcome = storage
            .insert_batch(&[event_with("u1", "2026-12-29T10:00:01.000Z")], None, "2026-12-29T10:00:02.000Z", 0)
            .unwrap();
        assert_eq!(outcome.inserted, 1);
    }

    #[test]
    fn stop_closes_the_open_period_once_with_final_count() {
        let mut storage = test_storage();
        open_period(&storage, "period-1", "2026-12-29T10:00:00.000Z");
        storage
            .insert_batch(&[event_with("u1", "2026-12-29T10:00:01.000Z"), event_with("u2", "2026-12-29T10:00:01.100Z")], Some("period-1"), "2026-12-29T10:00:02.000Z", 0)
            .unwrap();
        let outcome = storage.close_open_period_for_stop("2026-12-29T10:05:00.000Z").unwrap();
        assert_eq!(
            outcome,
            StopOutcome {
                period_id: Some("period-1".to_string()),
                ended_at: "2026-12-29T10:05:00.000Z".to_string(),
                event_count: 2,
            }
        );
        let (ended_at, reason, action, count): (Option<String>, Option<String>, String, i64) = storage
            .conn
            .query_row(
                "SELECT ended_at, stop_reason, records_action, event_count FROM d_monitoring_periods WHERE id = 'period-1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(ended_at.as_deref(), Some("2026-12-29T10:05:00.000Z"));
        assert_eq!(reason.as_deref(), Some("user_stop"));
        assert_eq!(action, "pending");
        assert_eq!(count, 2);
        assert!(storage.open_period().unwrap().is_none());

        // Idempotent: a second stop finds no open period.
        let again = storage.close_open_period_for_stop("2026-12-29T10:06:00.000Z").unwrap();
        assert_eq!(again.period_id, None);
        assert_eq!(again.event_count, 0);
    }

    #[test]
    fn retention_deletes_events_older_than_the_window_and_updates_open_period_count() {
        let mut storage = test_storage();
        open_period(&storage, "period-1", "2026-11-01T00:00:00.000Z");
        let now = t0();
        let old = ts(now - Duration::days(31));
        let borderline = ts(now - Duration::days(29));
        storage
            .insert_batch(
                &[
                    event_with("old-1", &old),
                    event_with("old-2", &old),
                    event_with("new-1", &borderline),
                ],
                Some("period-1"),
                &ts(now),
                0,
            )
            .unwrap();
        storage
            .conn
            .execute(
                "INSERT INTO d_extension_events (id, period_id, ts_utc, browser, extension_version, site_host, kind, field_types_json)
                 VALUES ('ext-old', 'period-1', ?1, 'chrome', '1.0.0', 'site.example', 'form_submit', '[\"email\"]')",
                params![old],
            )
            .unwrap();
        storage
            .conn
            .execute(
                "INSERT INTO d_extension_events (id, period_id, ts_utc, browser, extension_version, site_host, kind, field_types_json)
                 VALUES ('ext-new', 'period-1', ?1, 'chrome', '1.0.0', 'site.example', 'form_submit', '[\"email\"]')",
                params![borderline],
            )
            .unwrap();

        let outcome = storage.apply_retention(&RetentionConfig::default(), now).unwrap();
        assert_eq!(outcome.deleted_events, 2);
        assert_eq!(outcome.deleted_extension_events, 1);
        let ids: Vec<String> = {
            let mut stmt = storage.conn.prepare("SELECT event_uuid FROM d_events ORDER BY event_uuid").unwrap();
            let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
            rows.map(|r| r.unwrap()).collect()
        };
        assert_eq!(ids, vec!["new-1"]);
        let period = storage.get_period("period-1").unwrap().unwrap();
        assert_eq!(period.event_count, 1, "open period count reflects the remaining rows");
        let ext_count: i64 = storage
            .conn
            .query_row("SELECT COUNT(*) FROM d_extension_events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(ext_count, 1);
    }

    #[test]
    fn retention_max_events_keeps_the_newest_rows() {
        let mut storage = test_storage();
        open_period(&storage, "period-1", "2026-12-29T09:00:00.000Z");
        let now = t0();
        for i in 0..10 {
            let ev = event_with(&format!("e{i:02}"), &ts(now - Duration::seconds(100 - i)));
            storage.insert_batch(&[ev], Some("period-1"), &ts(now), 0).unwrap();
        }
        let retention = RetentionConfig { days: 30, max_events: 4 };
        let outcome = storage.apply_retention(&retention, now).unwrap();
        assert_eq!(outcome.deleted_events, 6);
        let remaining: Vec<String> = {
            let mut stmt = storage.conn.prepare("SELECT event_uuid FROM d_events ORDER BY ts_utc ASC").unwrap();
            let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
            rows.map(|r| r.unwrap()).collect()
        };
        assert_eq!(remaining, vec!["e06", "e07", "e08", "e09"]);
        assert_eq!(storage.get_period("period-1").unwrap().unwrap().event_count, 4);
        // Running again deletes nothing.
        let again = storage.apply_retention(&retention, now).unwrap();
        assert_eq!(again, RetentionOutcome::default());
    }

    #[test]
    fn update_activity_state_refreshes_only_activity_columns() {
        let mut storage = test_storage();
        storage
            .conn
            .execute(
                "UPDATE d_service_state SET last_event_at = '2026-12-29T10:00:05.000Z', consent_id = NULL, state = 'enabled' WHERE id = 1",
                [],
            )
            .unwrap();
        storage.update_activity_state(Some("2026-12-29T10:00:01.000Z"), 3).unwrap();
        let (last, lost, state): (Option<String>, i64, String) = storage
            .conn
            .query_row("SELECT last_event_at, lost_events, state FROM d_service_state WHERE id = 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .unwrap();
        assert_eq!(last.as_deref(), Some("2026-12-29T10:00:05.000Z"), "older timestamps never move it backwards");
        assert_eq!(lost, 3);
        assert_eq!(state, "enabled");
        storage.update_activity_state(Some("2026-12-29T10:01:00.000Z"), 4).unwrap();
        let last: Option<String> = storage
            .conn
            .query_row("SELECT last_event_at FROM d_service_state WHERE id = 1", [], |row| row.get(0))
            .unwrap();
        assert_eq!(last.as_deref(), Some("2026-12-29T10:01:00.000Z"));
    }

    #[test]
    fn load_activity_reads_persisted_columns_and_defaults_when_absent() {
        let mut storage = Storage::open_in_memory().unwrap();
        apply_test_schema(&storage);
        assert_eq!(storage.load_activity().unwrap(), (None, 0));
        seed_state_row(&storage);
        storage
            .update_activity_state(Some("2026-12-29T10:00:00.000Z"), 9)
            .unwrap();
        assert_eq!(
            storage.load_activity().unwrap(),
            (Some("2026-12-29T10:00:00.000Z".to_string()), 9)
        );
    }

    #[test]
    fn state_row_enum_values_match_the_contract() {
        // Guard against accidental drift between the service writer SQL and
        // the contract enums used by the core.
        assert_eq!(DServiceState::Enabled.as_str(), "enabled");
        assert_eq!(DBytesQuality::Approximate.as_str(), "approximate");
        assert_eq!(DHostSource::Dns.as_str(), "dns");
        assert_eq!(DProtocol::Tcp.as_str(), "tcp");
    }

    #[cfg(unix)]
    #[test]
    fn storage_open_rejects_a_symlinked_database_file() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!(
            "duyarga-d-agent-writer-symlink-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let victim = dir.join("victim.db");
        std::fs::write(&victim, b"not a database").unwrap();
        let link = dir.join("duyarga.db");
        symlink(&victim, &link).unwrap();
        let err = Storage::open(&link).unwrap_err();
        assert!(err.contains("symbolic link"), "{err}");
        assert_eq!(std::fs::read(&victim).unwrap(), b"not a database");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
