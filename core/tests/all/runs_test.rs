use chrono::FixedOffset;
use rig_core::chart;
use rig_core::collectors::agents::{Parsed, qwen};
use rig_core::db::{self, models::UsageRecord, usage as store};
use rig_core::gpu_energy::GpuPower;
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

/// The measured energy of the given runs, stored in order, after `(watts, from, to)` of GPU power, a sample a second.
fn watt_hours(runs: &[UsageRecord], power: &[(f64, i64, i64)]) -> Option<f64> {
    let mut gpu_power = GpuPower::default();
    for &(watts, from, to) in power {
        (from..=to).for_each(|ts| gpu_power.add(ts, watts));
    }
    let mut conn = db::open(":memory:").unwrap();
    store::store(&mut conn, runs, &[], &[]).unwrap();
    // Twice, as when the log is read again: it must not count twice.
    for _ in 0..2 {
        store::store_energy(&mut conn, runs, &gpu_power).unwrap();
    }
    store::totals(&mut conn, 0, None).unwrap().qwen.gpu_wh
}

fn assert_close(actual: &[f64], expected: &[f64]) {
    assert_eq!(actual.len(), expected.len());
    for (a, b) in actual.iter().zip(expected) {
        assert!((a - b).abs() < 1e-9, "{actual:?} != {expected:?}");
    }
}

#[test]
fn test_run_energy() {
    let runs = [record("qwen", 10_000, 100), record("qwen", 10_060, 100)];
    let first = [(360.0, 9_901, 10_000)];
    // 360 W for 100 s.
    assert_close(&[watt_hours(&runs[..1], &first).unwrap()], &[10.0]);

    // The second run waited for the first: 180 W for the 60 s it had the GPU.
    let both = [first[0], (180.0, 10_001, 10_060)];
    assert_close(&[watt_hours(&runs, &both).unwrap()], &[13.0]);
}

#[test]
fn test_unmeasured_runs() {
    let run = [record("qwen", 10_000, 100)];
    assert_eq!(watt_hours(&run, &[]), None);
    assert_eq!(
        watt_hours(&run, &[(360.0, 9_952, 10_000)]),
        None,
        "49 of 100 s"
    );
    assert_close(
        &[watt_hours(&run, &[(360.0, 9_951, 10_000)]).unwrap()],
        &[10.0],
    );
    // Only the last hour is kept.
    assert_eq!(
        watt_hours(&run, &[(360.0, 9_901, 10_000), (50.0, 13_700, 13_700)]),
        None
    );

    let unknown_length = [record("qwen", 10_000, 0)];
    assert_eq!(watt_hours(&unknown_length, &[(360.0, 9_901, 10_000)]), None);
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
    let mut conn = db::open(":memory:").unwrap();
    store::store(&mut conn, &records, &[], &[]).unwrap();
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
