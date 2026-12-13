use rig_meter::collectors::ping::{self, Icmp, PingWindow, WINDOW};
use rig_meter::collectors::power::DAY;
use rig_meter::collectors::speedtest::{data_centre, first_due, median, server_ms};
use rig_meter::collectors::system::is_virtual_interface;
use rig_meter::config::Config;
use rig_meter::db::models::SpeedTest;
use rig_meter::db::network::{TrafficSum, insert_speed_test, last_speed_test_ts, speed_tests};
use rig_meter::db::{self, maintenance, samples::MetricIds};
use rig_meter::network_page::{
    CHART_DAYS, internet_target, load_traffic, speed_test_text, target_label, traffic_per_day,
};
use rig_meter::sample::Sample;
use std::net::Ipv4Addr;

fn value(samples: &[Sample], key: &str) -> Option<f64> {
    samples.iter().find(|s| s.key == key).map(|s| s.value)
}

fn test_at(ts: i64, down: f64) -> SpeedTest {
    SpeedTest {
        ts,
        down_mbps: Some(down),
        up_mbps: Some(40.0),
        idle_ms: Some(12.0),
        loaded_ms: Some(48.3),
        server: Some("LAX".into()),
        error: None,
    }
}

#[test]
fn test_ping_window_loss_and_jitter() {
    let mut window = PingWindow::default();
    assert_eq!(window.loss_pct(), 0.0);
    assert_eq!(window.jitter(), None);

    for rtt in [Some(10.0), Some(14.0), None, Some(12.0)] {
        window.push(rtt);
    }
    assert_eq!(window.loss_pct(), 25.0);
    // Lost pings are skipped: |14 - 10| and |12 - 14|.
    assert_eq!(window.jitter(), Some(3.0));
}

#[test]
fn test_ping_window_keeps_the_last_60() {
    let mut window = PingWindow::default();
    for _ in 0..WINDOW {
        window.push(None);
    }
    assert_eq!(window.loss_pct(), 100.0);
    for _ in 0..WINDOW / 2 {
        window.push(Some(5.0));
    }
    assert_eq!(window.loss_pct(), 50.0);
    assert_eq!(window.jitter(), Some(0.0));
}

#[test]
fn test_ping_samples() {
    let mut window = PingWindow::default();
    window.push(Some(8.0));
    let samples = window.samples("1.1.1.1", 100);
    assert_eq!(value(&samples, "ping.1.1.1.1.latency"), Some(8.0));
    assert_eq!(value(&samples, "ping.1.1.1.1.loss"), Some(0.0));
    // One reply has no jitter yet.
    assert_eq!(value(&samples, "ping.1.1.1.1.jitter"), None);

    // A lost ping leaves latency out, so the chart doesn't draw it as 0 ms.
    window.push(None);
    let samples = window.samples("gateway", 105);
    assert_eq!(value(&samples, "ping.gateway.latency"), None);
    assert_eq!(value(&samples, "ping.gateway.loss"), Some(50.0));
    assert!(samples.iter().all(|s| s.ts == 105));
}

#[test]
fn test_ping_loopback_smoke() {
    let icmp = Icmp::new().unwrap();
    let rtt = icmp.ping(Ipv4Addr::LOCALHOST).unwrap();
    assert!((0.0..1000.0).contains(&rtt));
    assert_eq!(ping::resolve("127.0.0.1"), Some(Ipv4Addr::LOCALHOST));
    assert_eq!(ping::resolve("localhost"), Some(Ipv4Addr::LOCALHOST));
    // Depends on the machine's network: it only must not fail.
    let _ = ping::default_gateway();
}

#[test]
fn test_speed_test_first_due() {
    let now = 10_000;
    let every = 7200;
    // Never tested, or tested long ago: after the startup delay.
    assert_eq!(first_due(None, now, every), now + 60);
    assert_eq!(first_due(Some(0), now, every), now + 60);
    // Tested 10 minutes ago: one interval after that test.
    assert_eq!(first_due(Some(now - 600), now, every), now - 600 + every);
}

#[test]
fn test_speed_test_helpers() {
    assert_eq!(data_centre("8f1a2b3c4d5e6f70-LAX"), Some("LAX"));
    assert_eq!(data_centre("8f1a2b3c4d5e6f70-"), None);
    assert_eq!(data_centre("no-dash-code-AMS"), Some("AMS"));
    assert_eq!(data_centre("nodash"), None);

    assert_eq!(server_ms("cfSpeedEdge;dur=2, cfSpeedWorker;dur=17"), 19.0);
    assert_eq!(server_ms("cfRequestDuration;dur=1.5"), 1.5);
    assert_eq!(server_ms("cache;desc=hit"), 0.0);
    assert_eq!(server_ms(""), 0.0);

    assert_eq!(median(&[]), None);
    assert_eq!(median(&[3.0]), Some(3.0));
    assert_eq!(median(&[9.0, 1.0, 5.0]), Some(5.0));
    assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
}

#[test]
fn test_speed_test_text() {
    assert_eq!(
        speed_test_text(&test_at(0, 312.44)),
        "↓ 312.4 Mbit/s · ↑ 40.0 Mbit/s · 12 ms idle · 48 ms loaded · LAX"
    );
    let failed = SpeedTest {
        error: Some("timed out".into()),
        ..test_at(0, 0.0)
    };
    assert_eq!(speed_test_text(&failed), "Failed: timed out");
}

