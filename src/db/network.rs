//! Speed test history, and network traffic summed per day for the Network page.

use super::models::SpeedTest;
use super::schema::speed_tests;
use diesel::dsl::max;
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Double, Text};

pub fn insert_speed_test(conn: &mut SqliteConnection, test: &SpeedTest) -> QueryResult<usize> {
    diesel::insert_into(speed_tests::table)
        .values(test)
        .execute(conn)
}

/// The latest `limit` tests, newest first.
pub fn speed_tests(conn: &mut SqliteConnection, limit: i64) -> QueryResult<Vec<SpeedTest>> {
    speed_tests::table
        .order(speed_tests::ts.desc())
        .limit(limit)
        .select(SpeedTest::as_select())
        .load(conn)
}

/// When the last test ran, failed or not: the schedule continues from there after a restart.
pub fn last_speed_test_ts(conn: &mut SqliteConnection) -> QueryResult<Option<i64>> {
    speed_tests::table.select(max(speed_tests::ts)).first(conn)
}

/// The sum of one `net.<interface>.<down|up>` metric's values over one local day.
#[derive(Debug, Clone, PartialEq, QueryableByName)]
pub struct TrafficSum {
    #[diesel(sql_type = Text)]
    pub key: String,
    #[diesel(sql_type = BigInt)]
    pub day: i64,
    /// Mbit/s summed over the rows; times the seconds each row stands for, that's Mbit.
    #[diesel(sql_type = Double)]
    pub mbit_per_s: f64,
}

/// Per-day sums of every network throughput metric with `from <= ts < to`: raw 5-second rows, or 1-minute
/// rollups' averages. Days are local: `(ts + utc_offset) / 86400`.
pub fn traffic_sums(
    conn: &mut SqliteConnection,
    minutes: bool,
    from: i64,
    to: i64,
    utc_offset: i64,
) -> QueryResult<Vec<TrafficSum>> {
    let (table, value) = if minutes {
        ("samples_1m", "avg")
    } else {
        ("samples", "value")
    };
    diesel::sql_query(format!(
        "SELECT metrics.key AS key, (t.ts + ?3) / 86400 AS day, SUM(t.{value}) AS mbit_per_s
         FROM {table} t JOIN metrics ON metrics.id = t.metric_id
         WHERE metrics.key LIKE 'net.%' AND t.ts >= ?1 AND t.ts < ?2
         GROUP BY metrics.key, day"
    ))
    .bind::<BigInt, _>(from)
    .bind::<BigInt, _>(to)
    .bind::<BigInt, _>(utc_offset)
    .load(conn)
}
