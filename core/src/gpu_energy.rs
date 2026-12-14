//! The GPU's energy during each local run, worked out from the last hour of its power, which is kept in memory.

use std::collections::VecDeque;

const KEEP_SECONDS: i64 = 3600;

#[derive(Default)]
pub struct GpuPower {
    /// (ts, watts), oldest first, about one per second.
    recent: VecDeque<(i64, f64)>,
}

impl GpuPower {
    pub fn add(&mut self, ts: i64, watts: f64) {
        self.recent.push_back((ts, watts));
        while self
            .recent
            .front()
            .is_some_and(|&(oldest, _)| oldest < ts - KEEP_SECONDS)
        {
            self.recent.pop_front();
        }
    }

    /// Wh between two moments: the average power times the time. `None` when the samples cover less than half of it.
    pub fn watt_hours(&self, started: i64, ended: i64) -> Option<f64> {
        let watts: Vec<f64> = self
            .recent
            .iter()
            .filter(|&&(ts, _)| ts > started && ts <= ended)
            .map(|&(_, watts)| watts)
            .collect();
        let seconds = ended - started;
        if watts.is_empty() || (watts.len() as i64) * 2 < seconds {
            return None;
        }
        let average = watts.iter().sum::<f64>() / watts.len() as f64;
        Some(average * seconds as f64 / 3600.0)
    }
}
