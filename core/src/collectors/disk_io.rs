//! Throughput and active time per physical disk.

use super::pdh::Query;
use crate::sample::Sample;

const MB: f64 = 1_048_576.0;
const READ: usize = 0;
const WRITE: usize = 1;
const IDLE: usize = 2;

pub struct DiskIo(Query);

impl DiskIo {
    pub fn new() -> Option<Self> {
        Query::new(&[
            r"\PhysicalDisk(*)\Disk Read Bytes/sec",
            r"\PhysicalDisk(*)\Disk Write Bytes/sec",
            r"\PhysicalDisk(*)\% Idle Time",
        ])
        .map(Self)
    }

    pub fn poll(&mut self, ts: i64, out: &mut Vec<Sample>) {
        if !self.0.collect() {
            return;
        }
        for (index, name) in [(READ, "read"), (WRITE, "write"), (IDLE, "active")] {
            for (instance, value) in self.0.read(index) {
                // "_Total" sums every disk; "total" reads better in keys.
                let disk = if instance == "_Total" {
                    "total"
                } else {
                    instance.as_str()
                };
                let value = match index {
                    // "% Disk Time" can pass 100; 100 minus idle time can't.
                    IDLE => (100.0 - value).clamp(0.0, 100.0),
                    _ => value / MB,
                };
                out.push(Sample::new(format!("disk.{disk}.{name}"), ts, value));
            }
        }
    }
}
