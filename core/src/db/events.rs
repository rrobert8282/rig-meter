//! The events table: alerts raised and cleared, and what the Windows event log reports.

use super::models::Event;
use super::schema::events;
use super::usage::save_offsets;
use diesel::prelude::*;

/// Saves events and how far their log was read together, so a crash can't store one twice or skip it.
pub fn store(
    conn: &mut SqliteConnection,
    events: &[Event],
    offsets: &[(String, i64)],
) -> QueryResult<()> {
    conn.transaction(|conn| {
        diesel::insert_into(events::table)
            .values(events)
            .execute(conn)?;
        save_offsets(conn, offsets)
    })
}

/// The latest `limit` events, newest first.
pub fn recent(conn: &mut SqliteConnection, limit: i64) -> QueryResult<Vec<Event>> {
    events::table
        .order((events::ts.desc(), events::id.desc()))
        .limit(limit)
        .select(Event::as_select())
        .load(conn)
}
