use chrono::FixedOffset;
use rig_core::collectors::agents::{Parsed, claude, log_file, qwen};
use rig_core::db::models::UsageRecord;
use std::fs;
use std::io::Write;
use tempfile::TempDir;

fn read(path: &std::path::Path, offset: u64) -> (Vec<String>, u64) {
    let mut lines = Vec::new();
    let new_offset =
        log_file::read_new_lines(path, offset, |line| lines.push(line.to_owned())).unwrap();
    (lines, new_offset)
}

fn record(p: Parsed) -> UsageRecord {
    match p {
        Parsed::Record(r) => r,
        _ => panic!("Expected Record, got {:?}", p),
    }
}

#[test]
fn test_log_file_empty() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("log");
    fs::write(&path, "a\nb\n").unwrap();
    let (lines, offset) = read(&path, 0);
    assert_eq!(lines, vec!["a", "b"]);
    assert_eq!(offset, 4);
}

#[test]
fn test_log_file_append() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("log");
    fs::write(&path, "a\nb\n").unwrap();
    let (_, offset) = read(&path, 0);
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(file, "c").unwrap();
    let (lines, new_offset) = read(&path, offset);
    assert_eq!(lines, vec!["c"]);
    assert_eq!(new_offset, 6);
}

#[test]
fn test_log_file_partial_line() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("log");
    fs::write(&path, "a\npar").unwrap();
    let (lines, offset) = read(&path, 0);
    assert_eq!(lines, vec!["a"]);
    assert_eq!(offset, 2);

    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(file, "tial").unwrap();
    let (lines, new_offset) = read(&path, offset);
    assert_eq!(lines, vec!["partial"]);
    assert_eq!(new_offset, 10);
}

#[test]
fn test_log_file_nothing_new() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("log");
    fs::write(&path, "a\n").unwrap();
    let (lines, offset) = read(&path, 2);
    assert_eq!(lines, Vec::<String>::new());
    assert_eq!(offset, 2);
}

#[test]
fn test_log_file_replaced_file() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("log");
    fs::write(&path, "0123456789\n").unwrap();
    fs::write(&path, "x\n").unwrap();
    let (lines, offset) = read(&path, 11);
    assert_eq!(lines, vec!["x"]);
    assert_eq!(offset, 2);
}

#[test]
fn test_log_file_crlf() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("log");
    fs::write(&path, "a\r\n").unwrap();
    let (lines, offset) = read(&path, 0);
    assert_eq!(lines, vec!["a"]);
    assert_eq!(offset, 3);
}

#[test]
fn test_log_file_invalid_utf8() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("log");
    fs::write(&path, [0xFF, b'\n']).unwrap();
    let (lines, offset) = read(&path, 0);
    assert_eq!(lines, vec!["\u{FFFD}"]);
    assert_eq!(offset, 2);
}

#[test]
fn test_log_file_missing_file() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("missing");
    let result = log_file::read_new_lines(&path, 0, |_| {});
    assert!(result.is_err());
}

#[test]
fn test_claude_full_line() {
    const LINE: &str = r#"{"type":"assistant","timestamp":"2026-12-01T10:00:00.000Z","sessionId":"s1","cwd":"/home/u/proj/app","isSidechain":false,"requestId":"req_1","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":40}}}"#;
    let parsed = claude::parse_line(LINE);
    let record = record(parsed);
    assert_eq!(
        record,
        UsageRecord {
            dedupe_key: "req_1".into(),
            ts: 1796119200,
            agent: "claude".into(),
            project: "app".into(),
            session: Some("s1".into()),
            model: "claude-opus-5-5".into(),
            tool: None,
            input: 10,
            cache_write: 20,
            cache_read: 30,
            output: 40,
            ok: None,
            returned_chars: 0,
            ..Default::default()
        }
    );
}

#[test]
fn test_claude_subagent() {
    const LINE: &str = r#"{"type":"assistant","timestamp":"2026-12-01T10:00:00.000Z","sessionId":"s1","cwd":"/home/u/proj/app","isSidechain":true,"requestId":"req_1","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":40}}}"#;
    let parsed = claude::parse_line(LINE);
    let record = record(parsed);
    assert_eq!(record.agent, "subagent");
}

