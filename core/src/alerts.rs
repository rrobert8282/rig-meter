//! Alerts: thresholds from `config.toml` checked against the latest readings once a second.
//!
//! A breach must last `hold_seconds` before its alert shows, and an alert must be clear for as long before it goes,
//! so a value hovering at its limit can't make the banner flicker. Raising and clearing are stored as events.

use crate::collectors::Hardware;
use crate::collectors::gpu::Limit;
use crate::collectors::lhm::DriveHealth;
use crate::config::Config;
use crate::db::models::{Event, SpeedTest};
use crate::format;
use crate::live::Live;
use crate::status::Level;
use std::collections::BTreeMap;

/// A threshold that's past its limit right now.
#[derive(Debug, Clone, PartialEq)]
pub struct Breach {
    /// Stable across seconds: `cpu.temp`, `drive.C:.free`, `ping.1.1.1.1.loss`.
    pub id: String,
    pub message: String,
    pub level: Level,
}

impl Breach {
    fn new(id: impl Into<String>, message: String, level: Level) -> Self {
        Self {
            id: id.into(),
            message,
            level,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Raised(Breach),
    Cleared(Breach),
}

/// Everything past its limit in the latest readings.
pub fn breaches(
    live: &Live,
    hardware: &Hardware,
    config: &Config,
    last_test: Option<&SpeedTest>,
) -> Vec<Breach> {
    let limits = &config.alerts;
    let mut found = Vec::new();

    for (id, name) in [("cpu.package.temp", "CPU"), ("gpu.temp", "GPU")] {
        if let Some(celsius) = live.latest(id).filter(|&c| c >= limits.temp_c) {
            found.push(Breach::new(
                id,
                format!(
                    "{name} at {} (limit {})",
                    format::celsius(celsius),
                    format::celsius(limits.temp_c)
                ),
                Level::Critical,
            ));
        }
    }
    if live.latest("cpu.throttling").is_some_and(|flag| flag > 0.0) {
        found.push(Breach::new(
            "cpu.throttling",
            "CPU is throttling".into(),
            Level::Warning,
        ));
    }
    if hardware.gpu_limit == Some(Limit::Heat) {
        found.push(Breach::new(
            "gpu.throttling",
            "GPU is throttling from heat".into(),
            Level::Warning,
        ));
    }
    found.extend(hardware.drives.iter().flat_map(drive_breaches));
    for drive in live.names("drive") {
        let id = format!("drive.{drive}.used_pct");
        let Some(free) = live.latest(&id).map(|used| 100.0 - used) else {
            continue;
        };
        if free < limits.disk_free_pct {
            found.push(Breach::new(
                id,
                format!(
                    "Drive {drive} has {} free (limit {})",
                    format::percent(free),
                    format::percent(limits.disk_free_pct)
                ),
                Level::Critical,
            ));
        }
    }
    for target in &config.network.ping_targets {
        let id = format!("ping.{target}.loss");
        if let Some(loss) = live
            .latest(&id)
            .filter(|&loss| loss >= limits.packet_loss_pct)
        {
            found.push(Breach::new(
                id,
                // One decimal: 2.5 % must not read as the 2 % limit.
                format!(
                    "{loss:.1}% packet loss to {target} (limit {})",
                    format::percent(limits.packet_loss_pct)
                ),
                // As on the Network tile, which turns red at the limit.
                Level::Critical,
            ));
        }
    }
    if let Some(test) = last_test {
        let plan = &config.network;
        let slow = |measured: Option<f64>, plan: u32| {
            plan > 0 && measured.is_some_and(|mbit| mbit < f64::from(plan) / 2.0)
        };
        if slow(test.down_mbps, plan.plan_down_mbps) || slow(test.up_mbps, plan.plan_up_mbps) {
            found.push(Breach::new(
                "speedtest",
                format!(
                    "Last speed test under half the plan's {} / {} Mbit/s",
                    plan.plan_down_mbps, plan.plan_up_mbps
                ),
                Level::Warning,
            ));
        }
    }
    found
}

/// A drive against the limits its maker set.
fn drive_breaches(drive: &DriveHealth) -> Vec<Breach> {
    let mut found = Vec::new();
    let name = &drive.name;
    if let (Some(temp), Some(limit)) = (drive.temp, drive.temp_limit)
        && temp >= limit
    {
        found.push(Breach::new(
            format!("{name}.temp"),
            format!(
                "{name} at {} (limit {})",
                format::celsius(temp),
                format::celsius(limit)
            ),
            Level::Critical,
        ));
    }
    if let (Some(spare), Some(limit)) = (drive.spare_pct, drive.spare_limit)
        && spare <= limit
    {
        found.push(Breach::new(
            format!("{name}.spare"),
            format!(
                "{name} is wearing out: {} spare blocks left",
                format::percent(spare)
            ),
            Level::Critical,
        ));
    }
    found
}

#[derive(Debug, Default)]
pub struct Alerts {
    /// Breaches not shown yet, and when each began.
    pending: BTreeMap<String, i64>,
    /// Shown alerts, with when each was last breached.
    active: BTreeMap<String, (Breach, i64)>,
}

impl Alerts {
    /// Takes the breaches seen at `now` and returns the alerts raised and cleared.
    pub fn update(&mut self, now: i64, breaches: Vec<Breach>, hold_seconds: i64) -> Vec<Change> {
        let mut changes = Vec::new();
        let seen: Vec<String> = breaches.iter().map(|breach| breach.id.clone()).collect();
        self.pending.retain(|id, _| seen.contains(id));
        for breach in breaches {
            if let Some((shown, last_seen)) = self.active.get_mut(&breach.id) {
                // Keep the message current: "CPU at 92 °C" follows the temperature.
                *shown = breach;
                *last_seen = now;
                continue;
            }
            let since = *self.pending.entry(breach.id.clone()).or_insert(now);
            if now - since >= hold_seconds {
                self.pending.remove(&breach.id);
                changes.push(Change::Raised(breach.clone()));
                self.active.insert(breach.id.clone(), (breach, now));
            }
        }
        let cleared: Vec<String> = self
            .active
            .iter()
            .filter(|(id, (_, last_seen))| !seen.contains(id) && now - last_seen >= hold_seconds)
            .map(|(id, _)| id.clone())
            .collect();
        for id in cleared {
            if let Some((breach, _)) = self.active.remove(&id) {
                changes.push(Change::Cleared(breach));
            }
        }
        changes
    }

    /// Shown alerts, critical first.
    pub fn active(&self) -> Vec<Breach> {
        let mut active: Vec<Breach> = self
            .active
            .values()
            .map(|(breach, _)| breach.clone())
            .collect();
        active.sort_by_key(|breach| std::cmp::Reverse(breach.level as i32));
        active
    }
}

/// The row stored for a change.
pub fn event(change: &Change, ts: i64) -> Event {
    let (kind, breach) = match change {
        Change::Raised(breach) => ("alert", breach),
        Change::Cleared(breach) => ("alert_cleared", breach),
    };
    Event {
        ts,
        kind: kind.into(),
        subject: breach.id.clone(),
        message: breach.message.clone(),
    }
}
