//! LibreHardwareMonitor's web server: CPU clock, temperature and power, every temperature sensor and fan, and the GPU
//! when NVML isn't available.
//!
//! Sensors are matched by `SensorId` (`/amdcpu/0/power/0`), not by their text: names repeat and differ between
//! vendors. The exception is a GPU's memory sensors, whose indices differ between NVIDIA and AMD while their names
//! don't.

use crate::sample::Sample;
use serde::Deserialize;
use std::time::Duration;

/// AMD has no throttle sensor: Tctl this close to the 95 °C limit means the CPU is holding its clocks back.
pub const THROTTLE_LIMIT_C: f64 = 95.0;
pub const THROTTLE_MARGIN_C: f64 = 2.0;
/// A GPU with less memory than this is integrated, and its power is already inside the CPU package's.
const INTEGRATED_GPU_MB: f64 = 4096.0;
/// LHM answers from localhost in a few milliseconds; a slow answer means something's wrong, not busy.
const TIMEOUT: Duration = Duration::from_millis(500);
/// After a failed request, wait this long before trying again so a missing server costs nothing.
const RETRY_SECONDS: i64 = 10;

/// One node of LHM's `data.json` tree. Leaves carry `SensorId`, `Type` and `Value`.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Node {
    pub text: String,
    pub value: String,
    pub hardware_id: Option<String>,
    pub sensor_id: Option<String>,
    #[serde(rename = "Type")]
    pub kind: Option<String>,
    pub children: Vec<Node>,
}

/// A sensor with a number.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The top-level hardware's name, e.g. the motherboard's for its sensor chip.
    pub hardware: String,
    /// `/amdcpu/0` for `/amdcpu/0/temperature/2`.
    pub hardware_id: String,
    pub sensor_id: String,
    pub kind: String,
    pub label: String,
    pub value: f64,
}

/// A temperature or fan sensor as the Thermals page lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct SensorInfo {
    pub key: String,
    pub hardware: String,
    pub label: String,
    pub fan: bool,
}

/// An NVMe drive's own report of its state, with the limits its maker set.
#[derive(Debug, Clone, PartialEq)]
pub struct DriveHealth {
    pub name: String,
    pub temp: Option<f64>,
    pub temp_limit: Option<f64>,
    /// 100 when new.
    pub life_pct: Option<f64>,
    /// Blocks left to replace failed ones.
    pub spare_pct: Option<f64>,
    pub spare_limit: Option<f64>,
    pub written_gb: Option<f64>,
}

/// What one `data.json` gives.
#[derive(Debug, Default, PartialEq)]
pub struct Mapped {
    pub samples: Vec<Sample>,
    pub sensors: Vec<SensorInfo>,
    pub drives: Vec<DriveHealth>,
    pub cpu_name: Option<String>,
    pub gpu_name: Option<String>,
}

pub struct Lhm {
    url: String,
    agent: ureq::Agent,
    retry_at: i64,
}

impl Lhm {
    pub fn new(url: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .build();
        Self {
            url: url.to_owned(),
            agent: ureq::Agent::new_with_config(config),
            retry_at: 0,
        }
    }

    /// `Ok(None)` while waiting to retry after an error.
    pub fn poll(&mut self, ts: i64, include_gpu: bool) -> Result<Option<Mapped>, String> {
        if ts < self.retry_at {
            return Ok(None);
        }
        self.fetch()
            .map(|root| Some(map(&flatten(&root), ts, include_gpu)))
            .inspect_err(|_| self.retry_at = ts + RETRY_SECONDS)
    }

    fn fetch(&self) -> Result<Node, String> {
        let mut response = self
            .agent
            .get(&self.url)
            .call()
            .map_err(|err| err.to_string())?;
        let text = response
            .body_mut()
            .read_to_string()
            .map_err(|err| err.to_string())?;
        serde_json::from_str(&text).map_err(|err| format!("unexpected data.json: {err}"))
    }
}

/// Every sensor with a numeric value, in tree order.
pub fn flatten(root: &Node) -> Vec<Reading> {
    let mut out = Vec::new();
    walk(root, None, &mut out);
    out
}

