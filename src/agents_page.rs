//! The Agents page: token usage read from the database, refreshed every 5 seconds while the page is open.

use crate::ui::{AppWindow, DayBar as UiDayBar, Tile, UsageRow};
use crate::ui_bridge::set_list;
use chrono::{DateTime, Local, TimeZone};
use diesel::SqliteConnection;
use rig_core::db;
use rig_core::format;
use rig_core::usage::{self, DAY, Range, SessionRow, Totals, agent_label, day_bars, sort_sessions};
use slint::{ModelRc, SharedString, VecModel};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// More rows than anyone scrolls through; keeps each refresh cheap.
const TABLE_LIMIT: i64 = 500;
/// Columns that start sorted A→Z when clicked; the others (dates, counts) start largest first.
const TEXT_COLUMNS: [usize; 3] = [1, 2, 3];

pub struct AgentsPage {
    conn: Option<SqliteConnection>,
    rows: Vec<SessionRow>,
    sort_column: usize,
    sort_ascending: bool,
    skipped: Arc<AtomicU64>,
}

impl AgentsPage {
    pub fn new(conn: Option<SqliteConnection>, skipped: Arc<AtomicU64>) -> Self {
        Self {
            conn,
            rows: Vec::new(),
            sort_column: 0,
            sort_ascending: false,
            skipped,
        }
    }

    pub fn refresh(&mut self, window: &AppWindow) {
        let mut notes = Vec::new();
        if let Err(err) = self.load(window) {
            notes.push(format!("Couldn't read usage: {err}"));
        }
        let skipped = self.skipped.load(Ordering::Relaxed);
        if skipped > 0 {
            notes.push(format!("{skipped} log lines skipped"));
        }
        window.set_agents_note(notes.join(" · ").into());
    }

    /// Clicking the sorted column again flips the direction.
    pub fn sort_by(&mut self, window: &AppWindow, column: usize) {
        if column == self.sort_column {
            self.sort_ascending = !self.sort_ascending;
        } else {
            self.sort_column = column;
            self.sort_ascending = TEXT_COLUMNS.contains(&column);
        }
        sort_sessions(&mut self.rows, self.sort_column, self.sort_ascending);
        self.show_rows(window);
    }

    fn load(&mut self, window: &AppWindow) -> Result<(), db::Error> {
        let conn = self
            .conn
            .as_mut()
            .ok_or("the history database isn't available")?;

        let projects = db::usage::projects(conn)?;
        // Entry 0 of the picker is "All projects".
        let project = (window.get_agents_project() as usize)
            .checked_sub(1)
            .and_then(|i| projects.get(i))
            .cloned();
        let names = std::iter::once("All projects".into())
            .chain(projects.iter().map(SharedString::from))
            .collect();
        set_list(window.get_agents_projects(), names, |model| {
            window.set_agents_projects(model)
        });

        let now = Local::now();
        let utc_offset = i64::from(now.offset().local_minus_utc());
        let today = (now.timestamp() + utc_offset).div_euclid(DAY);
        let range = Range::from_index(window.get_agents_range());
        let since = range.since(today * DAY - utc_offset);

        let totals = db::usage::totals(conn, since, project.as_deref())?;
        set_list(window.get_agents_tiles(), tiles(&totals), |model| {
            window.set_agents_tiles(model)
        });

        let days = range.chart_days();
        let first_day = today - days + 1;
        let rows = db::usage::per_day(
            conn,
            first_day * DAY - utc_offset,
            project.as_deref(),
            utc_offset,
        )?;
        let bars = day_bars(&rows, first_day, days, window.get_agents_cache_reads());
        let bars = bars
            .iter()
            .enumerate()
            .map(|(i, bar)| ui_day_bar(bar, days - 1 - i as i64, days))
            .collect();
        set_list(window.get_agents_days(), bars, |model| {
            window.set_agents_days(model)
        });

        self.rows = db::usage::sessions(conn, since, project.as_deref(), utc_offset, TABLE_LIMIT)?;
        sort_sessions(&mut self.rows, self.sort_column, self.sort_ascending);
        self.show_rows(window);
        Ok(())
    }

    fn show_rows(&self, window: &AppWindow) {
        let rows = self.rows.iter().map(table_row).collect();
        set_list(window.get_agents_rows(), rows, |model| {
            window.set_agents_rows(model)
        });
        window.set_agents_sort_column(self.sort_column as i32);
        window.set_agents_sort_ascending(self.sort_ascending);
    }
}

fn tiles(totals: &Totals) -> Vec<Tile> {
    let stat = |title: &str, value: f64, detail: String| Tile {
        title: title.into(),
        value: format::short(value).into(),
        detail: detail.into(),
        ..Default::default()
    };
    let cache = totals
        .cache_read_pct()
        .map(|pct| format!("{} from cache", format::percent(pct)));
    let ok = totals
        .qwen_ok_pct()
        .map(|pct| format!("{} ok · ", format::percent(pct)));
    vec![
        stat(
            "Claude output",
            totals.claude.output as f64,
            format!("{} requests", totals.claude.requests),
        ),
        stat(
            "Claude input",
            totals.claude_input() as f64,
            cache.unwrap_or_default(),
        ),
        stat(
            "Qwen output",
            totals.qwen.output as f64,
            format!("{}{} calls", ok.unwrap_or_default(), totals.qwen.requests),
        ),
        stat(
            "Saved by Qwen",
            totals.tokens_saved().max(0.0),
            "estimate, upper bound".into(),
        ),
        stat(
            "opencode output",
            totals.opencode.output as f64,
            format!(
                "{} requests · {} in",
                totals.opencode.requests,
                format::short(
                    (totals.opencode.input
                        + totals.opencode.cache_write
                        + totals.opencode.cache_read) as f64
                )
            ),
        ),
    ]
}

/// Labels every bar in a week; in longer charts every fifth day counting back from today, so they don't collide.
fn ui_day_bar(bar: &usage::DayBar, days_ago: i64, total_days: i64) -> UiDayBar {
    let label = DateTime::from_timestamp(bar.day * DAY, 0)
        .filter(|_| total_days <= 7 || days_ago % 5 == 0)
        .map(|date| date.format("%-d").to_string())
        .unwrap_or_default();
    UiDayBar {
        label: label.into(),
        claude_input: bar.claude_input,
        claude_output: bar.claude_output,
        cache_read: bar.cache_read,
        qwen_output: bar.qwen_output,
        opencode_output: bar.opencode_output,
    }
}

fn table_row(row: &SessionRow) -> UsageRow {
    let when = Local
        .timestamp_opt(row.last, 0)
        .single()
        .map(|time| time.format("%b %-d, %H:%M").to_string());
    let cells: Vec<SharedString> = vec![
        when.unwrap_or_default().into(),
        row.project.as_str().into(),
        agent_label(&row.agent).into(),
        row.model.as_str().into(),
        row.requests.to_string().into(),
        format::short(row.input as f64).into(),
        format::short(row.cache_read as f64).into(),
        format::short(row.output as f64).into(),
        row.ok_pct().map(format::percent).unwrap_or_default().into(),
    ];
    UsageRow {
        cells: ModelRc::new(VecModel::from(cells)),
    }
}
