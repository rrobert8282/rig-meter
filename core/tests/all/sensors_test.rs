use rig_core::collectors::lhm::{Node, Reading, flatten, map, parse_value};
use rig_core::collectors::power::{DAY, add_system, cost, estimate, kwh, kwh_per_day};
use rig_core::db::{self, maintenance, samples::MetricIds};
use rig_core::energy::{CHART_DAYS, EnergyHistory, load_energy};
use rig_core::live::Live;
use rig_core::sample::Sample;
use rig_core::thermals::{self, Row};
use rig_core::{collectors::lhm::SensorInfo, format};

const TS: i64 = 1_000;

fn fixture() -> Vec<Reading> {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/lhm.json"
    ))
    .unwrap();
    let root: Node = serde_json::from_str(&text).unwrap();
    flatten(&root)
}

fn value(samples: &[Sample], key: &str) -> Option<f64> {
    samples.iter().find(|s| s.key == key).map(|s| s.value)
}

fn reading(sensor_id: &str, kind: &str, label: &str, value: f64) -> Reading {
    let hardware_id = sensor_id.rsplitn(3, '/').nth(2).unwrap().to_owned();
    Reading {
        hardware: hardware_id.clone(),
        hardware_id,
        sensor_id: sensor_id.into(),
        kind: kind.into(),
        label: label.into(),
        value,
    }
}

#[test]
fn test_parse_value() {
    assert_eq!(parse_value("41.2 W"), Some(41.2));
    assert_eq!(parse_value("1430 RPM"), Some(1430.0));
    assert_eq!(parse_value("61,5 °C"), Some(61.5));
    assert_eq!(parse_value("-1.000"), Some(-1.0));
    assert_eq!(parse_value("-"), None);
    assert_eq!(parse_value(""), None);
}

#[test]
fn test_flatten_fixture() {
    let readings = fixture();
    let package = readings
        .iter()
        .find(|r| r.sensor_id == "/amdcpu/0/power/0")
        .unwrap();
    assert_eq!(package.value, 41.2);
    assert_eq!(package.hardware, "AMD Ryzen 7 7700");
    assert_eq!(package.hardware_id, "/amdcpu/0");
    assert_eq!(package.kind, "Power");
    // A chip on the motherboard is grouped under the board's name.
    let chip = readings
        .iter()
        .find(|r| r.sensor_id == "/lpc/it8689e/0/fan/0")
        .unwrap();
    assert_eq!(chip.hardware, "Gigabyte B650 GAMING X AX");
    assert_eq!(chip.hardware_id, "/lpc/it8689e/0");
    // Fan controls in automatic mode ("-") have no number and are left out.
    assert!(
        !readings
            .iter()
            .any(|r| r.sensor_id == "/lpc/it8689e/0/control/0")
    );
}

#[test]
fn test_map_cpu() {
    let mapped = map(&fixture(), TS, true);
    let s = &mapped.samples;
    assert_eq!(value(s, "cpu.package.power"), Some(41.2));
    assert_eq!(value(s, "cpu.package.temp"), Some(61.5));
    assert_eq!(value(s, "cpu.clock"), Some(5340.0));
    assert_eq!(value(s, "cpu.throttling"), Some(0.0));
    assert_eq!(mapped.cpu_name.as_deref(), Some("AMD Ryzen 7 7700"));
    assert!(s.iter().all(|sample| sample.ts == TS));
}

#[test]
fn test_map_gpu_prefers_discrete_nvidia() {
    let mapped = map(&fixture(), TS, true);
    let s = &mapped.samples;
    assert_eq!(mapped.gpu_name.as_deref(), Some("NVIDIA GeForce RTX 4080"));
    assert_eq!(value(s, "gpu.load"), Some(5.0));
    assert_eq!(value(s, "gpu.temp"), Some(46.0));
    assert_eq!(value(s, "gpu.power"), Some(59.3));
    assert_eq!(value(s, "gpu.clock"), Some(855.0));
    assert_eq!(value(s, "gpu.fan"), Some(0.0));
    assert_eq!(value(s, "gpu.vram.used"), Some(2394.0));
    assert_eq!(value(s, "gpu.vram.total"), Some(16376.0));
}

#[test]
fn test_map_without_gpu_when_nvml_reads_it() {
    let mapped = map(&fixture(), TS, false);
    assert!(!mapped.samples.iter().any(|s| s.key.starts_with("gpu.")));
    assert_eq!(mapped.gpu_name, None);
    // The GPU's temperatures still belong on the Thermals page.
    assert!(
        mapped
            .sensors
            .iter()
            .any(|s| s.key == "temp.gpu-nvidia-0.0")
    );
}

#[test]
fn test_map_integrated_gpu_power_not_counted() {
    // Only the Ryzen iGPU: its power is already inside the CPU package's.
    let readings: Vec<Reading> = fixture()
        .into_iter()
        .filter(|r| !r.hardware_id.starts_with("/gpu-nvidia/"))
        .collect();
    let mapped = map(&readings, TS, true);
    assert_eq!(mapped.gpu_name.as_deref(), Some("AMD Radeon(TM) Graphics"));
    assert_eq!(value(&mapped.samples, "gpu.load"), Some(0.0));
    assert_eq!(value(&mapped.samples, "gpu.vram.total"), Some(512.0));
    assert_eq!(value(&mapped.samples, "gpu.power"), None);
    // No temperature/0 on this iGPU.
    assert_eq!(value(&mapped.samples, "gpu.temp"), None);
}

