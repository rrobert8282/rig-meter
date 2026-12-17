#![windows_subsystem = "windows"]

use rig_core::collectors::{self, agents, background, event_log, ping, speedtest};
use rig_core::config::{self, Config};
use rig_core::db::{self, network, writer};
use rig_core::history::History;
use rig_core::single_instance::{self, Instance};
use rig_core::startup::Startup;
use rig_meter::agents_page::AgentsPage;
use rig_meter::network_page::NetworkPage;
use rig_meter::power_page::PowerPage;
use rig_meter::processes_page::ProcessesPage;
use rig_meter::settings_page::SettingsPage;
use rig_meter::timeline_page::TimelinePage;
use rig_meter::ui::{AppWindow, Theme};
use rig_meter::ui_bridge::{self, Pages};
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::platform::windows::{Color, WindowExtWindows};
use slint::winit_030::winit::window::Theme as TitleBarTheme;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::collections::HashMap;
use std::sync::mpsc;

fn main() -> Result<(), slint::PlatformError> {
    // Kept until the writer has saved its last bucket, so the next copy never opens the history while it's in use.
    let Some(_instance) = Instance::claim(single_instance::NAME) else {
        single_instance::show_open_window();
        return Ok(());
    };
    // Problems never stop the app: it runs with what works and says what doesn't.
    let mut problems = Vec::new();
    let config = load_config().unwrap_or_else(|err| {
        problems.push(format!("Using default settings. {err}"));
        Config::default()
    });

    use_dark_title_bar()?;
    let window = AppWindow::new()?;
    let theme = window.global::<Theme>();
    theme.set_terminal(config.ui.terminal);
    theme.set_scanlines(config.ui.scanlines);
    window.on_look_changed({
        let window = window.as_weak();
        move || {
            if let Some(window) = window.upgrade() {
                paint_title_bar(&window);
                save_look(&window.global::<Theme>());
            }
        }
    });
    // The title bar can be painted once Windows has made the window.
    let opened = window.as_weak();
    let _ = slint::spawn_local(async move {
        if let Some(window) = opened.upgrade()
            && window.window().winit_window().await.is_ok()
        {
            paint_title_bar(&window);
        }
    });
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
        agents: AgentsPage::new(open_database().ok(), agents_status.skipped.clone(), &config),
        power: PowerPage::new(open_database().ok()),
        network: NetworkPage::new(open_database().ok(), speedtest),
        processes: ProcessesPage::new(open_database().ok()),
        timeline: TimelinePage::new(open_database().ok(), &config),
        settings: SettingsPage::new(Startup::for_this_app().ok()),
        history: History::new(open_database().ok()),
    };

    let events_read_to = offsets.remove(event_log::OFFSET_KEY);
    background::spawn(
        events_read_to.map(|micros| micros as i64),
        config.power.plug_url.clone(),
        hardware.clone(),
        ui_sender.clone(),
        db_sender.clone(),
    );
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

fn use_dark_title_bar() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .with_winit_window_attributes_hook(|attributes| {
            attributes.with_theme(Some(TitleBarTheme::Dark))
        })
        .select()
}

/// Windows draws the title bar, and an accent colour set in Windows overrides dark mode, so paint it directly
/// (Windows 11) with the sidebar's colours from `ui/theme.slint`.
fn paint_title_bar(window: &AppWindow) {
    let theme = window.global::<Theme>();
    let rgb = |color: slint::Color| Color::from_rgb(color.red(), color.green(), color.blue());
    let (background, text, border) = (
        rgb(theme.get_surface()),
        rgb(theme.get_text()),
        rgb(theme.get_border()),
    );
    window.window().with_winit_window(|window| {
        window.set_title_background_color(Some(background));
        window.set_title_text_color(text);
        window.set_border_color(Some(border));
    });
}

/// Keeps the look for the next start.
fn save_look(theme: &Theme) {
    let _ = config::update(|config| {
        config.ui.terminal = theme.get_terminal();
        config.ui.scanlines = theme.get_scanlines();
    });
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
