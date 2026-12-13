//! The Timeline page: alerts and what the Windows event log reported, newest first.

use crate::ui::{AppWindow, EventRow};
use crate::ui_bridge::set_list;
use chrono::{Local, TimeZone};
use diesel::SqliteConnection;
use rig_core::db;
use rig_core::db::models::Event;
use rig_core::status::Level;

/// More than anyone scrolls through; keeps each refresh cheap.
const EVENTS_SHOWN: i64 = 200;

pub struct TimelinePage {
    conn: Option<SqliteConnection>,
}

impl TimelinePage {
    pub fn new(conn: Option<SqliteConnection>) -> Self {
        Self { conn }
    }

    pub fn refresh(&mut self, window: &AppWindow) {
        let note = match self.load(window) {
            Ok(()) => String::new(),
            Err(err) => format!("Couldn't read events: {err}"),
        };
        window.set_timeline_note(note.into());
    }

    fn load(&mut self, window: &AppWindow) -> Result<(), db::Error> {
        let conn = self
            .conn
            .as_mut()
            .ok_or("the history database isn't available")?;

        let events = db::events::recent(conn, EVENTS_SHOWN)?;
        let rows: Vec<EventRow> = events.iter().map(event_row).collect();
        set_list(window.get_timeline_rows(), rows, |model| {
            window.set_timeline_rows(model)
        });
        Ok(())
    }
}

fn event_row(event: &Event) -> EventRow {
    let when = Local
        .timestamp_opt(event.ts, 0)
        .single()
        .map(|time| time.format("%b %-d, %H:%M").to_string())
        .unwrap_or_default();

    let message = if event.kind == "alert_cleared" {
        format!("Over: {}", event.message)
    } else {
        event.message.clone()
    };

    EventRow {
        when: when.into(),
        message: message.into(),
        level: level_of(&event.kind) as i32,
    }
}

fn level_of(kind: &str) -> Level {
    match kind {
        "shutdown" | "hardware_error" => Level::Critical,
        "alert" | "app_crash" | "app_hang" => Level::Warning,
        _ => Level::Ok,
    }
}
