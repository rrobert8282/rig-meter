// Record and row builders take every column, as the table does.
#![allow(clippy::too_many_arguments)]

use rig_core::db::models::UsageRecord;
use rig_core::db::{self, usage as store};
use rig_core::usage::{
    DAY, DayRow, Grouping, Range, Sums, TableRow, Totals, agent_label, day_bars, sort_rows,
};

fn rec(
    key: &str,
    ts: i64,
    agent: &str,
    project: &str,
    session: Option<&str>,
    model: &str,
    tool: Option<&str>,
    input: i64,
    cache_write: i64,
    cache_read: i64,
    output: i64,
    ok: Option<bool>,
    returned_chars: i64,
) -> UsageRecord {
    UsageRecord {
        dedupe_key: key.to_string(),
        ts,
        agent: agent.to_string(),
        project: project.to_string(),
        session: session.map(|s| s.to_string()),
        model: model.to_string(),
        tool: tool.map(|t| t.to_string()),
        input,
        cache_write,
        cache_read,
        output,
        ok,
        returned_chars,
        ..Default::default()
    }
}

fn save(conn: &mut diesel::SqliteConnection, records: &[UsageRecord]) {
    store::store(conn, records, &[], &[]).unwrap();
}

#[test]
fn test_range_from_index() {
    assert_eq!(Range::from_index(0), Range::Today);
    assert_eq!(Range::from_index(1), Range::Week);
    assert_eq!(Range::from_index(2), Range::Month);
    assert_eq!(Range::from_index(3), Range::All);
    assert_eq!(Range::from_index(7), Range::All);
    assert_eq!(Range::from_index(-1), Range::All);
}

#[test]
fn test_range_since() {
    let today_start = 100 * DAY;
    assert_eq!(Range::Today.since(today_start), 8_640_000);
    assert_eq!(Range::Week.since(today_start), 8_121_600);
    assert_eq!(Range::Month.since(today_start), 6_134_400);
    assert_eq!(Range::All.since(today_start), 0);
}

#[test]
fn test_range_chart_days() {
    assert_eq!(Range::Today.chart_days(), 7);
    assert_eq!(Range::Week.chart_days(), 7);
    assert_eq!(Range::Month.chart_days(), 30);
    assert_eq!(Range::All.chart_days(), 90);
}

