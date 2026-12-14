//! Storing agent token usage and the queries behind the Agents page.

use super::models::UsageRecord;
use super::schema::{run_energy, source_offsets, tool_calls, usage_records};
use crate::config::Prices;
use crate::gpu_energy::GpuPower;
use crate::usage::{
    self, CLAUDE, DayRow, Grouping, OPENCODE, QWEN, SUBAGENT, Sums, TableRow, Totals, Worker,
};
use diesel::dsl::{max, sql};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Double, Nullable, Text};
use diesel::upsert::excluded;
use std::collections::HashMap;

/// Shared by every query: `?1` is the first second of the range, `?2` a project or NULL for all.
const FILTER: &str = "ts >= ?1 AND (?2 IS NULL OR project = ?2)";

/// Seconds.
const CLAUDE_PAUSE: i64 = 5 * 60;

const COST: &str = "token_cost(model, input, cache_write, cache_read, output)";
/// A table row's numbers. A Qwen record is itself a call, with `ok` saying how it went; Claude's calls are the
/// tools it used.
const ROW_SUMS: &str = "MAX(ts) AS last, COUNT(*) AS requests, SUM(input + cache_write) AS input,
    SUM(cache_read) AS cache_read, SUM(output) AS output,
    COUNT(ok) + COALESCE(SUM(tools.calls), 0) AS calls,
    COALESCE(SUM(ok = 0), 0) + COALESCE(SUM(tools.failed), 0) AS failed_calls";
const RECORDS_WITH_TOOLS: &str = "usage_records LEFT JOIN
    (SELECT record_id, COUNT(*) AS calls, SUM(failed) AS failed FROM tool_calls GROUP BY record_id) AS tools
    ON tools.record_id = usage_records.id";

#[diesel::declare_sql_function]
extern "SQL" {
    /// A request's cost in USD at API prices, or NULL for a model without a price.
    fn token_cost(
        model: Text,
        input: BigInt,
        cache_write: BigInt,
        cache_read: BigInt,
        output: BigInt,
    ) -> Nullable<Double>;
}

/// The prices `token_cost` uses in this connection's queries.
pub fn set_prices(conn: &mut SqliteConnection, prices: Prices) -> QueryResult<()> {
    token_cost_utils::register_impl(
        conn,
        move |model: String, input: i64, cache_write: i64, cache_read: i64, output: i64| {
            usage::cost(&prices, &model, input, cache_write, cache_read, output)
        },
    )
}

/// Saves records, which earlier tool calls failed, and how far each file was read, together, so a crash can't count
/// lines twice or skip them.
/// A record seen before keeps the largest counts: Claude writes one line per content block of a request.
pub fn store(
    conn: &mut SqliteConnection,
    records: &[UsageRecord],
    failed_calls: &[String],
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
                    usage_records::thinking.eq(sql::<BigInt>("MAX(thinking, excluded.thinking)")),
                    usage_records::seconds.eq(sql::<BigInt>("MAX(seconds, excluded.seconds)")),
                    usage_records::model.eq(excluded(usage_records::model)),
                ))
                .execute(conn)?;
            store_tool_calls(conn, record)?;
        }
        diesel::update(tool_calls::table.filter(tool_calls::id.eq_any(failed_calls)))
            .set(tool_calls::failed.eq(true))
            .execute(conn)?;
        save_offsets(conn, offsets)
    })
}

fn store_tool_calls(conn: &mut SqliteConnection, record: &UsageRecord) -> QueryResult<()> {
    if record.tool_calls.is_empty() {
        return Ok(());
    }
    let record_id: i32 = usage_records::table
        .filter(usage_records::dedupe_key.eq(&record.dedupe_key))
        .select(usage_records::id)
        .first(conn)?;
    for id in &record.tool_calls {
        diesel::insert_or_ignore_into(tool_calls::table)
            .values((
                tool_calls::id.eq(id),
                tool_calls::record_id.eq(record_id),
                tool_calls::failed.eq(false),
            ))
            .execute(conn)?;
    }
    Ok(())
}

