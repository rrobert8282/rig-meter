use std::time::{SystemTime, UNIX_EPOCH};

/// One reading of one metric. Keys look like `area.device.measure`, e.g. `cpu.total.load`.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub key: String,
    /// Unix seconds.
    pub ts: i64,
    pub value: f64,
}

impl Sample {
    pub fn new(key: impl Into<String>, ts: i64, value: f64) -> Self {
        Self {
            key: key.into(),
            ts,
            value,
        }
    }
}

pub fn unix_now() -> i64 {
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    since_epoch.as_secs() as i64
}
