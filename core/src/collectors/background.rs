//! The background thread: sources too slow, or changing too slowly, for the collector's one-second beat.

use super::{SharedHardware, event_log, wifi, wsl_disk};
use crate::db::writer::Message;
use crate::sample::{Sample, unix_now};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

const POLL_EVERY: Duration = Duration::from_secs(5);
/// Of those polls, how many until the sources that rarely change are read again: once a minute.
const SLOW_EVERY: u32 = 12;

/// `events_read_to` is where the Windows event log was left off, if it was ever read.
pub fn spawn(
    events_read_to: Option<i64>,
    hardware: SharedHardware,
    ui: Sender<Vec<Sample>>,
    db: Sender<Message>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("background".into())
        .spawn(move || run(events_read_to, hardware, ui, db))
        .expect("failed to start the background thread")
}

/// Stops when the UI is gone. A missing database only means nothing gets stored.
fn run(
    events_read_to: Option<i64>,
    hardware: SharedHardware,
    ui: Sender<Vec<Sample>>,
    db: Sender<Message>,
) {
    let mut event_log = event_log::Reader::new(events_read_to);
    let wifi = wifi::Reader::new();
    for tick in (0..SLOW_EVERY).cycle() {
        let connection = wifi.as_ref().and_then(wifi::Reader::poll);
        if let Ok(mut hardware) = hardware.lock() {
            hardware.wifi = connection;
        }
        if tick == 0 {
            store_events(&mut event_log, &db);
            let disks = wsl_disk::poll(unix_now());
            let _ = db.send(Message::Samples(disks.clone()));
            if ui.send(disks).is_err() {
                return;
            }
        }
        thread::sleep(POLL_EVERY);
    }
}

fn store_events(event_log: &mut event_log::Reader, db: &Sender<Message>) {
    let events = event_log.read_new();
    if !events.is_empty() {
        let _ = db.send(Message::Events {
            events,
            offsets: vec![(event_log::OFFSET_KEY.into(), event_log.read_to())],
        });
    }
}
