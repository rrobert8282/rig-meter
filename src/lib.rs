pub mod agents_page;
pub mod chart;
pub mod collectors;
pub mod config;
pub mod db;
pub mod format;
pub mod live;
pub mod power_page;
pub mod sample;
pub mod status;
pub mod thermals;
pub mod ui_bridge;
pub mod usage;

/// The Rust types Slint generates from `ui/`.
#[allow(clippy::all)]
pub mod ui {
    slint::include_modules!();
}
