//! opencode's own SQLite database (`~/.local/share/opencode/opencode.db`): one row per message, with token counts on
//! assistant messages.
//!
//! The database is live and in WAL mode, with recent messages still in `opencode.db-wal`. SQLite can't share a WAL
//! database across the `\\wsl.localhost` boundary, so the two files are copied to a local folder when they change
//! and the copy is read. Messages are read from where the last pass stopped (`time_updated`, in ms, kept in
//! `source_offsets` like a log file's byte offset); a message still being written is read again when it changes,
//! and the store keeps its largest counts.
//!
//! The opencode-mcp helper runs opencode in a sandbox with a throwaway home folder, so those messages never reach this
//! database. The helper logs each run's totals itself; `parse_run` reads that log.

use super::claude::folder_name;
use super::{Parsed, qwen};
use crate::db::models::UsageRecord;
use crate::usage::{OPENCODE, QWEN};
use chrono::FixedOffset;
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Text};
use serde::Deserialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Deserialize)]
struct Message {
    role: String,
    #[serde(rename = "modelID", default)]
    model_id: String,
    #[serde(default)]
    path: MessagePath,
    #[serde(default)]
    tokens: Tokens,
    time: Time,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct MessagePath {
    cwd: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Tokens {
    input: i64,
    output: i64,
    reasoning: i64,
    cache: Cache,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Cache {
    read: i64,
    write: i64,
}

#[derive(Deserialize)]
struct Time {
    /// Unix milliseconds.
    created: i64,
}

/// One `message` row's JSON. User messages and assistant messages without tokens (a failed call) count nothing.
pub fn parse_message(id: &str, session: &str, data: &str) -> Parsed {
    let Ok(message) = serde_json::from_str::<Message>(data) else {
        return Parsed::Invalid;
    };
    let tokens = &message.tokens;
    let total =
        tokens.input + tokens.output + tokens.reasoning + tokens.cache.read + tokens.cache.write;
    if message.role != "assistant" || total == 0 {
        return Parsed::Ignored;
    }
    Parsed::Record(UsageRecord {
        dedupe_key: format!("opencode:{id}"),
        ts: message.time.created.div_euclid(1000),
        agent: OPENCODE.to_owned(),
        project: folder_name(&message.path.cwd),
        session: Some(session.to_owned()),
        model: message.model_id,
        tool: None,
        input: tokens.input,
        cache_write: tokens.cache.write,
        cache_read: tokens.cache.read,
        // Reasoning tokens are generated, and billed, as output.
        output: tokens.output + tokens.reasoning,
        ok: None,
        returned_chars: 0,
        thinking: tokens.reasoning,
        seconds: 0,
        tool_calls: Vec::new(),
    })
}

/// One line of the opencode-mcp log, which has the Qwen log's format: one sandboxed run with its total tokens.
pub fn parse_run(text: &str, offset: FixedOffset) -> Parsed {
    let call = match qwen::parse_line(text, offset) {
        Parsed::Record(call) => call,
        other => return other,
    };
    // Like a failed call in the database.
    if call.input + call.output == 0 {
        return Parsed::Ignored;
    }
    let key = call.dedupe_key.replacen(QWEN, OPENCODE, 1);
    Parsed::Record(UsageRecord {
        agent: OPENCODE.to_owned(),
        // Each run is its own session; the log doesn't name the model, so the tool stands in.
        session: Some(key.clone()),
        dedupe_key: key,
        model: call.tool.clone().unwrap_or_default(),
        ..call
    })
}

#[derive(QueryableByName)]
struct Row {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    session_id: String,
    #[diesel(sql_type = BigInt)]
    time_updated: i64,
    #[diesel(sql_type = Text)]
    data: String,
}

/// A file's modification time and length.
type FileState = (Option<SystemTime>, u64);

/// Copies the database when it changed and reads it from there.
pub struct Reader {
    source: PathBuf,
    copy_dir: PathBuf,
    /// Modification time and length of the database and its WAL at the last copy.
    copied: Option<[FileState; 2]>,
}

impl Reader {
    pub fn new(source: PathBuf, copy_dir: PathBuf) -> Self {
        Self {
            source,
            copy_dir,
            copied: None,
        }
    }

    /// Messages changed after `since` (ms), each passed to `found`. Returns the new `since`, unchanged when nothing
    /// changed. A missing database is an error; the caller treats it as "nothing yet".
    pub fn read_new(
        &mut self,
        since: i64,
        mut found: impl FnMut(Parsed),
    ) -> Result<i64, crate::db::Error> {
        let Some((copy, state)) = self.copy_if_changed()? else {
            return Ok(since);
        };
        let mut conn = SqliteConnection::establish(&copy.to_string_lossy())?;
        let rows: Vec<Row> = diesel::sql_query(
            "SELECT id, session_id, time_updated, data FROM message WHERE time_updated > ? ORDER BY time_updated",
        )
        .bind::<BigInt, _>(since)
        .load(&mut conn)?;
        let mut last = since;
        for row in rows {
            found(parse_message(&row.id, &row.session_id, &row.data));
            last = last.max(row.time_updated);
        }
        // Only now: a copy that couldn't be read is copied and read again next time.
        self.copied = Some(state);
        Ok(last)
    }

    /// The copy's path and the source's state when it changed since the last read (or there's none yet).
    fn copy_if_changed(&self) -> io::Result<Option<(PathBuf, [FileState; 2])>> {
        let wal = with_suffix(&self.source, "-wal");
        let state = [stat(&self.source)?, stat(&wal).unwrap_or((None, 0))];
        if self.copied == Some(state) {
            return Ok(None);
        }
        fs::create_dir_all(&self.copy_dir)?;
        let copy = self.copy_dir.join("opencode.db");
        let copy_wal = with_suffix(&copy, "-wal");
        // A stale shared-memory index from the last copy would describe the old WAL.
        let _ = fs::remove_file(with_suffix(&copy, "-shm"));
        fs::copy(&self.source, &copy)?;
        if fs::copy(&wal, &copy_wal).is_err() {
            let _ = fs::remove_file(&copy_wal);
        }
        Ok(Some((copy, state)))
    }
}

fn stat(path: &Path) -> io::Result<FileState> {
    let meta = fs::metadata(path)?;
    Ok((meta.modified().ok(), meta.len()))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}
