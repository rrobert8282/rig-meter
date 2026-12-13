-- How long a Qwen or opencode-mcp run took; 0 when the log doesn't say.
ALTER TABLE usage_records ADD COLUMN seconds BIGINT NOT NULL DEFAULT 0;

-- What the GPU used during a run. Maintenance fills it in while the raw power samples still exist.
CREATE TABLE run_energy (
    record_id INTEGER PRIMARY KEY NOT NULL REFERENCES usage_records (id),
    gpu_wh DOUBLE NOT NULL
);
