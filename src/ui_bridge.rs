//! Feeds the window: once a second it drains the collector's batches and fills the visible page.
//! With the `*_page.rs` files, the only code that knows Slint's generated types.

use crate::agents_page::AgentsPage;
use crate::network_page::NetworkPage;
use crate::power_page::PowerPage;
use crate::processes_page::ProcessesPage;
use crate::settings_page::SettingsPage;
use crate::timeline_page::TimelinePage;
use crate::ui::{Alert, AppWindow, Bar, Fact, ThermalRow, Tile};
use rig_core::alerts::{self, Alerts, Change};
use rig_core::collectors::gpu::Limit;
use rig_core::collectors::lhm::DriveHealth;
use rig_core::collectors::{Hardware, LhmState, SharedHardware, SharedProcesses};
use rig_core::config::Config;
use rig_core::db::writer::Message;
use rig_core::history::{History, Range};
use rig_core::live::{Live, WINDOW};
use rig_core::network_history::{Traffic, internet_target};
use rig_core::notify::Notifier;
use rig_core::sample::Sample;
use rig_core::status::level;
use rig_core::usage::Worker;
use rig_core::{chart, format, thermals};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

/// Sidebar entries; their order is the page numbers below and in `ui/app.slint`.
pub const PAGES: [&str; 10] = [
    "Overview",
    "CPU & GPU",
    "Memory & Storage",
    "Network",
    "Power",
    "Thermals",
    "Processes",
    "Agents",
    "Timeline",
    "Settings",
];

const OVERVIEW: i32 = 0;
const CPU: i32 = 1;
const MEMORY_STORAGE: i32 = 2;
const NETWORK: i32 = 3;
const POWER: i32 = 4;
const THERMALS: i32 = 5;
const PROCESSES: i32 = 6;
const AGENTS: i32 = 7;
const TIMELINE: i32 = 8;
const SETTINGS: i32 = 9;
/// These pages read the database, which only changes every few seconds.
const DATABASE_PAGES: [i32; 2] = [AGENTS, TIMELINE];
const DATABASE_EVERY_TICKS: u32 = 5;
const MB: f64 = 1_048_576.0;
const GB: f64 = 1_073_741_824.0;
const NO_VALUE: &str = "—";

/// The pages that keep state of their own (a database connection, a selection).
pub struct Pages {
    pub agents: AgentsPage,
    pub power: PowerPage,
    pub network: NetworkPage,
    pub processes: ProcessesPage,
    pub timeline: TimelinePage,
    pub settings: SettingsPage,
    /// The range picked in the top bar, for every history chart.
    pub history: History,
}

struct State {
    live: Live,
    samples: Receiver<Vec<Sample>>,
    config: Config,
    pages: Pages,
    hardware: SharedHardware,
    top: SharedProcesses,
    alerts: Alerts,
    /// Where raised and cleared alerts are stored.
    events: Sender<Message>,
    notifier: Option<Notifier>,
    ticks: u32,
}

