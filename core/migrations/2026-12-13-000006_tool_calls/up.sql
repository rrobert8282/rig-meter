-- Part of `output`.
ALTER TABLE usage_records ADD COLUMN thinking BIGINT NOT NULL DEFAULT 0;

-- The tools an agent called. The agent's own id for a call means one that's read twice counts once.
CREATE TABLE tool_calls (
    id TEXT PRIMARY KEY NOT NULL,
    record_id INTEGER NOT NULL REFERENCES usage_records (id),
    failed BOOLEAN NOT NULL
) WITHOUT ROWID;

-- Reads the agents' logs once more from the start, to fill the above. Known requests aren't counted again.
DELETE FROM source_offsets WHERE path <> 'windows-event-log';
