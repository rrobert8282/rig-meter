//! The green / amber / red status dots.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok = 0,
    Warning = 1,
    Critical = 2,
}

/// For values where higher is worse. A value exactly at a threshold counts as past it.
pub fn level(value: f64, warning: f64, critical: f64) -> Level {
    if value >= critical {
        Level::Critical
    } else if value >= warning {
        Level::Warning
    } else {
        Level::Ok
    }
}
