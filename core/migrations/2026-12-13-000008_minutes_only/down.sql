ALTER TABLE samples RENAME TO samples_1m;
ALTER TABLE samples_1m RENAME COLUMN value TO avg;
ALTER TABLE samples_1m ADD COLUMN min DOUBLE NOT NULL DEFAULT 0;
ALTER TABLE samples_1m ADD COLUMN max DOUBLE NOT NULL DEFAULT 0;
UPDATE samples_1m SET min = avg, max = avg;

CREATE TABLE samples (
    metric_id INTEGER NOT NULL REFERENCES metrics (id),
    ts BIGINT NOT NULL,
    value DOUBLE NOT NULL,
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
