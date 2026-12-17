use rig_core::single_instance::Instance;

/// Not the app's own name, so the tests run while the app is open.
fn test_name(test: &str) -> String {
    format!(r"Local\rig-meter-test-{test}-{}", std::process::id())
}

#[test]
fn a_second_copy_is_refused() {
    let name = test_name("second");
    let _first = Instance::claim(&name).expect("the first copy runs");
    assert!(Instance::claim(&name).is_none());
    assert!(Instance::claim(&name).is_none());
}

#[test]
fn the_next_copy_runs_once_the_first_has_quit() {
    let name = test_name("after");
    let first = Instance::claim(&name).expect("the first copy runs");
    // A refused copy must not keep the mutex alive after the first is gone.
    assert!(Instance::claim(&name).is_none());
    drop(first);
    assert!(Instance::claim(&name).is_some());
}

#[test]
fn other_names_dont_interfere() {
    let _one = Instance::claim(&test_name("one")).expect("one runs");
    assert!(Instance::claim(&test_name("two")).is_some());
}