/// Updates the window until the returned timer is dropped.
pub fn start(
    window: &AppWindow,
    samples: Receiver<Vec<Sample>>,
    config: Config,
    pages: Pages,
    hardware: SharedHardware,
    top: SharedProcesses,
    events: Sender<Message>,
) -> Timer {
    let state = Rc::new(RefCell::new(State {
        live: Live::default(),
        samples,
        config,
        pages,
        hardware,
        top,
        alerts: Alerts::default(),
        events,
        notifier: Notifier::new(),
        ticks: 0,
    }));

    // Fill a newly opened page right away instead of on the next tick.
    window.on_page_changed({
        let state = state.clone();
        let window = window.as_weak();
        move || {
            if let Some(window) = window.upgrade() {
                show(&window, &mut state.borrow_mut());
            }
        }
    });

    window.on_agents_changed({
        let state = state.clone();
        let window = window.as_weak();
        move || {
            if let Some(window) = window.upgrade() {
                state.borrow_mut().pages.agents.refresh(&window);
            }
        }
    });

    window.on_agents_sort({
        let state = state.clone();
        let window = window.as_weak();
        move |column| {
            if let Some(window) = window.upgrade() {
                state
                    .borrow_mut()
                    .pages
                    .agents
                    .sort_by(&window, column as usize);
            }
        }
    });

    window.on_range_changed({
        let state = state.clone();
        let window = window.as_weak();
        move || {
            if let Some(window) = window.upgrade() {
                let range = Range::from_index(window.get_range());
                window.set_range_span(range.span().into());
                let mut state = state.borrow_mut();
                state.pages.history.set_range(range);
                show(&window, &mut state);
            }
        }
    });

    window.on_run_speed_test({
        let state = state.clone();
        move || state.borrow().pages.network.run_test()
    });

    window.on_processes_pick({
        let state = state.clone();
        let window = window.as_weak();
        move |fraction| {
            if let Some(window) = window.upgrade() {
                let mut state = state.borrow_mut();
                state.pages.processes.pick(fraction);
                show(&window, &mut state);
            }
        }
    });

    window.on_processes_now({
        let state = state.clone();
        let window = window.as_weak();
        move || {
            if let Some(window) = window.upgrade() {
                let mut state = state.borrow_mut();
                state.pages.processes.show_now();
                show(&window, &mut state);
            }
        }
    });

    window.on_launch_on_startup_changed({
        let state = state.clone();
        let window = window.as_weak();
        move |enabled| {
            if let Some(window) = window.upgrade() {
                let state = state.borrow();
                state
                    .pages
                    .settings
                    .set_launch_on_startup(&window, &state.config, enabled);
            }
        }
    });

    window.on_notifications_changed({
        let state = state.clone();
        let window = window.as_weak();
        move |enabled| {
            if let Some(window) = window.upgrade() {
                let state = &mut *state.borrow_mut();
                state
                    .pages
                    .settings
                    .set_notifications(&window, &mut state.config, enabled);
            }
        }
    });

    let timer = Timer::default();
    let window = window.as_weak();
    let mut was_minimized = false;
    timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        let mut guard = state.borrow_mut();
        let state = &mut *guard;
        state.ticks = state.ticks.wrapping_add(1);
        let mut received = false;
        for batch in state.samples.try_iter() {
            state.live.push(batch);
            received = true;
        }
        let Some(window) = window.upgrade() else {
            return;
        };
        if received {
            check_alerts(state);
        }
        // Nobody sees the page while it's minimised, and it must not show old values once it's back.
        if window.window().is_minimized() {
            was_minimized = true;
            return;
        }
        let restored = std::mem::take(&mut was_minimized);
        if received || restored {
            show_status(&window, state);
        }
        let due = if DATABASE_PAGES.contains(&window.get_current_page()) {
            state.ticks.is_multiple_of(DATABASE_EVERY_TICKS)
        } else {
            received
        };
        if due || restored {
            show(&window, state);
        }
    });
    timer
}

/// Checks the thresholds against the newest readings, and stores and notifies what changed.
fn check_alerts(state: &mut State) {
    let now = state.live.now();
    let last_test = state.pages.network.last_test().cloned();
    let hardware = read(&state.hardware);
    let breaches = alerts::breaches(&state.live, &hardware, &state.config, last_test.as_ref());
    let hold = i64::from(state.config.alerts.hold_seconds);
    let changes = state.alerts.update(now, breaches, hold);
    if changes.is_empty() {
        return;
    }
    let all_clear = state.alerts.active().is_empty();
    notify(state, &changes, all_clear);
    let events = changes.iter().map(|change| alerts::event(change, now));
    let _ = state.events.send(Message::Events {
        events: events.collect(),
        offsets: Vec::new(),
    });
}

/// The active alerts and the time of the newest readings, which every page shows.
fn show_status(window: &AppWindow, state: &State) {
    let active = state
        .alerts
        .active()
        .into_iter()
        .map(|breach| Alert {
            message: breach.message.into(),
            level: breach.level as i32,
        })
        .collect();
    set_list(window.get_alerts(), active, |model| {
        window.set_alerts(model)
    });
    let updated = chrono::DateTime::from_timestamp(state.live.now(), 0)
        .map(|time| {
            format!(
                "Updated {}",
                time.with_timezone(&chrono::Local).format("%H:%M:%S")
            )
        })
        .unwrap_or_default();
    window.set_updated(updated.into());
}

/// Raised alerts as one Windows notification; its icon goes once every alert is over.
fn notify(state: &mut State, changes: &[Change], all_clear: bool) {
    let Some(notifier) = state.notifier.as_mut() else {
        return;
    };
    let raised: Vec<&str> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Raised(breach) => Some(breach.message.as_str()),
            Change::Cleared(_) => None,
        })
        .collect();
    if all_clear {
        notifier.clear();
    } else if state.config.alerts.notifications && !raised.is_empty() {
        notifier.show("rig-meter alert", &raised.join("\n"));
    }
}

