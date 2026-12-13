-- One row per speed test. A failed test keeps its error and has no measurements.
CREATE TABLE speed_tests (
    id INTEGER PRIMARY KEY NOT NULL,
    ts BIGINT NOT NULL,
    down_mbps DOUBLE,
    up_mbps DOUBLE,
    idle_ms DOUBLE,
    loaded_ms DOUBLE,
    server TEXT,
    error TEXT
);

CREATE INDEX speed_tests_ts ON speed_tests (ts);
