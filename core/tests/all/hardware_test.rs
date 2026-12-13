use rig_core::alerts::breaches;
use rig_core::collectors::Hardware;
use rig_core::collectors::gpu::Limit;
use rig_core::collectors::lhm::{DriveHealth, Node, flatten, map};
use rig_core::collectors::{wifi, wsl_disk};
use rig_core::config::Config;
use rig_core::live::Live;
use rig_core::status::Level;

fn drive() -> DriveHealth {
    DriveHealth {
        name: "SSD".into(),
        temp: Some(50.0),
        temp_limit: Some(80.0),
        life_pct: Some(90.0),
        spare_pct: Some(100.0),
        spare_limit: Some(10.0),
        written_gb: Some(1000.0),
    }
}

fn found(hardware: Hardware) -> Vec<rig_core::alerts::Breach> {
    breaches(&Live::default(), &hardware, &Config::default(), None)
}

#[test]
fn test_lhm_fixture_drives() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/lhm.json"
    ))
    .unwrap();
    let root: Node = serde_json::from_str(&text).unwrap();
    let readings = flatten(&root);
    let mapped = map(&readings, 0, false);
    let drives = &mapped.drives;
    assert_eq!(drives.len(), 2);
    assert!(!drives[0].name.is_empty());
    assert!(!drives[1].name.is_empty());
    assert_eq!(drives[0].temp, Some(47.0));
    assert_eq!(drives[0].temp_limit, Some(84.0));
    assert_eq!(drives[0].life_pct, Some(84.0));
    assert_eq!(drives[0].spare_pct, Some(50.0));
    assert_eq!(drives[0].spare_limit, Some(10.0));
    assert_eq!(drives[0].written_gb, Some(262126.0));
    assert_eq!(drives[1].temp, Some(61.0));
    assert_eq!(drives[1].temp_limit, Some(79.0));
    assert_eq!(drives[1].life_pct, Some(98.0));
    assert_eq!(drives[1].spare_pct, Some(100.0));
    assert_eq!(drives[1].spare_limit, Some(5.0));
    assert_eq!(drives[1].written_gb, Some(15880.0));
}

#[test]
fn test_map_empty_drives() {
    let mapped = map(&[], 0, false);
    assert!(mapped.drives.is_empty());
}

#[test]
fn test_healthy_drive_no_breach() {
    let hardware = Hardware {
        drives: vec![drive()],
        ..Default::default()
    };
    assert!(found(hardware).is_empty());
}

#[test]
fn test_drive_temp_at_limit() {
    let mut d = drive();
    d.temp = Some(80.0);
    let hardware = Hardware {
        drives: vec![d],
        ..Default::default()
    };
    let breaches = found(hardware);
    assert_eq!(breaches.len(), 1);
    assert_eq!(breaches[0].id, "SSD.temp");
    assert_eq!(breaches[0].level, Level::Critical);
    assert_eq!(breaches[0].message, "SSD at 80 °C (limit 80 °C)");

    let mut d2 = drive();
    d2.temp = Some(79.9);
    let hardware2 = Hardware {
        drives: vec![d2],
        ..Default::default()
    };
    assert!(found(hardware2).is_empty());
}

#[test]
fn test_drive_spare_at_limit() {
    let mut d = drive();
    d.spare_pct = Some(10.0);
    let hardware = Hardware {
        drives: vec![d],
        ..Default::default()
    };
    let breaches = found(hardware);
    assert_eq!(breaches.len(), 1);
    assert_eq!(breaches[0].id, "SSD.spare");
    assert_eq!(breaches[0].level, Level::Critical);

    let mut d2 = drive();
    d2.spare_pct = Some(11.0);
    let hardware2 = Hardware {
        drives: vec![d2],
        ..Default::default()
    };
    assert!(found(hardware2).is_empty());
}

#[test]
fn test_drive_no_limits_no_breach() {
    let mut d = drive();
    d.temp_limit = None;
    d.spare_limit = None;
    d.temp = Some(200.0);
    d.spare_pct = Some(0.0);
    let hardware = Hardware {
        drives: vec![d],
        ..Default::default()
    };
    assert!(found(hardware).is_empty());
}

#[test]
fn test_gpu_heat_limit_breach() {
    let hardware = Hardware {
        gpu_limit: Some(Limit::Heat),
        ..Default::default()
    };
    let breaches = found(hardware);
    assert_eq!(breaches.len(), 1);
    assert_eq!(breaches[0].id, "gpu.throttling");
    assert_eq!(breaches[0].level, Level::Warning);

    let hardware2 = Hardware {
        gpu_limit: Some(Limit::Power),
        ..Default::default()
    };
    assert!(found(hardware2).is_empty());
}

#[test]
fn test_wsl_disk_smoke() {
    let samples = wsl_disk::poll(5);
    for sample in &samples {
        assert_eq!(sample.ts, 5);
        assert!(sample.key.starts_with("wsl_disk."));
        assert!(sample.key.ends_with(".gb"));
        assert!(sample.value > 0.0);
    }
}

#[test]
fn test_wifi_smoke() {
    let Some(reader) = wifi::Reader::new() else {
        return;
    };
    let Some(wifi::Wifi::Connected(connection)) = reader.poll() else {
        return;
    };
    assert!(connection.signal_pct >= 0.0);
    assert!(connection.signal_pct <= 100.0);
}