#[test]
fn test_totals_math() {
    let totals = Totals {
        claude: Sums {
            input: 100,
            cache_write: 300,
            cache_read: 600,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(totals.claude_input(), 1000);
    assert_eq!(totals.cache_read_pct(), Some(60.0));
    assert_eq!(Totals::default().cache_read_pct(), None);
    assert_eq!(Totals::default().qwen_ok_pct(), None);
    assert_eq!(Totals::default().tokens_saved(), 0.0);
}

#[test]
fn test_qwen_ok_pct() {
    let totals = Totals {
        qwen: Sums {
            requests: 4,
            ok: 3,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(totals.qwen_ok_pct(), Some(75.0));
}

#[test]
fn test_tokens_saved() {
    let totals = Totals {
        qwen: Sums {
            input: 1000,
            output: 500,
            returned_chars: 2000,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!((totals.tokens_saved() - (1500.0 - 2000.0 / 3.5)).abs() < 1e-9);

    let totals = Totals {
        qwen: Sums {
            input: 0,
            output: 10,
            returned_chars: 100,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!((totals.tokens_saved() - (10.0 - 100.0 / 3.5)).abs() < 1e-9);
}

#[test]
fn test_sums_add() {
    let mut sums = Sums {
        requests: 1,
        input: 2,
        cache_write: 3,
        cache_read: 4,
        output: 5,
        ok: 6,
        returned_chars: 7,
        ..Default::default()
    };
    let other = sums;
    sums.add(&other);
    assert_eq!(
        sums,
        Sums {
            requests: 2,
            input: 4,
            cache_write: 6,
            cache_read: 8,
            output: 10,
            ok: 12,
            returned_chars: 14,
            ..Default::default()
        }
    );
}

#[test]
fn test_day_bars_without_cache_reads() {
    let rows = vec![
        DayRow {
            day: 10,
            qwen: false,
            opencode: false,
            input: 100,
            cache_read: 1000,
            output: 50,
        },
        DayRow {
            day: 10,
            qwen: true,
            opencode: false,
            input: 9,
            cache_read: 0,
            output: 50,
        },
        DayRow {
            day: 12,
            qwen: false,
            opencode: false,
            input: 20,
            cache_read: 0,
            output: 30,
        },
        DayRow {
            day: 9,
            qwen: false,
            opencode: false,
            input: 999,
            cache_read: 0,
            output: 999,
        },
    ];
    let bars = day_bars(&rows, 10, 3, false);
    assert_eq!(bars.len(), 3);
    assert_eq!(bars[0].day, 10);
    assert!((bars[0].claude_input - 0.5).abs() < 1e-6);
    assert!((bars[0].claude_output - 0.25).abs() < 1e-6);
    assert_eq!(bars[0].cache_read, 0.0);
    assert!((bars[0].qwen_output - 0.25).abs() < 1e-6);
    assert_eq!(bars[1].day, 11);
    assert_eq!(bars[1].claude_input, 0.0);
    assert_eq!(bars[1].claude_output, 0.0);
    assert_eq!(bars[1].cache_read, 0.0);
    assert_eq!(bars[1].qwen_output, 0.0);
    assert_eq!(bars[2].day, 12);
    assert!((bars[2].claude_input - 0.1).abs() < 1e-6);
    assert!((bars[2].claude_output - 0.15).abs() < 1e-6);
    assert_eq!(bars[2].cache_read, 0.0);
    assert_eq!(bars[2].qwen_output, 0.0);
}

#[test]
fn test_day_bars_with_cache_reads() {
    let rows = vec![
        DayRow {
            day: 10,
            qwen: false,
            opencode: false,
            input: 100,
            cache_read: 1000,
            output: 50,
        },
        DayRow {
            day: 10,
            qwen: true,
            opencode: false,
            input: 9,
            cache_read: 0,
            output: 50,
        },
        DayRow {
            day: 12,
            qwen: false,
            opencode: false,
            input: 20,
            cache_read: 0,
            output: 30,
        },
        DayRow {
            day: 9,
            qwen: false,
            opencode: false,
            input: 999,
            cache_read: 0,
            output: 999,
        },
    ];
    let bars = day_bars(&rows, 10, 3, true);
    assert_eq!(bars.len(), 3);
    assert_eq!(bars[0].day, 10);
    assert!((bars[0].claude_input - 100.0 / 1200.0).abs() < 1e-6);
    assert!((bars[0].claude_output - 50.0 / 1200.0).abs() < 1e-6);
    assert!((bars[0].cache_read - 1000.0 / 1200.0).abs() < 1e-6);
    assert!((bars[0].qwen_output - 50.0 / 1200.0).abs() < 1e-6);
}

#[test]
fn test_day_bars_empty() {
    let bars = day_bars(&[], 5, 7, false);
    assert_eq!(bars.len(), 7);
    assert_eq!(
        bars.iter().map(|bar| bar.day).collect::<Vec<_>>(),
        (5..=11).collect::<Vec<_>>()
    );
    for bar in &bars {
        assert_eq!(bar.claude_input, 0.0);
        assert_eq!(bar.claude_output, 0.0);
        assert_eq!(bar.cache_read, 0.0);
        assert_eq!(bar.qwen_output, 0.0);
    }
}

fn row(
    last: i64,
    project: &str,
    agent: &str,
    model: &str,
    requests: i64,
    input: i64,
    cache_read: i64,
    output: i64,
    calls: i64,
    failed_calls: i64,
) -> TableRow {
    TableRow {
        last,
        project: project.to_string(),
        agent: agent.to_string(),
        model: model.to_string(),
        requests,
        input,
        cache_read,
        output,
        calls,
        failed_calls,
        ..Default::default()
    }
}

#[test]
fn test_failed_pct() {
    let failed_pct =
        |calls, failed| row(300, "b", "qwen", "m", 4, 10, 0, 5, calls, failed).failed_pct();
    assert_eq!(failed_pct(4, 1), Some(25.0));
    assert_eq!(failed_pct(4, 0), Some(0.0));
    assert_eq!(failed_pct(0, 0), None);
}

#[test]
fn test_sort_rows() {
    let mut rows = vec![
        row(300, "b", "claude", "m2", 1, 10, 0, 5, 0, 0),
        row(100, "a", "qwen", "t", 4, 30, 0, 1, 4, 2),
        row(200, "c", "qwen", "t", 4, 20, 0, 9, 4, 4),
    ];

    sort_rows(&mut rows, 0, false); // last descending
    assert_eq!(rows[0].last, 300);
    assert_eq!(rows[1].last, 200);
    assert_eq!(rows[2].last, 100);

    sort_rows(&mut rows, 1, true); // project ascending
    assert_eq!(rows[0].project, "a");
    assert_eq!(rows[1].project, "b");
    assert_eq!(rows[2].project, "c");

    sort_rows(&mut rows, 7, false); // output descending
    assert_eq!(rows[0].output, 9);
    assert_eq!(rows[1].output, 5);
    assert_eq!(rows[2].output, 1);

    sort_rows(&mut rows, 10, false); // failed % descending
    assert_eq!(rows[0].last, 200); // C 100%
    assert_eq!(rows[1].last, 100); // B 50%
    assert_eq!(rows[2].last, 300); // A made no calls and sorts last
}

#[test]
fn test_agent_label() {
    assert_eq!(agent_label("claude"), "Claude");
    assert_eq!(agent_label("subagent"), "Claude subagent");
    assert_eq!(agent_label("qwen"), "Qwen");
    assert_eq!(agent_label("x"), "Other");
}

#[test]
fn test_store_dedupe() {
    let mut conn = db::open(":memory:").unwrap();
    save(
        &mut conn,
        &[rec(
            "k",
            100,
            "claude",
            "p",
            Some("s"),
            "m1",
            None,
            5,
            0,
            0,
            10,
            None,
            0,
        )],
    );
    save(
        &mut conn,
        &[rec(
            "k",
            100,
            "claude",
            "p",
            Some("s"),
            "m2",
            None,
            3,
            0,
            0,
            40,
            None,
            0,
        )],
    );
    let totals = store::totals(&mut conn, 0, None).unwrap();
    assert_eq!(totals.claude.requests, 1);
    assert_eq!(totals.claude.input, 5);
    assert_eq!(totals.claude.output, 40);
    let sessions = store::table_rows(&mut conn, Grouping::Sessions, 0, None, 0, 10).unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].model, "m2");
}

#[test]
fn test_store_saving_same_records_twice() {
    let mut conn = db::open(":memory:").unwrap();
    save(
        &mut conn,
        &[
            rec(
                "a", 100, "claude", "p", None, "m", None, 0, 0, 0, 7, None, 0,
            ),
            rec(
                "b", 200, "claude", "p", None, "m", None, 0, 0, 0, 7, None, 0,
            ),
        ],
    );
    save(
        &mut conn,
        &[
            rec(
                "a", 100, "claude", "p", None, "m", None, 0, 0, 0, 7, None, 0,
            ),
            rec(
                "b", 200, "claude", "p", None, "m", None, 0, 0, 0, 7, None, 0,
            ),
        ],
    );
    let totals = store::totals(&mut conn, 0, None).unwrap();
    assert_eq!(totals.claude.requests, 2);
    assert_eq!(totals.claude.output, 14);
}

#[test]
fn test_offsets_persist() {
    let mut conn = db::open(":memory:").unwrap();
    assert_eq!(
        store::offsets(&mut conn).unwrap(),
        std::collections::HashMap::new()
    );
    store::store(&mut conn, &[], &[], &[("x".into(), 10)]).unwrap();
    store::store(&mut conn, &[], &[], &[("x".into(), 25), ("y".into(), 3)]).unwrap();
    let offsets = store::offsets(&mut conn).unwrap();
    assert_eq!(offsets.get("x"), Some(&25));
    assert_eq!(offsets.get("y"), Some(&3));
}

#[test]
fn test_totals_by_range_and_project() {
    let mut conn = db::open(":memory:").unwrap();
    save(
        &mut conn,
        &[
            rec(
                "a", 100, "claude", "p1", None, "m", None, 10, 20, 30, 40, None, 0,
            ),
            rec(
                "b", 200, "subagent", "p1", None, "m", None, 1, 2, 3, 4, None, 0,
            ),
            rec(
                "c",
                300,
                "qwen",
                "p2",
                None,
                "qwen",
                None,
                100,
                0,
                0,
                50,
                Some(true),
                40,
            ),
            rec(
                "d",
                400,
                "qwen",
                "p1",
                None,
                "qwen",
                None,
                10,
                0,
                0,
                5,
                Some(false),
                0,
            ),
        ],
    );

    let totals = store::totals(&mut conn, 0, None).unwrap();
    assert_eq!(totals.claude.requests, 2);
    assert_eq!(totals.claude.input, 11);
    assert_eq!(totals.claude.cache_write, 22);
    assert_eq!(totals.claude.cache_read, 33);
    assert_eq!(totals.claude.output, 44);
    assert_eq!(totals.claude.ok, 0);
    assert_eq!(totals.qwen.requests, 2);
    assert_eq!(totals.qwen.input, 110);
    assert_eq!(totals.qwen.cache_write, 0);
    assert_eq!(totals.qwen.cache_read, 0);
    assert_eq!(totals.qwen.output, 55);
    assert_eq!(totals.qwen.ok, 1);
    assert_eq!(totals.qwen.returned_chars, 40);

    let totals = store::totals(&mut conn, 350, None).unwrap();
    assert_eq!(totals.claude.requests, 0);
    assert_eq!(totals.qwen.requests, 1);
    assert_eq!(totals.qwen.input, 10);
    assert_eq!(totals.qwen.output, 5);
    assert_eq!(totals.qwen.ok, 0);

    let totals = store::totals(&mut conn, 300, None).unwrap();
    assert_eq!(totals.qwen.requests, 2); // since is inclusive

    let totals = store::totals(&mut conn, 0, Some("p2")).unwrap();
    assert_eq!(totals.claude.requests, 0);
    assert_eq!(totals.qwen.requests, 1);
    assert_eq!(totals.qwen.input, 100);
    assert_eq!(totals.qwen.output, 50);
    assert_eq!(totals.qwen.ok, 1);
    assert_eq!(totals.qwen.returned_chars, 40);
}

#[test]
fn test_per_day() {
    let mut conn = db::open(":memory:").unwrap();
    save(
        &mut conn,
        &[
            rec(
                "a",
                DAY * 10 + 7200,
                "claude",
                "p",
                None,
                "m",
                None,
                1,
                2,
                3,
                4,
                None,
                0,
            ),
            rec(
                "b",
                DAY * 10 + 7300,
                "claude",
                "p",
                None,
                "m",
                None,
                10,
                0,
                0,
                1,
                None,
                0,
            ),
            rec(
                "c",
                DAY * 11 + 100,
                "qwen",
                "p",
                None,
                "qwen",
                None,
                9,
                0,
                0,
                7,
                None,
                0,
            ),
        ],
    );

    let mut rows = store::per_day(&mut conn, 0, None, 0).unwrap();
    rows.sort_by_key(|row| (row.day, row.qwen));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].day, 10);
    assert!(!rows[0].qwen);
    assert_eq!(rows[0].input, 13);
    assert_eq!(rows[0].cache_read, 3);
    assert_eq!(rows[0].output, 5);
    assert_eq!(rows[1].day, 11);
    assert!(rows[1].qwen);
    assert_eq!(rows[1].input, 9);
    assert_eq!(rows[1].cache_read, 0);
    assert_eq!(rows[1].output, 7);

    let mut rows = store::per_day(&mut conn, 0, None, -3600).unwrap();
    rows.sort_by_key(|row| (row.day, row.qwen));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].day, 10);
    assert!(!rows[0].qwen);
    assert_eq!(rows[0].input, 13);
    assert_eq!(rows[0].cache_read, 3);
    assert_eq!(rows[0].output, 5);
    assert_eq!(rows[1].day, 10);
    assert!(rows[1].qwen);
    assert_eq!(rows[1].input, 9);
    assert_eq!(rows[1].cache_read, 0);
    assert_eq!(rows[1].output, 7);
}

#[test]
fn test_sessions() {
    let mut conn = db::open(":memory:").unwrap();
    save(
        &mut conn,
        &[
            rec(
                "a",
                100,
                "claude",
                "p",
                Some("s1"),
                "m1",
                None,
                1,
                1,
                5,
                2,
                None,
                0,
            ),
            rec(
                "b",
                200,
                "claude",
                "p",
                Some("s1"),
                "m1",
                None,
                3,
                0,
                0,
                4,
                None,
                0,
            ),
            rec(
                "c",
                150,
                "subagent",
                "p",
                Some("s1"),
                "h",
                None,
                1,
                0,
                0,
                1,
                None,
                0,
            ),
            rec(
                "d",
                300,
                "qwen",
                "p",
                None,
                "qwen",
                Some("t1"),
                10,
                0,
                0,
                5,
                Some(true),
                0,
            ),
            rec(
                "e",
                400,
                "qwen",
                "p",
                None,
                "qwen",
                Some("t1"),
                10,
                0,
                0,
                5,
                Some(false),
                0,
            ),
            rec(
                "f",
                DAY + 10,
                "qwen",
                "p",
                None,
                "qwen",
                Some("t1"),
                1,
                0,
                0,
                1,
                Some(true),
                0,
            ),
            rec(
                "g",
                500,
                "qwen",
                "p",
                None,
                "qwen",
                Some("t2"),
                1,
                0,
                0,
                1,
                Some(true),
                0,
            ),
        ],
    );

    let sessions = store::table_rows(&mut conn, Grouping::Sessions, 0, None, 0, 10).unwrap();
    assert_eq!(sessions.len(), 5);
    assert_eq!(sessions[0].last, DAY + 10);
    assert_eq!(sessions[0].agent, "qwen");
    assert_eq!(sessions[0].model, "t1");
    assert_eq!(sessions[0].requests, 1);
    assert_eq!(sessions[0].input, 1);
    assert_eq!(sessions[0].cache_read, 0);
    assert_eq!(sessions[0].output, 1);
    assert_eq!(sessions[0].calls - sessions[0].failed_calls, 1);
    assert_eq!(sessions[1].last, 500);
    assert_eq!(sessions[1].agent, "qwen");
    assert_eq!(sessions[1].model, "t2");
    assert_eq!(sessions[1].requests, 1);
    assert_eq!(sessions[1].input, 1);
    assert_eq!(sessions[1].cache_read, 0);
    assert_eq!(sessions[1].output, 1);
    assert_eq!(sessions[1].calls - sessions[1].failed_calls, 1);
    assert_eq!(sessions[2].last, 400);
    assert_eq!(sessions[2].agent, "qwen");
    assert_eq!(sessions[2].model, "t1");
    assert_eq!(sessions[2].requests, 2);
    assert_eq!(sessions[2].input, 20);
    assert_eq!(sessions[2].cache_read, 0);
    assert_eq!(sessions[2].output, 10);
    assert_eq!(sessions[2].calls - sessions[2].failed_calls, 1);
    assert_eq!(sessions[3].last, 200);
    assert_eq!(sessions[3].agent, "claude");
    assert_eq!(sessions[3].model, "m1");
    assert_eq!(sessions[3].requests, 2);
    assert_eq!(sessions[3].input, 5);
    assert_eq!(sessions[3].cache_read, 5);
    assert_eq!(sessions[3].output, 6);
    assert_eq!(sessions[3].calls - sessions[3].failed_calls, 0);
    assert_eq!(sessions[4].last, 150);
    assert_eq!(sessions[4].agent, "subagent");
    assert_eq!(sessions[4].model, "h");
    assert_eq!(sessions[4].requests, 1);
    assert_eq!(sessions[4].input, 1);
    assert_eq!(sessions[4].cache_read, 0);
    assert_eq!(sessions[4].output, 1);
    assert_eq!(sessions[4].calls - sessions[4].failed_calls, 0);

    let sessions = store::table_rows(&mut conn, Grouping::Sessions, 0, None, 0, 2).unwrap();
    assert_eq!(sessions.len(), 2);
}

#[test]
fn test_projects() {
    let mut conn = db::open(":memory:").unwrap();
    save(
        &mut conn,
        &[
            rec(
                "a", 100, "claude", "b", None, "m", None, 0, 0, 0, 0, None, 0,
            ),
            rec(
                "b", 200, "claude", "a", None, "m", None, 0, 0, 0, 0, None, 0,
            ),
            rec(
                "c", 300, "claude", "b", None, "m", None, 0, 0, 0, 0, None, 0,
            ),
        ],
    );

    let projects = store::projects(&mut conn).unwrap();
    assert_eq!(projects.len(), 2);
    assert_eq!(projects[0], "a");
    assert_eq!(projects[1], "b");
}
