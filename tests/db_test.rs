use diesel::prelude::*;
use diesel_migrations::MigrationHarness;
use rig_meter::db::{
    self, maintenance,
    models::Rollup,
    samples::{self, MetricIds, Resolution},
    schema,
};
use rig_meter::sample::Sample;
use std::time::Instant;

fn insert(
    conn: &mut diesel::SqliteConnection,
    data: &[(String, i64, f64)],
) -> Result<(), diesel::result::Error> {
    let mut ids = MetricIds::default();
    let samples: Vec<Sample> = data
        .iter()
        .map(|(key, ts, value)| Sample::new(key.clone(), *ts, *value))
        .collect();
    samples::insert(conn, &mut ids, &samples)?;
    Ok(())
}

/// Minute 0: 1.0..=12.0 every 5 s. Minute 60: 100.0 and 200.0. Minute 120: 7.0.
fn insert_minute_scenario(conn: &mut diesel::SqliteConnection, key: &str) {
    let mut samples: Vec<Sample> = (0..12)
        .map(|i| Sample::new(key, i * 5, (i + 1) as f64))
        .collect();
    samples.push(Sample::new(key, 60, 100.0));
    samples.push(Sample::new(key, 65, 200.0));
    samples.push(Sample::new(key, 120, 7.0));
    samples::insert(conn, &mut MetricIds::default(), &samples).unwrap();
}

#[test]
fn test_rollup_minutes() {
    let mut conn = db::open(":memory:").unwrap();
    let key = "a";
    insert_minute_scenario(&mut conn, key);

    maintenance::run(&mut conn, 125).unwrap();

    let result = samples::rollups(&mut conn, Resolution::Minute, key, 0, 10_000).unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(
        result[0],
        Rollup {
            ts: 0,
            min: 1.0,
            avg: 6.5,
            max: 12.0
        }
    );
    assert_eq!(
        result[1],
        Rollup {
            ts: 60,
            min: 100.0,
            avg: 150.0,
            max: 200.0
        }
    );

    let result = samples::rollups(&mut conn, Resolution::Hour, key, 0, 10_000).unwrap();
    assert_eq!(result.len(), 0);

    maintenance::run(&mut conn, 125).unwrap();
    let result = samples::rollups(&mut conn, Resolution::Minute, key, 0, 10_000).unwrap();
    assert_eq!(result.len(), 2);
}

#[test]
fn test_continue_rollup_minutes() {
    let mut conn = db::open(":memory:").unwrap();
    let key = "a";
    insert_minute_scenario(&mut conn, key);
    maintenance::run(&mut conn, 125).unwrap();

    insert(&mut conn, &[(key.to_string(), 125, 9.0)]).unwrap();
    maintenance::run(&mut conn, 185).unwrap();

    let result = samples::rollups(&mut conn, Resolution::Minute, key, 0, 10_000).unwrap();
    assert_eq!(result.len(), 3);
    assert_eq!(
        result[2],
        Rollup {
            ts: 120,
            min: 7.0,
            avg: 8.0,
            max: 9.0
        }
    );

    maintenance::run(&mut conn, 3600).unwrap();
    let result = samples::rollups(&mut conn, Resolution::Hour, key, 0, 10_000).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].ts, 0);
    assert_eq!(result[0].min, 1.0);
    assert_eq!(result[0].max, 200.0);
    assert!((result[0].avg - 164.5 / 3.0).abs() < 1e-9);
}

#[test]
fn test_raw_retention() {
    let mut conn = db::open(":memory:").unwrap();
    let key = "b";
    insert(
        &mut conn,
        &[
            (key.to_string(), 0, 1.0),
            (key.to_string(), 500, 2.0),
            (key.to_string(), 1000, 3.0),
        ],
    )
    .unwrap();
    maintenance::run(&mut conn, 172_800 + 500).unwrap();

    let result = samples::series(&mut conn, key, 0, i64::MAX).unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(result[0], (500, 2.0));
    assert_eq!(result[1], (1000, 3.0));
}