#[test]
fn test_map_thermals() {
    let mapped = map(&fixture(), TS, true);
    let keys: Vec<&str> = mapped.sensors.iter().map(|s| s.key.as_str()).collect();
    assert!(keys.contains(&"temp.amdcpu-0.2"));
    assert!(keys.contains(&"temp.lpc-it8689e-0.4"));
    assert!(keys.contains(&"fan.lpc-it8689e-0.0"));
    assert!(keys.contains(&"temp.memory-dimm-1.0"));
    assert!(keys.contains(&"temp.nvme-0.2"));
    // Limits, not readings.
    assert!(!keys.contains(&"temp.memory-dimm-1.3"));
    assert!(!keys.contains(&"temp.nvme-0.10"));
    assert!(!keys.contains(&"temp.nvme-1.11"));
    let fan = mapped
        .sensors
        .iter()
        .find(|s| s.key == "fan.lpc-it8689e-0.0")
        .unwrap();
    assert_eq!(fan.label, "CPU Fan");
    assert_eq!(fan.hardware, "Gigabyte B650 GAMING X AX");
    assert!(fan.fan);
    assert_eq!(value(&mapped.samples, "fan.lpc-it8689e-0.0"), Some(1430.0));
    // Every listed sensor has a sample.
    for sensor in &mapped.sensors {
        assert!(
            value(&mapped.samples, &sensor.key).is_some(),
            "{}",
            sensor.key
        );
    }
}

#[test]
fn test_map_missing_sensors() {
    assert_eq!(map(&[], TS, true), Default::default());
    // A CPU with only a load sensor: no power, temperature or clock keys.
    let readings = [reading("/amdcpu/0/load/0", "Load", "CPU Total", 10.0)];
    let mapped = map(&readings, TS, true);
    assert!(mapped.samples.is_empty());
    assert_eq!(mapped.cpu_name.as_deref(), Some("/amdcpu/0"));
}

#[test]
fn test_map_tctl_fallback_and_throttling() {
    // Tctl and Tdie differ: sensor 0 is Tctl, and 94 °C is within 2 °C of 95.
    let readings = [
        reading(
            "/amdcpu/0/temperature/0",
            "Temperature",
            "Core (Tctl)",
            94.0,
        ),
        reading(
            "/amdcpu/0/temperature/1",
            "Temperature",
            "Core (Tdie)",
            84.0,
        ),
    ];
    let mapped = map(&readings, TS, true);
    assert_eq!(value(&mapped.samples, "cpu.package.temp"), Some(94.0));
    assert_eq!(value(&mapped.samples, "cpu.throttling"), Some(1.0));
    // Intel: no known index, so the hottest CPU sensor.
    let readings = [
        reading(
            "/intelcpu/0/temperature/0",
            "Temperature",
            "CPU Core #1",
            50.0,
        ),
        reading(
            "/intelcpu/0/temperature/9",
            "Temperature",
            "CPU Package",
            55.0,
        ),
    ];
    let mapped = map(&readings, TS, true);
    assert_eq!(value(&mapped.samples, "cpu.package.temp"), Some(55.0));
}

#[test]
fn test_power_estimate() {
    assert_eq!(estimate(Some(40.0), Some(60.0), 40.0), Some(140.0));
    assert_eq!(estimate(Some(40.0), None, 40.0), Some(80.0));
    assert_eq!(estimate(None, Some(60.0), 40.0), None);

    let mut batch = vec![
        Sample::new("cpu.package.power", TS, 30.0),
        Sample::new("gpu.power", TS, 20.0),
    ];
    add_system(&mut batch, TS, None, 40.0);
    assert_eq!(value(&batch, "power.system"), Some(90.0));
    let mut batch = vec![Sample::new("gpu.power", TS, 20.0)];
    add_system(&mut batch, TS, None, 40.0);
    assert_eq!(value(&batch, "power.system"), None);
}

#[test]
fn test_kwh_skips_gaps() {
    // 100 W for an hour of 5-second rows is 0.1 kWh.
    let hour: Vec<(i64, f64)> = (0..720).map(|i| (i * 5, 100.0)).collect();
    assert!((kwh(&hour, 5.0) - 0.1).abs() < 1e-9);
    // The same rows with an 8-hour sleep in the middle: the gap adds nothing.
    let with_gap: Vec<(i64, f64)> = hour
        .iter()
        .map(|&(ts, w)| (if ts >= 1800 { ts + 8 * 3600 } else { ts }, w))
        .collect();
    assert!((kwh(&with_gap, 5.0) - 0.1).abs() < 1e-9);
    assert_eq!(kwh(&[], 5.0), 0.0);
}