fn walk(node: &Node, hardware: Option<&str>, out: &mut Vec<Reading>) {
    let hardware = hardware.or(node.hardware_id.as_ref().map(|_| node.text.as_str()));
    if let (Some(sensor_id), Some(kind)) = (&node.sensor_id, &node.kind)
        && let (Some(value), Some((hardware_id, _))) =
            (parse_value(&node.value), split_id(sensor_id))
    {
        out.push(Reading {
            hardware: hardware.unwrap_or(hardware_id).to_owned(),
            hardware_id: hardware_id.to_owned(),
            sensor_id: sensor_id.clone(),
            kind: kind.clone(),
            label: node.text.clone(),
            value,
        });
    }
    for child in &node.children {
        walk(child, hardware, out);
    }
}

/// The number at the front of a formatted value: `"41.2 W"` → 41.2. Locales with a decimal comma (`"41,2 W"`)
/// work too. `"-"` (a fan control in automatic mode) has no number.
pub fn parse_value(text: &str) -> Option<f64> {
    let number: String = text
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-'))
        .map(|c| if c == ',' { '.' } else { c })
        .collect();
    number.parse().ok()
}

/// `/amdcpu/0/temperature/2` → (`/amdcpu/0`, 2).
fn split_id(sensor_id: &str) -> Option<(&str, u32)> {
    let (rest, index) = sensor_id.rsplit_once('/')?;
    let (hardware_id, _kind) = rest.rsplit_once('/')?;
    Some((hardware_id, index.parse().ok()?))
}

fn index_of(reading: &Reading) -> u32 {
    split_id(&reading.sensor_id).map_or(0, |(_, index)| index)
}

/// `/memory/dimm/1` → `memory-dimm-1`, for metric keys.
fn slug(hardware_id: &str) -> String {
    hardware_id.trim_start_matches('/').replace('/', "-")
}

/// Turns readings into metric samples. With `include_gpu` false (NVML reads the GPU), no `gpu.*` keys come from here.
pub fn map(readings: &[Reading], ts: i64, include_gpu: bool) -> Mapped {
    let mut mapped = Mapped::default();
    cpu(readings, ts, &mut mapped);
    if include_gpu {
        gpu(readings, ts, &mut mapped);
    }
    thermals(readings, ts, &mut mapped);
    mapped.drives = drives(readings);
    mapped
}

fn cpu(readings: &[Reading], ts: i64, mapped: &mut Mapped) {
    let Some(cpu) = readings
        .iter()
        .find(|r| r.hardware_id.starts_with("/amdcpu/") || r.hardware_id.starts_with("/intelcpu/"))
    else {
        return;
    };
    let id = cpu.hardware_id.as_str();
    mapped.cpu_name = Some(cpu.hardware.clone());
    let sensor = |path: &str| {
        readings
            .iter()
            .find(|r| r.sensor_id == format!("{id}/{path}"))
    };
    let of_kind = |kind: &'static str| {
        readings
            .iter()
            .filter(move |r| r.hardware_id == id && r.kind == kind)
    };
    let mut push = |key: &str, value: f64| mapped.samples.push(Sample::new(key, ts, value));

    // Package power is sensor 0 on both AMD ("Package") and Intel ("CPU Package").
    if let Some(power) = sensor("power/0") {
        push("cpu.package.power", power.value);
    }
    // AMD: 2 is "Core (Tctl/Tdie)"; 0 is Tctl when Tctl and Tdie differ. Intel's package sensor has no fixed
    // index, so there (and on AMD without either) the hottest CPU sensor.
    let amd = id
        .starts_with("/amdcpu/")
        .then(|| sensor("temperature/2").or_else(|| sensor("temperature/0")))
        .flatten();
    let temp = amd
        .map(|r| r.value)
        .or_else(|| of_kind("Temperature").map(|r| r.value).reduce(f64::max));
    if let Some(temp) = temp {
        push("cpu.package.temp", temp);
        let throttling = temp >= THROTTLE_LIMIT_C - THROTTLE_MARGIN_C;
        push("cpu.throttling", f64::from(u8::from(throttling)));
    }
    // Clock 0 is the bus; of the rest, the fastest core is what Task Manager calls the speed.
    if let Some(clock) = of_kind("Clock")
        .filter(|r| index_of(r) > 0)
        .map(|r| r.value)
        .reduce(f64::max)
    {
        push("cpu.clock", clock);
    }
}

