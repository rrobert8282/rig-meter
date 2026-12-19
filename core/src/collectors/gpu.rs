//! NVIDIA GPUs through NVML (`nvml.dll`, installed with the driver): exact power draw, no admin rights. Without an
//! NVIDIA GPU this source is simply absent and LHM reads the GPU instead.

use crate::sample::Sample;
use nvml_wrapper::Nvml;
use nvml_wrapper::bitmasks::device::ThrottleReasons;
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use std::path::{Path, PathBuf};

const MB: f64 = 1_048_576.0;

/// Why the clock is below what the GPU could reach. Being idle isn't a limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// Normal at full load.
    Power,
    Heat,
}

impl Limit {
    /// Heat wins when both apply: it's the one to act on.
    pub fn from_reasons(reasons: ThrottleReasons) -> Option<Self> {
        let heat = ThrottleReasons::SW_THERMAL_SLOWDOWN | ThrottleReasons::HW_THERMAL_SLOWDOWN;
        let power = ThrottleReasons::SW_POWER_CAP | ThrottleReasons::HW_POWER_BRAKE_SLOWDOWN;
        if reasons.intersects(heat) {
            Some(Self::Heat)
        } else if reasons.intersects(power) {
            Some(Self::Power)
        } else {
            None
        }
    }
}

/// The driver's own copy. By name alone, Windows looks first beside the `.exe`, and in a Downloads folder anyone's
/// `nvml.dll` could be waiting there.
fn library() -> Option<PathBuf> {
    let windows = std::env::var_os("SystemRoot")?;
    Some(Path::new(&windows).join(r"System32\nvml.dll"))
}

pub struct Gpu {
    nvml: Nvml,
    pub name: String,
}

impl Gpu {
    /// The first NVIDIA GPU, if the driver and one are present.
    pub fn new() -> Option<Self> {
        let nvml = Nvml::builder()
            .lib_path(library()?.as_os_str())
            .init()
            .ok()?;
        let name = nvml.device_by_index(0).ok()?.name().ok()?;
        Some(Self { nvml, name })
    }

    /// In watts.
    pub fn power_limit(&self) -> Option<f64> {
        let device = self.nvml.device_by_index(0).ok()?;
        device
            .enforced_power_limit()
            .ok()
            .map(|mw| f64::from(mw) / 1000.0)
    }

    pub fn limit(&self) -> Option<Limit> {
        let device = self.nvml.device_by_index(0).ok()?;
        Limit::from_reasons(device.current_throttle_reasons().ok()?)
    }

    /// A value the GPU doesn't report (fanless cards, some laptop GPUs) is left out.
    pub fn poll(&self, ts: i64, out: &mut Vec<Sample>) {
        // A device handle borrows the library, so it's looked up each time; NVML caches it.
        let Ok(device) = self.nvml.device_by_index(0) else {
            return;
        };
        let mut push = |key: &str, value: Option<f64>| {
            if let Some(value) = value {
                out.push(Sample::new(key, ts, value));
            }
        };
        push(
            "gpu.load",
            device.utilization_rates().ok().map(|u| f64::from(u.gpu)),
        );
        push(
            "gpu.temp",
            device
                .temperature(TemperatureSensor::Gpu)
                .ok()
                .map(f64::from),
        );
        push(
            "gpu.power",
            device.power_usage().ok().map(|mw| f64::from(mw) / 1000.0),
        );
        push(
            "gpu.clock",
            device.clock_info(Clock::Graphics).ok().map(f64::from),
        );
        push(
            "gpu.memory_clock",
            device.clock_info(Clock::Memory).ok().map(f64::from),
        );
        push("gpu.fan", device.fan_speed(0).ok().map(f64::from));
        if let Ok(memory) = device.memory_info() {
            push("gpu.vram.used", Some(memory.used as f64 / MB));
            push("gpu.vram.total", Some(memory.total as f64 / MB));
        }
    }
}
