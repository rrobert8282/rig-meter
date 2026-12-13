//! Rollups and retention, run by the writer once a minute.

use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use diesel::sql_types::BigInt;

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

pub const KEEP_RAW: i64 = 2 * DAY;
pub const KEEP_MINUTES: i64 = 90 * DAY;
pub const KEEP_PROCESSES: i64 = 7 * DAY;

/// Rolls finished minutes and hours up, then deletes expired rows. Calling it again changes nothing.
pub fn run(conn: &mut SqliteConnection, now: i64) -> QueryResult<()> {
    conn.transaction(|conn| {
        roll_up_minutes(conn, now)?;
        roll_up_hours(conn, now)?;
        prune(conn, now)
    })?;
    // Hand the pages freed by pruning back to the OS.
    conn.batch_execute("PRAGMA incremental_vacuum;")
}

/// Every minute after the last rolled-up one, up to the current (unfinished) minute.
/// A minute the app was partly off for rolls up with the samples it has.
fn roll_up_minutes(conn: &mut SqliteConnection, now: i64) -> QueryResult<usize> {
    diesel::sql_query(
        "INSERT OR REPLACE INTO samples_1m (metric_id, ts, min, avg, max)
         SELECT metric_id, ts / 60 * 60 AS minute, MIN(value), AVG(value), MAX(value)
         FROM samples
         WHERE ts >= (SELECT COALESCE(MAX(ts) + 60, 0) FROM samples_1m) AND ts < ?
         GROUP BY metric_id, minute",
    )
    .bind::<BigInt, _>(now - now.rem_euclid(MINUTE))
    .execute(conn)
}

/// Hours are built from minutes; their average is the mean of the minute averages.
fn roll_up_hours(conn: &mut SqliteConnection, now: i64) -> QueryResult<usize> {
    diesel::sql_query(
        "INSERT OR REPLACE INTO samples_1h (metric_id, ts, min, avg, max)
         SELECT metric_id, ts / 3600 * 3600 AS hour, MIN(min), AVG(avg), MAX(max)
         FROM samples_1m
         WHERE ts >= (SELECT COALESCE(MAX(ts) + 3600, 0) FROM samples_1h) AND ts < ?
         GROUP BY metric_id, hour",
    )
    .bind::<BigInt, _>(now - now.rem_euclid(HOUR))
    .execute(conn)
}

/// Runs every minute, so each pass deletes about a minute of rows: no batching needed.
fn prune(conn: &mut SqliteConnection, now: i64) -> QueryResult<()> {
    diesel::sql_query("DELETE FROM samples WHERE ts < ?")
        .bind::<BigInt, _>(now - KEEP_RAW)
        .execute(conn)?;
    diesel::sql_query("DELETE FROM samples_1m WHERE ts < ?")
        .bind::<BigInt, _>(now - KEEP_MINUTES)
        .execute(conn)?;
    diesel::sql_query("DELETE FROM process_snaps WHERE ts < ?")
        .bind::<BigInt, _>(now - KEEP_PROCESSES)
        .execute(conn)?;
    Ok(())
}
