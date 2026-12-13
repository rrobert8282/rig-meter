-- Things that happened, newest last: alerts raised and cleared.
CREATE TABLE events (
    id INTEGER PRIMARY KEY NOT NULL,
    ts BIGINT NOT NULL,
    -- "alert" or "alert_cleared".
    kind TEXT NOT NULL,
    -- What it's about, e.g. "cpu.package.temp" or "drive.C:.used_pct".
    subject TEXT NOT NULL,
    message TEXT NOT NULL
);

CREATE INDEX events_ts ON events (ts);
