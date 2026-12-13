//! Snapshots of the top processes, for the Processes page's history.

use super::models::ProcessRow;
use super::schema::process_snaps;
use diesel::prelude::*;

/// Stores one snapshot; a snapshot already stored at the same time is replaced.
pub fn insert(conn: &mut SqliteConnection, rows: &[ProcessRow]) -> QueryResult<usize> {
    diesel::replace_into(process_snaps::table)
        .values(rows)
        .execute(conn)
}

/// The last snapshot taken at or before `ts`; empty when there's none.
pub fn snapshot_at(conn: &mut SqliteConnection, ts: i64) -> QueryResult<Vec<ProcessRow>> {
    let taken: Option<i64> = process_snaps::table
        .filter(process_snaps::ts.le(ts))
        .select(diesel::dsl::max(process_snaps::ts))
        .first(conn)?;
    let Some(taken) = taken else {
        return Ok(Vec::new());
    };
    process_snaps::table
        .filter(process_snaps::ts.eq(taken))
        .order(process_snaps::cpu_pct.desc())
        .select(ProcessRow::as_select())
        .load(conn)
}
