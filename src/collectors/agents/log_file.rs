//! Reading log files that only grow, a few new lines at a time.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

/// Calls `on_line` for each complete line added to `path` since byte `offset` and returns the offset to continue
/// from. A file shorter than `offset` was replaced, so it's read from the start. A last line without a newline is
/// still being written: it's left for the next call.
pub fn read_new_lines(path: &Path, offset: u64, mut on_line: impl FnMut(&str)) -> io::Result<u64> {
    // Checking the size first keeps the common case, nothing new, to one cheap call.
    let len = fs::metadata(path)?.len();
    let start = if len < offset { 0 } else { offset };
    if len == start {
        return Ok(start);
    }

    let mut reader = BufReader::new(File::open(path)?);
    reader.seek(SeekFrom::Start(start))?;
    let mut position = start;
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = reader.read_until(b'\n', &mut line)?;
        if read == 0 || line.last() != Some(&b'\n') {
            return Ok(position);
        }
        position += read as u64;
        on_line(String::from_utf8_lossy(&line).trim_end());
    }
}