/// Only the visible page is built: hidden charts would cost CPU for nothing.
fn show(window: &AppWindow, state: &mut State) {
    let live = &state.live;
    let history = &mut state.pages.history;
    let hardware = read(&state.hardware);
    let config = &state.config;
    match window.get_current_page() {
        OVERVIEW => {
            state.pages.power.refresh();
            window.set_cpu_tile(cpu_tile(live, history, config));
            window.set_gpu_tile(gpu_tile(live, history, &hardware, config));
            window.set_memory_tile(memory_tile(live, history));
            window.set_storage_tile(storage_tile(live, history, config));
            let today = state.pages.network.today();
            window.set_network_tile(network_tile(live, history, config, today));
            let today_kwh = state.pages.power.today_kwh();
            window.set_power_tile(power_tile(live, history, today_kwh, &hardware, config));
        }
        CPU => show_cpu_gpu(window, live, history, &hardware, config),
        MEMORY_STORAGE => show_memory_storage(window, live, history, &hardware, config),
        NETWORK => state
            .pages
            .network
            .show(window, live, history, &hardware, config),
        POWER => state.pages.power.show(
            window,
            live,
            history,
            config,
            &hardware,
            &lhm_note(&hardware),
        ),
        THERMALS => show_thermals(window, live, &hardware, config),
        PROCESSES => {
            let top = state.top.lock().map(|top| top.clone()).unwrap_or_default();
            state.pages.processes.show(window, live, &top);
        }
        AGENTS => state.pages.agents.refresh(window),
        TIMELINE => state.pages.timeline.refresh(window),
        SETTINGS => state.pages.settings.show(window, config),
        _ => {}
    }
    let error = state
        .pages
        .history
        .error()
        .map(|error| format!("Couldn't read history: {error}"));
    window.set_history_error(error.unwrap_or_default().into());
}

fn read(hardware: &SharedHardware) -> Hardware {
    hardware
        .lock()
        .map(|hardware| hardware.clone())
        .unwrap_or_default()
}

/// Empty while LHM answers, or before the first try.
fn lhm_note(hardware: &Hardware) -> String {
    match &hardware.lhm {
        LhmState::NotRunning(err) => format!(
            "LibreHardwareMonitor not running ({err}): CPU temperature, power and clock, fans and the power \
             estimate need it. Run it as administrator with Options → Remote Web Server on; see the README."
        ),
        _ => String::new(),
    }
}

fn cpu_tile(live: &Live, history: &mut History, config: &Config) -> Tile {
    let load = live.latest("cpu.total.load");
    let temp = live.latest("cpu.package.temp");
    let uptime = live
        .latest("system.uptime")
        .map(|seconds| format!(" · up {}", format::duration(seconds as u64)))
        .unwrap_or_default();
    let temp_text = temp
        .map(|c| format!(" · {}", format::celsius(c)))
        .unwrap_or_default();
    let (line, area) = sparkline(&history.values(live, "cpu.total.load"), 100.0);
    Tile {
        title: "CPU".into(),
        value: or_dash(load.map(format::percent)),
        detail: format!("{} threads{temp_text}{uptime}", core_count(live)).into(),
        line,
        area,
        level: level_of(load, 85.0, 95.0).max(temp_level(temp, config)),
    }
}

fn gpu_tile(live: &Live, history: &mut History, hardware: &Hardware, config: &Config) -> Tile {
    let load = live.latest("gpu.load");
    let temp = live.latest("gpu.temp");
    let detail = [
        temp.map(format::celsius),
        live.latest("gpu.power").map(format::watts),
        hardware.gpu_name.clone(),
    ];
    let (line, area) = sparkline(&history.values(live, "gpu.load"), 100.0);
    Tile {
        title: "GPU".into(),
        value: or_dash(load.map(format::percent)),
        detail: detail
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
            .into(),
        line,
        area,
        level: temp_level(temp, config),
    }
}

