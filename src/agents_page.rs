//! The Agents page: token usage read from the database, refreshed every 5 seconds while the page is open.

use crate::ui::{AppWindow, DayBar as UiDayBar, Tile, UsageRow};
use crate::ui_bridge::set_list;
use chrono::{DateTime, Local, TimeZone};
use diesel::SqliteConnection;
use rig_core::collectors::power;
use rig_core::config::{Config, Power};
use rig_core::db;
use rig_core::format;
use rig_core::usage::{
    self, DAY, Grouping, Range, TableRow, Totals, agent_label, day_bars, sort_rows,
};
use slint::{ModelRc, SharedString, VecModel};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// More rows than anyone scrolls through; keeps each refresh cheap.
const TABLE_LIMIT: i64 = 500;
/// Columns that start sorted A→Z when clicked; the others (dates, counts) start largest first.
const TEXT_COLUMNS: [usize; 3] = [1, 2, 3];

pub struct AgentsPage {
    conn: Option<SqliteConnection>,
    rows: Vec<TableRow>,
    sort_column: usize,
    sort_ascending: bool,
    skipped: Arc<AtomicU64>,
    power: Power,
}

impl AgentsPage {
    pub fn new(
        mut conn: Option<SqliteConnection>,
        skipped: Arc<AtomicU64>,
        config: &Config,
    ) -> Self {
        if let Some(conn) = conn.as_mut() {
            // Without them the default prices stay.
            let _ = db::usage::set_prices(conn, config.prices.clone());
        }
        Self {
            conn,
            rows: Vec::new(),
            sort_column: 0,
            sort_ascending: false,
            skipped,
            power: config.power.clone(),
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
        sort_rows(&mut self.rows, self.sort_column, self.sort_ascending);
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
        let mut since_hours_ago = |hours: i64| {
            db::usage::totals(conn, now.timestamp() - hours * 3600, project.as_deref())
        };
        let recent = [since_hours_ago(5)?, since_hours_ago(7 * 24)?];
        let claude = claude_tiles(&totals, &recent);
        set_list(window.get_agents_claude_tiles(), claude, |model| {
            window.set_agents_claude_tiles(model)
        });
        set_list(
            window.get_agents_local_tiles(),
            local_tiles(&totals, &self.power),
            |model| window.set_agents_local_tiles(model),
        );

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

        self.rows = db::usage::table_rows(
            conn,
            Grouping::from_index(window.get_agents_grouping()),
            since,
            project.as_deref(),
            utc_offset,
            TABLE_LIMIT,
        )?;
        sort_rows(&mut self.rows, self.sort_column, self.sort_ascending);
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

fn tile(title: &str, value: String, detail: String) -> Tile {
    Tile {
        title: title.into(),
        value: value.into(),
        detail: detail.into(),
        ..Default::default()
    }
}

/// `recent` is the last 5 hours and the last 7 days, the windows Claude's plans count usage in.
fn claude_tiles(totals: &Totals, recent: &[Totals; 2]) -> Vec<Tile> {
    let thinking = totals
        .thinking_pct()
        .map(|pct| format!(" · {} thinking", format::percent(pct)));
    let cache = totals
        .cache_read_pct()
        .map(|pct| format!("{} from cache", format::percent(pct)));
    let [five_hours, week] = recent.map(|totals| totals.claude.cost);
    vec![
        tile(
            "Claude output",
            format::short(totals.claude.output as f64),
            format!(
                "{} requests{}",
                totals.claude.requests,
                thinking.unwrap_or_default()
            ),
        ),
        tile(
            "Claude input",
            format::short(totals.claude_input() as f64),
            cache.unwrap_or_default(),
        ),
        tile(
            "Claude at API prices",
            dollars(totals.claude.cost),
            "a plan doesn't bill this".into(),
        ),
        tile(
            "Last 5 hours, API prices",
            dollars(five_hours),
            format!("7 days {}", dollars(week)),
        ),
    ]
}

fn local_tiles(totals: &Totals, power: &Power) -> Vec<Tile> {
    let ok = totals
        .qwen_ok_pct()
        .map(|pct| format!("{} ok · ", format::percent(pct)));
    let opencode_input =
        totals.opencode.input + totals.opencode.cache_write + totals.opencode.cache_read;
    vec![
        tile(
            "Qwen output",
            format::short(totals.qwen.output as f64),
            format!("{}{} calls", ok.unwrap_or_default(), totals.qwen.requests),
        ),
        tile(
            "Saved by Qwen",
            format::short(totals.tokens_saved().max(0.0)),
            "estimate, upper bound".into(),
        ),
        tile(
            "opencode output",
            format::short(totals.opencode.output as f64),
            format!(
                "{} requests · {} in",
                totals.opencode.requests,
                format::short(opencode_input as f64)
            ),
        ),
        energy_tile(totals, power),
    ]
}

/// The GPU's whole draw, idle included, while Qwen or opencode-mcp ran.
fn energy_tile(totals: &Totals, power: &Power) -> Tile {
    let (qwen, opencode) = (&totals.qwen, &totals.opencode);
    let title = "Whole GPU in local runs";
    let wh = qwen.gpu_wh.unwrap_or(0.0) + opencode.gpu_wh.unwrap_or(0.0);
    if wh == 0.0 {
        return tile(title, "—".into(), "no measured runs".into());
    }
    let output = (qwen.measured_output + opencode.measured_output) as f64;
    let cost = power::cost(wh / 1000.0, power.price_per_kwh)
        .map(|cost| format!(" · {}", format::money(cost, &power.currency)));
    tile(
        title,
        format!("{} Wh", format::short(wh)),
        format!(
            "{} tokens per Wh{}",
            format::short(output / wh),
            cost.unwrap_or_default()
        ),
    )
}

fn dollars(cost: Option<f64>) -> String {
    cost.map_or("—".into(), |cost| format::money(cost, "USD"))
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

fn table_row(row: &TableRow) -> UsageRow {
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
        count_or_blank(row.context),
        count_or_blank(row.calls),
        row.failed_pct()
            .map(format::percent)
            .unwrap_or_default()
            .into(),
        row.cost
            .map(|cost| format::money(cost, "USD"))
            .unwrap_or_default()
            .into(),
    ];
    UsageRow {
        cells: ModelRc::new(VecModel::from(cells)),
    }
}

/// Blank where the row has nothing to count.
fn count_or_blank(count: i64) -> SharedString {
    if count == 0 {
        SharedString::new()
    } else {
        format::short(count as f64).into()
    }
}
