//! One week in a few numbers, for comparing it with the week before.

use super::schema::speed_tests;
use crate::usage::{CLAUDE, SUBAGENT};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Double, Nullable, Text};

pub const WEEK: i64 = 7 * 86_400;

/// `None` where nothing was recorded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Week {
    pub kwh: Option<f64>,
    /// The hottest minute, in °C.
    pub cpu_temp: Option<f64>,
    pub gpu_temp: Option<f64>,
    /// The median speed test, in Mbit/s.
    pub download: Option<f64>,
    pub packet_loss: Option<f64>,
    pub claude_output: i64,
    pub local_output: i64,
}

/// The week that ends at `to`. `internet` is the ping target whose loss counts.
pub fn load(conn: &mut SqliteConnection, internet: Option<&str>, to: i64) -> QueryResult<Week> {
    let from = to - WEEK;
    let mut minutes = |aggregate: &str, key: &str| over_minutes(conn, aggregate, key, from, to);
    let packet_loss = match internet {
        Some(target) => minutes("AVG(value)", &format!("ping.{target}.loss"))?,
        None => None,
    };
    let mut week = Week {
        // Watts for a minute each.
        kwh: minutes("SUM(value) / 60000.0", "power.system")?,
        cpu_temp: minutes("MAX(value)", "cpu.package.temp")?,
        gpu_temp: minutes("MAX(value)", "gpu.temp")?,
        packet_loss,
        download: median_download(conn, from, to)?,
        ..Default::default()
    };
    (week.claude_output, week.local_output) = output_tokens(conn, from, to)?;
    Ok(week)
}

fn over_minutes(
    conn: &mut SqliteConnection,
    aggregate: &str,
    key: &str,
    from: i64,
    to: i64,
) -> QueryResult<Option<f64>> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = Nullable<Double>)]
        value: Option<f64>,
    }
    let row: Row = diesel::sql_query(format!(
        "SELECT {aggregate} AS value FROM samples
         WHERE metric_id = (SELECT id FROM metrics WHERE key = ?1) AND ts >= ?2 AND ts < ?3"
    ))
    .bind::<Text, _>(key)
    .bind::<BigInt, _>(from)
    .bind::<BigInt, _>(to)
    .get_result(conn)?;
    Ok(row.value)
}

fn median_download(conn: &mut SqliteConnection, from: i64, to: i64) -> QueryResult<Option<f64>> {
    let speeds: Vec<Option<f64>> = speed_tests::table
        .filter(speed_tests::ts.ge(from).and(speed_tests::ts.lt(to)))
        .filter(speed_tests::down_mbps.is_not_null())
        .order(speed_tests::down_mbps)
        .select(speed_tests::down_mbps)
        .load(conn)?;
    Ok(speeds.get(speeds.len() / 2).copied().flatten())
}

/// Claude's and the local agents' output tokens.
fn output_tokens(conn: &mut SqliteConnection, from: i64, to: i64) -> QueryResult<(i64, i64)> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = BigInt)]
        claude: i64,
        #[diesel(sql_type = BigInt)]
        everyone: i64,
    }
    let row: Row = diesel::sql_query(format!(
        "SELECT COALESCE(SUM(IIF(agent IN ('{CLAUDE}', '{SUBAGENT}'), output, 0)), 0) AS claude,
                COALESCE(SUM(output), 0) AS everyone
         FROM usage_records WHERE ts >= ?1 AND ts < ?2"
    ))
    .bind::<BigInt, _>(from)
    .bind::<BigInt, _>(to)
    .get_result(conn)?;
    Ok((row.claude, row.everyone - row.claude))
}
