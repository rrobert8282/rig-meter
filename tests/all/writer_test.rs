use rig_meter::db::writer::Averager;
use rig_meter::sample::Sample;

#[test]
fn test_averager_default_add_returns_empty_vec() {
    let mut averager = Averager::default();
    assert_eq!(averager.add(Sample::new("a", 0, 1.0)), Vec::<Sample>::new());
    assert_eq!(averager.add(Sample::new("a", 1, 2.0)), Vec::<Sample>::new());
    assert_eq!(averager.add(Sample::new("a", 2, 3.0)), Vec::<Sample>::new());
    assert_eq!(averager.add(Sample::new("a", 3, 4.0)), Vec::<Sample>::new());
    assert_eq!(averager.add(Sample::new("a", 4, 5.0)), Vec::<Sample>::new());
    let result = averager.add(Sample::new("a", 5, 10.0));
    assert_eq!(result, vec![Sample::new("a", 0, 3.0)]);
}

#[test]
fn test_averager_multiple_keys_in_one_bucket() {
    let mut averager = Averager::default();
    averager.add(Sample::new("a", 0, 2.0));
    averager.add(Sample::new("a", 1, 4.0));
    averager.add(Sample::new("b", 2, 10.0));
    let result = averager.add(Sample::new("c", 5, 1.0));
    let mut sorted_result = result;
    sorted_result.sort_by_key(|s| s.key.clone());
    assert_eq!(
        sorted_result,
        vec![Sample::new("a", 0, 3.0), Sample::new("b", 0, 10.0)]
    );
}

#[test]
fn test_averager_take() {
    let mut averager = Averager::default();
    averager.add(Sample::new("a", 7, 1.0));
    averager.add(Sample::new("a", 8, 3.0));
    let result1 = averager.take();
    assert_eq!(result1, vec![Sample::new("a", 5, 2.0)]);
    let result2 = averager.take();
    assert_eq!(result2, Vec::<Sample>::new());
}

#[test]
fn test_averager_bucket_boundary() {
    let mut averager = Averager::default();
    let result1 = averager.add(Sample::new("a", 9, 1.0));
    assert_eq!(result1, Vec::<Sample>::new());
    let result2 = averager.add(Sample::new("a", 10, 5.0));
    assert_eq!(result2, vec![Sample::new("a", 5, 1.0)]);
}

#[test]
fn test_averager_first_sample_at_ts_7() {
    let mut averager = Averager::default();
    let result = averager.add(Sample::new("a", 7, 1.0));
    assert_eq!(result, Vec::<Sample>::new());
}

#[test]
fn test_averager_late_sample_joins_current_bucket() {
    let mut averager = Averager::default();
    averager.add(Sample::new("a", 10, 1.0));
    // From another thread, stamped in the bucket that already finished.
    assert_eq!(averager.add(Sample::new("b", 9, 4.0)), Vec::<Sample>::new());
    let mut finished = averager.add(Sample::new("a", 15, 0.0));
    finished.sort_by_key(|s| s.key.clone());
    assert_eq!(
        finished,
        vec![Sample::new("a", 10, 1.0), Sample::new("b", 10, 4.0)]
    );
}
