use rig_core::collectors::event_log::{self, Reader};
use rig_core::db::models::Event;
use rig_core::db::{self, events, usage};

fn xml(provider: &str, id: &str, data: &str) -> String {
    format!(
        "<Event xmlns='x'><System><Provider Name='{provider}' Guid='{{g}}'/><EventID>{id}</EventID><TimeCreated SystemTime='2026-12-02T10:32:29.0528851Z'/></System><EventData>{data}</EventData></Event>"
    )
}

#[test]
fn test_parse_app_crash() {
    let data = "<Data Name='AppName'>game.exe</Data>";
    let xml = xml("Application Error", "1000", data);
    let result = event_log::parse(&xml);
    assert!(result.is_some());
    let (micros, event) = result.unwrap();
    assert_eq!(micros, 1796207549052885);
    assert_eq!(event.ts, 1796207549);
    assert_eq!(event.kind, "app_crash");
    assert_eq!(event.subject, "game.exe");
    assert_eq!(event.message, "game.exe crashed");
}

#[test]
fn test_parse_app_hang() {
    let data = "<Data Name='AppName'>game.exe</Data>";
    let xml = xml("Application Hang", "1002", data);
    let result = event_log::parse(&xml);
    assert!(result.is_some());
    let (_micros, event) = result.unwrap();
    assert_eq!(event.kind, "app_hang");
    assert_eq!(event.message, "game.exe stopped responding");
}

#[test]
fn test_parse_app_crash_no_data() {
    let xml = xml("Application Error", "1000", "");
    let result = event_log::parse(&xml);
    assert!(result.is_some());
    let (_micros, event) = result.unwrap();
    assert_eq!(event.message, "An app crashed");
}

#[test]
fn test_parse_power_events() {
    let shutdown_xml = xml("Microsoft-Windows-Kernel-Power", "41", "");
    let sleep_xml = xml("Microsoft-Windows-Kernel-Power", "42", "");
    let wake_xml = xml("Microsoft-Windows-Power-Troubleshooter", "1", "");

    let (_, shutdown) = event_log::parse(&shutdown_xml).unwrap();
    assert_eq!(shutdown.kind, "shutdown");
    assert_eq!(shutdown.subject, "system");

    let (_, sleep) = event_log::parse(&sleep_xml).unwrap();
    assert_eq!(sleep.kind, "sleep");
    assert_eq!(sleep.subject, "system");

    let (_, wake) = event_log::parse(&wake_xml).unwrap();
    assert_eq!(wake.kind, "wake");
    assert_eq!(wake.subject, "system");
}

#[test]
fn test_parse_hardware_error() {
    let xml = xml("Microsoft-Windows-WHEA-Logger", "17", "");
    let result = event_log::parse(&xml);
    assert!(result.is_some());
    let (_micros, event) = result.unwrap();
    assert_eq!(event.kind, "hardware_error");
    assert_eq!(
        event.message,
        "Hardware error reported by Windows (WHEA 17)"
    );
}

#[test]
fn test_parse_eventid_with_attributes() {
    let mut xml = xml("Application Error", "1000", "");
    xml = xml.replace("<EventID>", "<EventID Qualifiers='0'>");
    let result = event_log::parse(&xml);
    assert!(result.is_some());
    let (_micros, event) = result.unwrap();
    assert_eq!(event.kind, "app_crash");
}

#[test]
fn test_parse_returns_none() {
    let power_xml = xml("Microsoft-Windows-Kernel-Power", "566", "");
    assert!(event_log::parse(&power_xml).is_none());

    assert!(event_log::parse("not xml").is_none());

    let mut bad_time_xml = xml("Application Error", "1000", "");
    bad_time_xml = bad_time_xml.replace("2026-12-02T10:32:29.0528851Z", "yesterday");
    assert!(event_log::parse(&bad_time_xml).is_none());
}

#[test]
fn test_reader_smoke() {
    let mut reader = Reader::new(Some(i64::MAX / 2));
    let events = reader.read_new();
    assert!(events.is_empty());
    assert_eq!(reader.read_to(), i64::MAX / 2);
}

#[test]
fn test_store_and_recent() {
    let mut conn = db::open(":memory:").unwrap();
    let event = Event {
        ts: 100,
        kind: "test".into(),
        subject: "test".into(),
        message: "test".into(),
    };
    let offsets = [(event_log::OFFSET_KEY.into(), 42)];
    events::store(&mut conn, std::slice::from_ref(&event), &offsets).unwrap();

    let recent = events::recent(&mut conn, 10).unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0], event);

    let offsets_map = usage::offsets(&mut conn).unwrap();
    assert_eq!(offsets_map.get(event_log::OFFSET_KEY), Some(&42u64));
}

/// Reads this PC's own log, so it only checks what holds for any: nothing is read twice.
#[test]
fn test_read_new_never_repeats_events() {
    let mut reader = Reader::new(Some(0));
    reader.read_new();
    assert_eq!(reader.read_new(), []);
}
