//! The range picked in the top bar (Live · 24 h · 7 d · 30 d) and the chart values for it: the live window, or
//! minute rollups from the database averaged into the chart's slots.

use crate::chart;
use crate::db::samples::{self, Resolution};
use crate::db::usage;
use crate::live::{Live, WINDOW};
use crate::usage::Worker;
use chrono::Utc;
use diesel::{QueryResult, SqliteConnection};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Range {
    #[default]
    Live,
    Day,
    Week,
    Month,
}

impl Range {
    /// The top bar's pills, in order.
    pub const ALL: [Range; 4] = [Range::Live, Range::Day, Range::Week, Range::Month];

    pub fn from_index(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }

    pub fn seconds(self) -> i64 {
        match self {
            Range::Live => WINDOW as i64,
            Range::Day => 86_400,
            Range::Week => 7 * 86_400,
            Range::Month => 30 * 86_400,
        }
    }

    /// For chart titles: "CPU load, last 24 hours".
    pub fn span(self) -> &'static str {
        match self {
            Range::Live => "last 10 minutes",
            Range::Day => "last 24 hours",
            Range::Week => "last 7 days",
            Range::Month => "last 30 days",
        }
    }
}

pub struct History {
    conn: Option<SqliteConnection>,
    range: Range,
    /// Loaded series, all ending at `loaded_to`.
    cache: HashMap<String, Vec<f64>>,
    loaded_to: i64,
    error: Option<String>,
}

impl History {
    pub fn new(conn: Option<SqliteConnection>) -> Self {
        Self {
            conn,
            range: Range::Live,
            cache: HashMap::new(),
            loaded_to: 0,
            error: None,
        }
    }

    pub fn range(&self) -> Range {
        self.range
    }

    pub fn set_range(&mut self, range: Range) {
        if range != self.range {
            self.range = range;
            self.cache.clear();
        }
    }

    /// The last failed read, for a page's note.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The chart values of `key`, oldest first: the live window, or the range in `WINDOW` slots with `NaN` gaps.
    pub fn values(&mut self, live: &Live, key: &str) -> Vec<f64> {
        if self.range == Range::Live {
            return live.values(key);
        }
        self.cached(key, |conn, range, to| load(conn, key, range, to))
    }

    /// The share of each slot that `worker` was at work, for the same slots as `values`.
    pub fn activity(&mut self, worker: Worker) -> Vec<f64> {
        if self.range == Range::Live {
            // New requests show up as they come, and ten minutes of them are few.
            self.cache.clear();
        }
        let key = match worker {
            Worker::Claude => "activity.claude",
            Worker::Local => "activity.local",
        };
        self.cached(key, |conn, range, to| {
            let from = to - range.seconds();
            let spans = usage::activity(conn, worker, from, to)?;
            Ok(chart::coverage(&spans, from, to, WINDOW))
        })
    }

    /// `load` gets the range and its end, and runs once per slot.
    fn cached(
        &mut self,
        key: &str,
        load: impl FnOnce(&mut SqliteConnection, Range, i64) -> QueryResult<Vec<f64>>,
    ) -> Vec<f64> {
        let now = Utc::now().timestamp();
        // Reload once a new slot has passed: 2.4 minutes at 24 hours, 72 at 30 days.
        if now - self.loaded_to >= self.range.seconds() / WINDOW as i64 {
            self.cache.clear();
            self.loaded_to = now;
        }
        if let Some(values) = self.cache.get(key) {
            return values.clone();
        }
        let values = match self.conn.as_mut() {
            Some(conn) => match load(conn, self.range, self.loaded_to) {
                Ok(values) => {
                    self.error = None;
                    values
                }
                Err(err) => {
                    self.error = Some(err.to_string());
                    Vec::new()
                }
            },
            None => {
                self.error = Some("the history database isn't available".into());
                Vec::new()
            }
        };
        self.cache.insert(key.to_owned(), values.clone());
        values
    }
}

/// `range` up to `to` from minute rollups, averaged into `WINDOW` slots.
pub fn load(
    conn: &mut SqliteConnection,
    key: &str,
    range: Range,
    to: i64,
) -> QueryResult<Vec<f64>> {
    let from = to - range.seconds();
    let minutes: Vec<(i64, f64)> = samples::rollups(conn, Resolution::Minute, key, from, to)?
        .into_iter()
        .map(|rollup| (rollup.ts, rollup.avg))
        .collect();
    Ok(chart::resample(&minutes, from, to, WINDOW))
}
