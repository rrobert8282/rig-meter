use super::schema::samples;
use diesel::prelude::*;

#[derive(Insertable)]
#[diesel(table_name = samples)]
pub struct NewSample {
    pub metric_id: i32,
    pub ts: i64,
    pub value: f64,
}

/// One minute or hour of a metric.
#[derive(Debug, Clone, Copy, PartialEq, Queryable)]
pub struct Rollup {
    pub ts: i64,
    pub min: f64,
    pub avg: f64,
    pub max: f64,
}

/// One Claude API request or one Qwen tool call.
#[derive(Debug, Clone, Default, PartialEq, Insertable)]
#[diesel(table_name = super::schema::usage_records)]
pub struct UsageRecord {
    pub dedupe_key: String,
    pub ts: i64,
    pub agent: String,
    pub project: String,
    pub session: Option<String>,
    pub model: String,
    pub tool: Option<String>,
    pub input: i64,
    pub cache_write: i64,
    pub cache_read: i64,
    pub output: i64,
    pub ok: Option<bool>,
    pub returned_chars: i64,
    /// Part of `output`.
    pub thinking: i64,
    /// How long a local run took; 0 when unknown.
    pub seconds: i64,
    /// Ids of the tools this request called; stored in `tool_calls`.
    #[diesel(skip_insertion)]
    pub tool_calls: Vec<String>,
}

/// One speed test: measurements, or the error that stopped it.
#[derive(Debug, Clone, Default, PartialEq, Insertable, Queryable, Selectable)]
#[diesel(table_name = super::schema::speed_tests)]
pub struct SpeedTest {
    pub ts: i64,
    pub down_mbps: Option<f64>,
    pub up_mbps: Option<f64>,
    /// Latency on an idle line, and while the download runs (bufferbloat).
    pub idle_ms: Option<f64>,
    pub loaded_ms: Option<f64>,
    /// The Cloudflare data centre that answered, e.g. "LAX".
    pub server: Option<String>,
    pub error: Option<String>,
}

/// One process name's share of the machine: all its instances together.
#[derive(Debug, Clone, PartialEq, Insertable, Queryable, Selectable)]
#[diesel(table_name = super::schema::process_snaps)]
pub struct ProcessRow {
    pub ts: i64,
    pub name: String,
    /// Running instances.
    pub count: i32,
    /// Share of the whole CPU (all cores), 0–100.
    pub cpu_pct: f64,
    /// Private working set, as Task Manager's "Memory" column.
    pub mem_mb: f64,
}

/// Something that happened: an alert raised or cleared, a crash, a sleep.
#[derive(Debug, Clone, PartialEq, Insertable, Queryable, Selectable)]
#[diesel(table_name = super::schema::events)]
pub struct Event {
    pub ts: i64,
    pub kind: String,
    pub subject: String,
    pub message: String,
}
