-- The busiest processes once a minute, grouped by name: every `chrome` instance is one row, with their count.
CREATE TABLE process_snaps (
    ts BIGINT NOT NULL,
    name TEXT NOT NULL,
    count INTEGER NOT NULL,
    cpu_pct DOUBLE NOT NULL,
    mem_mb DOUBLE NOT NULL,
    PRIMARY KEY (ts, name)
) WITHOUT ROWID;
