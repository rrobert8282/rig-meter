#![windows_subsystem = "windows"]

use rig_meter::config::{self, Config};
use rig_meter::db::{self, writer};
use rig_meter::ui::AppWindow;
use rig_meter::{collectors, ui_bridge};
use slint::winit_030::winit::platform::windows::{Color, WindowAttributesExtWindows};
use slint::winit_030::winit::window::Theme;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::sync::mpsc;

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
    // Problems never stop the app: it runs with what works and says what doesn't.
    let mut problems = Vec::new();
    let config = load_config().unwrap_or_else(|err| {
        problems.push(format!("Using default settings. {err}"));
        Config::default()
    });

    use_dark_title_bar()?;
    let window = AppWindow::new()?;
    let pages: Vec<SharedString> = PAGES.iter().map(|&page| page.into()).collect();
    window.set_pages(ModelRc::new(VecModel::from(pages)));

    let (ui_sender, ui_receiver) = mpsc::channel();
    let (db_sender, db_receiver) = mpsc::channel();
    let writer = match open_database() {
        Ok(conn) => Some(writer::spawn(conn, db_receiver)),
        Err(err) => {
            problems.push(format!("History is not being saved. {err}"));
            None
        }
    };
    collectors::spawn(ui_sender, db_sender);
    let dashboard = ui_bridge::start(&window, ui_receiver, config);

    window.set_status(problems.join("\n").into());
    window.run()?;

    // Dropping the UI side stops the collector, which lets the writer save its last bucket and exit.
    drop(dashboard);
    drop(window);
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    Ok(())
}

/// Windows draws the title bar, and an accent colour set in Windows overrides dark mode, so paint it directly
/// (Windows 11) with the sidebar's colours from `ui/theme.slint`.
fn use_dark_title_bar() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .with_winit_window_attributes_hook(|attributes| {
            attributes
                .with_theme(Some(Theme::Dark))
                .with_title_background_color(Some(Color::from_rgb(0x16, 0x1b, 0x22)))
                .with_title_text_color(Color::from_rgb(0xe6, 0xed, 0xf3))
                .with_border_color(Some(Color::from_rgb(0x2a, 0x33, 0x40)))
        })
        .select()
}

fn load_config() -> Result<Config, String> {
    let path = config::default_path().ok_or("No config folder found.")?;
    config::load_or_create(&path)
}

fn open_database() -> Result<diesel::SqliteConnection, db::Error> {
    let dir = config::data_dir().ok_or("No data folder found.")?;
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("rig-meter.db");
    db::open(&path.to_string_lossy())
}
