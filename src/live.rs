//! The last 10 minutes of every metric, in memory, for the live charts.

use crate::sample::Sample;
use std::collections::{HashMap, VecDeque};

/// Points per series: 10 minutes at one sample a second. `ui/widgets.slint` draws charts this wide.
pub const WINDOW: usize = 600;
/// A metric that hasn't reported for this long (a removed drive or adapter) has no current value.
const STALE_SECONDS: i64 = 90;

#[derive(Default)]
pub struct Live {
    series: HashMap<String, VecDeque<(i64, f64)>>,
    now: i64,
}

impl Live {
    pub fn push(&mut self, batch: Vec<Sample>) {
        for sample in batch {
            self.now = self.now.max(sample.ts);
            let series = self.series.entry(sample.key).or_default();
            if series.len() == WINDOW {
                series.pop_front();
            }
            series.push_back((sample.ts, sample.value));
        }
    }

    /// The time of the newest reading; 0 before the first.
    pub fn now(&self) -> i64 {
        self.now
    }

    pub fn latest(&self, key: &str) -> Option<f64> {
        let &(ts, value) = self.series.get(key)?.back()?;
        (self.now - ts <= STALE_SECONDS).then_some(value)
    }

    /// Values of `key`, oldest first.
    pub fn values(&self, key: &str) -> Vec<f64> {
        self.series
            .get(key)
            .map(|series| series.iter().map(|&(_, value)| value).collect())
            .unwrap_or_default()
    }

    /// The `<name>` parts of current keys shaped `<prefix>.<name>.<measure>`, sorted and without duplicates:
    /// drive letters, disks, network interfaces.
    pub fn names(&self, prefix: &str) -> Vec<String> {
        let mut names: Vec<String> = self
            .series
            .keys()
            .filter(|key| self.latest(key).is_some())
            .filter_map(|key| {
                key.strip_prefix(prefix)?
                    .strip_prefix('.')?
                    .rsplit_once('.')
            })
            .map(|(name, _)| name.to_owned())
            .collect();
        names.sort();
        names.dedup();
        names
    }
}
