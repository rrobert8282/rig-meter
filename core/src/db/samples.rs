//! Writing and reading metric samples: one-minute averages of the metrics some page has a history for.

use super::models::NewSample;
use super::schema::{metrics, samples};
use crate::collectors::system::is_virtual_interface;
use crate::sample::Sample;
use diesel::prelude::*;
use std::collections::HashMap;

/// SQLite allows 32,766 bound values per statement; a sample row binds 3.
const ROWS_PER_STATEMENT: usize = 10_000;

/// Every other metric is only shown live.
const STORED: [&str; 11] = [
    "cpu.package.power",
    "cpu.package.temp",
    "cpu.throttling",
    "cpu.total.load",
    "disk.total.active",
    "disk.total.read",
    "disk.total.write",
    "gpu.load",
    "gpu.power",
    "gpu.temp",
    "memory.used",
];

pub fn is_stored(key: &str) -> bool {
    let (group, rest) = key.split_once('.').unwrap_or((key, ""));
    match group {
        // A virtual adapter's traffic also crosses a physical one.
        "net" => !is_virtual_interface(rest),
        "ping" => !rest.ends_with(".jitter"),
        "power" | "wsl_disk" => true,
        _ => STORED.contains(&key),
    }
}

/// Caches metric ids so each key costs one lookup per run, not one per sample.
#[derive(Default)]
pub struct MetricIds(HashMap<String, i32>);

impl MetricIds {
    fn get_or_create(&mut self, conn: &mut SqliteConnection, key: &str) -> QueryResult<i32> {
        if let Some(&id) = self.0.get(key) {
            return Ok(id);
        }
        diesel::insert_or_ignore_into(metrics::table)
            .values(metrics::key.eq(key))
            .execute(conn)?;
        let id = metrics::table
            .filter(metrics::key.eq(key))
            .select(metrics::id)
            .first(conn)?;
        self.0.insert(key.to_owned(), id);
        Ok(id)
    }
}

/// Inserts samples in one transaction. A sample for an existing (key, ts) replaces it.
pub fn insert(
    conn: &mut SqliteConnection,
    ids: &mut MetricIds,
    batch: &[Sample],
) -> QueryResult<()> {
    let result = conn.transaction(|conn| {
        let mut rows = Vec::with_capacity(batch.len());
        for sample in batch {
            let metric_id = ids.get_or_create(conn, &sample.key)?;
            rows.push(NewSample {
                metric_id,
                ts: sample.ts,
                value: sample.value,
            });
        }
        for chunk in rows.chunks(ROWS_PER_STATEMENT) {
            diesel::replace_into(samples::table)
                .values(chunk)
                .execute(conn)?;
        }
        Ok(())
    });
    if result.is_err() {
        // Ids created inside the rolled-back transaction no longer exist.
        ids.0.clear();
    }
    result
}

/// Samples of `key` with `from <= ts < to`, oldest first.
pub fn series(
    conn: &mut SqliteConnection,
    key: &str,
    from: i64,
    to: i64,
) -> QueryResult<Vec<(i64, f64)>> {
    samples::table
        .inner_join(metrics::table)
        .filter(metrics::key.eq(key))
        .filter(samples::ts.ge(from).and(samples::ts.lt(to)))
        .order(samples::ts)
        .select((samples::ts, samples::value))
        .load(conn)
}
