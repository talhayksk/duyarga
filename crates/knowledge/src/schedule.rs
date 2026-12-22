//! Automatic update scheduling (architecture §6.3 A5): when `auto_update_kb`
//! (and/or `auto_update_rules`) is enabled, a check/update runs at the earliest
//! 10 minutes after application start and then at most once every 24 hours.
//! Pure functions so the due logic is testable without sleeping.

use chrono::{DateTime, Duration, Utc};

pub const AUTO_CHECK_INITIAL_DELAY_MINUTES: i64 = 10;
pub const AUTO_CHECK_INTERVAL_HOURS: i64 = 24;

/// Earliest instant at which the next automatic check may run.
///
/// * never checked before → `started_at + 10 min`
/// * checked before → `max(started_at + 10 min, last_checked_at + 24 h)`
pub fn next_auto_check_at(started_at: DateTime<Utc>, last_checked_at: Option<DateTime<Utc>>) -> DateTime<Utc> {
    let earliest_after_start = started_at + Duration::minutes(AUTO_CHECK_INITIAL_DELAY_MINUTES);
    match last_checked_at {
        None => earliest_after_start,
        Some(last) => {
            let after_interval = last + Duration::hours(AUTO_CHECK_INTERVAL_HOURS);
            if after_interval > earliest_after_start {
                after_interval
            } else {
                earliest_after_start
            }
        }
    }
}

/// True when an automatic check is due at `now`.
pub fn is_auto_check_due(
    now: DateTime<Utc>,
    started_at: DateTime<Utc>,
    last_checked_at: Option<DateTime<Utc>>,
) -> bool {
    now >= next_auto_check_at(started_at, last_checked_at)
}

/// Parses an RFC 3339 / ISO-8601 UTC timestamp (`2026-12-22T09:05:00.000Z`).
pub fn parse_utc_timestamp(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}
