//! Deletes what no page reads any more, run by the writer once an hour.

use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use diesel::sql_types::BigInt;

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;

/// The longest chart, data used per day, covers 31 days.
pub const KEEP_SAMPLES: i64 = 32 * DAY;
/// The Processes page goes back 24 hours.
pub const KEEP_PROCESSES: i64 = 25 * HOUR;

pub fn run(conn: &mut SqliteConnection, now: i64) -> QueryResult<()> {
    // Naming the metrics lets SQLite look each one's oldest rows up instead of reading the whole table.
    diesel::sql_query("DELETE FROM samples WHERE metric_id IN (SELECT id FROM metrics) AND ts < ?")
        .bind::<BigInt, _>(now - KEEP_SAMPLES)
        .execute(conn)?;
    diesel::sql_query("DELETE FROM process_snaps WHERE ts < ?")
        .bind::<BigInt, _>(now - KEEP_PROCESSES)
        .execute(conn)?;
    // Hand the freed pages back to the OS.
    conn.batch_execute("PRAGMA incremental_vacuum;")
}
