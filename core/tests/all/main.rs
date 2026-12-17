//! All the tests in one program. Each file directly in `tests/` would link its own copy of the crate, so new test
//! files go in this folder, with a `mod` line here.

mod agents_detail_test;
mod agents_test;
mod alerts_test;
mod chart_test;
mod collectors_test;
mod config_test;
mod db_test;
mod event_log_test;
mod format_test;
mod hardware_test;
mod history_test;
mod locate_test;
mod network_test;
mod opencode_runs_test;
mod opencode_test;
mod plug_and_week_test;
mod processes_test;
mod runs_test;
mod sensors_test;
mod single_instance_test;
mod startup_test;
mod usage_test;
mod writer_test;
