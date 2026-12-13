use rig_core::collectors::agents::Parsed;
use rig_core::collectors::agents::claude::parse_line;
use rig_core::config::Prices;
use rig_core::db::{self, models::UsageRecord, usage as store};
use rig_core::usage::{Grouping, cost};

fn record(key: &str, ts: i64, session: &str, model: &str) -> UsageRecord {
    UsageRecord {
        dedupe_key: key.to_owned(),
        ts,
        agent: "claude".to_owned(),
        project: "p".to_owned(),
        session: Some(session.to_owned()),
        model: model.to_owned(),
        input: 10,
        cache_write: 100,
        cache_read: 1000,
        output: 50,
        ..Default::default()
    }
}

#[test]
fn test_parse_line_with_thinking_and_tools() {
    let line = r#"{
        "type": "assistant",
        "timestamp": "2026-12-02T10:00:00Z",
        "requestId": "r1",
        "sessionId": "s",
        "cwd": "/home/x/p",
        "message": {
            "model": "claude-opus-5-5",
            "usage": {
                "input_tokens": 1,
                "output_tokens": 50,
                "output_tokens_details": { "thinking_tokens": 20 }
            },
            "content": [
                { "type": "text", "text": "hi" },
                { "type": "tool_use", "id": "t1", "name": "Bash", "input": {} }
            ]
        }
    }"#;

    match parse_line(line) {
        Parsed::Record(rec) => {
            assert_eq!(rec.thinking, 20);
            assert_eq!(rec.tool_calls, vec!["t1"]);
        }
        other => panic!("Expected Record, got {:?}", other),
    }
}

#[test]
fn test_parse_line_without_details_or_content() {
    let line = r#"{
        "type": "assistant",
        "timestamp": "2026-12-02T10:00:00Z",
        "requestId": "r1",
        "sessionId": "s",
        "cwd": "/home/x/p",
        "message": {
            "model": "claude-opus-5-5",
            "usage": {
                "input_tokens": 1,
                "output_tokens": 50
            }
        }
    }"#;

    match parse_line(line) {
        Parsed::Record(rec) => {
            assert_eq!(rec.thinking, 0);
            assert!(rec.tool_calls.is_empty());
        }
        other => panic!("Expected Record, got {:?}", other),
    }
}

#[test]
fn test_parse_line_with_error_tool_input() {
    let line = r#"{
        "type": "assistant",
        "timestamp": "2026-12-02T10:00:00Z",
        "requestId": "r1",
        "sessionId": "s",
        "cwd": "/home/x/p",
        "message": {
            "model": "claude-opus-5-5",
            "usage": {
                "input_tokens": 1,
                "output_tokens": 50
            },
            "content": [
                { "type": "tool_use", "id": "t1", "name": "Bash", "input": {"is_error":true} }
            ]
        }
    }"#;

    match parse_line(line) {
        Parsed::Record(rec) => {
            assert_eq!(rec.input, 1);
            assert_eq!(rec.output, 50);
        }
        other => panic!("Expected Record, got {:?}", other),
    }
}

#[test]
fn test_parse_user_line_with_failed_tool() {
    let line = r#"{
        "type": "user",
        "timestamp": "2026-12-02T10:00:00Z",
        "sessionId": "s",
        "message": {
            "content": [{"type":"tool_result","tool_use_id":"t1","is_error":true}]
        }
    }"#;

    match parse_line(line) {
        Parsed::FailedCalls(failed) => {
            assert_eq!(failed, vec!["t1".to_string()]);
        }
        other => panic!("Expected FailedCalls, got {:?}", other),
    }
}

#[test]
fn test_parse_user_line_with_successful_tool() {
    let line = r#"{
        "type": "user",
        "timestamp": "2026-12-02T10:00:00Z",
        "sessionId": "s",
        "message": {
            "content": [{"type":"tool_result","tool_use_id":"t1","is_error":false}]
        }
    }"#;

    match parse_line(line) {
        Parsed::Ignored => {}
        other => panic!("Expected Ignored, got {:?}", other),
    }
}

