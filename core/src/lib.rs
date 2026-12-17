//! Everything that isn't the window: collectors, database, sums and formatting. It doesn't depend on Slint, so its
//! tests build fast and small.

pub mod alerts;
pub mod chart;
pub mod collectors;
pub mod config;
pub mod db;
pub mod energy;
pub mod format;
pub mod gpu_energy;
pub mod history;
pub mod live;
pub mod network_history;
pub mod notify;
mod registry;
pub mod sample;
pub mod single_instance;
pub mod startup;
pub mod status;
pub mod thermals;
pub mod usage;
mod wide;
