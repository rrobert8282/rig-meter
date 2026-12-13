//! Token usage of the coding agents: the numbers and groupings the Agents page shows.

use crate::config::Prices;
use diesel::QueryableByName;
use diesel::sql_types::{BigInt, Bool, Double, Nullable, Text};
use std::cmp::Ordering;

pub const CLAUDE: &str = "claude";
pub const SUBAGENT: &str = "subagent";
pub const QWEN: &str = "qwen";
pub const OPENCODE: &str = "opencode";
pub const DAY: i64 = 86_400;
/// The same estimate `stats.py` uses, so both report the same savings.
const CHARS_PER_TOKEN: f64 = 3.5;

fn sum(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a + b),
        _ => a.or(b),
    }
}

/// Whose activity is shaded on the hardware charts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Worker {
    Claude,
    Local,
}

/// What a request would cost through the API, in USD.
pub fn cost(
    prices: &Prices,
    model: &str,
    input: i64,
    cache_write: i64,
    cache_read: i64,
    output: i64,
) -> Option<f64> {
    let price = prices.of(model)?;
    let total = input as f64 * price.input
        + cache_write as f64 * price.cache_write
        + cache_read as f64 * price.cache_read
        + output as f64 * price.output;
    Some(total / 1_000_000.0)
}

/// What each row of the page's table stands for, in the order of its picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grouping {
    Sessions,
    Models,
    Projects,
}

impl Grouping {
    pub fn from_index(index: i32) -> Self {
        match index {
            0 => Self::Sessions,
            1 => Self::Models,
            _ => Self::Projects,
        }
    }
}

/// The ranges in the page's range picker, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    Today,
    Week,
    Month,
    All,
}

impl Range {
    pub fn from_index(index: i32) -> Self {
        match index {
            0 => Self::Today,
            1 => Self::Week,
            2 => Self::Month,
            _ => Self::All,
        }
    }

    /// First second of the range, given the first second of today (local time).
    pub fn since(self, today_start: i64) -> i64 {
        match self {
            Self::Today => today_start,
            Self::Week => today_start - 6 * DAY,
            Self::Month => today_start - 29 * DAY,
            Self::All => 0,
        }
    }

    /// Days in the per-day chart: at least a week, so "Today" still shows a trend.
    pub fn chart_days(self) -> i64 {
        match self {
            Self::Today | Self::Week => 7,
            Self::Month => 30,
            Self::All => 90,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, QueryableByName)]
pub struct Sums {
    #[diesel(sql_type = BigInt)]
    pub requests: i64,
    #[diesel(sql_type = BigInt)]
    pub input: i64,
    #[diesel(sql_type = BigInt)]
    pub cache_write: i64,
    #[diesel(sql_type = BigInt)]
    pub cache_read: i64,
    #[diesel(sql_type = BigInt)]
    pub output: i64,
    /// Qwen calls with status "ok".
    #[diesel(sql_type = BigInt)]
    pub ok: i64,
    #[diesel(sql_type = BigInt)]
    pub returned_chars: i64,
    /// Part of `output`.
    #[diesel(sql_type = BigInt)]
    pub thinking: i64,
    /// USD at API prices; `None` when no model has a price.
    #[diesel(sql_type = Nullable<Double>)]
    pub cost: Option<f64>,
    /// What the GPU used during the runs that were measured, and the output of those runs.
    #[diesel(sql_type = Nullable<Double>)]
    pub gpu_wh: Option<f64>,
    #[diesel(sql_type = BigInt)]
    pub measured_output: i64,
}

impl Sums {
    pub fn add(&mut self, other: &Sums) {
        self.requests += other.requests;
        self.input += other.input;
        self.cache_write += other.cache_write;
        self.cache_read += other.cache_read;
        self.output += other.output;
        self.ok += other.ok;
        self.returned_chars += other.returned_chars;
        self.thinking += other.thinking;
        self.cost = sum(self.cost, other.cost);
        self.gpu_wh = sum(self.gpu_wh, other.gpu_wh);
        self.measured_output += other.measured_output;
    }
}

/// Claude main sessions and subagents together; Qwen and opencode separately.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Totals {
    pub claude: Sums,
    pub qwen: Sums,
    pub opencode: Sums,
}

impl Totals {
    /// Every input token Claude processed: uncached, written to the cache, and read from it.
    pub fn claude_input(&self) -> i64 {
        self.claude.input + self.claude.cache_write + self.claude.cache_read
    }

    pub fn cache_read_pct(&self) -> Option<f64> {
        let input = self.claude_input();
        (input > 0).then(|| self.claude.cache_read as f64 / input as f64 * 100.0)
    }

    /// The share of Claude's output spent thinking.
    pub fn thinking_pct(&self) -> Option<f64> {
        let output = self.claude.output;
        (output > 0).then(|| self.claude.thinking as f64 / output as f64 * 100.0)
    }

    pub fn qwen_ok_pct(&self) -> Option<f64> {
        (self.qwen.requests > 0).then(|| self.qwen.ok as f64 / self.qwen.requests as f64 * 100.0)
    }

    /// As the qwen-mcp `stats.py` computes it: the tokens Qwen handled minus what Claude read back. It ignores
    /// Claude's instructions and reviews, so it's an upper bound.
    pub fn tokens_saved(&self) -> f64 {
        (self.qwen.input + self.qwen.output) as f64
            - self.qwen.returned_chars as f64 / CHARS_PER_TOKEN
    }
}

