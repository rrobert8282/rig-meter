//! Processes: the count, WSL's memory, and CPU and memory per process name. Every 5 seconds: walking all processes
//! is the most expensive read the collector does.

use super::process_list::{Process, ProcessList};
use crate::db::models::ProcessRow;
use crate::sample::Sample;
use std::collections::HashMap;
use std::time::Instant;

const MB: f64 = 1_048_576.0;
/// CPU times are in units of 100 ns.
const TICKS_PER_SECOND: f64 = 1e7;
/// Windows lists the time no process used as process 0.
const IDLE_PID: usize = 0;
/// How many processes each top list holds.
pub const TOP: usize = 10;

pub struct Processes {
    list: ProcessList,
    cores: f64,
    /// CPU time per process id at the last read.
    previous: HashMap<usize, i64>,
    read_at: Instant,
}

impl Processes {
    pub fn new() -> Option<Self> {
        let mut list = ProcessList::default();
        let processes = list.read();
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        (!processes.is_empty()).then(|| Self {
            list,
            cores: cores as f64,
            previous: cpu_times(&processes),
            read_at: Instant::now(),
        })
    }

    /// Adds the count and WSL's memory to `out`; returns every process name's usage.
    pub fn poll(&mut self, ts: i64, out: &mut Vec<Sample>) -> Vec<ProcessRow> {
        let processes = self.list.read();
        if processes.is_empty() {
            return Vec::new();
        }
        let available = self.read_at.elapsed().as_secs_f64() * TICKS_PER_SECOND * self.cores;
        self.read_at = Instant::now();

        let wsl_bytes: i64 = processes
            .iter()
            .filter(|process| is_wsl(&process.name))
            .map(|process| process.private_bytes)
            .sum();
        out.push(Sample::new("memory.wsl", ts, wsl_bytes as f64 / MB));
        out.push(Sample::new("system.processes", ts, processes.len() as f64));

        let rows = group(ts, &processes, &self.previous, available);
        self.previous = cpu_times(&processes);
        rows
    }
}

fn cpu_times(processes: &[Process]) -> HashMap<usize, i64> {
    processes
        .iter()
        .map(|process| (process.pid, process.cpu_time))
        .collect()
}

/// WSL 2's virtual machine runs as `VmmemWSL`; older builds call it `vmmem`.
pub fn is_wsl(process: &str) -> bool {
    process.to_ascii_lowercase().starts_with("vmmem")
}

/// Processes summed per name. `previous` has the CPU times of the last read, and `available` is the CPU time all
/// cores had since. A process that started in between counts from the next read.
pub fn group(
    ts: i64,
    processes: &[Process],
    previous: &HashMap<usize, i64>,
    available: f64,
) -> Vec<ProcessRow> {
    let mut rows: HashMap<&str, ProcessRow> = HashMap::new();
    for process in processes.iter().filter(|process| process.pid != IDLE_PID) {
        let row = rows.entry(&process.name).or_insert_with(|| ProcessRow {
            ts,
            name: process.name.clone(),
            count: 0,
            cpu_pct: 0.0,
            mem_mb: 0.0,
        });
        // Windows reuses ids, so a new process can have less time than the one before it.
        let used = previous
            .get(&process.pid)
            .map_or(0, |before| (process.cpu_time - before).max(0));
        row.count += 1;
        row.cpu_pct += used as f64 / available * 100.0;
        row.mem_mb += process.private_bytes as f64 / MB;
    }
    rows.into_values().collect()
}

/// The `n` busiest by CPU and the `n` largest by memory, each once, busiest first.
pub fn top(mut rows: Vec<ProcessRow>, n: usize) -> Vec<ProcessRow> {
    rows.sort_by(|a, b| b.mem_mb.total_cmp(&a.mem_mb));
    let largest: Vec<String> = rows.iter().take(n).map(|row| row.name.clone()).collect();
    rows.sort_by(|a, b| b.cpu_pct.total_cmp(&a.cpu_pct));
    let mut kept = 0;
    rows.retain(|row| {
        let busiest = kept < n;
        kept += 1;
        busiest || largest.contains(&row.name)
    });
    rows
}

/// "chrome (×12)" for a name with several instances.
pub fn process_label(row: &ProcessRow) -> String {
    if row.count > 1 {
        format!("{} (×{})", row.name, row.count)
    } else {
        row.name.clone()
    }
}

/// `n` rows, largest `key` first.
pub fn largest(rows: &[ProcessRow], n: usize, key: fn(&ProcessRow) -> f64) -> Vec<ProcessRow> {
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| key(b).total_cmp(&key(a)));
    rows.truncate(n);
    rows
}