fn gpu(readings: &[Reading], ts: i64, mapped: &mut Mapped) {
    let Some(gpu) = ["/gpu-nvidia/", "/gpu-amd/", "/gpu-intel"]
        .iter()
        .find_map(|prefix| readings.iter().find(|r| r.hardware_id.starts_with(prefix)))
    else {
        return;
    };
    let id = gpu.hardware_id.as_str();
    mapped.gpu_name = Some(gpu.hardware.clone());
    let sensor = |path: &str| {
        readings
            .iter()
            .find(|r| r.sensor_id == format!("{id}/{path}"))
            .map(|r| r.value)
    };
    let memory = |label: &str| {
        readings
            .iter()
            .find(|r| r.hardware_id == id && r.kind == "SmallData" && r.label == label)
            .map(|r| r.value)
    };
    let fan = readings
        .iter()
        .filter(|r| r.hardware_id == id && r.kind == "Control")
        .min_by_key(|r| index_of(r))
        .map(|r| r.value);
    let vram_total = memory("GPU Memory Total");
    let integrated = vram_total.is_some_and(|mb| mb < INTEGRATED_GPU_MB);

    let values = [
        ("gpu.load", sensor("load/0")),
        ("gpu.temp", sensor("temperature/0")),
        ("gpu.power", sensor("power/0").filter(|_| !integrated)),
        ("gpu.clock", sensor("clock/0")),
        ("gpu.fan", fan),
        ("gpu.vram.used", memory("GPU Memory Used")),
        ("gpu.vram.total", vram_total),
    ];
    for (key, value) in values {
        if let Some(value) = value {
            mapped.samples.push(Sample::new(key, ts, value));
        }
    }
}

fn drives(readings: &[Reading]) -> Vec<DriveHealth> {
    let mut ids: Vec<&str> = readings
        .iter()
        .map(|r| r.hardware_id.as_str())
        .filter(|id| id.starts_with("/nvme/"))
        .collect();
    ids.sort();
    ids.dedup();
    ids.into_iter()
        .map(|id| drive_health(readings, id))
        .collect()
}

fn drive_health(readings: &[Reading], id: &str) -> DriveHealth {
    let sensor = |path: &str| {
        readings
            .iter()
            .find(|r| r.sensor_id == format!("{id}/{path}"))
            .map(|r| r.value)
    };
    let name = readings
        .iter()
        .find(|r| r.hardware_id == id)
        .map(|r| r.hardware.clone());
    DriveHealth {
        name: name.unwrap_or_default(),
        temp: sensor("temperature/0"),
        temp_limit: sensor("temperature/10"),
        life_pct: sensor("level/20"),
        spare_pct: sensor("level/100"),
        spare_limit: sensor("level/101"),
        written_gb: sensor("data/22"),
    }
}

fn thermals(readings: &[Reading], ts: i64, mapped: &mut Mapped) {
    for reading in readings {
        let fan = match reading.kind.as_str() {
            "Fan" => true,
            "Temperature" if !is_limit(reading) => false,
            _ => continue,
        };
        let prefix = if fan { "fan" } else { "temp" };
        let key = format!(
            "{prefix}.{}.{}",
            slug(&reading.hardware_id),
            index_of(reading)
        );
        mapped.samples.push(Sample::new(&key, ts, reading.value));
        mapped.sensors.push(SensorInfo {
            key,
            hardware: reading.hardware.clone(),
            label: reading.label.clone(),
            fan,
        });
    }
}

/// Some "temperatures" are fixed limits, not readings: a DIMM sensor's resolution and thresholds (everything after
/// sensor 0), an NVMe drive's warning and critical temperatures (10 and up).
fn is_limit(reading: &Reading) -> bool {
    let index = index_of(reading);
    (reading.hardware_id.starts_with("/memory/dimm/") && index > 0)
        || (reading.hardware_id.starts_with("/nvme/") && index >= 10)
}
