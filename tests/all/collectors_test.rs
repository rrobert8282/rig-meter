use rig_meter::collectors::{
    disk_io::DiskIo,
    processes::{Processes, is_wsl},
    system::{SystemCollector, counter_delta, mbit_per_s},
};
use rig_meter::sample::Sample;

fn value(out: &[Sample], key: &str) -> Option<f64> {
    out.iter().find(|s| s.key == key).map(|s| s.value)
}

#[test]
fn test_counter_delta() {
    assert_eq!(counter_delta(100, 150), 50);
    assert_eq!(counter_delta(150, 100), 0);
    assert_eq!(counter_delta(0, 0), 0);
    assert_eq!(counter_delta(u64::MAX - 1, u64::MAX), 1);
}

#[test]
fn test_mbit_per_s() {
    assert_eq!(mbit_per_s(125_000, 1.0), 1.0);
    assert_eq!(mbit_per_s(1_000_000, 2.0), 4.0);
    assert_eq!(mbit_per_s(500, 0.0), 0.0);
    assert_eq!(mbit_per_s(0, 1.0), 0.0);
}

#[test]
fn test_is_wsl() {
    assert!(is_wsl("VmmemWSL"));
    assert!(is_wsl("vmmem"));
    assert!(is_wsl("vmmem#1"));
    assert!(!is_wsl("svchost"));
    assert!(!is_wsl(""));
}

#[test]
fn test_system_collector_smoke() {
    let mut collector = SystemCollector::new().unwrap();
    let mut first = Vec::new();
    collector.poll(1000, &mut first);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let mut second = Vec::new();
    collector.poll(1001, &mut second);

    assert!(value(&second, "cpu.total.load").is_some());
    assert!(value(&second, "cpu.total.load").unwrap() >= 0.0);
    assert!(value(&second, "cpu.total.load").unwrap() <= 100.0);
    assert!(value(&second, "memory.total").unwrap() > 0.0);
    assert!(value(&second, "memory.used").unwrap() > 0.0);

    assert!(
        first
            .iter()
            .any(|s| s.key.starts_with("drive.") && s.key.ends_with(".free_gb"))
    );
    assert!(value(&first, "system.uptime").unwrap() > 0.0);

    for sample in &second {
        assert_eq!(sample.ts, 1001);
    }
}

#[test]
fn test_disk_io_smoke() {
    let mut disk_io = DiskIo::new().unwrap();
    let mut out = Vec::new();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    disk_io.poll(5, &mut out);

    assert!(value(&out, "disk.total.read").is_some());
    assert!(value(&out, "disk.total.read").unwrap() >= 0.0);
    assert!(value(&out, "disk.total.active").is_some());
    assert!(value(&out, "disk.total.active").unwrap() >= 0.0);
    assert!(value(&out, "disk.total.active").unwrap() <= 100.0);
}

#[test]
fn test_processes_smoke() {
    let mut processes = Processes::new().unwrap();
    let mut out = Vec::new();
    // CPU time is a rate: the second read has one.
    processes.poll(0, &mut Vec::new());
    std::thread::sleep(std::time::Duration::from_millis(200));
    let rows = processes.poll(5, &mut out);
    assert!(rows.iter().any(|row| row.name == "System"));
    assert!(rows.iter().all(|row| row.count > 0 && row.cpu_pct >= 0.0));
    assert!(
        rows.iter()
            .all(|row| row.name != "_Total" && row.name != "Idle")
    );

    assert!(value(&out, "system.processes").is_some());
    assert!(value(&out, "system.processes").unwrap() > 0.0);
    assert!(value(&out, "memory.wsl").is_some());
    assert!(value(&out, "memory.wsl").unwrap() >= 0.0);
}
