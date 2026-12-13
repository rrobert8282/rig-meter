//! The Power page: estimated draw now from the live buffers, energy and cost per day and month from the database.

use crate::ui::{AppWindow, Bar, Tile};
use crate::ui_bridge::set_list;
use chrono::DateTime;
use diesel::SqliteConnection;
use rig_core::collectors::Hardware;
use rig_core::collectors::power::{self, DAY};
use rig_core::config::Config;
use rig_core::energy::EnergyHistory;
use rig_core::history::History;
use rig_core::live::{Live, WINDOW};
use rig_core::{chart, format};

pub struct PowerPage {
    history: EnergyHistory,
}

impl PowerPage {
    pub fn new(conn: Option<SqliteConnection>) -> Self {
        Self {
            history: EnergyHistory::new(conn),
        }
    }

    pub fn refresh(&mut self) {
        self.history.refresh();
    }

    pub fn today_kwh(&self) -> Option<f64> {
        self.history.today_kwh()
    }

    pub fn show(
        &mut self,
        window: &AppWindow,
        live: &Live,
        history: &mut History,
        config: &Config,
        hardware: &Hardware,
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
        let energy = self.history.energy.as_ref();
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
                title: format!("Now ({})", hardware.power_source()).into(),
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

        let mut notes = Vec::new();
        if hardware.plug_watts.is_none() {
            if !config.power.plug_url.is_empty() {
                notes.push("The smart plug doesn't answer.".into());
            }
            notes.push(format!(
                "Estimated: CPU package + GPU + {} baseline (baseline_watts in config.toml).",
                format::watts(baseline)
            ));
        }
        if price <= 0.0 {
            notes.push("Set price_per_kwh in config.toml to see costs.".into());
        }
        if !lhm_note.is_empty() {
            notes.push(lhm_note.to_owned());
        }
        if let Some(error) = &self.history.error {
            notes.push(format!("Couldn't read energy history: {error}"));
        }
        window.set_power_note(notes.join(" ").into());
    }
}
