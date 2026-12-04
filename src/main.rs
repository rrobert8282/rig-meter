#![windows_subsystem = "windows"]

use rig_meter::agents_page::AgentsPage;
use rig_meter::collectors::{self, agents, ping, speedtest};
use rig_meter::config::{self, Config};
use rig_meter::db::{self, network, writer};
use rig_meter::history::History;
use rig_meter::network_page::NetworkPage;
use rig_meter::power_page::PowerPage;
use rig_meter::processes_page::ProcessesPage;
use rig_meter::ui::AppWindow;
use rig_meter::ui_bridge::{self, Pages};
use slint::winit_030::winit::platform::windows::{Color, WindowAttributesExtWindows};
use slint::winit_030::winit::window::Theme;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::collections::HashMap;
use std::sync::mpsc;

fn main() -> Result<(), slint::PlatformError> {
    // Problems never stop the app: it runs with what works and says what doesn't.
    let mut problems = Vec::new();
    let config = load_config().unwrap_or_else(|err| {
        problems.push(format!("Using default settings. {err}"));
        Config::default()
    });

    use_dark_title_bar()?;
    let window = AppWindow::new()?;
    let pages: Vec<SharedString> = ui_bridge::PAGES.iter().map(|&page| page.into()).collect();
    window.set_pages(ModelRc::new(VecModel::from(pages)));

    let (ui_sender, ui_receiver) = mpsc::channel();
    let (db_sender, db_receiver) = mpsc::channel();
    let agents_status = agents::Status::default();
    let hardware = collectors::SharedHardware::default();
    let top_processes = collectors::SharedProcesses::default();

    // The writer's connection first says where the logs were left off and when the last speed test ran; each page
    // that reads history has its own.
    let mut offsets = HashMap::new();
    let mut last_speed_test = None;
    let writer = match open_database() {
        Ok(mut conn) => {
            offsets = db::usage::offsets(&mut conn).unwrap_or_default();
            last_speed_test = network::last_speed_test_ts(&mut conn).unwrap_or_default();
            Some(writer::spawn(conn, db_receiver))
        }
        Err(err) => {
            problems.push(format!("History is not being saved. {err}"));
            None
        }
    };
    let speedtest = speedtest::spawn(
        config.network.speedtest_minutes,
        last_speed_test,
        db_sender.clone(),
    );
    let pages = Pages {
        agents: AgentsPage::new(open_database().ok(), agents_status.skipped.clone()),
        power: PowerPage::new(open_database().ok()),
        network: NetworkPage::new(open_database().ok(), speedtest),
        processes: ProcessesPage::new(open_database().ok()),
        history: History::new(open_database().ok()),
    };

    agents::spawn(
        config.agents.clone(),
        offsets,
        agents_status.clone(),
        db_sender.clone(),
    );
    if ping::spawn(
        config.network.ping_targets.clone(),
        ui_sender.clone(),
        db_sender.clone(),
    )
    .is_none()
        && !config.network.ping_targets.is_empty()
    {
        problems.push("Ping isn't available.".into());
    }
    collectors::spawn(
        ui_sender,
        db_sender.clone(),
        agents_status.wsl_running.clone(),
        hardware.clone(),
        top_processes.clone(),
        &config,
    );
    let dashboard = ui_bridge::start(
        &window,
        ui_receiver,
        config,
        pages,
        hardware,
        top_processes,
        db_sender.clone(),
    );

    window.set_status(problems.join("\n").into());
    window.run()?;

    // Dropping the UI side stops the collector; the writer saves its last bucket and exits.
    drop(dashboard);
    drop(window);
    let _ = db_sender.send(writer::Message::Stop);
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
