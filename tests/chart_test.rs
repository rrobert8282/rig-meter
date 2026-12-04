#[test]
fn test_chart_line_path() {
    use rig_meter::chart::line_path;

    assert_eq!(
        line_path(&[0.0, 50.0, 100.0], 3, 100.0),
        "M0 100.0 L1 50.0 L2 0.0"
    );
    assert_eq!(
        line_path(&[0.0, 50.0, 100.0], 5, 100.0),
        "M2 100.0 L3 50.0 L4 0.0"
    );
    assert_eq!(line_path(&[], 5, 100.0), "");
    assert_eq!(line_path(&[150.0, -10.0], 2, 100.0), "M0 0.0 L1 100.0");
    assert_eq!(line_path(&[1.0, 2.0, 3.0, 4.0], 2, 4.0), "M0 25.0 L1 0.0");
    assert_eq!(line_path(&[5.0], 1, 0.0), "M0 100.0");
}

#[test]
fn test_chart_area_path() {
    use rig_meter::chart::area_path;

    assert_eq!(
        area_path(&[0.0, 100.0], 2, 100.0),
        "M0 100.0 L1 0.0 L1 100 L0 100 Z"
    );
    assert_eq!(
        area_path(&[50.0], 4, 100.0),
        "M2 50.0 L3 50.0 L3 100 L2 100 Z"
    );
    assert_eq!(area_path(&[], 4, 100.0), "");
    assert_eq!(
        area_path(&[1.0, 2.0, 3.0, 4.0], 2, 4.0),
        "M0 25.0 L1 0.0 L1 100 L0 100 Z"
    );
}

#[test]
fn test_chart_scale() {
    use rig_meter::chart::scale;

    assert_eq!(scale(&[0.2, 0.5], 1.0), 1.0);
    assert_eq!(scale(&[3.0, 7.5], 1.0), 7.5);
    assert_eq!(scale(&[], 2.0), 2.0);
}

#[test]
fn test_live_window() {
    use rig_meter::live::Live;
    use rig_meter::sample::Sample;

    let mut live = Live::default();
    let samples: Vec<Sample> = (1..=601)
        .map(|ts| Sample::new("a", ts, ts as f64))
        .collect();
    live.push(samples);

    assert_eq!(live.values("a").len(), 600);
    assert_eq!(live.values("a")[0], 2.0);
    assert_eq!(live.latest("a"), Some(601.0));
}

#[test]
fn test_live_stale_values() {
    use rig_meter::live::Live;
    use rig_meter::sample::Sample;

    let mut live = Live::default();
    live.push(vec![Sample::new("a", 100, 1.0), Sample::new("b", 100, 2.0)]);
    live.push(vec![Sample::new("b", 191, 3.0)]);

    assert_eq!(live.latest("a"), None);
    assert_eq!(live.latest("b"), Some(3.0));

    let mut live2 = Live::default();
    live2.push(vec![Sample::new("a", 100, 1.0)]);
    live2.push(vec![Sample::new("b", 190, 3.0)]);

    assert_eq!(live2.latest("a"), Some(1.0));
    assert_eq!(live2.latest("unknown"), None);
    assert_eq!(live2.values("unknown"), Vec::<f64>::new());
}

#[test]
fn test_live_names() {
    use rig_meter::live::Live;
    use rig_meter::sample::Sample;

    let mut live = Live::default();
    live.push(vec![
        Sample::new("drive.C:.free_gb", 10, 1.0),
        Sample::new("drive.C:.used_pct", 10, 2.0),
        Sample::new("drive.G:.used_pct", 10, 3.0),
        Sample::new("drivex.Z:.free", 10, 4.0),
        Sample::new("disk.total.read", 10, 5.0),
        Sample::new("net.vEthernet (WSL (Hyper-V firewall)).down", 10, 6.0),
    ]);

    assert_eq!(live.names("drive"), vec!["C:", "G:"]);
    assert_eq!(
        live.names("net"),
        vec!["vEthernet (WSL (Hyper-V firewall))"]
    );
    assert_eq!(live.names("disk"), vec!["total"]);
    assert_eq!(live.names("gpu"), Vec::<String>::new());
}

#[test]
fn test_live_names_skip_stale_keys() {
    use rig_meter::live::Live;
    use rig_meter::sample::Sample;

    let mut live = Live::default();
    live.push(vec![Sample::new("drive.D:.used_pct", 10, 1.0)]);
    live.push(vec![Sample::new("drive.C:.used_pct", 200, 2.0)]);

    assert_eq!(live.names("drive"), vec!["C:"]);
}

#[test]
fn test_chart_spaced_line_path() {
    use rig_meter::chart::spaced_line_path;

    // Newest on the right edge, each value `step` slots from the next.
    assert_eq!(
        spaced_line_path(&[0.0, 100.0], 5, 600, 100.0),
        "M594 100.0 L599 0.0"
    );
    // 600 slots hold 120 values 5 apart; older ones are dropped.
    let values = vec![50.0; 200];
    let path = spaced_line_path(&values, 5, 600, 100.0);
    assert_eq!(path.matches(['M', 'L']).count(), 120);
    assert!(path.starts_with("M4 50.0"));
    assert_eq!(spaced_line_path(&[], 5, 600, 100.0), "");
}

#[test]
fn test_chart_gaps_break_lines_and_areas() {
    use rig_meter::chart::{area_path, line_path};

    let values = [10.0, f64::NAN, f64::NAN, 30.0, 40.0];
    // The lone first point becomes a dash, so it shows.
    assert_eq!(
        line_path(&values, 5, 100.0),
        "M0 90.0 L1 90.0 M3 70.0 L4 60.0"
    );
    assert_eq!(
        area_path(&values, 5, 100.0),
        "M0 90.0 L1 90.0 L1 100 L0 100 Z M3 70.0 L4 60.0 L4 100 L3 100 Z"
    );
    // At the right edge it reaches left.
    assert_eq!(line_path(&[f64::NAN, 50.0], 2, 100.0), "M0 50.0 L1 50.0");
    assert_eq!(line_path(&[f64::NAN; 3], 3, 100.0), "");
    assert_eq!(area_path(&[f64::NAN; 3], 3, 100.0), "");
}

#[test]
fn test_chart_resample() {
    use rig_meter::chart::resample;

    // Four slots of 10 seconds: two points average, an empty slot is a gap (NaN), points outside are ignored.
    let points = [
        (0, 2.0),
        (5, 4.0),
        (25, 9.0),
        (39, 1.0),
        (40, 100.0),
        (-1, 100.0),
    ];
    let slots = resample(&points, 0, 40, 4);
    assert_eq!([slots[0], slots[2], slots[3]], [3.0, 9.0, 1.0]);
    assert!(slots[1].is_nan());
    assert!(resample(&[], 0, 40, 2).iter().all(|value| value.is_nan()));
}

#[test]
fn test_chart_marker_path() {
    use rig_meter::chart::marker_path;

    assert_eq!(marker_path(10), "M10 0 L13 0 L13 100 L10 100 Z");
}