/// The energy of the local runs among `records`. Runs queue for the one GPU and their logged time includes the wait,
/// so a run starts no earlier than the previous one ended.
pub fn store_energy(
    conn: &mut SqliteConnection,
    records: &[UsageRecord],
    gpu_power: &GpuPower,
) -> QueryResult<()> {
    for run in records.iter().filter(|record| record.seconds > 0) {
        let previous_end: Option<i64> = usage_records::table
            .filter(
                usage_records::seconds
                    .gt(0)
                    .and(usage_records::ts.lt(run.ts)),
            )
            .select(max(usage_records::ts))
            .first(conn)?;
        let started = (run.ts - run.seconds).max(previous_end.unwrap_or(0));
        let Some(gpu_wh) = gpu_power.watt_hours(started, run.ts) else {
            continue;
        };
        usage_records::table
            .filter(usage_records::dedupe_key.eq(&run.dedupe_key))
            .select((usage_records::id, gpu_wh.into_sql::<Double>()))
            .insert_into(run_energy::table)
            .into_columns((run_energy::record_id, run_energy::gpu_wh))
            .on_conflict_do_nothing()
            .execute(conn)?;
    }
    Ok(())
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
                SUM(returned_chars) AS returned_chars, SUM(thinking) AS thinking, SUM({COST}) AS cost,
                SUM(gpu_wh) AS gpu_wh, SUM(IIF(gpu_wh IS NULL, 0, output)) AS measured_output
         FROM usage_records LEFT JOIN run_energy ON record_id = usage_records.id
         WHERE {FILTER} GROUP BY agent"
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

/// The table's rows, newest first, at most `limit`. Sessions are Claude's and opencode's; Qwen has none, so her
/// calls are grouped by project, tool and local day.
pub fn table_rows(
    conn: &mut SqliteConnection,
    grouping: Grouping,
    since: i64,
    project: Option<&str>,
    utc_offset: i64,
    limit: i64,
) -> QueryResult<Vec<TableRow>> {
    let select = |names: &str, context: &str, and: &str, group: &str| {
        format!(
            "SELECT {ROW_SUMS}, SUM({COST}) AS cost, {context} AS context, {names}
             FROM {RECORDS_WITH_TOOLS} WHERE {FILTER} {and} GROUP BY {group}"
        )
    };
    let rows = match grouping {
        // Beside a single MAX(ts), SQLite takes plain columns from the row that has it: the latest request.
        Grouping::Sessions => format!(
            "{} UNION ALL {}",
            select(
                "project, agent, model",
                "input + cache_write + cache_read",
                &format!("AND agent != '{QWEN}'"),
                "session, agent",
            ),
            select(
                "project, agent, COALESCE(tool, '') AS model",
                "0",
                &format!("AND agent = '{QWEN}'"),
                "project, tool, (ts + ?3) / 86400",
            )
        ),
        Grouping::Models => select("'' AS project, agent, model", "0", "", "agent, model"),
        Grouping::Projects => select("project, '' AS agent, '' AS model", "0", "", "project"),
    };
    diesel::sql_query(format!("{rows} ORDER BY last DESC LIMIT ?4"))
        .bind::<BigInt, _>(since)
        .bind::<Nullable<Text>, _>(project)
        .bind::<BigInt, _>(utc_offset)
        .bind::<BigInt, _>(limit)
        .load(conn)
}

/// When Claude (with its subagents) or the local model was at work between `from` and `to`, as (start, end).
/// Claude's log only has the moment each answer came: requests up to `CLAUDE_PAUSE` apart count as one stretch.
pub fn activity(
    conn: &mut SqliteConnection,
    worker: Worker,
    from: i64,
    to: i64,
) -> QueryResult<Vec<(i64, i64)>> {
    let records = usage_records::table
        .filter(usage_records::ts.ge(from).and(usage_records::ts.lt(to)))
        .order(usage_records::ts);
    match worker {
        Worker::Claude => {
            let answers: Vec<i64> = records
                .filter(usage_records::agent.eq_any([CLAUDE, SUBAGENT]))
                .select(usage_records::ts)
                .load(conn)?;
            Ok(answers
                .windows(2)
                .map(|pair| (pair[0], pair[1]))
                .filter(|(start, end)| end - start <= CLAUDE_PAUSE)
                .collect())
        }
        Worker::Local => records
            .filter(usage_records::seconds.gt(0))
            .select((
                usage_records::ts - usage_records::seconds,
                usage_records::ts,
            ))
            .load(conn),
    }
}
