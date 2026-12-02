//! Process count and WSL's memory, from performance counters. Every 5 seconds: walking all processes is the most
//! expensive read the collector does.

use super::pdh::Query;
use crate::sample::Sample;

const MB: f64 = 1_048_576.0;
const WORKING_SET: usize = 0;
const PROCESS_COUNT: usize = 1;

pub struct Processes(Query);

impl Processes {
    pub fn new() -> Option<Self> {
        Query::new(&[r"\Process(*)\Working Set - Private", r"\System\Processes"]).map(Self)
    }

    pub fn poll(&mut self, ts: i64, out: &mut Vec<Sample>) {
        if !self.0.collect() {
            return;
        }
        let wsl_bytes: f64 = self
            .0
            .read(WORKING_SET)
            .iter()
            .filter(|(name, _)| is_wsl(name))
            .map(|(_, bytes)| bytes)
            .sum();
        out.push(Sample::new("memory.wsl", ts, wsl_bytes / MB));
        if let Some((_, count)) = self.0.read(PROCESS_COUNT).first() {
            out.push(Sample::new("system.processes", ts, *count));
        }
    }
}

/// WSL 2's virtual machine runs as `VmmemWSL`; older builds call it `vmmem`.
pub fn is_wsl(process: &str) -> bool {
    process.to_ascii_lowercase().starts_with("vmmem")
}
