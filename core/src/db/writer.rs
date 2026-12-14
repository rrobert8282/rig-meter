//! The writer thread owns the only write connection. It averages incoming 1-second samples into one-minute
//! rows, inserts each finished minute in one transaction, and runs maintenance once an hour.

use super::models::{Event, ProcessRow, SpeedTest, UsageRecord};
use super::{events, maintenance, network, processes, samples, usage};
use crate::gpu_energy::GpuPower;
use crate::sample::{Sample, unix_now};
use diesel::SqliteConnection;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Stored rows are averages over this many seconds.
pub const BUCKET_SECONDS: i64 = 60;
const MAINTENANCE_SECONDS: i64 = 3600;

pub enum Message {
    Samples(Vec<Sample>),
    /// New usage records and the log offsets they were read up to.
    Usage {
        records: Vec<UsageRecord>,
        failed_calls: Vec<String>,
        offsets: Vec<(String, i64)>,
    },
    SpeedTest(SpeedTest),
    /// One snapshot of the top processes.
    Processes(Vec<ProcessRow>),
    /// Events, and how far their log was read when they come from one.
    Events {
        events: Vec<Event>,
        offsets: Vec<(String, i64)>,
    },
    /// Save what's pending and exit, even if other threads still hold a sender.
    Stop,
}

/// Averages samples into fixed buckets, stamped with the bucket's start.
#[derive(Default)]
pub struct Averager {
    bucket: i64,
    sums: HashMap<String, (f64, u32)>,
}

impl Averager {
    /// Adds a sample; returns the previous bucket's averages when the sample starts a new bucket.
    /// A late sample (from another thread, stamped just before the bucket changed) joins the current bucket:
    /// reopening a finished one would replace its stored average with a partial one.
    pub fn add(&mut self, sample: Sample) -> Vec<Sample> {
        let bucket = (sample.ts - sample.ts.rem_euclid(BUCKET_SECONDS)).max(self.bucket);
        let finished = if bucket != self.bucket {
            self.take()
        } else {
            Vec::new()
        };
        self.bucket = bucket;
        let (sum, count) = self.sums.entry(sample.key).or_insert((0.0, 0));
        *sum += sample.value;
        *count += 1;
        finished
    }

    /// The current bucket's averages, leaving the averager empty.
    pub fn take(&mut self) -> Vec<Sample> {
        let ts = self.bucket;
        self.sums
            .drain()
            .map(|(key, (sum, count))| Sample {
                key,
                ts,
                value: sum / f64::from(count),
            })
            .collect()
    }
}

pub fn spawn(conn: SqliteConnection, messages: Receiver<Message>) -> JoinHandle<()> {
    thread::Builder::new()
        .name("writer".into())
        .spawn(move || run(conn, messages))
        .expect("failed to start the writer thread")
}

fn run(mut conn: SqliteConnection, messages: Receiver<Message>) {
    let mut ids = samples::MetricIds::default();
    let mut averager = Averager::default();
    let mut gpu_power = GpuPower::default();
    let mut pending = Vec::new();
    let mut last_maintenance = 0;

    loop {
        let disconnected = match messages.recv_timeout(Duration::from_secs(1)) {
            Ok(Message::Samples(batch)) => {
                for sample in batch {
                    if sample.key == "gpu.power" {
                        gpu_power.add(sample.ts, sample.value);
                    }
                    if samples::is_stored(&sample.key) {
                        pending.extend(averager.add(sample));
                    }
                }
                false
            }
            Ok(Message::Usage {
                records,
                failed_calls,
                offsets,
            }) => {
                let stored = usage::store(&mut conn, &records, &failed_calls, &offsets)
                    .and_then(|()| usage::store_energy(&mut conn, &records, &gpu_power));
                if let Err(err) = stored {
                    eprintln!("writing usage failed: {err}");
                }
                false
            }
            Ok(Message::SpeedTest(test)) => {
                if let Err(err) = network::insert_speed_test(&mut conn, &test) {
                    eprintln!("writing a speed test failed: {err}");
                }
                false
            }
            Ok(Message::Processes(rows)) => {
                if let Err(err) = processes::insert(&mut conn, &rows) {
                    eprintln!("writing processes failed: {err}");
                }
                false
            }
            Ok(Message::Events { events, offsets }) => {
                if let Err(err) = events::store(&mut conn, &events, &offsets) {
                    eprintln!("writing events failed: {err}");
                }
                false
            }
            Err(RecvTimeoutError::Timeout) => false,
            Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => {
                pending.extend(averager.take());
                true
            }
        };

        if !pending.is_empty() {
            if let Err(err) = samples::insert(&mut conn, &mut ids, &pending) {
                eprintln!("writing samples failed: {err}");
            }
            pending.clear();
        }

        let now = unix_now();
        if disconnected || now - last_maintenance >= MAINTENANCE_SECONDS {
            if let Err(err) = maintenance::run(&mut conn, now) {
                eprintln!("database maintenance failed: {err}");
            }
            last_maintenance = now;
        }

        if disconnected {
            return;
        }
    }
}
