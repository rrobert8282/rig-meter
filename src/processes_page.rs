//! The Processes page: the busiest and largest processes now, or at a moment picked on the 24-hour CPU chart.

use crate::chart;
use crate::collectors::power::DAY;
use crate::collectors::processes::TOP;
use crate::db::models::ProcessRow;
use crate::db::samples::{self, Resolution};
use crate::db::{self, processes};
use crate::format;
use crate::live::{Live, WINDOW};
use crate::ui::{AppWindow, Bar};
use crate::ui_bridge::set_list;
use chrono::{DateTime, Local};
use diesel::SqliteConnection;

const MB: f64 = 1_048_576.0;
/// The day chart changes slowly; read it once a minute.
const CHART_EVERY_SECONDS: i64 = 60;

/// "chrome (×12)" for a name with several instances.
pub fn process_label(row: &ProcessRow) -> String {
    if row.count > 1 {
        format!("{} (×{})", row.name, row.count)
    } else {
        row.name.clone()
    }
}

/// `n` rows, largest `key` first.
pub fn largest(rows: &[ProcessRow], n: usize, key: fn(&ProcessRow) -> f64) -> Vec<ProcessRow> {
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| key(b).total_cmp(&key(a)));
    rows.truncate(n);
    rows
}

pub struct ProcessesPage {
    conn: Option<SqliteConnection>,
    /// The moment picked on the chart, and the snapshot stored then; `None` shows now.
    picked: Option<(i64, Vec<ProcessRow>)>,
    /// CPU load over the last 24 hours, one value per chart slot, starting at `day_from`.
    day: Vec<f64>,
    day_from: i64,
    error: Option<String>,
}

impl ProcessesPage {
    pub fn new(conn: Option<SqliteConnection>) -> Self {
        Self {
            conn,
            picked: None,
            day: Vec::new(),
            day_from: 0,
            error: None,
        }
    }

    /// Shows the snapshot at `fraction` (0–1) of the way across the day chart.
    pub fn pick(&mut self, fraction: f32) {
        let ts = self.day_from + (f64::from(fraction.clamp(0.0, 1.0)) * DAY as f64) as i64;
        let Some(conn) = self.conn.as_mut() else {
            return;
        };
        match processes::snapshot_at(conn, ts) {
            Ok(rows) => self.picked = Some((ts, rows)),
            Err(err) => self.error = Some(err.to_string()),
        }
    }

    pub fn show_now(&mut self) {
        self.picked = None;
    }

    fn refresh_chart(&mut self) {
        let now = Local::now().timestamp();
        let loaded_at = self.day_from + DAY;
        if now - loaded_at < CHART_EVERY_SECONDS {
            return;
        }
        let Some(conn) = self.conn.as_mut() else {
            self.error = Some("the history database isn't available".into());
            return;
        };
        let from = now - DAY;
        match load_day(conn, from, now) {
            Ok(day) => {
                self.day = day;
                self.day_from = from;
                self.error = None;
            }
            Err(err) => self.error = Some(err.to_string()),
        }
    }

    pub fn show(&mut self, window: &AppWindow, live: &Live, now: &[ProcessRow]) {
        self.refresh_chart();
        let (rows, when) = match &self.picked {
            Some((ts, rows)) => {
                let taken = rows.first().map_or(*ts, |row| row.ts);
                (rows.as_slice(), format!("At {}", local_time(taken)))
            }
            None => (now, "Now".to_owned()),
        };
        let total_mb = live.latest("memory.total").unwrap_or(0.0);
        let bar = |row: &ProcessRow, fraction: f64| Bar {
            label: process_label(row).into(),
            fraction: fraction.clamp(0.0, 1.0) as f32,
            text: format!(
                "{} · {}",
                format::percent(row.cpu_pct),
                format::bytes(row.mem_mb * MB)
            )
            .into(),
            level: 0,
        };
        let by_cpu = largest(rows, TOP, |row| row.cpu_pct)
            .iter()
            .map(|row| bar(row, row.cpu_pct / 100.0))
            .collect();
        let by_memory = largest(rows, TOP, |row| row.mem_mb)
            .iter()
            .map(|row| {
                bar(
                    row,
                    if total_mb > 0.0 {
                        row.mem_mb / total_mb
                    } else {
                        0.0
                    },
                )
            })
            .collect();
        set_list(window.get_processes_cpu(), by_cpu, |model| {
            window.set_processes_cpu(model)
        });
        set_list(window.get_processes_memory(), by_memory, |model| {
            window.set_processes_memory(model)
        });

        window.set_processes_day_line(chart::line_path(&self.day, WINDOW, 100.0).into());
        window.set_processes_day_area(chart::area_path(&self.day, WINDOW, 100.0).into());
        let marker = self.picked.as_ref().map(|(ts, _)| {
            let fraction = (ts - self.day_from) as f64 / DAY as f64;
            chart::marker_path((fraction * (WINDOW - 1) as f64) as usize)
        });
        window.set_processes_marker(marker.unwrap_or_default().into());
        window.set_processes_picked(self.picked.is_some());
        window.set_processes_when(when.into());

        let note = match (&self.error, &self.picked) {
            (Some(error), _) => format!("Couldn't read process history: {error}"),
            (None, Some((_, rows))) if rows.is_empty() => {
                "No snapshot that early: they're taken once a minute and kept for 7 days.".into()
            }
            _ => String::new(),
        };
        window.set_processes_note(note.into());
    }
}

/// CPU load from minute rollups, averaged into the chart's slots.
fn load_day(conn: &mut SqliteConnection, from: i64, to: i64) -> Result<Vec<f64>, db::Error> {
    let minutes: Vec<(i64, f64)> =
        samples::rollups(conn, Resolution::Minute, "cpu.total.load", from, to)?
            .into_iter()
            .map(|rollup| (rollup.ts, rollup.avg))
            .collect();
    Ok(chart::resample(&minutes, from, to, WINDOW))
}

fn local_time(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|date| {
            date.with_timezone(&Local)
                .format("%b %-d, %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}
