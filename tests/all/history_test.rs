use rig_meter::db::samples::{self, MetricIds};
use rig_meter::db::{self, maintenance};
use rig_meter::history::{self, History, Range};
use rig_meter::live::{Live, WINDOW};
use rig_meter::sample::Sample;

const DAY: i64 = 86_400;

#[test]
fn test_range_from_index() {
    assert_eq!(Range::from_index(0), Range::Live);
    assert_eq!(Range::from_index(3), Range::Month);
    // Anything else falls back to live.
    assert_eq!(Range::from_index(4), Range::Live);
    assert_eq!(Range::from_index(-1), Range::Live);
    assert_eq!(Range::Week.span(), "last 7 days");
    assert_eq!(Range::Live.seconds(), WINDOW as i64);
}

#[test]
fn test_day_loads_minutes_with_gaps() {
    let mut conn = db::open(":memory:").unwrap();
    let to = 10 * DAY;
    let from = to - DAY;
    // The first 12 minutes of the day, then nothing until the last minute: the PC was off.
    let mut batch: Vec<Sample> = (0..12)
        .map(|minute| Sample::new("cpu.total.load", from + minute * 60, 50.0))
        .collect();
    batch.push(Sample::new("cpu.total.load", to - 60, 80.0));
    samples::insert(&mut conn, &mut MetricIds::default(), &batch).unwrap();
    maintenance::run(&mut conn, to).unwrap();

    let values = history::load(&mut conn, "cpu.total.load", Range::Day, to).unwrap();
    assert_eq!(values.len(), WINDOW);
    // A slot is 144 seconds: 12 minutes fill the first 5.
    assert_eq!(&values[..5], [50.0; 5]);
    assert!(values[5..WINDOW - 1].iter().all(|value| value.is_nan()));
    assert_eq!(values[WINDOW - 1], 80.0);

    let unknown = history::load(&mut conn, "nothing", Range::Day, to).unwrap();
    assert!(unknown.iter().all(|value| value.is_nan()));
}

#[test]
fn test_live_range_reads_the_live_window() {
    let mut live = Live::default();
    live.push(vec![Sample::new("a", 1, 3.0)]);
    live.push(vec![Sample::new("a", 2, 4.0)]);
    let mut history = History::new(None);
    assert_eq!(history.values(&live, "a"), [3.0, 4.0]);
    assert_eq!(history.error(), None);

    // A range without a database: no values and a reason.
    history.set_range(Range::Day);
    assert_eq!(history.range(), Range::Day);
    assert!(history.values(&live, "a").is_empty());
    assert!(history.error().is_some());

    history.set_range(Range::Live);
    assert_eq!(history.values(&live, "a"), [3.0, 4.0]);
}
