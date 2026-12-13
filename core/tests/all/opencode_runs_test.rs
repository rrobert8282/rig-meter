use chrono::FixedOffset;
use rig_core::collectors::agents::{Parsed, opencode};
use rig_core::db::{self, usage as store};
use rig_core::usage::Grouping;

fn line(ts: &str, input: i64, output: i64, status: &str) -> String {
    format!(
        r#"{{"ts":"{ts}","project":"/home/u/code/site","tool":"opencode_run","in_tokens":{input},"out_tokens":{output},"attempts":20,"status":"{status}","returned_chars":307}}"#,
    )
}

fn parse(text: &str) -> Parsed {
    opencode::parse_run(text, FixedOffset::west_opt(8 * 3600).unwrap())
}

#[test]
fn test_full_run() {
    let text = line("2026-12-12T00:29:00", 27315, 7171, "ok");
    let Parsed::Record(r) = parse(&text) else {
        panic!("expected record");
    };
    assert_eq!(r.ts, 1797064140);
    assert_eq!(r.agent, "opencode");
    assert_eq!(r.project, "site");
    assert_eq!(r.model, "opencode_run");
    assert_eq!(r.tool, Some("opencode_run".into()));
    assert_eq!(r.input, 27315);
    assert_eq!(r.output, 7171);
    assert_eq!(r.cache_read, 0);
    assert_eq!(r.cache_write, 0);
    assert_eq!(
        r.dedupe_key,
        "opencode:2026-12-12T00:29:00:opencode_run:27315:7171:307"
    );
    assert_eq!(
        r.session,
        Some("opencode:2026-12-12T00:29:00:opencode_run:27315:7171:307".into())
    );
}

#[test]
fn test_timeout_run() {
    let text = line("2026-12-12T00:29:00", 100, 50, "timeout");
    let Parsed::Record(r) = parse(&text) else {
        panic!("expected record");
    };
    assert_eq!(r.output, 50);
    assert_eq!(r.ok, Some(false));
}

#[test]
fn test_error_run_ignored() {
    let text = line("2026-12-12T00:29:00", 0, 0, "error");
    assert_eq!(parse(&text), Parsed::Ignored);
}

#[test]
fn test_blank_and_invalid() {
    assert_eq!(parse(""), Parsed::Ignored);
    assert_eq!(parse("not json"), Parsed::Invalid);
}

#[test]
fn test_storage() {
    let mut conn = db::open(":memory:").unwrap();

    let text1 = line("2026-12-12T00:29:00", 27315, 7171, "ok");
    let text2 = line("2026-12-12T00:37:14", 16618, 15405, "ok");

    let r1 = match parse(&text1) {
        Parsed::Record(r) => r,
        other => panic!("expected record, got {other:?}"),
    };
    let r2 = match parse(&text2) {
        Parsed::Record(r) => r,
        other => panic!("expected record, got {other:?}"),
    };

    store::store(&mut conn, &[r1.clone(), r2.clone()], &[], &[]).unwrap();
    store::store(&mut conn, &[r1, r2], &[], &[]).unwrap();

    let totals = store::totals(&mut conn, 0, None).unwrap();
    assert_eq!(totals.opencode.requests, 2);
    assert_eq!(totals.opencode.output, 22576);
    assert_eq!(totals.opencode.input, 43933);
    assert_eq!(totals.qwen.requests, 0);
}

#[test]
fn test_sessions() {
    let mut conn = db::open(":memory:").unwrap();

    let text1 = line("2026-12-12T00:29:00", 27315, 7171, "ok");
    let text2 = line("2026-12-12T00:37:14", 16618, 15405, "ok");

    let r1 = match parse(&text1) {
        Parsed::Record(r) => r,
        other => panic!("expected record, got {other:?}"),
    };
    let r2 = match parse(&text2) {
        Parsed::Record(r) => r,
        other => panic!("expected record, got {other:?}"),
    };

    store::store(&mut conn, &[r1, r2], &[], &[]).unwrap();

    let sessions = store::table_rows(&mut conn, Grouping::Sessions, 0, None, 0, 10).unwrap();
    assert_eq!(sessions.len(), 2);
    let outputs: Vec<i64> = sessions.iter().map(|s| s.output).collect();
    assert_eq!(outputs, vec![15405, 7171]);
}