#[test]
fn test_cost_calculation() {
    let mut prices = Prices::default();
    let million_each = |prices: &Prices, model: &str| {
        cost(prices, model, 1_000_000, 1_000_000, 1_000_000, 1_000_000)
    };
    // 4 + 8 + 0.2 + 20
    assert!((million_each(&prices, "claude-opus-5-5").unwrap() - 32.2).abs() < 1e-9);
    assert!((million_each(&prices, "claude-opus-5-5-20260901").unwrap() - 32.2).abs() < 1e-9);
    assert_eq!(million_each(&prices, "qwen"), None);

    // A shorter id that also matches doesn't take over.
    let haiku = *prices.of("claude-haiku-5-5").unwrap();
    prices.0.insert("claude-opus-5".into(), haiku);
    assert!((million_each(&prices, "claude-opus-5-5").unwrap() - 32.2).abs() < 1e-9);
}

#[test]
fn test_failed_tools_stored() {
    let conn = &mut db::open(":memory:").unwrap();
    let mut r1 = record("r1", 100, "s", "claude-opus-5-5");
    r1.tool_calls = vec!["a".to_string(), "b".to_string()];

    store::store(conn, std::slice::from_ref(&r1), &[], &[]).unwrap();
    store::store(conn, &[], &["a".into()], &[]).unwrap();
    // Read again: neither counts twice nor clears the failure.
    store::store(conn, &[r1], &[], &[]).unwrap();

    let rows = store::table_rows(conn, Grouping::Sessions, 0, None, 0, 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].calls, 2);
    assert_eq!(rows[0].failed_calls, 1);
    assert_eq!(rows[0].failed_pct(), Some(50.0));
}

#[test]
fn test_context_is_latest_request() {
    let conn = &mut db::open(":memory:").unwrap();

    let r1 = record("r1", 100, "s", "claude-opus-5-5");
    let mut r2 = record("r2", 200, "s", "claude-opus-5-5");
    r2.cache_read = 5000;

    store::store(conn, &[r1, r2], &[], &[]).unwrap();

    let rows = store::table_rows(conn, Grouping::Sessions, 0, None, 0, 10).unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    // 10 + 100 + 5000, from the latest request.
    assert_eq!(row.context, 5110);
    assert_eq!(row.last, 200);
    assert_eq!(row.requests, 2);
}

#[test]
fn test_grouping_models() {
    let conn = &mut db::open(":memory:").unwrap();

    let r1 = record("r1", 100, "s1", "claude-opus-5-5");
    let r2 = record("r2", 200, "s2", "claude-opus-5-5");
    let r3 = record("r3", 300, "s3", "unknown-model");

    store::store(conn, &[r1, r2, r3], &[], &[]).unwrap();

    let rows = store::table_rows(conn, Grouping::Models, 0, None, 0, 10).unwrap();
    assert_eq!(rows.len(), 2);

    let opus_row = rows.iter().find(|r| r.model == "claude-opus-5-5").unwrap();
    assert_eq!(opus_row.requests, 2);
    assert_eq!(opus_row.project, "");
    assert_eq!(opus_row.context, 0);
    // 2 × (10 × 4 + 100 × 8 + 1000 × 0.2 + 50 × 20) / 1M
    assert!(opus_row.cost.is_some());
    assert!((opus_row.cost.unwrap() - 0.00408).abs() < 1e-9);

    let unknown_row = rows.iter().find(|r| r.model == "unknown-model").unwrap();
    assert!(unknown_row.cost.is_none());
}

#[test]
fn test_grouping_projects() {
    let conn = &mut db::open(":memory:").unwrap();

    let mut r1 = record("r1", 100, "s", "claude-opus-5-5");
    r1.project = "p".to_owned();

    let mut r2 = record("r2", 200, "s", "claude-opus-5-5");
    r2.project = "q".to_owned();

    store::store(conn, &[r1, r2], &[], &[]).unwrap();

    let rows = store::table_rows(conn, Grouping::Projects, 0, None, 0, 10).unwrap();
    assert_eq!(rows.len(), 2);

    for row in &rows {
        assert_eq!(row.agent, "");
        assert_eq!(row.model, "");
    }
}

#[test]
fn test_totals() {
    let conn = &mut db::open(":memory:").unwrap();

    let mut r1 = record("r1", 100, "s", "claude-opus-5-5");
    r1.thinking = 25;

    let r2 = record("r2", 200, "s", "unknown-model");

    store::store(conn, &[r1, r2], &[], &[]).unwrap();

    let totals = store::totals(conn, 0, None).unwrap();

    assert_eq!(totals.claude.thinking, 25);
    assert!(totals.claude.cost.is_some());
    assert!((totals.claude.cost.unwrap() - 0.00204).abs() < 1e-9);
    // 25 of the 100 output tokens of both requests.
    assert_eq!(totals.thinking_pct(), Some(25.0));
}
