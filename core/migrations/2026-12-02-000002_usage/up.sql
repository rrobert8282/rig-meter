-- One row per Claude API request or Qwen tool call.
CREATE TABLE usage_records (
    id INTEGER PRIMARY KEY NOT NULL,
    -- Claude's requestId, or a key built from the Qwen line: re-reading a log never counts anything twice.
    dedupe_key TEXT NOT NULL UNIQUE,
    ts BIGINT NOT NULL,
    agent TEXT NOT NULL,
    project TEXT NOT NULL,
    session TEXT,
    model TEXT NOT NULL,
    tool TEXT,
    input BIGINT NOT NULL,
    cache_write BIGINT NOT NULL,
    cache_read BIGINT NOT NULL,
    output BIGINT NOT NULL,
    ok BOOLEAN,
    returned_chars BIGINT NOT NULL
);

CREATE INDEX usage_records_ts ON usage_records (ts);

-- How far each log file has been read, so a restart doesn't re-read months of transcripts.
CREATE TABLE source_offsets (
    path TEXT PRIMARY KEY NOT NULL,
    byte_offset BIGINT NOT NULL
) WITHOUT ROWID;
