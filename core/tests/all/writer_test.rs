use rig_core::db::writer::Averager;
use rig_core::sample::Sample;

fn sorted(mut samples: Vec<Sample>) -> Vec<Sample> {
    samples.sort_by_key(|sample| sample.key.clone());
    samples
}

#[test]
fn test_averager_finishes_a_minute_when_the_next_starts() {
    let mut averager = Averager::default();
    for (key, ts, value) in [("a", 60, 2.0), ("a", 119, 4.0), ("b", 90, 10.0)] {
        assert!(averager.add(Sample::new(key, ts, value)).is_empty());
    }
    let finished = averager.add(Sample::new("a", 120, 7.0));
    assert_eq!(
        sorted(finished),
        [Sample::new("a", 60, 3.0), Sample::new("b", 60, 10.0)]
    );
}

#[test]
fn test_averager_take() {
    let mut averager = Averager::default();
    averager.add(Sample::new("a", 67, 1.0));
    averager.add(Sample::new("a", 68, 3.0));
    assert_eq!(averager.take(), [Sample::new("a", 60, 2.0)]);
    assert!(averager.take().is_empty());
}

#[test]
fn test_averager_late_sample_joins_current_minute() {
    let mut averager = Averager::default();
    averager.add(Sample::new("a", 120, 1.0));
    // From another thread, stamped in the minute that already finished.
    assert!(averager.add(Sample::new("b", 119, 4.0)).is_empty());
    assert_eq!(
        sorted(averager.add(Sample::new("a", 180, 0.0))),
        [Sample::new("a", 120, 1.0), Sample::new("b", 120, 4.0)]
    );
}