/// One day of one side (Claude, Qwen or opencode). `day` counts local days since 1970-01-01.
#[derive(Debug, Clone, Copy, PartialEq, QueryableByName)]
pub struct DayRow {
    #[diesel(sql_type = BigInt)]
    pub day: i64,
    #[diesel(sql_type = Bool)]
    pub qwen: bool,
    #[diesel(sql_type = Bool)]
    pub opencode: bool,
    /// Uncached input plus cache writes.
    #[diesel(sql_type = BigInt)]
    pub input: i64,
    #[diesel(sql_type = BigInt)]
    pub cache_read: i64,
    #[diesel(sql_type = BigInt)]
    pub output: i64,
}

/// One stacked bar, each part as a fraction of the tallest bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DayBar {
    pub day: i64,
    pub claude_input: f32,
    pub claude_output: f32,
    pub cache_read: f32,
    pub qwen_output: f32,
    pub opencode_output: f32,
}

/// Bars for `days` days starting at `first_day`, empty days included. Cache reads dwarf everything else, so they
/// only count when shown.
pub fn day_bars(rows: &[DayRow], first_day: i64, days: i64, cache_reads: bool) -> Vec<DayBar> {
    let totals: Vec<[i64; 5]> = (first_day..first_day + days)
        .map(|day| {
            let mut parts = [0; 5];
            for row in rows.iter().filter(|row| row.day == day) {
                if row.qwen {
                    parts[3] += row.output;
                } else if row.opencode {
                    parts[4] += row.output;
                } else {
                    parts[0] += row.input;
                    parts[1] += row.output;
                    parts[2] += if cache_reads { row.cache_read } else { 0 };
                }
            }
            parts
        })
        .collect();
    let tallest = totals
        .iter()
        .map(|parts| parts.iter().sum::<i64>())
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    totals
        .iter()
        .zip(first_day..)
        .map(|(parts, day)| DayBar {
            day,
            claude_input: parts[0] as f32 / tallest,
            claude_output: parts[1] as f32 / tallest,
            cache_read: parts[2] as f32 / tallest,
            qwen_output: parts[3] as f32 / tallest,
            opencode_output: parts[4] as f32 / tallest,
        })
        .collect()
}

/// A session (Claude's main or subagents, or opencode's), a day of one Qwen tool in one project, a model or a
/// project. Names that don't apply are empty.
#[derive(Debug, Clone, Default, PartialEq, QueryableByName)]
pub struct TableRow {
    #[diesel(sql_type = BigInt)]
    pub last: i64,
    #[diesel(sql_type = Text)]
    pub project: String,
    #[diesel(sql_type = Text)]
    pub agent: String,
    /// The model for Claude, the tool for Qwen.
    #[diesel(sql_type = Text)]
    pub model: String,
    #[diesel(sql_type = BigInt)]
    pub requests: i64,
    /// Uncached input plus cache writes.
    #[diesel(sql_type = BigInt)]
    pub input: i64,
    #[diesel(sql_type = BigInt)]
    pub cache_read: i64,
    #[diesel(sql_type = BigInt)]
    pub output: i64,
    /// Everything the session's latest request read: how full its context is. 0 when the row isn't a session.
    #[diesel(sql_type = BigInt)]
    pub context: i64,
    /// Tools Claude called, or calls made to Qwen.
    #[diesel(sql_type = BigInt)]
    pub calls: i64,
    #[diesel(sql_type = BigInt)]
    pub failed_calls: i64,
    /// USD at API prices.
    #[diesel(sql_type = Nullable<Double>)]
    pub cost: Option<f64>,
}

impl TableRow {
    pub fn failed_pct(&self) -> Option<f64> {
        (self.calls > 0).then(|| self.failed_calls as f64 / self.calls as f64 * 100.0)
    }
}

/// Table columns, in order: when, project, agent, model, requests, input, cache read, output, context, calls,
/// failed %, cost.
pub fn sort_rows(rows: &mut [TableRow], column: usize, ascending: bool) {
    rows.sort_by(|a, b| {
        let order = match column {
            0 => a.last.cmp(&b.last),
            1 => a.project.cmp(&b.project),
            2 => a.agent.cmp(&b.agent),
            3 => a.model.cmp(&b.model),
            4 => a.requests.cmp(&b.requests),
            5 => a.input.cmp(&b.input),
            6 => a.cache_read.cmp(&b.cache_read),
            7 => a.output.cmp(&b.output),
            8 => a.context.cmp(&b.context),
            9 => a.calls.cmp(&b.calls),
            10 => compare(a.failed_pct(), b.failed_pct()),
            _ => compare(a.cost, b.cost),
        };
        if ascending { order } else { order.reverse() }
    });
}

/// Missing values sort below every number.
fn compare(a: Option<f64>, b: Option<f64>) -> Ordering {
    a.unwrap_or(-1.0).total_cmp(&b.unwrap_or(-1.0))
}

pub fn agent_label(agent: &str) -> &'static str {
    match agent {
        CLAUDE => "Claude",
        SUBAGENT => "Claude subagent",
        QWEN => "Qwen",
        OPENCODE => "opencode",
        "" => "",
        _ => "Other",
    }
}
