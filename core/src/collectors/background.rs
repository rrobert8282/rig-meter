//! The background thread: sources too slow for the collector's one-second beat, all read once a minute.

use super::event_log;
use crate::db::writer::Message;
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

const POLL_EVERY: Duration = Duration::from_secs(60);

/// `events_read_to` is where the Windows event log was left off, if it was ever read.
pub fn spawn(events_read_to: Option<i64>, db: Sender<Message>) -> JoinHandle<()> {
    thread::Builder::new()
        .name("background".into())
        .spawn(move || run(events_read_to, db))
        .expect("failed to start the background thread")
}

/// Stops when the writer is gone.
fn run(events_read_to: Option<i64>, db: Sender<Message>) {
    let mut event_log = event_log::Reader::new(events_read_to);
    loop {
        let events = event_log.read_new();
        if !events.is_empty() {
            let message = Message::Events {
                events,
                offsets: vec![(event_log::OFFSET_KEY.into(), event_log.read_to())],
            };
            if db.send(message).is_err() {
                return;
            }
        }
        thread::sleep(POLL_EVERY);
    }
}
