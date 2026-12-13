use chrono::FixedOffset;
use diesel::SqliteConnection;
use rig_core::chart;
use rig_core::collectors::agents::{Parsed, qwen};
use rig_core::db::samples::{self, MetricIds};
use rig_core::db::{self, maintenance, models::UsageRecord, usage as store};
use rig_core::sample::Sample;
use rig_core::usage::Worker;

fn record(agent: &str, ts: i64, seconds: i64) -> UsageRecord {
    UsageRecord {
        dedupe_key: format!("{agent}{ts}"),
        ts,
        agent: agent.into(),
        output: 100,
        seconds,
        ..Default::default()
    }
}

/// A database with the given runs and `(metric, value, from, to)` samples, one every 5 seconds as the writer stores.
fn database(runs: &[UsageRecord], metrics: &[(&str, f64, i64, i64)]) -> SqliteConnection {
    let mut conn = db::open(":memory:").unwrap();
    store::store(&mut conn, runs, &[], &[]).unwrap();
    for &(key, value, from, to) in metrics {
        let batch: Vec<Sample> = (from..=to)
            .step_by(5)
            .map(|ts| Sample::new(key, ts, value))
            .collect();
        samples::insert(&mut conn, &mut MetricIds::default(), &batch).unwrap();
    }
    conn
}

fn wh_after_maintenance(conn: &mut SqliteConnection, now: i64) -> Option<f64> {
    maintenance::run(conn, now).unwrap();
    store::totals(conn, 0, None).unwrap().qwen.gpu_wh
}

fn assert_close(actual: &[f64], expected: &[f64]) {
    assert_eq!(actual.len(), expected.len());
    for (a, b) in actual.iter().zip(expected) {
        assert!((a - b).abs() < 1e-9, "{actual:?} != {expected:?}");
    }
}

#[test]
fn test_run_energy_counts_only_gpu_power() {
    let mut conn = database(
        &[record("qwen", 10_000, 100)],
        &[
            ("gpu.power", 360.0, 9_900, 9_995),
            ("gpu.temp", 4_000.0, 9_900, 9_995),
        ],
    );
    // 360 W for 100 s; a second pass adds nothing.
    for now in [10_200, 10_260] {
        assert_close(&[wh_after_maintenance(&mut conn, now).unwrap()], &[10.0]);
    }
    let totals = store::totals(&mut conn, 0, None).unwrap();
    assert_eq!(totals.qwen.measured_output, 100);
}

#[test]
fn test_queued_run_starts_when_the_previous_ended() {
    let mut conn = database(
        &[record("qwen", 10_000, 100), record("qwen", 10_060, 100)],
        &[
            ("gpu.power", 360.0, 9_900, 9_995),
            ("gpu.power", 180.0, 10_000, 10_055),
        ],
    );
    // 10 Wh, then 180 W for the 60 s it had the GPU.
    assert_close(&[wh_after_maintenance(&mut conn, 10_200).unwrap()], &[13.0]);
}

#[test]
fn test_unmeasured_runs() {
    let power = |from| [("gpu.power", 360.0, from, 9_995)];
    let run = [record("qwen", 10_000, 100)];

    let mut conn = database(&run, &power(9_900));
    assert_eq!(wh_after_maintenance(&mut conn, 10_030), None, "too recent");

    let mut conn = database(&run, &power(9_955));
    assert_eq!(wh_after_maintenance(&mut conn, 10_200), None, "45 of 100 s");

    let mut conn = database(&run, &power(9_950));
    assert_close(&[wh_after_maintenance(&mut conn, 10_200).unwrap()], &[10.0]);

    let mut conn = database(&[record("qwen", 10_000, 0)], &power(9_900));
    assert_eq!(wh_after_maintenance(&mut conn, 10_200), None, "no length");
}

#[test]
fn test_activity() {
    let records = [
        record("claude", 100, 0),
        record("subagent", 200, 0),
        record("claude", 500, 0),
        record("claude", 900, 0),
        record("qwen", 1_000, 60),
    ];
    let mut conn = database(&records, &[]);
    let mut activity = |worker| store::activity(&mut conn, worker, 0, 2_000).unwrap();
    // 300 s apart is still one stretch, 400 isn't.
    assert_eq!(activity(Worker::Claude), [(100, 200), (200, 500)]);
    assert_eq!(activity(Worker::Local), [(940, 1_000)]);
}

#[test]
fn test_coverage_and_marks() {
    let coverage = |spans: &[(i64, i64)]| chart::coverage(spans, 0, 40, 4);
    assert_close(&coverage(&[(0, 15)]), &[1.0, 0.5, 0.0, 0.0]);
    assert_close(&coverage(&[(0, 10), (5, 10)]), &[1.0, 0.0, 0.0, 0.0]);
    assert_close(&coverage(&[(-10, 5), (38, 60)]), &[0.5, 0.0, 0.0, 0.2]);
    assert_close(&coverage(&[(50, 60), (-9, -1)]), &[0.0; 4]);

    assert!(chart::marks_path(&[0.0, 0.0], 2).is_empty());
    assert!(!chart::marks_path(&[0.0, 1.0], 2).is_empty());
}

#[test]
fn test_qwen_log_seconds() {
    let seconds = |field: &str| {
        let line = format!(
            r#"{{"ts": "2026-12-13T13:55:37", "project": "/x/p", "tool": "qwen_edit_file", {field} "status": "ok"}}"#
        );
        match qwen::parse_line(&line, FixedOffset::east_opt(0).unwrap()) {
            Parsed::Record(record) => record.seconds,
            other => panic!("expected a record, got {other:?}"),
        }
    };
    assert_eq!(seconds(r#""seconds": 7.6,"#), 8);
    assert_eq!(seconds(""), 0);
}
