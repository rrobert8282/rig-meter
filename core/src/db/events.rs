//! The events table: alerts raised and cleared.

use super::models::Event;
use super::schema::events;
use diesel::prelude::*;

pub fn insert(conn: &mut SqliteConnection, event: &Event) -> QueryResult<usize> {
    diesel::insert_into(events::table)
        .values(event)
        .execute(conn)
}

/// The latest `limit` events, newest first.
pub fn recent(conn: &mut SqliteConnection, limit: i64) -> QueryResult<Vec<Event>> {
    events::table
        .order((events::ts.desc(), events::id.desc()))
        .limit(limit)
        .select(Event::as_select())
        .load(conn)
}
