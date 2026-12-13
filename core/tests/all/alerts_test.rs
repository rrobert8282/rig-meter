use rig_core::alerts::{Alerts, Breach, Change, breaches, event};
use rig_core::collectors::Hardware;
use rig_core::config::Config;
use rig_core::db::models::{Event, SpeedTest};
use rig_core::db::{self, events};
use rig_core::live::Live;
use rig_core::sample::Sample;
use rig_core::status::Level;

const HOLD: i64 = 30;

fn live(readings: &[(&str, f64)]) -> Live {
    let mut live = Live::default();
    live.push(
        readings
            .iter()
            .map(|&(key, value)| Sample::new(key, 100, value))
            .collect(),
    );
    live
}

fn ids(found: &[Breach]) -> Vec<&str> {
    found.iter().map(|breach| breach.id.as_str()).collect()
}

fn breach(id: &str) -> Breach {
    Breach {
        id: id.into(),
        message: format!("{id} is bad"),
        level: Level::Warning,
    }
}

fn speed_test(down: f64) -> SpeedTest {
    SpeedTest {
        ts: 0,
        down_mbps: Some(down),
        up_mbps: Some(50.0),
        idle_ms: None,
        loaded_ms: None,
        server: None,
        error: None,
    }
}

#[test]
fn test_breaches_at_their_limits() {
    let config = Config::default();
    let readings = live(&[
        ("cpu.package.temp", 90.0),
        ("gpu.temp", 89.9),
        ("cpu.throttling", 1.0),
        ("drive.C:.used_pct", 91.0),
        ("drive.D:.used_pct", 90.0),
        ("ping.1.1.1.1.loss", 2.0),
        ("ping.gateway.loss", 1.9),
    ]);
    let found = breaches(&readings, &Hardware::default(), &config, None);
    // At the temperature limit counts; a drive at exactly 10 % free doesn't (under the limit does).
    assert_eq!(
        ids(&found),
        [
            "cpu.package.temp",
            "cpu.throttling",
            "drive.C:.used_pct",
            "ping.1.1.1.1.loss"
        ]
    );
    assert_eq!(found[0].message, "CPU at 90 °C (limit 90 °C)");
    assert_eq!(found[0].level, Level::Critical);
    assert_eq!(found[2].message, "Drive C: has 9% free (limit 10%)");
    assert_eq!(found[3].message, "2.0% packet loss to 1.1.1.1 (limit 2%)");
    assert_eq!(found[3].level, Level::Critical);
    assert_eq!(found[1].level, Level::Warning);

    assert!(breaches(&live(&[]), &Hardware::default(), &config, None).is_empty());
}

#[test]
fn test_slow_speed_test_needs_a_plan() {
    let mut config = Config::default();
    // No plan set: no speed alert, however slow.
    assert!(
        breaches(
            &live(&[]),
            &Hardware::default(),
            &config,
            Some(&speed_test(1.0))
        )
        .is_empty()
    );

    config.network.plan_down_mbps = 200;
    assert!(
        breaches(
            &live(&[]),
            &Hardware::default(),
            &config,
            Some(&speed_test(100.0))
        )
        .is_empty()
    );
    let found = breaches(
        &live(&[]),
        &Hardware::default(),
        &config,
        Some(&speed_test(99.0)),
    );
    assert_eq!(ids(&found), ["speedtest"]);
    // A failed test measured nothing: not "slow".
    let failed = SpeedTest {
        down_mbps: None,
        ..speed_test(0.0)
    };
    assert!(breaches(&live(&[]), &Hardware::default(), &config, Some(&failed)).is_empty());
}

#[test]
fn test_alert_holds_before_showing_and_clearing() {
    let mut alerts = Alerts::default();
    assert_eq!(alerts.update(0, vec![breach("a")], HOLD), []);
    assert_eq!(alerts.update(29, vec![breach("a")], HOLD), []);
    assert_eq!(
        alerts.update(30, vec![breach("a")], HOLD),
        [Change::Raised(breach("a"))]
    );
    assert_eq!(alerts.active(), [breach("a")]);

    // Gone for less than the hold: still shown.
    assert_eq!(alerts.update(59, vec![], HOLD), []);
    assert_eq!(alerts.active().len(), 1);
    assert_eq!(
        alerts.update(60, vec![], HOLD),
        [Change::Cleared(breach("a"))]
    );
    assert!(alerts.active().is_empty());
}

#[test]
fn test_spikes_and_hovering_dont_flicker() {
    let mut alerts = Alerts::default();
    // A 10-second spike never shows, and a new breach starts its hold again.
    for now in 0..10 {
        assert_eq!(alerts.update(now, vec![breach("a")], HOLD), []);
    }
    assert_eq!(alerts.update(10, vec![], HOLD), []);
    assert_eq!(alerts.update(11, vec![breach("a")], HOLD), []);
    assert_eq!(alerts.update(41, vec![breach("a")], HOLD).len(), 1);

    // Hovering at the limit (breached every other second) keeps the alert up without new events.
    for now in 42..200 {
        let seen = if now % 2 == 0 {
            vec![breach("a")]
        } else {
            vec![]
        };
        assert_eq!(alerts.update(now, seen, HOLD), []);
    }
}

#[test]
fn test_alert_message_follows_the_value() {
    let mut alerts = Alerts::default();
    alerts.update(0, vec![breach("a")], 0);
    let hotter = Breach {
        message: "hotter".into(),
        ..breach("a")
    };
    assert_eq!(alerts.update(1, vec![hotter.clone()], 0), []);
    assert_eq!(alerts.active(), [hotter]);
}

#[test]
fn test_hold_zero_and_order() {
    let mut alerts = Alerts::default();
    let critical = Breach {
        level: Level::Critical,
        ..breach("z")
    };
    let changes = alerts.update(0, vec![breach("a"), critical.clone()], 0);
    assert_eq!(changes.len(), 2);
    // Still breached in the next second: stays up even with no hold.
    assert_eq!(alerts.update(1, vec![breach("a"), critical.clone()], 0), []);
    assert_eq!(alerts.active(), [critical, breach("a")]);
    assert_eq!(alerts.update(2, vec![], 0).len(), 2);
}

#[test]
fn test_events_stored() {
    let raised = event(&Change::Raised(breach("cpu.package.temp")), 100);
    let cleared = event(&Change::Cleared(breach("cpu.package.temp")), 200);
    assert_eq!(
        raised,
        Event {
            ts: 100,
            kind: "alert".into(),
            subject: "cpu.package.temp".into(),
            message: "cpu.package.temp is bad".into(),
        }
    );
    assert_eq!(cleared.kind, "alert_cleared");

    let mut conn = db::open(":memory:").unwrap();
    events::store(&mut conn, &[raised.clone(), cleared.clone()], &[]).unwrap();
    assert_eq!(
        events::recent(&mut conn, 10).unwrap(),
        [cleared.clone(), raised]
    );
    assert_eq!(events::recent(&mut conn, 1).unwrap(), [cleared]);
}
