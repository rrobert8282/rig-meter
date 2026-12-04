//! CPU, memory, drives and network through `sysinfo`, plus Windows' commit charge.

use crate::sample::Sample;
use std::collections::HashMap;
use std::ffi::OsString;
use std::time::Instant;
use sysinfo::{CpuRefreshKind, Disks, MemoryRefreshKind, Networks, RefreshKind, System};
use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};

const MB: f64 = 1_048_576.0;
const GB: f64 = 1_073_741_824.0;
const DRIVES_EVERY: i64 = 60;

pub struct SystemCollector {
    system: System,
    disks: Disks,
    networks: Networks,
    /// Last (received, transmitted) byte counters per interface.
    counters: HashMap<OsString, (u64, u64)>,
    last_poll: Option<Instant>,
}

impl SystemCollector {
    pub fn new() -> Result<Self, sysinfo::Error> {
        let refresh = RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing().with_usage())
            .with_memory(MemoryRefreshKind::everything());
        Ok(Self {
            system: System::new_with_specifics(refresh)?,
            disks: Disks::new_with_refreshed_list()?,
            networks: Networks::new_with_refreshed_list()?,
            counters: HashMap::new(),
            last_poll: None,
        })
    }

    pub fn poll(&mut self, ts: i64, out: &mut Vec<Sample>) {
        let first = self.last_poll.is_none();
        self.cpu(ts, out);
        self.memory(ts, out);
        self.network(ts, out);
        if first || ts % DRIVES_EVERY == 0 {
            self.drives(ts, out);
            if let Ok(uptime) = System::uptime() {
                out.push(Sample::new("system.uptime", ts, uptime as f64));
            }
        }
    }

    fn cpu(&mut self, ts: i64, out: &mut Vec<Sample>) {
        self.system.refresh_cpu_usage();
        out.push(Sample::new(
            "cpu.total.load",
            ts,
            self.system.global_cpu_usage().into(),
        ));
        for (i, cpu) in self.system.cpus().iter().enumerate() {
            out.push(Sample::new(
                format!("cpu.core{i}.load"),
                ts,
                cpu.usage().into(),
            ));
        }
    }

    fn memory(&mut self, ts: i64, out: &mut Vec<Sample>) {
        self.system.refresh_memory();
        out.push(Sample::new(
            "memory.total",
            ts,
            self.system.total_memory() as f64 / MB,
        ));
        out.push(Sample::new(
            "memory.used",
            ts,
            self.system.used_memory() as f64 / MB,
        ));
        out.push(Sample::new(
            "memory.available",
            ts,
            self.system.available_memory() as f64 / MB,
        ));
        out.push(Sample::new(
            "memory.swap.used",
            ts,
            self.system.used_swap() as f64 / MB,
        ));
        if let Some((committed, limit)) = commit_charge() {
            out.push(Sample::new("memory.committed", ts, committed / MB));
            out.push(Sample::new("memory.commit_limit", ts, limit / MB));
        }
    }

    fn network(&mut self, ts: i64, out: &mut Vec<Sample>) {
        self.networks.refresh(true);
        let seconds = self.last_poll.map(|at| at.elapsed().as_secs_f64());
        self.last_poll = Some(Instant::now());
        for (name, data) in self.networks.iter() {
            let current = (data.total_received(), data.total_transmitted());
            let previous = self.counters.insert(name.clone(), current);
            // Adapters that never moved a byte (virtual ones, mostly) would only add noise.
            if current == (0, 0) {
                continue;
            }
            if let (Some(previous), Some(seconds)) = (previous, seconds) {
                let down = mbit_per_s(counter_delta(previous.0, current.0), seconds);
                let up = mbit_per_s(counter_delta(previous.1, current.1), seconds);
                let name = name.to_string_lossy();
                out.push(Sample::new(format!("net.{name}.down"), ts, down));
                out.push(Sample::new(format!("net.{name}.up"), ts, up));
            }
        }
    }

    fn drives(&mut self, ts: i64, out: &mut Vec<Sample>) {
        self.disks.refresh(true);
        for disk in self.disks.iter() {
            let total = disk.total_space();
            if total == 0 {
                continue;
            }
            let mount = disk.mount_point().to_string_lossy();
            let name = mount.trim_end_matches('\\');
            let free = disk.available_space();
            out.push(Sample::new(
                format!("drive.{name}.free_gb"),
                ts,
                free as f64 / GB,
            ));
            out.push(Sample::new(
                format!("drive.{name}.total_gb"),
                ts,
                total as f64 / GB,
            ));
            let used_pct = (total - free.min(total)) as f64 / total as f64 * 100.0;
            out.push(Sample::new(format!("drive.{name}.used_pct"), ts, used_pct));
        }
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

/// Committed memory and its limit (RAM + page file), in bytes.
fn commit_charge() -> Option<(f64, f64)> {
    let mut info = PERFORMANCE_INFORMATION {
        cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    if unsafe { GetPerformanceInfo(&mut info, info.cb) } == 0 {
        return None;
    }
    let page = info.PageSize as f64;
    Some((
        info.CommitTotal as f64 * page,
        info.CommitLimit as f64 * page,
    ))
}
