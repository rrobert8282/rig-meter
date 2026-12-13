-- Metrics are rows, not columns: a new sensor needs no migration.
CREATE TABLE metrics (
    id INTEGER PRIMARY KEY NOT NULL,
    key TEXT NOT NULL UNIQUE
);

-- Raw values, one per 5 seconds. ts is Unix seconds.
CREATE TABLE samples (
    metric_id INTEGER NOT NULL REFERENCES metrics (id),
    ts BIGINT NOT NULL,
    value DOUBLE NOT NULL,
    PRIMARY KEY (metric_id, ts)
) WITHOUT ROWID;

CREATE TABLE samples_1m (
    metric_id INTEGER NOT NULL REFERENCES metrics (id),
    ts BIGINT NOT NULL,
    min DOUBLE NOT NULL,
    avg DOUBLE NOT NULL,
    max DOUBLE NOT NULL,
    PRIMARY KEY (metric_id, ts)
) WITHOUT ROWID;

CREATE TABLE samples_1h (
    metric_id INTEGER NOT NULL REFERENCES metrics (id),
    ts BIGINT NOT NULL,
    min DOUBLE NOT NULL,
    avg DOUBLE NOT NULL,
    max DOUBLE NOT NULL,
    PRIMARY KEY (metric_id, ts)
) WITHOUT ROWID;
