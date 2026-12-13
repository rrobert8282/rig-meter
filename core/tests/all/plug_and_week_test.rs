use rig_core::collectors::plug::parse;
use rig_core::collectors::power::add_system;
use rig_core::db::models::{SpeedTest, UsageRecord};
use rig_core::db::samples::{self, MetricIds};
use rig_core::db::weekly::{self, WEEK, Week};
use rig_core::db::{self, maintenance, network, usage};
use rig_core::sample::Sample;

#[test]
fn test_plug_status() {
    let cases = [
        (
            r#"{"id":0,"output":true,"apower":142.5,"voltage":121.3}"#,
            Some(142.5),
        ),
        (r#"{"power":87,"is_valid":true}"#, Some(87.0)),
        (
            r#"{"StatusSNS":{"Time":"x","ENERGY":{"Total":3.1,"Power":205}}}"#,
            Some(205.0),
        ),
        (r#"{"apower":0.0}"#, Some(0.0)),
        (r#"{"StatusSNS":{"Time":"x"}}"#, None),
        (r#"{"apower":"high"}"#, None),
        ("<html>Not found</html>", None),
    ];
    for (status, watts) in cases {
        assert_eq!(parse(status), watts, "{status}");
    }
}

#[test]
fn test_measured_power_replaces_the_estimate() {
    let system = |measured, cpu: Option<f64>| {
        let mut batch: Vec<Sample> = cpu
            .map(|watts| Sample::new("cpu.package.power", 1, watts))
            .into_iter()
            .collect();
        add_system(&mut batch, 1, measured, 40.0);
        batch
            .iter()
            .find(|s| s.key == "power.system")
            .map(|s| s.value)
    };
    assert_eq!(system(Some(150.0), Some(60.0)), Some(150.0));
    assert_eq!(system(Some(150.0), None), Some(150.0));
    assert_eq!(system(None, Some(60.0)), Some(100.0));
    assert_eq!(system(None, None), None);
}

#[test]
fn test_week() {
    let mut conn = db::open(":memory:").unwrap();
    let now = 3 * WEEK;
    assert_eq!(
        weekly::load(&mut conn, Some("1.1.1.1"), now).unwrap(),
        Week::default()
    );

    // Two minutes this week, and one just before it.
    let minute = now - 600;
    let mut batch = Vec::new();
    for (ts, watts, celsius) in [
        (minute, 120.0, 60.0),
        (minute + 60, 180.0, 70.0),
        (now - WEEK - 60, 600.0, 95.0),
    ] {
        batch.push(Sample::new("power.system", ts, watts));
        batch.push(Sample::new("cpu.package.temp", ts, celsius));
        batch.push(Sample::new("ping.1.1.1.1.loss", ts, celsius - 60.0));
    }
    samples::insert(&mut conn, &mut MetricIds::default(), &batch).unwrap();
    maintenance::run(&mut conn, now).unwrap();
    for (ago, down_mbps) in [
        (10, Some(90.0)),
        (20, Some(300.0)),
        (30, Some(100.0)),
        (40, None),
    ] {
        let test = SpeedTest {
            ts: now - ago,
            down_mbps,
            ..Default::default()
        };
        network::insert_speed_test(&mut conn, &test).unwrap();
    }
    let record = |agent: &str, ts| UsageRecord {
        dedupe_key: format!("{agent}{ts}"),
        ts,
        agent: agent.into(),
        output: 10,
        ..Default::default()
    };
    let records = [
        record("claude", now - 5),
        record("subagent", now - 5),
        record("qwen", now - 5),
        record("claude", now - WEEK - 5),
    ];
    usage::store(&mut conn, &records, &[], &[]).unwrap();

    let this = weekly::load(&mut conn, Some("1.1.1.1"), now).unwrap();
    // 120 W and 180 W for a minute each: 0.005 kWh.
    assert!((this.kwh.unwrap() - 0.005).abs() < 1e-12);
    assert_eq!(this.cpu_temp, Some(70.0));
    assert_eq!(this.gpu_temp, None);
    assert_eq!(this.packet_loss, Some(5.0));
    assert_eq!(this.download, Some(100.0));
    assert_eq!((this.claude_output, this.local_output), (20, 10));

    let before = weekly::load(&mut conn, None, now - WEEK).unwrap();
    assert!((before.kwh.unwrap() - 0.01).abs() < 1e-12);
    assert_eq!(before.cpu_temp, Some(95.0));
    assert_eq!((before.packet_loss, before.download), (None, None));
    assert_eq!((before.claude_output, before.local_output), (10, 0));
}
