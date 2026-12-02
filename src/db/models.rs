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