#[test]
fn test_kwh_per_day() {
    // UTC-8: local midnight is 08:00 UTC.
    let offset = -8 * 3600;
    let rows = [
        (7 * 3600, 60.0),        // 23:00 local, day -1
        (8 * 3600, 120.0),       // 00:00 local, day 0
        (DAY + 7 * 3600, 600.0), // 23:00 local, day 0
    ];
    let days = kwh_per_day(&rows, 60.0, offset);
    assert_eq!(days.len(), 2);
    assert!((days[&-1] - 0.001).abs() < 1e-9);
    assert!((days[&0] - 0.012).abs() < 1e-9);
}

#[test]
fn test_cost() {
    assert_eq!(cost(2.0, 0.25), Some(0.5));
    assert_eq!(cost(2.0, 0.0), None);
}

#[test]
fn test_load_energy() {
    let mut conn = db::open(":memory:").unwrap();
    let offset = 0;
    let today = 20_000;
    let now = today * DAY + 3600;
    // Yesterday: 10 minutes at 600 W (0.1 kWh), rolled up into minutes. Today: one hour at 120 W in raw rows.
    let mut rows: Vec<Sample> = (0..120)
        .map(|i| Sample::new("power.system", (today - 1) * DAY + i * 5, 600.0))
        .collect();
    rows.extend((0..720).map(|i| Sample::new("power.system", today * DAY + i * 5, 120.0)));
    db::samples::insert(&mut conn, &mut MetricIds::default(), &rows).unwrap();
    maintenance::run(&mut conn, now).unwrap();

    let energy = load_energy(&mut conn, now, offset, today - 1).unwrap();
    assert!((energy.today_kwh - 0.12).abs() < 1e-9);
    assert!((energy.month_kwh - 0.22).abs() < 1e-9);
    assert_eq!(energy.days.len(), CHART_DAYS as usize);
    assert_eq!(energy.days.last().unwrap().0, today);
    let yesterday = energy.days[energy.days.len() - 2];
    assert_eq!(yesterday.0, today - 1);
    assert!((yesterday.1 - 0.1).abs() < 1e-9);
    assert_eq!(energy.days[0].1, 0.0);

    // The month started today: yesterday is in the chart but not the month.
    let energy = load_energy(&mut conn, now, offset, today).unwrap();
    assert!((energy.month_kwh - 0.12).abs() < 1e-9);
}

#[test]
fn test_thermal_rows_and_columns() {
    let sensor = |key: &str, hardware: &str, label: &str, fan: bool| SensorInfo {
        key: key.into(),
        hardware: hardware.into(),
        label: label.into(),
        fan,
    };
    let sensors = [
        sensor("fan.board.0", "Board", "CPU Fan", true),
        sensor("temp.board.0", "Board", "System", false),
        sensor("temp.cpu.2", "CPU", "Tctl", false),
        sensor("temp.nvme.0", "SSD", "Composite", false),
    ];
    let mut live = Live::default();
    for (ts, temp) in [(1, 50.0), (2, 70.0), (3, 60.0)] {
        live.push(vec![
            Sample::new("fan.board.0", ts, 1000.0),
            Sample::new("temp.board.0", ts, 30.0),
            Sample::new("temp.cpu.2", ts, temp),
            Sample::new("temp.nvme.0", ts, 40.0),
        ]);
    }
    let groups = thermals::rows(&sensors, &live);
    assert_eq!(groups.len(), 3);
    let labels: Vec<&str> = groups[0].iter().map(|r| r.label.as_str()).collect();
    // Header first, temperatures before fans.
    assert_eq!(labels, ["Board", "System", "CPU Fan"]);
    assert!(groups[0][0].header);
    let cpu = &groups[1][1];
    assert_eq!(
        (cpu.now, cpu.min, cpu.max),
        (Some(60.0), Some(50.0), Some(70.0))
    );

    let (left, right) = thermals::columns(groups);
    let labels = |rows: &[Row]| rows.iter().map(|r| r.label.clone()).collect::<Vec<_>>();
    assert_eq!(labels(&left), ["Board", "System", "CPU Fan"]);
    assert_eq!(labels(&right), ["CPU", "Tctl", "SSD", "Composite"]);
    assert_eq!(thermals::columns(Vec::new()), (Vec::new(), Vec::new()));
}

#[test]
fn test_format_sensor_units() {
    assert_eq!(format::celsius(61.4), "61 °C");
    assert_eq!(format::watts(59.3), "59 W");
    assert_eq!(format::clock(855.0), "855 MHz");
    assert_eq!(format::clock(5340.0), "5.34 GHz");
    assert_eq!(format::rpm(1430.0), "1430 RPM");
    assert_eq!(format::kwh(0.042), "0.042 kWh");
    assert_eq!(format::kwh(1.5), "1.50 kWh");
    assert_eq!(format::kwh(31.24), "31.2 kWh");
    assert_eq!(format::money(1.5, "EUR"), "1.50 EUR");
}

#[test]
fn test_energy_history_loads_on_first_refresh() {
    let mut history = EnergyHistory::new(Some(db::open(":memory:").unwrap()));
    assert_eq!(history.today_kwh(), None);
    history.refresh();
    assert_eq!(history.today_kwh(), Some(0.0));
}
