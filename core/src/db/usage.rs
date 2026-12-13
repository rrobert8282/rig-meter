//! Storing agent token usage and the queries behind the Agents page.

use super::models::UsageRecord;
use super::schema::{source_offsets, usage_records};
use crate::usage::{DayRow, OPENCODE, QWEN, SessionRow, Sums, Totals};
use diesel::dsl::sql;
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};
use diesel::upsert::excluded;
use std::collections::HashMap;

/// Shared by every query: `?1` is the first second of the range, `?2` a project or NULL for all.
const FILTER: &str = "ts >= ?1 AND (?2 IS NULL OR project = ?2)";

/// Saves records and how far each file was read, together, so a crash can't count lines twice or skip them.
/// A record seen before keeps the largest counts: Claude writes one line per content block of a request.
pub fn store(
    conn: &mut SqliteConnection,
    records: &[UsageRecord],
    offsets: &[(String, i64)],
) -> QueryResult<()> {
    conn.transaction(|conn| {
        for record in records {
            diesel::insert_into(usage_records::table)
                .values(record)
                .on_conflict(usage_records::dedupe_key)
                .do_update()
                .set((
                    usage_records::input.eq(sql::<BigInt>("MAX(input, excluded.input)")),
                    usage_records::cache_write
                        .eq(sql::<BigInt>("MAX(cache_write, excluded.cache_write)")),
                    usage_records::cache_read
                        .eq(sql::<BigInt>("MAX(cache_read, excluded.cache_read)")),
                    usage_records::output.eq(sql::<BigInt>("MAX(output, excluded.output)")),
                    usage_records::model.eq(excluded(usage_records::model)),
                ))
                .execute(conn)?;
        }
        save_offsets(conn, offsets)
    })
}

pub fn save_offsets(conn: &mut SqliteConnection, offsets: &[(String, i64)]) -> QueryResult<()> {
    for (path, offset) in offsets {
        diesel::replace_into(source_offsets::table)
            .values((
                source_offsets::path.eq(path),
                source_offsets::byte_offset.eq(offset),
            ))
            .execute(conn)?;
    }
    Ok(())
}

pub fn offsets(conn: &mut SqliteConnection) -> QueryResult<HashMap<String, u64>> {
    let rows: Vec<(String, i64)> = source_offsets::table.load(conn)?;
    Ok(rows
        .into_iter()
        .map(|(path, offset)| (path, offset as u64))
        .collect())
}

pub fn projects(conn: &mut SqliteConnection) -> QueryResult<Vec<String>> {
    usage_records::table
        .select(usage_records::project)
        .distinct()
        .order(usage_records::project)
        .load(conn)
}

#[derive(QueryableByName)]
struct AgentSums {
    #[diesel(sql_type = Text)]
    agent: String,
    #[diesel(embed)]
    sums: Sums,
}

pub fn totals(
    conn: &mut SqliteConnection,
    since: i64,
    project: Option<&str>,
) -> QueryResult<Totals> {
    let rows: Vec<AgentSums> = diesel::sql_query(format!(
        "SELECT agent, COUNT(*) AS requests, SUM(input) AS input, SUM(cache_write) AS cache_write,
                SUM(cache_read) AS cache_read, SUM(output) AS output, SUM(COALESCE(ok, 0)) AS ok,
                SUM(returned_chars) AS returned_chars
         FROM usage_records WHERE {FILTER} GROUP BY agent"
    ))
    .bind::<BigInt, _>(since)
    .bind::<Nullable<Text>, _>(project)
    .load(conn)?;

    let mut totals = Totals::default();
    for row in rows {
        let side = match row.agent.as_str() {
            QWEN => &mut totals.qwen,
            OPENCODE => &mut totals.opencode,
            _ => &mut totals.claude,
        };
        side.add(&row.sums);
    }
    Ok(totals)
}

/// Per local day; `utc_offset` is the local offset in seconds.
pub fn per_day(
    conn: &mut SqliteConnection,
    since: i64,
    project: Option<&str>,
    utc_offset: i64,
) -> QueryResult<Vec<DayRow>> {
    diesel::sql_query(format!(
        "SELECT (ts + ?3) / 86400 AS day, agent = '{QWEN}' AS qwen, agent = '{OPENCODE}' AS opencode,
                SUM(input + cache_write) AS input, SUM(cache_read) AS cache_read, SUM(output) AS output
         FROM usage_records WHERE {FILTER} GROUP BY day, qwen, opencode"
    ))
    .bind::<BigInt, _>(since)
    .bind::<Nullable<Text>, _>(project)
    .bind::<BigInt, _>(utc_offset)
    .load(conn)
}

/// Claude and opencode sessions, and Qwen calls grouped by project, tool and local day; newest first, at most `limit`.
pub fn sessions(
    conn: &mut SqliteConnection,
    since: i64,
    project: Option<&str>,
    utc_offset: i64,
    limit: i64,
) -> QueryResult<Vec<SessionRow>> {
    diesel::sql_query(format!(
        "SELECT MAX(ts) AS last, project, agent, MAX(model) AS model, COUNT(*) AS requests,
                SUM(input + cache_write) AS input, SUM(cache_read) AS cache_read, SUM(output) AS output,
                SUM(COALESCE(ok, 0)) AS ok
         FROM usage_records WHERE {FILTER} AND agent != '{QWEN}' GROUP BY session, agent
         UNION ALL
         SELECT MAX(ts), project, agent, COALESCE(MAX(tool), ''), COUNT(*), SUM(input + cache_write), SUM(cache_read), SUM(output),
                SUM(COALESCE(ok, 0))
         FROM usage_records WHERE {FILTER} AND agent = '{QWEN}' GROUP BY project, tool, (ts + ?3) / 86400
         ORDER BY last DESC LIMIT ?4"
    ))
    .bind::<BigInt, _>(since)
    .bind::<Nullable<Text>, _>(project)
    .bind::<BigInt, _>(utc_offset)
    .bind::<BigInt, _>(limit)
    .load(conn)
}