#[test]
fn test_ping_targets() {
    assert_eq!(target_label("gateway"), "Gateway");
    assert_eq!(target_label("1.1.1.1"), "1.1.1.1");
    let mut config = Config::default();
    assert_eq!(internet_target(&config), Some("1.1.1.1"));
    config.network.ping_targets = vec!["gateway".into()];
    assert_eq!(internet_target(&config), None);
}

#[test]
fn test_virtual_interfaces() {
    assert!(is_virtual_interface("vEthernet (WSL)"));
    assert!(is_virtual_interface("Loopback Pseudo-Interface 1"));
    assert!(!is_virtual_interface("Ethernet"));
    assert!(!is_virtual_interface("Wi-Fi"));
}

#[test]
fn test_traffic_per_day() {
    let sum = |key: &str, day: i64, mbit_per_s: f64| TrafficSum {
        key: key.into(),
        day,
        mbit_per_s,
    };
    let sums = [
        // 8 Mbit/s for one 60-second row is 60 MB.
        sum("net.Ethernet.down", 1, 8.0),
        sum("net.Ethernet.up", 1, 0.8),
        sum("net.Wi-Fi.down", 1, 8.0),
        sum("net.vEthernet (WSL).down", 1, 800.0),
        sum("net.Ethernet.down", 2, 16.0),
        sum("cpu.total.load", 2, 50.0),
    ];
    let days = traffic_per_day(&sums, 60.0);
    assert_eq!(days.len(), 2);
    assert_eq!(days[&1].down, 120_000_000.0);
    assert_eq!(days[&1].up, 6_000_000.0);
    assert_eq!(days[&2].total(), 120_000_000.0);
}

#[test]
fn test_load_traffic() {
    let mut conn = db::open(":memory:").unwrap();
    let today = 20_000;
    let now = today * DAY + 3600;
    // Yesterday: 10 minutes at 8 Mbit/s down, rolled up into minutes. Today: one hour at 1.6 Mbit/s up.
    let mut rows: Vec<Sample> = (0..120)
        .map(|i| Sample::new("net.Ethernet.down", (today - 1) * DAY + i * 5, 8.0))
        .collect();
    rows.extend((0..720).map(|i| Sample::new("net.Ethernet.up", today * DAY + i * 5, 1.6)));
    db::samples::insert(&mut conn, &mut MetricIds::default(), &rows).unwrap();
    maintenance::run(&mut conn, now).unwrap();

    let days = load_traffic(&mut conn, now, 0).unwrap();
    assert_eq!(days.len(), CHART_DAYS as usize);
    let (day, traffic) = days[days.len() - 1];
    assert_eq!(day, today);
    // 1.6 Mbit/s for an hour: 720 MB.
    assert!((traffic.up - 720_000_000.0).abs() < 1.0);
    assert_eq!(traffic.down, 0.0);
    let (day, traffic) = days[days.len() - 2];
    assert_eq!(day, today - 1);
    // 8 Mbit/s for 10 minutes: 600 MB.
    assert!((traffic.down - 600_000_000.0).abs() < 1.0);
    assert_eq!(days[0].1.total(), 0.0);
}

#[test]
fn test_speed_tests_stored() {
    let mut conn = db::open(":memory:").unwrap();
    assert_eq!(last_speed_test_ts(&mut conn).unwrap(), None);
    for ts in [100, 300, 200] {
        insert_speed_test(&mut conn, &test_at(ts, ts as f64)).unwrap();
    }
    let failed = SpeedTest {
        ts: 400,
        down_mbps: None,
        up_mbps: None,
        idle_ms: None,
        loaded_ms: None,
        server: None,
        error: Some("no network".into()),
    };
    insert_speed_test(&mut conn, &failed).unwrap();

    assert_eq!(last_speed_test_ts(&mut conn).unwrap(), Some(400));
    let latest = speed_tests(&mut conn, 3).unwrap();
    assert_eq!(
        latest.iter().map(|t| t.ts).collect::<Vec<_>>(),
        [400, 300, 200]
    );
    assert_eq!(latest[0], failed);
    assert_eq!(latest[1], test_at(300, 300.0));
}

/// Moves about 35 MB over the internet: run by hand with `cargo test -- --ignored`.
#[test]
#[ignore]
fn test_speed_test_live() {
    let test = rig_meter::collectors::speedtest::run_test();
    assert_eq!(test.error, None);
    println!("{}", speed_test_text(&test));
    assert!(test.down_mbps.unwrap() > 0.0);
    assert!(test.up_mbps.unwrap() > 0.0);
    assert!(test.idle_ms.is_some());
}

#[test]
fn test_network_page_loads_on_first_refresh() {
    // 0 minutes: the speed test thread only waits for "Run now", which never comes.
    let control = rig_meter::collectors::speedtest::spawn(0, None, std::sync::mpsc::channel().0);
    let mut page =
        rig_meter::network_page::NetworkPage::new(Some(db::open(":memory:").unwrap()), control);
    assert_eq!(page.today().map(|traffic| traffic.total()), Some(0.0));
}
