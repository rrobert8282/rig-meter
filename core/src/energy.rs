//! Energy used per day and month, read from the database for the Power page.

use crate::collectors::power::{self, DAY};
use crate::db::samples::{self, Resolution};
use crate::db::{self, writer::BUCKET_SECONDS};
use chrono::{Datelike, Local};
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

/// The energy last read, read again when it's old.
pub struct EnergyHistory {
    conn: Option<SqliteConnection>,
    pub energy: Option<Energy>,
    pub error: Option<String>,
    loaded_at: i64,
}

impl EnergyHistory {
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
}
