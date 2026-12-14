//! Claude Code transcripts: one JSON object per line. Only assistant lines with a `usage` object count; every other
//! line and every unknown field is ignored, because the format changes between Claude Code versions. The exception:
//! results of tool calls that failed.

use super::Parsed;
use crate::db::models::UsageRecord;
use crate::usage::{CLAUDE, SUBAGENT};
use chrono::DateTime;
use serde::Deserialize;
use serde::de::IgnoredAny;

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
    content: Option<Content>,
}

/// A prompt typed by the user is plain text; everything else is a list of blocks.
#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Blocks(Vec<Block>),
    Other(IgnoredAny),
}

#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    /// Of a `tool_use` block.
    id: Option<String>,
    /// Of a `tool_result` block.
    tool_use_id: Option<String>,
    is_error: Option<bool>,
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
    output_tokens_details: Option<OutputDetails>,
}

#[derive(Deserialize)]
struct OutputDetails {
    #[serde(default)]
    thinking_tokens: i64,
}

/// Claude Code writes these for errors and interruptions; they never reached the API.
const SYNTHETIC_MODEL: &str = "<synthetic>";

pub fn parse_line(text: &str) -> Parsed {
    // Most lines are prompts, tool results and bookkeeping: skip them without parsing.
    if !text.contains("\"usage\"") && !text.contains("\"is_error\":true") {
        return Parsed::Ignored;
    }
    let Ok(line) = serde_json::from_str::<Line>(text) else {
        return Parsed::Invalid;
    };
    match line.kind.as_str() {
        "assistant" => request(line),
        "user" => failed_calls(line),
        _ => Parsed::Ignored,
    }
}

fn request(line: Line) -> Parsed {
    let Some(message) = line.message else {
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
    let tool_calls = blocks(message.content)
        .into_iter()
        .filter(|block| block.kind == "tool_use")
        .filter_map(|block| block.id)
        .collect();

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
        thinking: usage
            .output_tokens_details
            .map_or(0, |details| details.thinking_tokens),
        seconds: 0,
        tool_calls,
    })
}

fn failed_calls(line: Line) -> Parsed {
    let failed: Vec<String> = blocks(line.message.and_then(|message| message.content))
        .into_iter()
        .filter(|block| block.kind == "tool_result" && block.is_error == Some(true))
        .filter_map(|block| block.tool_use_id)
        .collect();
    if failed.is_empty() {
        Parsed::Ignored
    } else {
        Parsed::FailedCalls(failed)
    }
}

fn blocks(content: Option<Content>) -> Vec<Block> {
    match content {
        Some(Content::Blocks(blocks)) => blocks,
        Some(Content::Other(_)) | None => Vec::new(),
    }
}

/// The last part of a Linux or Windows path: `/home/user/code/rig-meter` → `rig-meter`.
pub fn folder_name(path: &str) -> String {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_owned()
}
