use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use diesel_migrations::MigrationHarness;
use rig_core::db::{
    self, maintenance,
    samples::{self, MetricIds},
    schema,
};
use rig_core::sample::Sample;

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

#[test]
fn test_retention() {
    let mut conn = db::open(":memory:").unwrap();
    let rows = |key: &str| [(key.to_string(), 0, 1.0), (key.to_string(), 60, 2.0)];
    insert(&mut conn, &rows("a")).unwrap();
    insert(&mut conn, &rows("b")).unwrap();

    maintenance::run(&mut conn, maintenance::KEEP_SAMPLES).unwrap();
    assert_eq!(
        samples::series(&mut conn, "a", 0, i64::MAX).unwrap().len(),
        2
    );

    maintenance::run(&mut conn, maintenance::KEEP_SAMPLES + 60).unwrap();
    for key in ["a", "b"] {
        let left = samples::series(&mut conn, key, 0, i64::MAX).unwrap();
        assert_eq!(left, [(60, 2.0)]);
    }
}

#[test]
fn test_is_stored() {
    for key in [
        "cpu.total.load",
        "net.Wi-Fi.down",
        "ping.1.1.1.1.loss",
        "power.system",
        "wsl_disk.Ubuntu.gb",
    ] {
        assert!(samples::is_stored(key), "{key}");
    }
    for key in [
        "cpu.core3.load",
        "memory.total",
        "temp.nvme-0.0",
        "ping.1.1.1.1.jitter",
        "net.vEthernet (WSL).up",
    ] {
        assert!(!samples::is_stored(key), "{key}");
    }
}

/// An older database keeps its minutes, and only those.
#[test]
fn test_migration_keeps_minutes() {
    let mut conn = db::open(":memory:").unwrap();
    conn.revert_last_migration(db::MIGRATIONS).unwrap();
    conn.batch_execute(
        "INSERT INTO metrics (id, key) VALUES (1, 'a');
         INSERT INTO samples (metric_id, ts, value) VALUES (1, 125, 9);
         INSERT INTO samples_1m (metric_id, ts, min, avg, max) VALUES (1, 60, 1, 5, 12);",
    )
    .unwrap();
    conn.run_pending_migrations(db::MIGRATIONS).unwrap();
    assert_eq!(
        samples::series(&mut conn, "a", 0, i64::MAX).unwrap(),
        [(60, 5.0)]
    );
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
