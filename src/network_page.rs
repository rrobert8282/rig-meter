//! The Network page: live throughput and ping from the live buffers; speed tests and data used per day from the
//! database.

use crate::collectors::ping::{self, GATEWAY};
use crate::collectors::power::DAY;
use crate::collectors::speedtest::Control;
use crate::collectors::system::is_virtual_interface;
use crate::config::Config;
use crate::db::models::SpeedTest;
use crate::db::network::{self, TrafficSum};
use crate::db::{self, writer::BUCKET_SECONDS};
use crate::live::{Live, WINDOW};
use crate::ui::{AppWindow, Bar, Fact, Tile};
use crate::ui_bridge::{busiest_interface, set_list};
use crate::{chart, format};
use chrono::{DateTime, Datelike, Local};
use diesel::SqliteConnection;
use std::collections::BTreeMap;

/// Days in the data-used chart: enough to hold the whole month for the month's total.
pub const CHART_DAYS: i64 = 31;
const SPEED_TESTS_SHOWN: i64 = 8;
/// Speed tests are read every few seconds, so a finished test shows up soon; traffic once a minute.
const TESTS_EVERY_SECONDS: i64 = 5;
const TRAFFIC_EVERY_SECONDS: i64 = 60;
/// The latency chart draws at most this many targets.
const CHART_TARGETS: usize = 3;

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

pub struct NetworkPage {
    conn: Option<SqliteConnection>,
    speedtest: Control,
    tests: Vec<SpeedTest>,
    traffic: Vec<(i64, Traffic)>,
    error: Option<String>,
    tests_loaded_at: i64,
    traffic_loaded_at: i64,
}

impl NetworkPage {
    pub fn new(conn: Option<SqliteConnection>, speedtest: Control) -> Self {
        Self {
            conn,
            speedtest,
            tests: Vec::new(),
            traffic: Vec::new(),
            error: None,
            tests_loaded_at: i64::MIN,
            traffic_loaded_at: i64::MIN,
        }
    }

    pub fn run_test(&self) {
        self.speedtest.run_now();
    }

    /// Bytes moved today, once the history has been read.
    pub fn today(&mut self) -> Option<Traffic> {
        self.refresh();
        self.traffic.last().map(|&(_, traffic)| traffic)
    }

