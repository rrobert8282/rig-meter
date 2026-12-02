//! The collector thread reads the machine once a second and sends each batch to the UI and the writer.

pub mod disk_io;
mod pdh;
pub mod processes;
pub mod system;

use crate::db::writer::Message;
use crate::sample::{Sample, unix_now};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Walking every process is the most expensive read, so it happens less often.
const PROCESSES_EVERY: i64 = 5;

pub fn spawn(ui: Sender<Vec<Sample>>, db: Sender<Message>) -> JoinHandle<()> {
    thread::Builder::new()
        .name("collector".into())
        .spawn(move || run(ui, db))
        .expect("failed to start the collector thread")
}

/// Stops when the UI is gone. A missing database only means nothing gets stored.
fn run(ui: Sender<Vec<Sample>>, db: Sender<Message>) {
    let mut system = system::SystemCollector::new().ok();
    let mut disk_io = disk_io::DiskIo::new();
    let mut processes = processes::Processes::new();
    loop {
        sleep_until_next_second();
        let ts = unix_now();
        let mut batch = Vec::with_capacity(64);
        if let Some(system) = system.as_mut() {
            system.poll(ts, &mut batch);
        }
        if let Some(disk_io) = disk_io.as_mut() {
            disk_io.poll(ts, &mut batch);
        }
        if let Some(processes) = processes.as_mut().filter(|_| ts % PROCESSES_EVERY == 0) {
            processes.poll(ts, &mut batch);
        }
        let _ = db.send(Message::Samples(batch.clone()));
        if ui.send(batch).is_err() {
            return;
        }
    }
}

/// Polling on the second keeps one timestamp per batch and lines charts up with the clock.
fn sleep_until_next_second() {
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    thread::sleep(Duration::from_nanos(
        1_000_000_000 - u64::from(since_epoch.subsec_nanos()),
    ));
}
