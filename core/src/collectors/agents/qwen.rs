//! The qwen-mcp usage log: one JSON line per tool call, with a local timestamp that has no zone.

use super::Parsed;
use super::claude::folder_name;
use crate::db::models::UsageRecord;
use crate::usage::QWEN;
use chrono::{FixedOffset, NaiveDateTime};
use serde::Deserialize;

#[derive(Deserialize)]
struct Line {
    ts: String,
    project: String,
    tool: String,
    #[serde(default)]
    in_tokens: i64,
    #[serde(default)]
    out_tokens: i64,
    status: String,
    #[serde(default)]
    returned_chars: i64,
    #[serde(default)]
    seconds: f64,
}

/// `offset` is the machine's UTC offset, which the log's local times were written in.
pub fn parse_line(text: &str, offset: FixedOffset) -> Parsed {
    if text.trim().is_empty() {
        return Parsed::Ignored;
    }
    let Ok(line) = serde_json::from_str::<Line>(text) else {
        return Parsed::Invalid;
    };
    let Ok(local) = NaiveDateTime::parse_from_str(&line.ts, "%Y-%m-%dT%H:%M:%S%.f") else {
        return Parsed::Invalid;
    };

    Parsed::Record(UsageRecord {
        // The log has no id; this combination doesn't repeat, so re-reading the file adds nothing.
        dedupe_key: format!(
            "qwen:{}:{}:{}:{}:{}",
            line.ts, line.tool, line.in_tokens, line.out_tokens, line.returned_chars
        ),
        ts: local.and_utc().timestamp() - i64::from(offset.local_minus_utc()),
        agent: QWEN.to_owned(),
        project: folder_name(&line.project),
        session: None,
        model: QWEN.to_owned(),
        tool: Some(line.tool),
        input: line.in_tokens,
        cache_write: 0,
        cache_read: 0,
        output: line.out_tokens,
        ok: Some(line.status == "ok"),
        returned_chars: line.returned_chars,
        thinking: 0,
        seconds: line.seconds.round() as i64,
        tool_calls: Vec::new(),
    })
}
