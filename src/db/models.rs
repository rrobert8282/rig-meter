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
#[derive(Debug, Clone, PartialEq, Insertable)]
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
}