#[test]
fn test_minute_retention_keeps_hours() {
    let mut conn = db::open(":memory:").unwrap();
    let key = "c";
    insert(&mut conn, &[(key.to_string(), 0, 4.0)]).unwrap();
    maintenance::run(&mut conn, 7_776_060).unwrap();

    let result = samples::rollups(&mut conn, Resolution::Minute, key, 0, i64::MAX).unwrap();
    assert_eq!(result.len(), 0);

    let result = samples::rollups(&mut conn, Resolution::Hour, key, 0, i64::MAX).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(
        result[0],
        Rollup {
            ts: 0,
            min: 4.0,
            avg: 4.0,
            max: 4.0
        }
    );

    let result = samples::series(&mut conn, key, 0, i64::MAX).unwrap();
    assert_eq!(result.len(), 0);
}

#[test]
fn test_replace_and_metric_row_created_once() {
    let mut conn = db::open(":memory:").unwrap();
    let key = "d";
    let mut ids1 = MetricIds::default();
    let samples: Vec<Sample> = vec![Sample::new(key.to_string(), 10, 1.0)];
    samples::insert(&mut conn, &mut ids1, &samples).unwrap();

    let mut ids2 = MetricIds::default();
    let samples: Vec<Sample> = vec![Sample::new(key.to_string(), 10, 2.0)];
    samples::insert(&mut conn, &mut ids2, &samples).unwrap();

    let result = samples::series(&mut conn, key, 0, i64::MAX).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0], (10, 2.0));

    let count = schema::metrics::table
        .count()
        .get_result::<i64>(&mut conn)
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn test_series_range_is_from_inclusive_to_exclusive() {
    let mut conn = db::open(":memory:").unwrap();
    let key = "e";
    insert(
        &mut conn,
        &[
            (key.to_string(), 0, 1.0),
            (key.to_string(), 5, 2.0),
            (key.to_string(), 10, 3.0),
        ],
    )
    .unwrap();

    let result = samples::series(&mut conn, key, 5, 10).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0], (5, 2.0));

    let result = samples::series(&mut conn, "nope", 0, i64::MAX).unwrap();
    assert_eq!(result.len(), 0);
}

#[test]
fn test_migrations_reverse() {
    let mut conn = db::open(":memory:").unwrap();
    conn.revert_all_migrations(db::MIGRATIONS).unwrap();
    conn.run_pending_migrations(db::MIGRATIONS).unwrap();

    let key = "test";
    insert(&mut conn, &[(key.to_string(), 10, 5.0)]).unwrap();

    let result = samples::series(&mut conn, key, 0, i64::MAX).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0], (10, 5.0));
}

#[test]
fn test_file_database_persists() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("rig.db");
    let path_str = db_path.to_str().unwrap();

    let mut conn = db::open(path_str).unwrap();
    insert(&mut conn, &[(String::from("f"), 1, 1.5)]).unwrap();
    drop(conn);

    let mut conn = db::open(path_str).unwrap();
    let result = samples::series(&mut conn, "f", 0, i64::MAX).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0], (1, 1.5));
}

#[test]
#[ignore = "performance check: cargo test --release --test db_test -- --ignored --nocapture"]
fn day_of_data_performance() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("rig.db");
    let mut conn = db::open(db_path.to_str().unwrap()).unwrap();
    let mut ids = MetricIds::default();
    let keys: Vec<String> = (0..60).map(|k| format!("m{k}")).collect();

    let start = Instant::now();
    for hour in 0..24 {
        let mut batch = Vec::with_capacity(720 * keys.len());
        for i in 0..720 {
            let ts = hour * 3600 + i * 5;
            for key in &keys {
                batch.push(Sample::new(key.as_str(), ts, i as f64));
            }
        }
        samples::insert(&mut conn, &mut ids, &batch).unwrap();
    }
    let insert_seconds = start.elapsed().as_secs_f64();

    let start = Instant::now();
    let series = samples::series(&mut conn, "m0", 0, i64::MAX).unwrap();
    let read_seconds = start.elapsed().as_secs_f64();
    assert_eq!(series.len(), 17_280);

    let size = |path: std::path::PathBuf| std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let bytes = size(db_path.clone()) + size(temp_dir.path().join("rig.db-wal"));
    println!(
        "insert {insert_seconds:.2} s, read {read_seconds:.3} s, size {:.1} MB",
        bytes as f64 / 1_048_576.0
    );
}
