use rig_core::collectors::processes::{group, top};
use rig_core::collectors::processes::{largest, process_label};
use rig_core::db::models::ProcessRow;
use rig_core::db::{self, maintenance, processes};

const MB: f64 = 1_048_576.0;

fn row(ts: i64, name: &str, cpu_pct: f64, mem_mb: f64) -> ProcessRow {
    ProcessRow {
        ts,
        name: name.into(),
        count: 1,
        cpu_pct,
        mem_mb,
    }
}

fn find<'a>(rows: &'a [ProcessRow], name: &str) -> &'a ProcessRow {
    rows.iter().find(|row| row.name == name).unwrap()
}

#[test]
fn test_group_by_name() {
    let instance = |name: &str, value: f64| (name.to_owned(), value);
    let cpu = [
        instance("chrome", 100.0),
        instance("chrome#1", 60.0),
        instance("code", 20.0),
        instance("_Total", 400.0),
        instance("Idle", 200.0),
    ];
    let memory = [
        instance("chrome", 100.0 * MB),
        instance("chrome#1", 50.0 * MB),
        instance("code", 30.0 * MB),
        instance("_Total", 999.0 * MB),
    ];
    let mut rows = group(7, &cpu, &memory, 4.0);
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    // Per-core time over 4 cores: 160 % of one core is 40 % of the machine.
    assert_eq!(
        rows,
        [
            ProcessRow {
                count: 2,
                ..row(7, "chrome", 40.0, 150.0)
            },
            row(7, "code", 5.0, 30.0),
        ]
    );
}

#[test]
fn test_top_keeps_busiest_and_largest() {
    let rows = vec![
        row(0, "a", 50.0, 1.0),
        row(0, "b", 40.0, 2.0),
        row(0, "c", 1.0, 900.0),
        row(0, "d", 0.0, 0.0),
    ];
    // Top 1 by CPU (a) and top 1 by memory (c), busiest first.
    let names: Vec<String> = top(rows.clone(), 1).into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["a", "c"]);
    // A process in both lists appears once.
    let names: Vec<String> = top(rows, 2).into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["a", "b", "c"]);
    assert!(top(Vec::new(), 10).is_empty());
}

#[test]
fn test_page_helpers() {
    assert_eq!(process_label(&row(0, "code", 0.0, 0.0)), "code");
    let many = ProcessRow {
        count: 12,
        ..row(0, "chrome", 0.0, 0.0)
    };
    assert_eq!(process_label(&many), "chrome (×12)");

    let rows = [
        row(0, "a", 1.0, 30.0),
        row(0, "b", 3.0, 10.0),
        row(0, "c", 2.0, 20.0),
    ];
    let names = |rows: Vec<ProcessRow>| rows.into_iter().map(|r| r.name).collect::<Vec<_>>();
    assert_eq!(names(largest(&rows, 2, |r| r.cpu_pct)), ["b", "c"]);
    assert_eq!(names(largest(&rows, 5, |r| r.mem_mb)), ["a", "c", "b"]);
}

#[test]
fn test_snapshots() {
    let mut conn = db::open(":memory:").unwrap();
    assert!(processes::snapshot_at(&mut conn, 1000).unwrap().is_empty());

    processes::insert(
        &mut conn,
        &[row(60, "a", 1.0, 10.0), row(60, "b", 9.0, 5.0)],
    )
    .unwrap();
    processes::insert(&mut conn, &[row(120, "a", 4.0, 12.0)]).unwrap();

    // Before the first snapshot there's nothing; after it, the last one taken by then, busiest first.
    assert!(processes::snapshot_at(&mut conn, 59).unwrap().is_empty());
    let at_90 = processes::snapshot_at(&mut conn, 90).unwrap();
    assert_eq!(at_90, [row(60, "b", 9.0, 5.0), row(60, "a", 1.0, 10.0)]);
    let later = processes::snapshot_at(&mut conn, 10_000).unwrap();
    assert_eq!(later, [row(120, "a", 4.0, 12.0)]);
    assert_eq!(find(&later, "a").cpu_pct, 4.0);
}

#[test]
fn test_snapshot_retention() {
    let mut conn = db::open(":memory:").unwrap();
    processes::insert(&mut conn, &[row(0, "old", 1.0, 1.0)]).unwrap();
    processes::insert(&mut conn, &[row(100, "new", 1.0, 1.0)]).unwrap();
    maintenance::run(&mut conn, maintenance::KEEP_PROCESSES + 50).unwrap();

    assert!(processes::snapshot_at(&mut conn, 50).unwrap().is_empty());
    assert_eq!(processes::snapshot_at(&mut conn, 100).unwrap().len(), 1);
}