#[test]
fn test_claude_not_assistant() {
    const LINE: &str = r#"{"type":"user","timestamp":"2026-12-01T10:00:00.000Z","sessionId":"s1","cwd":"/home/u/proj/app","isSidechain":false,"requestId":"req_1","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":40}}}"#;
    let parsed = claude::parse_line(LINE);
    assert_eq!(parsed, Parsed::Ignored);
}

#[test]
fn test_claude_no_usage() {
    let line = r#"{"type":"user","message":{"content":"hi"}}"#;
    let parsed = claude::parse_line(line);
    assert_eq!(parsed, Parsed::Ignored);
}

#[test]
fn test_claude_synthetic() {
    const LINE: &str = r#"{"type":"assistant","timestamp":"2026-12-01T10:00:00.000Z","sessionId":"s1","cwd":"/home/u/proj/app","isSidechain":false,"requestId":"req_1","message":{"id":"msg_1","model":"<synthetic>","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":40}}}"#;
    let parsed = claude::parse_line(LINE);
    assert_eq!(parsed, Parsed::Ignored);
}

#[test]
fn test_claude_broken() {
    let line = r#"{"type":"assistant","message":{"usage":"#;
    let parsed = claude::parse_line(line);
    assert_eq!(parsed, Parsed::Invalid);
}

#[test]
fn test_claude_fallback_to_message_id() {
    const LINE: &str = r#"{"type":"assistant","timestamp":"2026-12-01T10:00:00.000Z","sessionId":"s1","cwd":"/home/u/proj/app","isSidechain":false,"message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":40}}}"#;
    let parsed = claude::parse_line(LINE);
    let record = record(parsed);
    assert_eq!(record.dedupe_key, "msg_1");
}

#[test]
fn test_claude_no_id_at_all() {
    const LINE: &str = r#"{"type":"assistant","timestamp":"2026-12-01T10:00:00.000Z","sessionId":"s1","cwd":"/home/u/proj/app","isSidechain":false,"message":{"model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":40}}}"#;
    let parsed = claude::parse_line(LINE);
    assert_eq!(parsed, Parsed::Invalid);
}

#[test]
fn test_claude_no_timestamp() {
    const LINE: &str = r#"{"type":"assistant","sessionId":"s1","cwd":"/home/u/proj/app","isSidechain":false,"requestId":"req_1","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":40}}}"#;
    let parsed = claude::parse_line(LINE);
    assert_eq!(parsed, Parsed::Invalid);
}

#[test]
fn test_claude_timestamp_with_offset() {
    const LINE: &str = r#"{"type":"assistant","timestamp":"2026-12-01T02:00:00-08:00","sessionId":"s1","cwd":"/home/u/proj/app","isSidechain":false,"requestId":"req_1","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":40}}}"#;
    let parsed = claude::parse_line(LINE);
    let record = record(parsed);
    assert_eq!(record.ts, 1796119200);
}

#[test]
fn test_claude_unknown_fields_ignored() {
    const LINE: &str = r#"{"version":"9.9","newThing":{"a":[1,2]},"type":"assistant","timestamp":"2026-12-01T10:00:00.000Z","sessionId":"s1","cwd":"/home/u/proj/app","isSidechain":false,"requestId":"req_1","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":40,"service_tier":"standard"}}}"#;
    let parsed = claude::parse_line(LINE);
    let record = record(parsed);
    assert_eq!(record.output, 40);
}

#[test]
fn test_claude_missing_optional_fields() {
    const LINE: &str = r#"{"type":"assistant","timestamp":"2026-12-01T10:00:00.000Z","isSidechain":false,"requestId":"req_1","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":10}}}"#;
    let parsed = claude::parse_line(LINE);
    let record = record(parsed);
    assert_eq!(record.project, "unknown");
    assert_eq!(record.cache_write, 0);
    assert_eq!(record.cache_read, 0);
    assert_eq!(record.input, 10);
}