fn power_tile(
    live: &Live,
    history: &mut History,
    today_kwh: Option<f64>,
    hardware: &Hardware,
    config: &Config,
) -> Tile {
    let watts = history.values(live, "power.system");
    let today = today_kwh.map(|kwh| {
        let cost = rig_core::collectors::power::cost(kwh, config.power.price_per_kwh)
            .map(|cost| format!(" · {}", format::money(cost, &config.power.currency)))
            .unwrap_or_default();
        format!("today {}{cost}", format::kwh(kwh))
    });
    let (line, area) = sparkline(
        &watts,
        chart::scale(&watts, config.power.baseline_watts + 50.0),
    );
    Tile {
        title: format!("Power ({})", hardware.power_source()).into(),
        value: or_dash(live.latest("power.system").map(format::watts)),
        detail: today.unwrap_or_default().into(),
        line,
        area,
        level: 0,
    }
}

fn memory_tile(live: &Live, history: &mut History) -> Tile {
    let used = live.latest("memory.used");
    let total = live.latest("memory.total").unwrap_or(0.0);
    let wsl = live
        .latest("memory.wsl")
        .filter(|&mb| mb > 0.0)
        .map(|mb| format!(" · WSL {}", format::bytes(mb * MB)))
        .unwrap_or_default();
    let (line, area) = sparkline(&history.values(live, "memory.used"), total);
    Tile {
        title: "Memory".into(),
        value: or_dash(used.map(|mb| format::bytes(mb * MB))),
        detail: format!("of {}{wsl}", format::bytes(total * MB)).into(),
        line,
        area,
        level: level_of(used.map(|mb| mb / total * 100.0), 85.0, 95.0),
    }
}

fn storage_tile(live: &Live, history: &mut History, config: &Config) -> Tile {
    let fullest = live
        .names("drive")
        .into_iter()
        .filter_map(|drive| Some((live.latest(&format!("drive.{drive}.used_pct"))?, drive)))
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let (line, area) = sparkline(&history.values(live, "disk.total.active"), 100.0);
    let (value, detail, level) = match fullest {
        Some((used_pct, drive)) => {
            let free = live
                .latest(&format!("drive.{drive}.free_gb"))
                .unwrap_or(0.0);
            let detail = format!("{drive} · {} free", format::bytes(free * GB));
            (
                format!("{} full", format::percent(used_pct)),
                detail,
                drive_level(used_pct, config),
            )
        }
        None => (NO_VALUE.to_owned(), String::new(), 0),
    };
    Tile {
        title: "Storage".into(),
        value: value.into(),
        detail: detail.into(),
        line,
        area,
        level,
    }
}

fn network_tile(
    live: &Live,
    history: &mut History,
    config: &Config,
    today: Option<Traffic>,
) -> Tile {
    let Some(interface) = busiest_interface(live) else {
        return Tile {
            title: "Network".into(),
            value: NO_VALUE.into(),
            ..Default::default()
        };
    };
    let down = history.values(live, &format!("net.{interface}.down"));
    let down_now = live.latest(&format!("net.{interface}.down")).unwrap_or(0.0);
    let up = live.latest(&format!("net.{interface}.up")).unwrap_or(0.0);
    let internet = internet_target(config);
    let ping = internet.and_then(|target| live.latest(&format!("ping.{target}.latency")));
    let loss = internet.and_then(|target| live.latest(&format!("ping.{target}.loss")));
    let detail = [
        Some(format!("↑ {}", format::mbit(up))),
        ping.map(|ms| format!("ping {}", format::ms(ms))),
        today.map(|traffic| format!("{} today", format::bytes(traffic.total()))),
    ];
    let (line, area) = sparkline(&down, chart::scale(&down, 1.0));
    Tile {
        title: "Network".into(),
        value: format!("↓ {}", format::mbit(down_now)).into(),
        detail: detail
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
            .into(),
        line,
        area,
        level: level_of(
            loss,
            config.alerts.packet_loss_pct / 2.0,
            config.alerts.packet_loss_pct,
        ),
    }
}

