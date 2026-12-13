//! The Timeline page: the last 7 days next to the 7 before, then alerts and what the Windows event log reported,
//! newest first.

use crate::ui::{AppWindow, EventRow, Tile};
use crate::ui_bridge::set_list;
use chrono::{Local, TimeZone};
use diesel::SqliteConnection;
use rig_core::collectors::power;
use rig_core::config::{Config, Power};
use rig_core::db;
use rig_core::db::models::Event;
use rig_core::db::weekly::{self, WEEK, Week};
use rig_core::format;
use rig_core::network_history::internet_target;
use rig_core::sample::unix_now;
use rig_core::status::Level;

/// More than anyone scrolls through; keeps each refresh cheap.
const EVENTS_SHOWN: i64 = 200;
/// Two weeks of minutes change slowly.
const WEEKS_EVERY_SECONDS: i64 = 600;

pub struct TimelinePage {
    conn: Option<SqliteConnection>,
    /// The ping target whose packet loss is shown.
    internet: Option<String>,
    power: Power,
    weeks_loaded_at: i64,
}

impl TimelinePage {
    pub fn new(conn: Option<SqliteConnection>, config: &Config) -> Self {
        Self {
            conn,
            internet: internet_target(config).map(str::to_owned),
            power: config.power.clone(),
            weeks_loaded_at: 0,
        }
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

        let now = unix_now();
        if now - self.weeks_loaded_at >= WEEKS_EVERY_SECONDS {
            let internet = self.internet.as_deref();
            let this = weekly::load(conn, internet, now)?;
            let before = weekly::load(conn, internet, now - WEEK)?;
            set_list(
                window.get_week_tiles(),
                week_tiles(&this, &before, &self.power),
                |model| window.set_week_tiles(model),
            );
            self.weeks_loaded_at = now;
        }
        Ok(())
    }
}

fn week_tiles(this: &Week, before: &Week, power: &Power) -> Vec<Tile> {
    let tile = |title: &str, this: Option<String>, before: Option<String>| Tile {
        title: title.into(),
        value: this.unwrap_or("—".into()).into(),
        detail: before
            .map(|before| format!("before: {before}"))
            .unwrap_or_default()
            .into(),
        ..Default::default()
    };
    let compare = |title: &str, value: fn(&Week) -> Option<f64>, text: fn(f64) -> String| {
        tile(title, value(this).map(text), value(before).map(text))
    };
    let energy = |week: &Week| {
        let kwh = week.kwh?;
        let cost = power::cost(kwh, power.price_per_kwh);
        Some(cost.map_or_else(
            || format::kwh(kwh),
            |cost| {
                format!(
                    "{} · {}",
                    format::kwh(kwh),
                    format::money(cost, &power.currency)
                )
            },
        ))
    };
    let tokens = |tokens: i64| (tokens > 0).then(|| format::short(tokens as f64));
    vec![
        tile("Energy", energy(this), energy(before)),
        compare("Hottest CPU minute", |week| week.cpu_temp, format::celsius),
        compare("Hottest GPU minute", |week| week.gpu_temp, format::celsius),
        compare("Median download", |week| week.download, format::mbit),
        compare(
            "Packet loss",
            |week| week.packet_loss,
            |loss| format!("{loss:.2}%"),
        ),
        tile(
            "Claude output",
            tokens(this.claude_output),
            tokens(before.claude_output),
        ),
        tile(
            "Qwen + opencode",
            tokens(this.local_output),
            tokens(before.local_output),
        ),
    ]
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
