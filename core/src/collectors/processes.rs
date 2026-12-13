//! Processes from performance counters: the count, WSL's memory, and CPU and memory per process name. Every
//! 5 seconds: walking all processes is the most expensive read the collector does.

use super::pdh::Query;
use crate::db::models::ProcessRow;
use crate::sample::Sample;
use std::collections::HashMap;

const MB: f64 = 1_048_576.0;
const WORKING_SET: usize = 0;
const PROCESSOR_TIME: usize = 1;
const PROCESS_COUNT: usize = 2;
/// How many processes each top list holds.
pub const TOP: usize = 10;

pub struct Processes {
    query: Query,
    cores: f64,
}

impl Processes {
    pub fn new() -> Option<Self> {
        let query = Query::new(&[
            r"\Process(*)\Working Set - Private",
            r"\Process(*)\% Processor Time",
            r"\System\Processes",
        ])?;
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Some(Self {
            query,
            cores: cores as f64,
        })
    }

    /// Adds the count and WSL's memory to `out`; returns every process name's usage.
    pub fn poll(&mut self, ts: i64, out: &mut Vec<Sample>) -> Vec<ProcessRow> {
        if !self.query.collect() {
            return Vec::new();
        }
        let memory = self.query.read(WORKING_SET);
        let wsl_bytes: f64 = memory
            .iter()
            .filter(|(name, _)| is_wsl(name))
            .map(|(_, bytes)| bytes)
            .sum();
        out.push(Sample::new("memory.wsl", ts, wsl_bytes / MB));
        if let Some((_, count)) = self.query.read(PROCESS_COUNT).first() {
            out.push(Sample::new("system.processes", ts, *count));
        }
        group(ts, &self.query.read(PROCESSOR_TIME), &memory, self.cores)
    }
}

/// WSL 2's virtual machine runs as `VmmemWSL`; older builds call it `vmmem`.
pub fn is_wsl(process: &str) -> bool {
    process.to_ascii_lowercase().starts_with("vmmem")
}

/// Per-instance counters (`chrome`, `chrome#1`, …) summed per name. CPU time is per core, so it's divided by
/// `cores` to be a share of the whole machine. `_Total` and `Idle` aren't processes.
pub fn group(
    ts: i64,
    cpu: &[(String, f64)],
    memory_bytes: &[(String, f64)],
    cores: f64,
) -> Vec<ProcessRow> {
    let mut rows: HashMap<String, ProcessRow> = HashMap::new();
    let mut add = |instance: &str, cpu_pct: f64, mem_mb: f64, count: i32| {
        let name = instance.split_once('#').map_or(instance, |(name, _)| name);
        if name == "_Total" || name == "Idle" {
            return;
        }
        let row = rows.entry(name.to_owned()).or_insert_with(|| ProcessRow {
            ts,
            name: name.to_owned(),
            count: 0,
            cpu_pct: 0.0,
            mem_mb: 0.0,
        });
        row.count += count;
        row.cpu_pct += cpu_pct;
        row.mem_mb += mem_mb;
    };
    for (instance, pct) in cpu {
        add(instance, pct / cores, 0.0, 1);
    }
    for (instance, bytes) in memory_bytes {
        add(instance, 0.0, bytes / MB, 0);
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
