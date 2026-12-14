//! CPU load, memory, network traffic, drive space and uptime, straight from Windows.

use super::adapters::{self, Adapter};
use crate::sample::Sample;
use crate::wide::wide;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::time::Instant;
use windows_sys::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SystemProcessorPerformanceInformation,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
};
use windows_sys::Win32::System::ProcessStatus::{
    ENUM_PAGE_FILE_INFORMATION, EnumPageFilesW, GetPerformanceInfo, PERFORMANCE_INFORMATION,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::WindowsProgramming::{
    DRIVE_FIXED, DRIVE_REMOVABLE, SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION as CoreTimes,
};
use windows_sys::core::BOOL;

const MB: f64 = 1_048_576.0;
const GB: f64 = 1_073_741_824.0;
const DRIVES_EVERY: i64 = 60;

pub struct SystemCollector {
    /// Times since start, per core, at the last poll.
    cores: Vec<CoreTimes>,
    /// Last (received, transmitted) byte counters per interface.
    counters: HashMap<String, (u64, u64)>,
    last_poll: Option<Instant>,
}

impl Default for SystemCollector {
    fn default() -> Self {
        Self {
            cores: core_times(),
            counters: HashMap::new(),
            last_poll: None,
        }
    }
}

impl SystemCollector {
    pub fn poll(&mut self, ts: i64, out: &mut Vec<Sample>) {
        let first = self.last_poll.is_none();
        self.cpu(ts, out);
        memory(ts, out);
        self.network(ts, out);
        if first || ts % DRIVES_EVERY == 0 {
            drives(ts, out);
            let uptime = unsafe { GetTickCount64() } / 1000;
            out.push(Sample::new("system.uptime", ts, uptime as f64));
        }
    }

    fn cpu(&mut self, ts: i64, out: &mut Vec<Sample>) {
        let now = core_times();
        let loads: Vec<f64> = self
            .cores
            .iter()
            .zip(&now)
            .map(|(before, now)| core_load(before, now))
            .collect();
        self.cores = now;
        if loads.is_empty() {
            return;
        }
        let total = loads.iter().sum::<f64>() / loads.len() as f64;
        out.push(Sample::new("cpu.total.load", ts, total));
        for (i, load) in loads.into_iter().enumerate() {
            out.push(Sample::new(format!("cpu.core{i}.load"), ts, load));
        }
    }

    fn network(&mut self, ts: i64, out: &mut Vec<Sample>) {
        let seconds = self.last_poll.map(|at| at.elapsed().as_secs_f64());
        self.last_poll = Some(Instant::now());
        for Adapter {
            name,
            received,
            sent,
        } in adapters::read()
        {
            // Adapters that never moved a byte (virtual ones, mostly) would only add noise.
            if (received, sent) == (0, 0) {
                continue;
            }
            let previous = self.counters.insert(name.clone(), (received, sent));
            if let (Some(previous), Some(seconds)) = (previous, seconds) {
                let down = mbit_per_s(counter_delta(previous.0, received), seconds);
                let up = mbit_per_s(counter_delta(previous.1, sent), seconds);
                out.push(Sample::new(format!("net.{name}.down"), ts, down));
                out.push(Sample::new(format!("net.{name}.up"), ts, up));
            }
        }
    }
}

fn core_times() -> Vec<CoreTimes> {
    let count = std::thread::available_parallelism().map_or(1, usize::from);
    let mut cores = vec![CoreTimes::default(); count];
    let size = size_of_val(cores.as_slice()) as u32;
    let mut written = 0;
    let status = unsafe {
        NtQuerySystemInformation(
            SystemProcessorPerformanceInformation,
            cores.as_mut_ptr().cast(),
            size,
            &mut written,
        )
    };
    if status != 0 {
        return Vec::new();
    }
    cores.truncate(written as usize / size_of::<CoreTimes>());
    cores
}

/// The share of the time between two reads that a core was busy, in percent.
pub fn core_load(before: &CoreTimes, now: &CoreTimes) -> f64 {
    let idle = now.IdleTime - before.IdleTime;
    // Windows counts idle time as kernel time too.
    let total = now.KernelTime - before.KernelTime + now.UserTime - before.UserTime;
    if total <= 0 {
        return 0.0;
    }
    ((total - idle) as f64 / total as f64 * 100.0).clamp(0.0, 100.0)
}

fn memory(ts: i64, out: &mut Vec<Sample>) {
    let mut info = PERFORMANCE_INFORMATION {
        cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    if unsafe { GetPerformanceInfo(&mut info, info.cb) } == 0 {
        return;
    }
    let mut push = |key: &str, pages: usize| {
        let bytes = pages as f64 * info.PageSize as f64;
        out.push(Sample::new(key, ts, bytes / MB));
    };
    push("memory.total", info.PhysicalTotal);
    push("memory.used", info.PhysicalTotal - info.PhysicalAvailable);
    push("memory.available", info.PhysicalAvailable);
    push("memory.swap.used", page_files_used());
    push("memory.committed", info.CommitTotal);
    push("memory.commit_limit", info.CommitLimit);
}

/// In pages, over all page files.
fn page_files_used() -> usize {
    unsafe extern "system" fn add(
        used: *mut c_void,
        file: *mut ENUM_PAGE_FILE_INFORMATION,
        _path: *const u16,
    ) -> BOOL {
        unsafe { *used.cast::<usize>() += (*file).TotalInUse };
        1
    }
    let mut used = 0usize;
    unsafe { EnumPageFilesW(Some(add), (&raw mut used).cast()) };
    used
}

fn drives(ts: i64, out: &mut Vec<Sample>) {
    // One bit per letter.
    let present = unsafe { GetLogicalDrives() };
    for letter in (0..26u8).filter(|bit| present & (1 << bit) != 0) {
        let name = format!("{}:", char::from(b'A' + letter));
        let root = wide(&format!("{name}\\"));
        // Network drives can take seconds to answer, and their space isn't this computer's.
        let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
        if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
            continue;
        }
        let (mut free, mut total) = (0u64, 0u64);
        unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, null_mut()) };
        // An empty card reader, or a locked drive.
        if total == 0 {
            continue;
        }
        let used_pct = (total - free.min(total)) as f64 / total as f64 * 100.0;
        let mut push = |measure: &str, value: f64| {
            out.push(Sample::new(format!("drive.{name}.{measure}"), ts, value));
        };
        push("free_gb", free as f64 / GB);
        push("total_gb", total as f64 / GB);
        push("used_pct", used_pct);
    }
}

/// Bytes moved between two readings of a counter that only grows. A counter that went down was reset (reboot,
/// adapter restart): count nothing rather than a huge spike.
pub fn counter_delta(previous: u64, current: u64) -> u64 {
    current.saturating_sub(previous)
}

/// Hyper-V and WSL adapters (`vEthernet (WSL)`) and loopback carry traffic that a physical adapter also counts;
/// totals leave them out.
pub fn is_virtual_interface(name: &str) -> bool {
    name.starts_with("vEthernet") || name.contains("Loopback")
}

pub fn mbit_per_s(bytes: u64, seconds: f64) -> f64 {
    if seconds <= 0.0 {
        return 0.0;
    }
    bytes as f64 * 8.0 / seconds / 1_000_000.0
}
