pub mod agents_page;
pub mod network_page;
pub mod power_page;
pub mod processes_page;
pub mod settings_page;
pub mod timeline_page;
pub mod ui_bridge;

/// The Rust types Slint generates from `ui/`.
#[allow(clippy::all)]
pub mod ui {
    slint::include_modules!();
}
