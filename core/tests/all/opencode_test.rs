use diesel::connection::SimpleConnection;
use diesel::{Connection, SqliteConnection};
use rig_core::collectors::agents::{Parsed, opencode};
use rig_core::db::{self, models::UsageRecord, usage as store};
use rig_core::usage::Grouping;
use rig_core::usage::{DayRow, agent_label, day_bars};
use tempfile::TempDir;

fn message(
    role: &str,
    created_ms: i64,
    input: i64,
    output: i64,
    reasoning: i64,
    read: i64,
    write: i64,
) -> String {
    format!(
        r#"{{"role":"{role}","agent":"build","path":{{"cwd":"/home/u/code/site","root":"/home/u/code/site"}},
            "cost":0,"tokens":{{"total":0,"input":{input},"output":{output},"reasoning":{reasoning},
            "cache":{{"write":{write},"read":{read}}}}},"modelID":"big-pickle","providerID":"opencode",
            "time":{{"created":{created_ms}}},"unknown":[1,2]}}"#
    )
}

fn record(parsed: Parsed) -> UsageRecord {
    match parsed {
        Parsed::Record(record) => record,
        other => panic!("expected a record, got {other:?}"),
    }
}

#[test]
fn test_parse_assistant_message() {
    let r = record(opencode::parse_message(
        "msg_1",
        "ses_1",
        &message("assistant", 1_700_000_000_999, 100, 45, 5, 8192, 3),
    ));
    assert_eq!(r.dedupe_key, "opencode:msg_1");
    assert_eq!(r.ts, 1_700_000_000);
    assert_eq!(r.agent, "opencode");
    assert_eq!(r.project, "site");
    assert_eq!(r.session.as_deref(), Some("ses_1"));
    assert_eq!(r.model, "big-pickle");
    assert_eq!(
        (r.input, r.cache_write, r.cache_read, r.output),
        (100, 3, 8192, 50)
    );
    assert_eq!((r.tool, r.ok, r.returned_chars), (None, None, 0));
}

#[test]
fn test_parse_ignored_and_invalid() {
    let user = r#"{"role":"user","time":{"created":1}}"#;
    assert_eq!(opencode::parse_message("m", "s", user), Parsed::Ignored);
    // A failed call: an assistant message without tokens.
    let empty = message("assistant", 1, 0, 0, 0, 0, 0);
    assert_eq!(opencode::parse_message("m", "s", &empty), Parsed::Ignored);
    // In progress: no tokens object yet.
    let started = r#"{"role":"assistant","modelID":"x","time":{"created":1}}"#;
    assert_eq!(opencode::parse_message("m", "s", started), Parsed::Ignored);
    assert_eq!(
        opencode::parse_message("m", "s", "{not json"),
        Parsed::Invalid
    );
    assert_eq!(
        opencode::parse_message("m", "s", r#"{"role":"assistant"}"#),
        Parsed::Invalid
    );
}

fn insert(conn: &mut SqliteConnection, id: &str, updated: i64, data: &str) {
    let data = data.replace('\'', "''");
    conn.batch_execute(&format!(
        "INSERT OR REPLACE INTO message (id, session_id, time_created, time_updated, data)
         VALUES ('{id}', 'ses_1', {updated}, {updated}, '{data}')"
    ))
    .unwrap();
}

#[test]
fn test_reader_sees_wal_and_reads_incrementally() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("opencode.db");
    // opencode keeps its connection open in WAL mode, so new rows sit in opencode.db-wal.
    let mut live = SqliteConnection::establish(&source.to_string_lossy()).unwrap();
    live.batch_execute(
        "PRAGMA journal_mode = WAL;
         PRAGMA wal_autocheckpoint = 0;
         CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, time_created INTEGER NOT NULL,
                               time_updated INTEGER NOT NULL, data TEXT NOT NULL);",
    )
    .unwrap();
    insert(
        &mut live,
        "u1",
        1000,
        r#"{"role":"user","time":{"created":1000}}"#,
    );
    insert(
        &mut live,
        "a1",
        2000,
        &message("assistant", 2000, 10, 1, 0, 0, 0),
    );
    assert!(dir.path().join("opencode.db-wal").exists());

    let mut reader = opencode::Reader::new(dir.path().join("copy"));
    let mut found = Vec::new();
    let since = reader.read_new(&source, 0, |p| found.push(p)).unwrap();
    assert_eq!(since, 2000);
    assert_eq!(found.len(), 2);
    assert_eq!(record(found.pop().unwrap()).input, 10);

    // Nothing changed: no copy, no rows.
    let mut found = Vec::new();
    assert_eq!(
        reader.read_new(&source, since, |p| found.push(p)).unwrap(),
        2000
    );
    assert!(found.is_empty());

    // The message finished (more tokens) and another arrived.
    insert(
        &mut live,
        "a1",
        3000,
        &message("assistant", 2000, 10, 7, 0, 0, 0),
    );
    insert(
        &mut live,
        "a2",
        3500,
        &message("assistant", 3400, 5, 2, 0, 0, 0),
    );
    let mut found = Vec::new();
    assert_eq!(
        reader.read_new(&source, since, |p| found.push(p)).unwrap(),
        3500
    );
    let outputs: Vec<i64> = found.into_iter().map(|p| record(p).output).collect();
    assert_eq!(outputs, [7, 2]);

    // No database (opencode not installed) is an error the agents thread skips.
    let missing = dir.path().join("none.db");
    assert!(reader.read_new(&missing, 0, |_| {}).is_err());
}