fn show_cpu_gpu(
    window: &AppWindow,
    live: &Live,
    history: &mut History,
    hardware: &Hardware,
    config: &Config,
) {
    let cores = (0..core_count(live))
        .map(|i| {
            let load = live.latest(&format!("cpu.core{i}.load")).unwrap_or(0.0);
            Bar {
                label: (i + 1).to_string().into(),
                fraction: (load / 100.0) as f32,
                text: format::percent(load).into(),
                level: 0,
            }
        })
        .collect();
    set_list(window.get_cores(), cores, |model| window.set_cores(model));

    let (line, area) = sparkline(&history.values(live, "cpu.total.load"), 100.0);
    window.set_cpu_line(line);
    window.set_cpu_area(area);
    let (line, area) = sparkline(&history.values(live, "gpu.load"), 100.0);
    window.set_gpu_line(line);
    window.set_gpu_area(area);
    let cpu_temp = history.values(live, "cpu.package.temp");
    window.set_cpu_temp_line(chart::line_path(&cpu_temp, WINDOW, 100.0).into());
    let gpu_temp = history.values(live, "gpu.temp");
    window.set_gpu_temp_line(chart::line_path(&gpu_temp, WINDOW, 100.0).into());
    // Flags are 0 or 1: an area scaled to 1 fills the chart's height wherever the CPU throttled. Over a range,
    // a slot's height is the share of its time spent throttling.
    let throttling = history.values(live, "cpu.throttling");
    window.set_throttle_marks(chart::marks_path(&throttling, WINDOW).into());
    let claude = history.activity(Worker::Claude);
    window.set_claude_marks(chart::marks_path(&claude, WINDOW).into());
    let local = history.activity(Worker::Local);
    window.set_local_marks(chart::marks_path(&local, WINDOW).into());

    let throttling = live.latest("cpu.throttling").map(|flag| {
        if flag > 0.0 {
            "Yes".to_owned()
        } else {
            "No".to_owned()
        }
    });
    let cpu_facts = vec![
        fact("Model", hardware.cpu_name.clone()),
        fact("Load", live.latest("cpu.total.load").map(format::percent)),
        fact(
            "Clock (fastest core)",
            live.latest("cpu.clock").map(format::clock),
        ),
        fact(
            "Temperature",
            live.latest("cpu.package.temp").map(format::celsius),
        ),
        fact(
            "Package power",
            live.latest("cpu.package.power").map(format::watts),
        ),
        fact("Throttling", throttling),
        fact("Threads", Some(core_count(live).to_string())),
        fact(
            "Uptime",
            live.latest("system.uptime")
                .map(|s| format::duration(s as u64)),
        ),
    ];
    set_list(window.get_cpu_facts(), cpu_facts, |model| {
        window.set_cpu_facts(model)
    });

    let mb = |key: &str| live.latest(key).map(|mb| format::bytes(mb * MB));
    let vram = mb("gpu.vram.used").map(|used| match mb("gpu.vram.total") {
        Some(total) => format!("{used} of {total}"),
        None => used,
    });
    let gpu_name = hardware
        .gpu_name
        .clone()
        .map(|name| match hardware.gpu_source {
            Some(source) => format!("{name} ({source})"),
            None => name,
        });
    let gpu_power = live.latest("gpu.power").map(|watts| {
        let limit = hardware
            .gpu_power_limit
            .map(|limit| format!(" of {}", format::watts(limit)))
            .unwrap_or_default();
        format!("{}{limit}", format::watts(watts))
    });
    let gpu_limit = match hardware.gpu_limit {
        Some(Limit::Power) => "Power limit",
        Some(Limit::Heat) => "Heat",
        None => "Nothing",
    };
    let gpu_facts = vec![
        fact("Model", gpu_name),
        fact("Load", live.latest("gpu.load").map(format::percent)),
        fact("Memory", vram),
        fact("Clock", live.latest("gpu.clock").map(format::clock)),
        fact(
            "Memory clock",
            live.latest("gpu.memory_clock").map(format::clock),
        ),
        fact("Temperature", live.latest("gpu.temp").map(format::celsius)),
        fact("Power", gpu_power),
        fact("Fan", live.latest("gpu.fan").map(format::percent)),
        // Only NVML says what limits the clock, and it always reports the power limit too.
        fact(
            "Clock held back by",
            hardware.gpu_power_limit.map(|_| gpu_limit.to_owned()),
        ),
    ];
    set_list(window.get_gpu_facts(), gpu_facts, |model| {
        window.set_gpu_facts(model)
    });

    let mut notes = vec![lhm_note(hardware)];
    let temp_alert = live
        .latest("cpu.package.temp")
        .into_iter()
        .chain(live.latest("gpu.temp"))
        .any(|c| c >= config.alerts.temp_c);
    if temp_alert {
        notes.push(format!(
            "CPU or GPU at or above {}.",
            format::celsius(config.alerts.temp_c)
        ));
    }
    notes.retain(|note| !note.is_empty());
    window.set_cpu_note(notes.join(" ").into());
}

