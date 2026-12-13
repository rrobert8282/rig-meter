//! The Network page: live throughput and ping from the live buffers; speed tests and data used per day from the
//! database.

use crate::ui::{AppWindow, Bar, Fact, Tile};
use crate::ui_bridge::{busiest_interface, set_list};
use chrono::{DateTime, Datelike, Local};
use diesel::SqliteConnection;
use rig_core::collectors::power::DAY;
use rig_core::collectors::speedtest::Control;
use rig_core::collectors::wifi::Wifi;
use rig_core::collectors::{Hardware, ping};
use rig_core::config::Config;
use rig_core::db::models::SpeedTest;
use rig_core::history::{History, Range};
use rig_core::live::{Live, WINDOW};
use rig_core::network_history::{NetworkHistory, Traffic, speed_test_text, target_label};
use rig_core::{chart, format, status};

/// About −75 dBm: below it the link slows down.
const WEAK_SIGNAL_PCT: f64 = 50.0;
/// The latency chart draws at most this many targets.
const CHART_TARGETS: usize = 3;

pub struct NetworkPage {
    history: NetworkHistory,
    speedtest: Control,
}

impl NetworkPage {
    pub fn new(conn: Option<SqliteConnection>, speedtest: Control) -> Self {
        Self {
            history: NetworkHistory::new(conn),
            speedtest,
        }
    }

    pub fn run_test(&self) {
        self.speedtest.run_now();
    }

    /// Bytes moved today, once the history has been read.
    pub fn today(&mut self) -> Option<Traffic> {
        self.history.today()
    }

    /// The latest speed test, once the history has been read.
    pub fn last_test(&mut self) -> Option<&SpeedTest> {
        self.history.last_test()
    }

    pub fn show(
        &mut self,
        window: &AppWindow,
        live: &Live,
        history: &mut History,
        hardware: &Hardware,
        config: &Config,
    ) {
        self.history.refresh();
        let targets = &config.network.ping_targets;
        let interface = busiest_interface(live);

        let mut tiles = vec![throughput_tile(live, interface.as_deref())];
        tiles.extend(targets.iter().map(|target| ping_tile(live, target, config)));
        tiles.push(speed_test_tile(self.history.tests.first()));
        tiles.push(data_tile(&self.history.traffic));
        set_list(window.get_network_tiles(), tiles, |model| {
            window.set_network_tiles(model)
        });
        let wifi = hardware.wifi.as_ref().map(wifi_text);
        window.set_wifi(wifi.unwrap_or_default().into());

        let (down, up) = match &interface {
            Some(name) => (
                history.values(live, &format!("net.{name}.down")),
                history.values(live, &format!("net.{name}.up")),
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
            .map(|target| history.values(live, &format!("ping.{target}.latency")))
            .collect();
        let max = latencies
            .iter()
            .map(|values| chart::scale(values, 10.0))
            .fold(10.0, f64::max)
            * 1.1;
        // Live, a ping comes every 5 one-second slots; history has a value per slot.
        let step = match history.range() {
            Range::Live => ping::EVERY_SECONDS as usize,
            _ => 1,
        };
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

        let tests = self
            .history
            .tests
            .iter()
            .map(|test| Fact {
                label: local_time(test.ts, "%b %-d, %H:%M").into(),
                value: speed_test_text(test).into(),
            })
            .collect();
        set_list(window.get_speed_tests(), tests, |model| {
            window.set_speed_tests(model)
        });
        window.set_speed_test_running(self.speedtest.running());
        window.set_speed_test_status(self.schedule_text().into());

        let traffic = &self.history.traffic;
        let tallest = traffic
            .iter()
            .map(|(_, traffic)| traffic.total())
            .fold(0.0, f64::max);
        let days = traffic.len();
        let bars = traffic
            .iter()
            .enumerate()
            .map(|(i, (day, traffic))| {
                let days_ago = days - 1 - i;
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

        window.set_network_note(self.note().into());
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

    fn note(&self) -> String {
        self.history
            .error
            .as_ref()
            .map(|error| format!("Couldn't read network history: {error}"))
            .unwrap_or_default()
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
        level: loss.map_or(0, |pct| status::level(pct, limit / 2.0, limit) as i32),
        ..Default::default()
    }
}

/// "Wi-Fi Home · signal 78% · channel 36 · link ↓ 866 Mbit/s ↑ 780 Mbit/s".
fn wifi_text(wifi: &Wifi) -> String {
    let Wifi::Connected(connection) = wifi else {
        return "Wi-Fi connected. Windows shows its signal only to apps with location access \
                (Settings → Privacy & security → Location)."
            .into();
    };
    let weak = if connection.signal_pct < WEAK_SIGNAL_PCT {
        " (weak)"
    } else {
        ""
    };
    let channel = connection
        .channel
        .map(|channel| format!(" · channel {channel}"))
        .unwrap_or_default();
    format!(
        "Wi-Fi {} · signal {}{weak}{channel} · link ↓ {} ↑ {}",
        connection.network,
        format::percent(connection.signal_pct),
        format::mbit(connection.down_mbps),
        format::mbit(connection.up_mbps)
    )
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