#[test]
fn test_claude_folder_name() {
    assert_eq!(claude::folder_name("/a/b/c/"), "c");
    assert_eq!(claude::folder_name("rig-meter"), "rig-meter");
    assert_eq!(claude::folder_name("/home/u/proj/app"), "app");
    assert_eq!(claude::folder_name(r"C:\code\app"), "app");
}

#[test]
fn test_qwen_full_line() {
    const QWEN_LINE: &str = r#"{"ts":"2026-12-01T10:00:00.123","project":"/home/u/proj/app","tool":"qwen_write_tests","in_tokens":100,"out_tokens":50,"status":"ok","returned_chars":400}"#;
    let parsed = qwen::parse_line(QWEN_LINE, FixedOffset::west_opt(8 * 3600).unwrap());
    let record = record(parsed);
    assert_eq!(
        record,
        UsageRecord {
            dedupe_key: "qwen:2026-12-01T10:00:00.123:qwen_write_tests:100:50:400".into(),
            ts: 1796148000,
            agent: "qwen".into(),
            project: "app".into(),
            session: None,
            model: "qwen".into(),
            tool: Some("qwen_write_tests".into()),
            input: 100,
            cache_write: 0,
            cache_read: 0,
            output: 50,
            ok: Some(true),
            returned_chars: 400,
            ..Default::default()
        }
    );
}

#[test]
fn test_qwen_east_offset() {
    const QWEN_LINE: &str = r#"{"ts":"2026-12-01T10:00:00.123","project":"/home/u/proj/app","tool":"qwen_write_tests","in_tokens":100,"out_tokens":50,"status":"ok","returned_chars":400}"#;
    let parsed = qwen::parse_line(QWEN_LINE, FixedOffset::east_opt(2 * 3600).unwrap());
    let record = record(parsed);
    assert_eq!(record.ts, 1796112000);
}

#[test]
fn test_qwen_timestamp_without_fraction() {
    const QWEN_LINE: &str = r#"{"ts":"2026-12-01T10:00:00","project":"/home/u/proj/app","tool":"qwen_write_tests","in_tokens":100,"out_tokens":50,"status":"ok","returned_chars":400}"#;
    let parsed = qwen::parse_line(QWEN_LINE, FixedOffset::west_opt(8 * 3600).unwrap());
    let record = record(parsed);
    assert_eq!(record.ts, 1796148000);
}

#[test]
fn test_qwen_error_status() {
    const QWEN_LINE: &str = r#"{"ts":"2026-12-01T10:00:00.123","project":"/home/u/proj/app","tool":"qwen_write_tests","in_tokens":100,"out_tokens":50,"status":"error","returned_chars":400}"#;
    let parsed = qwen::parse_line(QWEN_LINE, FixedOffset::west_opt(8 * 3600).unwrap());
    let record = record(parsed);
    assert_eq!(record.ok, Some(false));
}

#[test]
fn test_qwen_missing_counts() {
    const QWEN_LINE: &str = r#"{"ts":"2026-12-01T10:00:00.123","project":"/home/u/proj/app","tool":"qwen_write_tests","status":"ok"}"#;
    let parsed = qwen::parse_line(QWEN_LINE, FixedOffset::west_opt(8 * 3600).unwrap());
    let record = record(parsed);
    assert_eq!(record.input, 0);
    assert_eq!(record.returned_chars, 0);
}

#[test]
fn test_qwen_blank_line() {
    let parsed = qwen::parse_line("   ", FixedOffset::west_opt(8 * 3600).unwrap());
    assert_eq!(parsed, Parsed::Ignored);
}

#[test]
fn test_qwen_not_json() {
    let parsed = qwen::parse_line("not json", FixedOffset::west_opt(8 * 3600).unwrap());
    assert_eq!(parsed, Parsed::Invalid);
}

#[test]
fn test_qwen_bad_timestamp() {
    const QWEN_LINE: &str = r#"{"ts":"yesterday","project":"/home/u/proj/app","tool":"qwen_write_tests","in_tokens":100,"out_tokens":50,"status":"ok","returned_chars":400}"#;
    let parsed = qwen::parse_line(QWEN_LINE, FixedOffset::west_opt(8 * 3600).unwrap());
    assert_eq!(parsed, Parsed::Invalid);
}