fn show_thermals(window: &AppWindow, live: &Live, hardware: &Hardware, config: &Config) {
    let (left, right) = thermals::columns(thermals::rows(&hardware.sensors, live));
    let to_ui = |rows: Vec<thermals::Row>| -> Vec<ThermalRow> {
        rows.into_iter()
            .map(|row| {
                let text = |value: Option<f64>| -> SharedString {
                    let format = if row.fan {
                        format::rpm
                    } else {
                        format::celsius
                    };
                    value.map(format).unwrap_or_default().into()
                };
                ThermalRow {
                    header: row.header,
                    label: row.label.as_str().into(),
                    value: text(row.now),
                    min: text(row.min),
                    max: text(row.max),
                    level: if row.fan {
                        0
                    } else {
                        temp_level(row.now, config)
                    },
                }
            })
            .collect()
    };
    set_list(window.get_thermals_left(), to_ui(left), |model| {
        window.set_thermals_left(model)
    });
    set_list(window.get_thermals_right(), to_ui(right), |model| {
        window.set_thermals_right(model)
    });
    let note = match (&hardware.lhm, hardware.sensors.is_empty()) {
        (LhmState::NotRunning(_), _) => lhm_note(hardware),
        (_, true) => "Waiting for LibreHardwareMonitor…".into(),
        _ => String::new(),
    };
    window.set_thermals_note(note.into());
}

fn show_memory_storage(
    window: &AppWindow,
    live: &Live,
    history: &mut History,
    hardware: &Hardware,
    config: &Config,
) {
    let mb = |key: &str| live.latest(key).map(|mb| format::bytes(mb * MB));
    let committed = live
        .latest("memory.committed")
        .zip(live.latest("memory.commit_limit"))
        .map(|(used, limit)| {
            format!(
                "{} of {}",
                format::bytes(used * MB),
                format::bytes(limit * MB)
            )
        });
    let facts = vec![
        fact("Used", mb("memory.used")),
        fact("Available", mb("memory.available")),
        fact("Total", mb("memory.total")),
        fact("Committed", committed),
        fact("Page file used", mb("memory.swap.used")),
        fact("WSL", mb("memory.wsl")),
    ];
    set_list(window.get_memory_facts(), facts, |model| {
        window.set_memory_facts(model)
    });

    let total = live.latest("memory.total").unwrap_or(0.0);
    let (line, area) = sparkline(&history.values(live, "memory.used"), total);
    window.set_memory_line(line);
    window.set_memory_area(area);

    let drives = live
        .names("drive")
        .into_iter()
        .map(|drive| {
            let used_pct = live
                .latest(&format!("drive.{drive}.used_pct"))
                .unwrap_or(0.0);
            let free = live
                .latest(&format!("drive.{drive}.free_gb"))
                .unwrap_or(0.0)
                * GB;
            let total = live
                .latest(&format!("drive.{drive}.total_gb"))
                .unwrap_or(0.0)
                * GB;
            Bar {
                text: format!("{} free of {}", format::bytes(free), format::bytes(total)).into(),
                label: drive.into(),
                fraction: (used_pct / 100.0) as f32,
                level: drive_level(used_pct, config),
            }
        })
        .collect();
    set_list(window.get_drives(), drives, |model| {
        window.set_drives(model)
    });

    let mut health: Vec<Fact> = hardware.drives.iter().map(drive_fact).collect();
    health.extend(live.names("wsl_disk").iter().map(|distro| {
        let key = format!("wsl_disk.{distro}.gb");
        let size = live.latest(&key).map(|gb| {
            let growth = growth(&history.values(live, &key))
                .map(|gb| format!(" ({} {})", history.range().span(), signed_bytes(gb * GB)))
                .unwrap_or_default();
            format!("{}{growth}", format::bytes(gb * GB))
        });
        fact(&format!("WSL disk, {distro}"), size)
    }));
    set_list(window.get_drive_facts(), health, |model| {
        window.set_drive_facts(model)
    });

    let read = history.values(live, "disk.total.read");
    let write = history.values(live, "disk.total.write");
    let max = chart::scale(&read, 1.0).max(chart::scale(&write, 1.0));
    window.set_disk_read_line(chart::line_path(&read, WINDOW, max).into());
    window.set_disk_read_area(chart::area_path(&read, WINDOW, max).into());
    window.set_disk_write_line(chart::line_path(&write, WINDOW, max).into());

    let disks = live
        .names("disk")
        .into_iter()
        .filter(|disk| disk != "total")
        .map(|disk| {
            let value = |measure: &str| {
                live.latest(&format!("disk.{disk}.{measure}"))
                    .unwrap_or(0.0)
            };
            let text = format!(
                "R {} · W {} · {} active",
                format::megabytes_per_s(value("read")),
                format::megabytes_per_s(value("write")),
                format::percent(value("active"))
            );
            fact(&disk, Some(text))
        })
        .collect();
    set_list(window.get_disk_facts(), disks, |model| {
        window.set_disk_facts(model)
    });
}

