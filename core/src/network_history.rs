//! What the Network page reads from the database: speed tests, and data used per day.

use crate::collectors::ping::GATEWAY;
use crate::collectors::power::DAY;
use crate::collectors::system::is_virtual_interface;
use crate::config::Config;
use crate::db::models::SpeedTest;
use crate::db::network::{self, TrafficSum};
use crate::db::{self, writer::BUCKET_SECONDS};
use crate::format;
use chrono::Local;
use diesel::SqliteConnection;
use std::collections::BTreeMap;

/// Days in the data-used chart: enough to hold the whole month for the month's total.
pub const CHART_DAYS: i64 = 31;
const SPEED_TESTS_SHOWN: i64 = 8;
/// Speed tests are read every few seconds, so a finished test shows up soon; traffic once a minute.
const TESTS_EVERY_SECONDS: i64 = 5;
const TRAFFIC_EVERY_SECONDS: i64 = 60;

/// Bytes moved in one local day, physical adapters only.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Traffic {
    pub down: f64,
    pub up: f64,
}

impl Traffic {
    pub fn total(&self) -> f64 {
        self.down + self.up
    }
}

/// Bytes per local day from per-day sums of Mbit/s rows that each stand for `seconds`. Virtual adapters are left
/// out: their traffic also crosses a physical one.
pub fn traffic_per_day(sums: &[TrafficSum], seconds: f64) -> BTreeMap<i64, Traffic> {
    let mut days: BTreeMap<i64, Traffic> = BTreeMap::new();
    for sum in sums {
        let Some((interface, way)) = sum
            .key
            .strip_prefix("net.")
            .and_then(|rest| rest.rsplit_once('.'))
        else {
            continue;
        };
        if is_virtual_interface(interface) {
            continue;
        }
        let bytes = sum.mbit_per_s * seconds * 1_000_000.0 / 8.0;
        let day = days.entry(sum.day).or_default();
        match way {
            "down" => day.down += bytes,
            "up" => day.up += bytes,
            _ => {}
        }
    }
    days
}

/// The last `CHART_DAYS` local days, oldest first; today from raw rows, earlier days from minute rollups.
pub fn load_traffic(
    conn: &mut SqliteConnection,
    now: i64,
    utc_offset: i64,
) -> Result<Vec<(i64, Traffic)>, db::Error> {
    let today = (now + utc_offset).div_euclid(DAY);
    let first_day = today - CHART_DAYS + 1;
    let today_start = today * DAY - utc_offset;
    let earlier = network::traffic_sums(
        conn,
        true,
        first_day * DAY - utc_offset,
        today_start,
        utc_offset,
    )?;
    let raw = network::traffic_sums(conn, false, today_start, now + 1, utc_offset)?;

    let mut days = traffic_per_day(&earlier, 60.0);
    days.extend(traffic_per_day(&raw, BUCKET_SECONDS as f64));
    Ok((first_day..=today)
        .map(|day| (day, days.get(&day).copied().unwrap_or_default()))
        .collect())
}

/// One line of the speed test history: "↓ 312.4 Mbit/s · ↑ 41.2 Mbit/s · 12 ms idle · 48 ms loaded · LAX".
pub fn speed_test_text(test: &SpeedTest) -> String {
    if let Some(error) = &test.error {
        return format!("Failed: {error}");
    }
    let parts = [
        test.down_mbps
            .map(|mbit| format!("↓ {}", format::mbit(mbit))),
        test.up_mbps.map(|mbit| format!("↑ {}", format::mbit(mbit))),
        test.idle_ms.map(|ms| format!("{} idle", format::ms(ms))),
        test.loaded_ms
            .map(|ms| format!("{} loaded", format::ms(ms))),
        test.server.clone(),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// How a ping target is shown: "Gateway", or the address or host name itself.
pub fn target_label(target: &str) -> String {
    if target == GATEWAY {
        "Gateway".into()
    } else {
        target.into()
    }
}

/// The first target that isn't the gateway: the one that stands for "the internet".
pub fn internet_target(config: &Config) -> Option<&str> {
    config
        .network
        .ping_targets
        .iter()
        .map(String::as_str)
        .find(|&target| target != GATEWAY)
}

/// The speed tests and traffic last read, read again when they're old.
pub struct NetworkHistory {
    conn: Option<SqliteConnection>,
    /// Newest first.
    pub tests: Vec<SpeedTest>,
    /// Per local day, oldest first.
    pub traffic: Vec<(i64, Traffic)>,
    pub error: Option<String>,
    tests_loaded_at: i64,
    traffic_loaded_at: i64,
}

impl NetworkHistory {
    pub fn new(conn: Option<SqliteConnection>) -> Self {
        Self {
            conn,
            tests: Vec::new(),
            traffic: Vec::new(),
            error: None,
            tests_loaded_at: 0,
            traffic_loaded_at: 0,
        }
    }

    /// Bytes moved today, once the history has been read.
    pub fn today(&mut self) -> Option<Traffic> {
        self.refresh();
        self.traffic.last().map(|&(_, traffic)| traffic)
    }

    /// The latest speed test, once the history has been read.
    pub fn last_test(&mut self) -> Option<&SpeedTest> {
        self.refresh();
        self.tests.first()
    }

    pub fn refresh(&mut self) {
        let now = Local::now();
        let ts = now.timestamp();
        let Some(conn) = self.conn.as_mut() else {
            self.error = Some("the history database isn't available".into());
            return;
        };
        let mut errors = Vec::new();
        if ts - self.tests_loaded_at >= TESTS_EVERY_SECONDS {
            self.tests_loaded_at = ts;
            match network::speed_tests(conn, SPEED_TESTS_SHOWN) {
                Ok(tests) => self.tests = tests,
                Err(err) => errors.push(err.to_string()),
            }
        }
        if ts - self.traffic_loaded_at >= TRAFFIC_EVERY_SECONDS {
            self.traffic_loaded_at = ts;
            let utc_offset = i64::from(now.offset().local_minus_utc());
            match load_traffic(conn, ts, utc_offset) {
                Ok(traffic) => self.traffic = traffic,
                Err(err) => errors.push(err.to_string()),
            }
        }
        self.error = (!errors.is_empty()).then(|| errors.join("; "));
    }
}
