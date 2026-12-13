pub mod agents_page;
pub mod alerts;
pub mod chart;
pub mod collectors;
pub mod config;
pub mod db;
pub mod format;
pub mod history;
pub mod live;
pub mod network_page;
pub mod power_page;
pub mod processes_page;
pub mod sample;
pub mod settings_page;
pub mod startup;
pub mod status;
pub mod thermals;
pub mod ui_bridge;
pub mod usage;

/// The Rust types Slint generates from `ui/`.
#[allow(clippy::all)]
pub mod ui {
    slint::include_modules!();
}