/// How much a series grew from its first to its last value, if it did at all.
fn growth(values: &[f64]) -> Option<f64> {
    let mut known = values.iter().filter(|value| !value.is_nan());
    let first = known.next()?;
    let last = known.next_back()?;
    (first != last).then_some(last - first)
}

fn signed_bytes(value: f64) -> String {
    let sign = if value < 0.0 { "−" } else { "+" };
    format!("{sign}{}", format::bytes(value.abs()))
}

/// "98% life · 100% spare · 15.5 TB written · 47 °C", with what the drive reports.
fn drive_fact(drive: &DriveHealth) -> Fact {
    let parts = [
        drive
            .life_pct
            .map(|pct| format!("{} life", format::percent(pct))),
        drive
            .spare_pct
            .map(|pct| format!("{} spare", format::percent(pct))),
        drive
            .written_gb
            .map(|gb| format!("{} written", format::bytes(gb * GB))),
        drive.temp.map(format::celsius),
    ];
    let known: Vec<String> = parts.into_iter().flatten().collect();
    fact(&drive.name, (!known.is_empty()).then(|| known.join(" · ")))
}

fn core_count(live: &Live) -> usize {
    (0..)
        .take_while(|i| live.latest(&format!("cpu.core{i}.load")).is_some())
        .count()
}

/// The interface that moved the most data in the last 10 minutes: the one worth showing.
pub fn busiest_interface(live: &Live) -> Option<String> {
    let traffic = |name: &String| -> f64 {
        ["down", "up"]
            .iter()
            .flat_map(|way| live.values(&format!("net.{name}.{way}")))
            .sum()
    };
    live.names("net")
        .into_iter()
        .max_by(|a, b| traffic(a).total_cmp(&traffic(b)))
}

fn drive_level(used_pct: f64, config: &Config) -> i32 {
    let critical = 100.0 - config.alerts.disk_free_pct;
    level(used_pct, critical - 10.0, critical) as i32
}

/// Critical at the configured alert temperature, a warning 10 °C before it.
fn temp_level(celsius: Option<f64>, config: &Config) -> i32 {
    let critical = config.alerts.temp_c;
    level_of(celsius, critical - 10.0, critical)
}

fn level_of(value: Option<f64>, warning: f64, critical: f64) -> i32 {
    value.map_or(0, |value| level(value, warning, critical) as i32)
}

fn sparkline(values: &[f64], max: f64) -> (SharedString, SharedString) {
    (
        chart::line_path(values, WINDOW, max).into(),
        chart::area_path(values, WINDOW, max).into(),
    )
}

fn fact(label: &str, value: Option<String>) -> Fact {
    Fact {
        label: label.into(),
        value: or_dash(value),
    }
}

fn or_dash(value: Option<String>) -> SharedString {
    value.unwrap_or_else(|| NO_VALUE.to_owned()).into()
}

/// Updates a list in place so Slint keeps its elements instead of rebuilding them every second.
pub fn set_list<T: Clone + PartialEq + 'static>(
    current: ModelRc<T>,
    items: Vec<T>,
    replace: impl FnOnce(ModelRc<T>),
) {
    match current.as_any().downcast_ref::<VecModel<T>>() {
        Some(model) if model.row_count() == items.len() => {
            for (row, item) in items.into_iter().enumerate() {
                if model.row_data(row).as_ref() != Some(&item) {
                    model.set_row_data(row, item);
                }
            }
        }
        Some(model) => model.set_vec(items),
        None => replace(ModelRc::new(VecModel::from(items))),
    }
}
