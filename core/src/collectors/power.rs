//! System power, and the energy and cost it adds up to.
//!
//! `system W` is what a smart plug measures, or else an estimate: `CPU package W + GPU W + baseline`. Energy comes from stored rows, each standing for a fixed slice of
//! time (5 s raw rows, 1-minute rollups). A sleeping or closed PC writes no rows, so a gap never counts.

use crate::sample::Sample;
use std::collections::BTreeMap;

pub const DAY: i64 = 86_400;

/// Adds `power.system` to a batch: `measured`, or the estimate when the batch has the CPU's package power. Without
/// that there's none: the CPU is the part that changes most. A missing GPU value counts as 0 W (integrated, or no
/// reading).
pub fn add_system(batch: &mut Vec<Sample>, ts: i64, measured: Option<f64>, baseline_watts: f64) {
    let value = |key: &str| batch.iter().find(|s| s.key == key).map(|s| s.value);
    let estimate = || {
        estimate(
            value("cpu.package.power"),
            value("gpu.power"),
            baseline_watts,
        )
    };
    if let Some(system) = measured.or_else(estimate) {
        batch.push(Sample::new("power.system", ts, system));
    }
}

pub fn estimate(
    cpu_watts: Option<f64>,
    gpu_watts: Option<f64>,
    baseline_watts: f64,
) -> Option<f64> {
    Some(cpu_watts? + gpu_watts.unwrap_or(0.0) + baseline_watts)
}

/// kWh from rows of average watts that each cover `seconds`.
pub fn kwh(rows: &[(i64, f64)], seconds: f64) -> f64 {
    rows.iter().map(|&(_, watts)| watts).sum::<f64>() * seconds / 3_600_000.0
}

/// kWh per local day, keyed by day number (local days since the epoch: `(ts + utc_offset) / DAY`).
pub fn kwh_per_day(rows: &[(i64, f64)], seconds: f64, utc_offset: i64) -> BTreeMap<i64, f64> {
    let mut days = BTreeMap::new();
    for &(ts, watts) in rows {
        *days.entry((ts + utc_offset).div_euclid(DAY)).or_insert(0.0) +=
            watts * seconds / 3_600_000.0;
    }
    days
}

/// `None` when no price is set: a cost of 0 would look like free power.
pub fn cost(kwh: f64, price_per_kwh: f64) -> Option<f64> {
    (price_per_kwh > 0.0).then_some(kwh * price_per_kwh)
}