fn rec(key: &str, ts: i64, agent: &str, output: i64) -> UsageRecord {
    UsageRecord {
        dedupe_key: key.into(),
        ts,
        agent: agent.into(),
        project: "p".into(),
        session: Some("s".into()),
        model: "m".into(),
        tool: None,
        input: 10,
        cache_write: 0,
        cache_read: 0,
        output,
        ok: None,
        returned_chars: 0,
        ..Default::default()
    }
}

#[test]
fn test_opencode_totals_and_days_are_their_own() {
    let mut conn = db::open(":memory:").unwrap();
    let records = [
        rec("c", 100, "claude", 40),
        rec("o1", 200, "opencode", 7),
        rec("o2", 300, "opencode", 3),
        rec("q", 400, "qwen", 5),
    ];
    store::store(&mut conn, &records, &[], &[]).unwrap();
    // A message seen again with more tokens keeps the larger count.
    store::store(&mut conn, &[rec("o2", 300, "opencode", 9)], &[], &[]).unwrap();

    let totals = store::totals(&mut conn, 0, None).unwrap();
    assert_eq!(totals.claude.requests, 1);
    assert_eq!(totals.claude.output, 40);
    assert_eq!(totals.opencode.requests, 2);
    assert_eq!(totals.opencode.output, 16);
    assert_eq!(totals.qwen.output, 5);

    let rows = store::per_day(&mut conn, 0, None, 0).unwrap();
    let opencode: Vec<&DayRow> = rows.iter().filter(|r| r.opencode).collect();
    assert_eq!(opencode.len(), 1);
    assert!(!opencode[0].qwen);
    assert_eq!(opencode[0].output, 16);

    let bars = day_bars(&rows, 0, 1, false);
    // Tallest day: Claude 10 in + 40 out, Qwen 5, opencode 16 = 71.
    assert!((bars[0].opencode_output - 16.0 / 71.0).abs() < 1e-6);
    assert!((bars[0].qwen_output - 5.0 / 71.0).abs() < 1e-6);

    let sessions = store::table_rows(&mut conn, Grouping::Sessions, 0, None, 0, 10).unwrap();
    let session = sessions.iter().find(|s| s.agent == "opencode").unwrap();
    assert_eq!((session.requests, session.output), (2, 16));
    assert_eq!(session.failed_pct(), None);
    assert_eq!(agent_label("opencode"), "opencode");
}
