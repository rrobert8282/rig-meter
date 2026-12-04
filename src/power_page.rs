//! The Power page: estimated draw now from the live buffers, energy and cost per day and month from the database.

use crate::chart;
use crate::collectors::power::{self, DAY};
use crate::config::Config;
use crate::db::samples::{self, Resolution};
use crate::db::{self, writer::BUCKET_SECONDS};
use crate::format;
use crate::history::History;
use crate::live::{Live, WINDOW};
use crate::ui::{AppWindow, Bar, Tile};
use crate::ui_bridge::set_list;
use chrono::{DateTime, Datelike, Local};
use diesel::SqliteConnection;

/// Days in the energy chart.
pub const CHART_DAYS: i64 = 30;
/// Energy changes slowly; reading it once a minute is plenty.
const ENERGY_EVERY_SECONDS: i64 = 60;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Energy {
    pub today_kwh: f64,
    pub month_kwh: f64,
    /// The last `CHART_DAYS` local days, oldest first, as (day number, kWh). Days without data are 0.
    pub days: Vec<(i64, f64)>,
}

/// Today comes from raw rows (exact, and current to the last 5 seconds); earlier days from minute rollups.
/// `today` and `month_first_day` are local day numbers: `(ts + utc_offset) / DAY`.
pub fn load_energy(
    conn: &mut SqliteConnection,
    now: i64,
    utc_offset: i64,
    month_first_day: i64,
) -> Result<Energy, db::Error> {
    let today = (now + utc_offset).div_euclid(DAY);
    let first_day = today - CHART_DAYS + 1;
    let today_start = today * DAY - utc_offset;
    let from = first_day.min(month_first_day) * DAY - utc_offset;

    let minutes: Vec<(i64, f64)> =
        samples::rollups(conn, Resolution::Minute, "power.system", from, today_start)?
            .into_iter()
            .map(|rollup| (rollup.ts, rollup.avg))
            .collect();
    let raw = samples::series(conn, "power.system", today_start, now + 1)?;

    let mut per_day = power::kwh_per_day(&minutes, 60.0, utc_offset);
    let today_kwh = power::kwh(&raw, BUCKET_SECONDS as f64);
    per_day.insert(today, today_kwh);

    Ok(Energy {
        today_kwh,
        month_kwh: per_day.range(month_first_day..).map(|(_, kwh)| kwh).sum(),
        days: (first_day..=today)
            .map(|day| (day, per_day.get(&day).copied().unwrap_or(0.0)))
            .collect(),
    })
}

pub struct PowerPage {
    conn: Option<SqliteConnection>,
    energy: Option<Energy>,
    error: Option<String>,
    loaded_at: i64,
}

impl PowerPage {
    pub fn new(conn: Option<SqliteConnection>) -> Self {
        Self {
            conn,
            energy: None,
            error: None,
            loaded_at: 0,
        }
    }

    /// Reloads energy when it's more than a minute old.
    pub fn refresh(&mut self) {
        let now = Local::now();
        if now.timestamp() - self.loaded_at < ENERGY_EVERY_SECONDS {
            return;
        }
        self.loaded_at = now.timestamp();
        let Some(conn) = self.conn.as_mut() else {
            self.error = Some("the history database isn't available".into());
            return;
        };
        let utc_offset = i64::from(now.offset().local_minus_utc());
        let today = (now.timestamp() + utc_offset).div_euclid(DAY);
        let month_first_day = today - i64::from(now.day0());
        match load_energy(conn, now.timestamp(), utc_offset, month_first_day) {
            Ok(energy) => {
                self.energy = Some(energy);
                self.error = None;
            }
            Err(err) => self.error = Some(err.to_string()),
        }
    }

    pub fn today_kwh(&self) -> Option<f64> {
        self.energy.as_ref().map(|energy| energy.today_kwh)
    }

    pub fn show(
        &mut self,
        window: &AppWindow,
        live: &Live,
        history: &mut History,
        config: &Config,
        lhm_note: &str,
    ) {
        self.refresh();
        let price = config.power.price_per_kwh;
        let currency = &config.power.currency;
        let system = live.latest("power.system");
        let cpu = live.latest("cpu.package.power");
        let gpu = live.latest("gpu.power");
        let baseline = config.power.baseline_watts;

        let energy_tile = |title: &str, kwh: Option<f64>| Tile {
            title: title.into(),
            value: kwh.map_or("—".into(), format::kwh).into(),
            detail: kwh
                .and_then(|kwh| power::cost(kwh, price))
                .map(|cost| format::money(cost, currency))
                .unwrap_or_default()
                .into(),
            ..Default::default()
        };
        let energy = self.energy.as_ref();
        let average = energy.map(|energy| {
            let days: Vec<f64> = energy
                .days
                .iter()
                .map(|&(_, kwh)| kwh)
                .filter(|&kwh| kwh > 0.0)
                .collect();
            days.iter().sum::<f64>() / days.len().max(1) as f64
        });
        let tiles = vec![
            Tile {
                title: "Now (estimated)".into(),
                value: system.map_or("—".into(), format::watts).into(),
                detail: format!(
                    "CPU {} · GPU {} · base {}",
                    cpu.map_or("—".into(), format::watts),
                    format::watts(gpu.unwrap_or(0.0)),
                    format::watts(baseline)
                )
                .into(),
                ..Default::default()
            },
            energy_tile("Today", energy.map(|energy| energy.today_kwh)),
            energy_tile("This month", energy.map(|energy| energy.month_kwh)),
            energy_tile("Average day", average),
        ];
        set_list(window.get_power_tiles(), tiles, |model| {
            window.set_power_tiles(model)
        });

        let watts = history.values(live, "power.system");
        let cpu_values = history.values(live, "cpu.package.power");
        let gpu_values = history.values(live, "gpu.power");
        let max = chart::scale(&watts, baseline + 50.0) * 1.1;
        window.set_power_area(chart::area_path(&watts, WINDOW, max).into());
        window.set_power_line(chart::line_path(&watts, WINDOW, max).into());
        window.set_power_cpu_line(chart::line_path(&cpu_values, WINDOW, max).into());
        window.set_power_gpu_line(chart::line_path(&gpu_values, WINDOW, max).into());

        let days = energy
            .map(|energy| energy.days.as_slice())
            .unwrap_or_default();
        let tallest = days.iter().map(|&(_, kwh)| kwh).fold(0.0, f64::max);
        let bars = days
            .iter()
            .enumerate()
            .map(|(i, &(day, kwh))| {
                let days_ago = days.len() - 1 - i;
                let label = DateTime::from_timestamp(day * DAY, 0)
                    .filter(|_| days_ago.is_multiple_of(5))
                    .map(|date| date.format("%-d").to_string())
                    .unwrap_or_default();
                Bar {
                    label: label.into(),
                    fraction: if tallest > 0.0 {
                        (kwh / tallest) as f32
                    } else {
                        0.0
                    },
                    text: format::kwh(kwh).into(),
                    level: 0,
                }
            })
            .collect();
        set_list(window.get_power_days(), bars, |model| {
            window.set_power_days(model)
        });

        let mut notes = vec![format!(
            "Estimated: CPU package + GPU + {} baseline (baseline_watts in config.toml).",
            format::watts(baseline)
        )];
        if price <= 0.0 {
            notes.push("Set price_per_kwh in config.toml to see costs.".into());
        }
        if !lhm_note.is_empty() {
            notes.push(lhm_note.to_owned());
        }
        if let Some(error) = &self.error {
            notes.push(format!("Couldn't read energy history: {error}"));
        }
        window.set_power_note(notes.join(" ").into());
    }
}
