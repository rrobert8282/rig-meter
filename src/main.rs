#![windows_subsystem = "windows"]

use rig_meter::config::{self, Config};
use slint::{ModelRc, SharedString, VecModel};

slint::include_modules!();

const PAGES: [&str; 8] = [
    "Overview",
    "CPU & GPU",
    "Memory & Storage",
    "Network",
    "Power",
    "Thermals",
    "Processes",
    "Agents",
];

fn main() -> Result<(), slint::PlatformError> {
    // A broken config must never stop the app: fall back to defaults and say so in the window.
    let (_config, status) = match load_config() {
        Ok(config) => (config, SharedString::new()),
        Err(err) => (
            Config::default(),
            format!("Using default settings. {err}").into(),
        ),
    };

    let window = AppWindow::new()?;
    let pages: Vec<SharedString> = PAGES.iter().map(|&page| page.into()).collect();
    window.set_pages(ModelRc::new(VecModel::from(pages)));
    window.set_status(status);
    window.run()
}

fn load_config() -> Result<Config, String> {
    let path = config::default_path().ok_or("No config folder found.")?;
    config::load_or_create(&path)
}
