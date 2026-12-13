//! Claude Code transcripts: one JSON object per line. Only assistant lines with a `usage` object count; every other
//! line and every unknown field is ignored, because the format changes between Claude Code versions.

use super::Parsed;
use crate::db::models::UsageRecord;
use crate::usage::{CLAUDE, SUBAGENT};
use chrono::DateTime;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    timestamp: Option<String>,
    session_id: Option<String>,
    cwd: Option<String>,
    #[serde(default)]
    is_sidechain: bool,
    request_id: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    #[serde(default)]
    model: String,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Usage {
    #[serde(default)]
    input_tokens: i64,
    #[serde(default)]
    cache_creation_input_tokens: i64,
    #[serde(default)]
    cache_read_input_tokens: i64,
    #[serde(default)]
    output_tokens: i64,
}

/// Claude Code writes these for errors and interruptions; they never reached the API.
const SYNTHETIC_MODEL: &str = "<synthetic>";

pub fn parse_line(text: &str) -> Parsed {
    // Most lines are prompts, tool results and bookkeeping: skip them without parsing.
    if !text.contains("\"usage\"") {
        return Parsed::Ignored;
    }
    let Ok(line) = serde_json::from_str::<Line>(text) else {
        return Parsed::Invalid;
    };
    let Some(message) = line.message.filter(|_| line.kind == "assistant") else {
        return Parsed::Ignored;
    };
    let Some(usage) = message.usage.filter(|_| message.model != SYNTHETIC_MODEL) else {
        return Parsed::Ignored;
    };
    let ts = line
        .timestamp
        .as_deref()
        .and_then(|ts| DateTime::parse_from_rfc3339(ts).ok());
    let (Some(ts), Some(dedupe_key)) = (ts, line.request_id.or(message.id)) else {
        return Parsed::Invalid;
    };

    Parsed::Record(UsageRecord {
        dedupe_key,
        ts: ts.timestamp(),
        agent: if line.is_sidechain { SUBAGENT } else { CLAUDE }.to_owned(),
        project: folder_name(line.cwd.as_deref().unwrap_or("unknown")),
        session: line.session_id,
        model: message.model,
        tool: None,
        input: usage.input_tokens,
        cache_write: usage.cache_creation_input_tokens,
        cache_read: usage.cache_read_input_tokens,
        output: usage.output_tokens,
        ok: None,
        returned_chars: 0,
    })
}

/// The last part of a Linux path: `/home/user/code/rig-meter` → `rig-meter`.
pub fn folder_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .to_owned()
}
