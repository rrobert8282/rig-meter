//! The agents thread: every 5 seconds it reads what the Claude Code transcripts, the Qwen log, opencode's database and
//! the log of its sandboxed runs gained since last time and sends the new records to the writer.

pub mod claude;
pub mod locate;
pub mod log_file;
pub mod opencode;
pub mod qwen;

use crate::config;
use crate::db::models::UsageRecord;
use crate::db::writer::Message;
use chrono::{Local, Offset};
use std::collections::HashMap;
use std::fs::{self, DirEntry};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// File change notifications don't cross the `\\wsl.localhost` boundary reliably, so poll.
const POLL_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "lives for one line: boxing would only add an allocation"
)]
pub enum Parsed {
    Record(UsageRecord),
    /// Ids of tool calls that failed, from an earlier record.
    FailedCalls(Vec<String>),
    /// A line without usage: most of them.
    Ignored,
    /// A line that should have had usage but couldn't be read. Counted, never fatal.
    Invalid,
}

/// Shared with the UI and the collector thread.
#[derive(Clone, Default)]
pub struct Status {
    /// Lines that couldn't be read, since the app started.
    pub skipped: Arc<AtomicU64>,
    /// Touching a `\\wsl.localhost` path boots WSL, so those logs are only read while it already runs.
    pub wsl_running: Arc<AtomicBool>,
}

#[derive(Default)]
struct Batch {
    records: Vec<UsageRecord>,
    failed_calls: Vec<String>,
    offsets: Vec<(String, i64)>,
}

impl Batch {
    fn add(&mut self, parsed: Parsed, status: &Status) {
        match parsed {
            Parsed::Record(record) => self.records.push(record),
            Parsed::FailedCalls(ids) => self.failed_calls.extend(ids),
            Parsed::Ignored => {}
            Parsed::Invalid => {
                status.skipped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

pub fn spawn(
    paths: config::Agents,
    offsets: HashMap<String, u64>,
    status: Status,
    db: Sender<Message>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("agents".into())
        .spawn(move || run(paths, offsets, status, db))
        .expect("failed to start the agents thread")
}

fn run(
    mut paths: config::Agents,
    mut offsets: HashMap<String, u64>,
    status: Status,
    db: Sender<Message>,
) {
    let mut opencode = opencode::Reader::new(std::env::temp_dir().join("rig-meter"));
    loop {
        if locate::incomplete(&paths) {
            let homes = locate::homes(status.wsl_running.load(Ordering::Relaxed));
            locate::fill_in(&mut paths, &homes);
        }
        let mut batch = Batch::default();
        if reachable(&paths.claude_projects, &status) {
            for path in transcripts(&paths.claude_projects) {
                read(&path, &mut offsets, &mut batch, &status, claude::parse_line);
            }
        }
        // The helpers' logs hold local times without a zone.
        let offset = Local::now().offset().fix();
        if reachable(&paths.qwen_usage, &status) {
            read(
                &paths.qwen_usage,
                &mut offsets,
                &mut batch,
                &status,
                |line| qwen::parse_line(line, offset),
            );
        }
        if reachable(&paths.opencode_runs, &status) {
            read(
                &paths.opencode_runs,
                &mut offsets,
                &mut batch,
                &status,
                |line| opencode::parse_run(line, offset),
            );
        }
        if reachable(&paths.opencode_db, &status) {
            read_opencode(
                &mut opencode,
                &paths.opencode_db,
                &mut offsets,
                &mut batch,
                &status,
            );
        }

        if !batch.offsets.is_empty() {
            let message = Message::Usage {
                records: batch.records,
                failed_calls: batch.failed_calls,
                offsets: batch.offsets,
            };
            if db.send(message).is_err() {
                return;
            }
        }
        thread::sleep(POLL_EVERY);
    }
}

fn reachable(path: &Path, status: &Status) -> bool {
    let in_wsl = path
        .to_string_lossy()
        .to_ascii_lowercase()
        .starts_with(r"\\wsl");
    !in_wsl || status.wsl_running.load(Ordering::Relaxed)
}

fn read(
    path: &Path,
    offsets: &mut HashMap<String, u64>,
    batch: &mut Batch,
    status: &Status,
    parse: impl Fn(&str) -> Parsed,
) {
    let key = path.to_string_lossy().into_owned();
    let start = offsets.get(&key).copied().unwrap_or(0);
    let read = log_file::read_new_lines(path, start, |line| batch.add(parse(line), status));
    if let Some(end) = read.ok().filter(|&end| end != start) {
        batch.offsets.push((key.clone(), end as i64));
        offsets.insert(key, end);
    }
}

/// Its position is the newest `time_updated` read (ms), stored like a byte offset. A database that isn't there
/// (opencode not installed) is simply skipped.
fn read_opencode(
    reader: &mut opencode::Reader,
    path: &Path,
    offsets: &mut HashMap<String, u64>,
    batch: &mut Batch,
    status: &Status,
) {
    let key = path.to_string_lossy().into_owned();
    let start = offsets.get(&key).copied().unwrap_or(0) as i64;
    let read = reader.read_new(path, start, |parsed| batch.add(parsed, status));
    if let Some(end) = read.ok().filter(|&end| end != start) {
        batch.offsets.push((key.clone(), end));
        offsets.insert(key, end as u64);
    }
}

/// `<project>/<session>.jsonl` and `<project>/<session>/subagents/*.jsonl`. Other folders (memory, tool results)
/// hold no usage.
pub fn transcripts(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for project in entries(root).filter(is_dir) {
        for entry in entries(&project.path()) {
            if is_dir(&entry) {
                files.extend(
                    entries(&entry.path().join("subagents"))
                        .map(|e| e.path())
                        .filter(|p| is_jsonl(p)),
                );
            } else if is_jsonl(&entry.path()) {
                files.push(entry.path());
            }
        }
    }
    files
}

fn entries(dir: &Path) -> impl Iterator<Item = DirEntry> {
    fs::read_dir(dir).into_iter().flatten().flatten()
}

fn is_dir(entry: &DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| kind.is_dir())
}

fn is_jsonl(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "jsonl")
}