    fn refresh(&mut self) {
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

    pub fn show(&mut self, window: &AppWindow, live: &Live, config: &Config) {
        self.refresh();
        let targets = &config.network.ping_targets;
        let interface = busiest_interface(live);

        let mut tiles = vec![throughput_tile(live, interface.as_deref())];
        tiles.extend(targets.iter().map(|target| ping_tile(live, target, config)));
        tiles.push(speed_test_tile(self.tests.first()));
        tiles.push(data_tile(&self.traffic));
        set_list(window.get_network_tiles(), tiles, |model| {
            window.set_network_tiles(model)
        });

        let (down, up) = match &interface {
            Some(name) => (
                live.values(&format!("net.{name}.down")),
                live.values(&format!("net.{name}.up")),
            ),
            None => Default::default(),
        };
        let max = chart::scale(&down, 1.0).max(chart::scale(&up, 1.0)) * 1.1;
        window.set_network_down_area(chart::area_path(&down, WINDOW, max).into());
        window.set_network_down_line(chart::line_path(&down, WINDOW, max).into());
        window.set_network_up_line(chart::line_path(&up, WINDOW, max).into());

        let latencies: Vec<Vec<f64>> = targets
            .iter()
            .take(CHART_TARGETS)
            .map(|target| live.values(&format!("ping.{target}.latency")))
            .collect();
        let max = latencies
            .iter()
            .map(|values| chart::scale(values, 10.0))
            .fold(10.0, f64::max)
            * 1.1;
        let step = ping::EVERY_SECONDS as usize;
        let mut lines = latencies
            .iter()
            .map(|values| chart::spaced_line_path(values, step, WINDOW, max).into());
        window.set_ping_line1(lines.next().unwrap_or_default());
        window.set_ping_line2(lines.next().unwrap_or_default());
        window.set_ping_line3(lines.next().unwrap_or_default());
        let labels = targets
            .iter()
            .take(CHART_TARGETS)
            .map(|target| target_label(target).into())
            .collect();
        set_list(window.get_ping_labels(), labels, |model| {
            window.set_ping_labels(model)
        });
        window.set_ping_max(format::ms(max).into());

        let history = self
            .tests
            .iter()
            .map(|test| Fact {
                label: local_time(test.ts, "%b %-d, %H:%M").into(),
                value: speed_test_text(test).into(),
            })
            .collect();
        set_list(window.get_speed_tests(), history, |model| {
            window.set_speed_tests(model)
        });
        window.set_speed_test_running(self.speedtest.running());
        window.set_speed_test_status(self.schedule_text().into());

        let tallest = self
            .traffic
            .iter()
            .map(|(_, traffic)| traffic.total())
            .fold(0.0, f64::max);
        let bars = self
            .traffic
            .iter()
            .enumerate()
            .map(|(i, (day, traffic))| {
                let days_ago = self.traffic.len() - 1 - i;
                Bar {
                    label: if days_ago.is_multiple_of(5) {
                        day_of_month(*day).to_string()
                    } else {
                        String::new()
                    }
                    .into(),
                    fraction: if tallest > 0.0 {
                        (traffic.total() / tallest) as f32
                    } else {
                        0.0
                    },
                    text: format::bytes(traffic.total()).into(),
                    level: 0,
                }
            })
            .collect();
        set_list(window.get_network_days(), bars, |model| {
            window.set_network_days(model)
        });

        window.set_network_note(self.note(config).into());
    }

    fn schedule_text(&self) -> String {
        if self.speedtest.running() {
            return "Testing… about 20 seconds.".into();
        }
        if let Some(reason) = self.speedtest.skipped() {
            return reason;
        }
        match self.speedtest.next_at() {
            Some(ts) => format!("Next test at {}.", local_time(ts, "%H:%M")),
            None => "Tests run only on demand (speedtest_minutes = 0).".into(),
        }
    }

    fn note(&self, config: &Config) -> String {
        let mut notes = Vec::new();
        let plan = &config.network;
        if let Some(test) = self.tests.first() {
            let slow = |measured: Option<f64>, plan: u32| {
                plan > 0 && measured.is_some_and(|mbit| mbit < f64::from(plan) / 2.0)
            };
            if slow(test.down_mbps, plan.plan_down_mbps) || slow(test.up_mbps, plan.plan_up_mbps) {
                notes.push(format!(
                    "The last speed test was under half the plan's {} / {} Mbit/s.",
                    plan.plan_down_mbps, plan.plan_up_mbps
                ));
            }
        }
        if let Some(error) = &self.error {
            notes.push(format!("Couldn't read network history: {error}"));
        }
        notes.join(" ")
    }
}

fn throughput_tile(live: &Live, interface: Option<&str>) -> Tile {
    let Some(name) = interface else {
        return Tile {
            title: "Throughput".into(),
            value: "—".into(),
            ..Default::default()
        };
    };
    let value = |way: &str| live.latest(&format!("net.{name}.{way}")).unwrap_or(0.0);
    Tile {
        title: "Throughput".into(),
        value: format!("↓ {}", format::mbit(value("down"))).into(),
        detail: format!("↑ {} · {name}", format::mbit(value("up"))).into(),
        ..Default::default()
    }
}

fn ping_tile(live: &Live, target: &str, config: &Config) -> Tile {
    let value = |measure: &str| live.latest(&format!("ping.{target}.{measure}"));
    let loss = value("loss");
    let jitter = value("jitter")
        .map(|ms| format!("jitter {} · ", format::ms(ms)))
        .unwrap_or_default();
    let latency = match (value("latency"), loss) {
        (Some(ms), _) => format::ms(ms),
        (None, Some(_)) => "no reply".into(),
        (None, None) => "—".into(),
    };
    let limit = config.alerts.packet_loss_pct;
    Tile {
        title: target_label(target).into(),
        value: latency.into(),
        detail: loss
            .map(|pct| format!("{jitter}loss {}", format::percent(pct)))
            .unwrap_or_default()
            .into(),
        level: loss.map_or(0, |pct| {
            crate::status::level(pct, limit / 2.0, limit) as i32
        }),
        ..Default::default()
    }
}

fn speed_test_tile(last: Option<&SpeedTest>) -> Tile {
    let (value, detail) = match last {
        None => ("—".into(), "No test yet".into()),
        Some(test) if test.error.is_some() => {
            ("Failed".into(), local_time(test.ts, "%b %-d, %H:%M"))
        }
        Some(test) => (
            test.down_mbps
                .map_or("—".into(), |mbit| format!("↓ {}", format::mbit(mbit))),
            format!(
                "↑ {} · {}",
                test.up_mbps.map_or("—".into(), format::mbit),
                local_time(test.ts, "%b %-d, %H:%M")
            ),
        ),
    };
    Tile {
        title: "Last speed test".into(),
        value: value.into(),
        detail: detail.into(),
        ..Default::default()
    }
}

fn data_tile(traffic: &[(i64, Traffic)]) -> Tile {
    let Some(&(today, today_traffic)) = traffic.last() else {
        return Tile {
            title: "Data today".into(),
            value: "—".into(),
            ..Default::default()
        };
    };
    let month_first_day = today + 1 - i64::from(day_of_month(today));
    let month: f64 = traffic
        .iter()
        .filter(|(day, _)| *day >= month_first_day)
        .map(|(_, traffic)| traffic.total())
        .sum();
    Tile {
        title: "Data today".into(),
        value: format::bytes(today_traffic.total()).into(),
        detail: format!(
            "↓ {} · ↑ {} · month {}",
            format::bytes(today_traffic.down),
            format::bytes(today_traffic.up),
            format::bytes(month)
        )
        .into(),
        ..Default::default()
    }
}

/// The day of the month of a local day number. Day numbers already count local days, so read them as UTC.
fn day_of_month(day: i64) -> u32 {
    DateTime::from_timestamp(day * DAY, 0).map_or(1, |date| date.day())
}

fn local_time(ts: i64, pattern: &str) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|date| date.with_timezone(&Local).format(pattern).to_string())
        .unwrap_or_default()
}
