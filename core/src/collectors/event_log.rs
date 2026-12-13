//! The Windows event log: hardware errors, unexpected shutdowns, sleep and wake, and apps that crashed or hung.
//! Both logs are readable without admin rights.

use crate::db::models::Event;
use crate::sample::unix_now;
use crate::wide::wide;
use chrono::{DateTime, SecondsFormat};
use std::ptr::{null, null_mut};
use windows_sys::Win32::System::EventLog::{
    EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtRender, EvtRenderEventXml,
};

/// Its position is kept next to the agent logs' byte offsets: the last event's time, in microseconds.
pub const OFFSET_KEY: &str = "windows-event-log";
/// How far back the first read goes.
const FIRST_READ_SECONDS: i64 = 7 * 86_400;
const MICROS: i64 = 1_000_000;

/// WHEA also logs routine start-up information, so only its warnings and errors (levels 1 to 3).
const SYSTEM_EVENTS: &str = "(Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=41 or EventID=42)) \
     or (Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and EventID=1) \
     or (Provider[@Name='Microsoft-Windows-WHEA-Logger'] and (Level=1 or Level=2 or Level=3))";
const APPLICATION_EVENTS: &str = "(Provider[@Name='Application Error'] and EventID=1000) \
     or (Provider[@Name='Application Hang'] and EventID=1002)";

pub struct Reader {
    read_to: i64,
}

impl Reader {
    pub fn new(read_to: Option<i64>) -> Self {
        Self {
            read_to: read_to.unwrap_or_else(|| (unix_now() - FIRST_READ_SECONDS) * MICROS),
        }
    }

    pub fn read_to(&self) -> i64 {
        self.read_to
    }

    /// Events since the last read, oldest first. Empty too when the log can't be read: the next read tries again.
    pub fn read_new(&mut self) -> Vec<Event> {
        let mut found: Vec<(i64, Event)> = query(&events_after(self.read_to))
            .iter()
            .filter_map(|xml| parse(xml))
            // Windows compares times more coarsely than it stores them, so the last event comes back.
            .filter(|&(micros, _)| micros > self.read_to)
            .collect();
        found.sort_by_key(|&(micros, _)| micros);
        if let Some(&(last, _)) = found.last() {
            self.read_to = last;
        }
        found.into_iter().map(|(_, event)| event).collect()
    }
}

/// One query over both logs.
fn events_after(micros: i64) -> String {
    let after = DateTime::from_timestamp_micros(micros)
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Micros, true);
    let select = |log: &str, events: &str| {
        format!(
            "<Select Path=\"{log}\">*[System[({events}) and TimeCreated[@SystemTime&gt;='{after}']]]</Select>"
        )
    };
    format!(
        "<QueryList><Query Id=\"0\">{}{}</Query></QueryList>",
        select("System", SYSTEM_EVENTS),
        select("Application", APPLICATION_EVENTS)
    )
}

/// The event and its time in microseconds. `None` for anything the query doesn't ask for.
pub fn parse(xml: &str) -> Option<(i64, Event)> {
    let provider = between(xml, "<Provider Name='", "'")?;
    // The element can carry attributes: `<EventID Qualifiers='0'>1000</EventID>`.
    let id = between(xml, "<EventID", "</EventID>")?.rsplit('>').next()?;
    let time = DateTime::parse_from_rfc3339(between(xml, "SystemTime='", "'")?).ok()?;
    let app = between(xml, "<Data Name='AppName'>", "</Data>").unwrap_or("An app");

    let (kind, subject, message) = match (provider, id) {
        ("Microsoft-Windows-Kernel-Power", "41") => (
            "shutdown",
            "system",
            "Windows stopped without shutting down: power loss, crash or reset".into(),
        ),
        ("Microsoft-Windows-Kernel-Power", "42") => ("sleep", "system", "Went to sleep".into()),
        ("Microsoft-Windows-Power-Troubleshooter", "1") => ("wake", "system", "Woke up".into()),
        ("Microsoft-Windows-WHEA-Logger", id) => (
            "hardware_error",
            "system",
            format!("Hardware error reported by Windows (WHEA {id})"),
        ),
        ("Application Error", _) => ("app_crash", app, format!("{app} crashed")),
        ("Application Hang", _) => ("app_hang", app, format!("{app} stopped responding")),
        _ => return None,
    };
    let event = Event {
        ts: time.timestamp(),
        kind: kind.into(),
        subject: subject.into(),
        message,
    };
    Some((time.timestamp_micros(), event))
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(start)?;
    rest.split_once(end).map(|(found, _)| found)
}

/// Closes the handle whichever way the function using it returns.
struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { EvtClose(self.0) };
    }
}

/// The XML of every event `query` selects.
fn query(query: &str) -> Vec<String> {
    let mut events = Vec::new();
    let results = unsafe { EvtQuery(0, null(), wide(query).as_ptr(), EvtQueryChannelPath) };
    if results == 0 {
        return events;
    }
    let results = Handle(results);
    loop {
        let (mut event, mut returned) = (0, 0);
        let more = unsafe { EvtNext(results.0, 1, &mut event, 0, 0, &mut returned) };
        if more == 0 {
            return events;
        }
        events.extend(render(&Handle(event)));
    }
}

fn render(event: &Handle) -> Option<String> {
    let flags = EvtRenderEventXml;
    let (mut bytes, mut properties) = (0, 0);
    // The first call only says how many bytes the XML needs.
    unsafe {
        EvtRender(
            0,
            event.0,
            flags,
            0,
            null_mut(),
            &mut bytes,
            &mut properties,
        )
    };
    let mut buffer = vec![0u16; (bytes as usize).div_ceil(2)];
    let rendered = unsafe {
        EvtRender(
            0,
            event.0,
            flags,
            bytes,
            buffer.as_mut_ptr().cast(),
            &mut bytes,
            &mut properties,
        )
    };
    (rendered != 0).then(|| String::from_utf16_lossy(&buffer))
}
