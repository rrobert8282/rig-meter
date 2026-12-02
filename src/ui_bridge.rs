//! Feeds the window: once a second it drains the collector's batches and fills the visible page.
//! With `agents_page`, the only code that knows Slint's generated types.

use crate::agents_page::AgentsPage;
use crate::config::Config;
use crate::live::{Live, WINDOW};
use crate::sample::Sample;
use crate::status::level;
use crate::ui::{AppWindow, Bar, Fact, Tile};
use crate::{chart, format};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

const OVERVIEW: i32 = 0;
const CPU: i32 = 1;
const MEMORY_STORAGE: i32 = 2;
const AGENTS: i32 = 7;
/// The Agents page reads the database, which only changes every few seconds.
const AGENTS_EVERY_TICKS: u32 = 5;
const MB: f64 = 1_048_576.0;
const GB: f64 = 1_073_741_824.0;
const NO_VALUE: &str = "—";

struct State {
    live: Live,
    samples: Receiver<Vec<Sample>>,
    config: Config,
    agents: AgentsPage,
    ticks: u32,
}

/// Updates the window until the returned timer is dropped.
pub fn start(
    window: &AppWindow,
    samples: Receiver<Vec<Sample>>,
    config: Config,
    agents: AgentsPage,
) -> Timer {
    let state = Rc::new(RefCell::new(State {
        live: Live::default(),
        samples,
        config,
        agents,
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
                state.borrow_mut().agents.refresh(&window);
            }
        }
    });

    window.on_agents_sort({
        let state = state.clone();
        let window = window.as_weak();
        move |column| {
            if let Some(window) = window.upgrade() {
                state.borrow_mut().agents.sort_by(&window, column as usize);
            }
        }
    });

    let timer = Timer::default();
    let window = window.as_weak();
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
        let on_agents = window.get_current_page() == AGENTS;
        if (on_agents && state.ticks.is_multiple_of(AGENTS_EVERY_TICKS)) || (!on_agents && received)
        {
            show(&window, state);
        }
    });
    timer
}

/// Only the visible page is built: hidden charts would cost CPU for nothing.
fn show(window: &AppWindow, state: &mut State) {
    let live = &state.live;
    match window.get_current_page() {
        OVERVIEW => {
            window.set_cpu_tile(cpu_tile(live));
            window.set_memory_tile(memory_tile(live));
            window.set_storage_tile(storage_tile(live, &state.config));
            window.set_network_tile(network_tile(live));
        }
        CPU => show_cpu(window, live),
        MEMORY_STORAGE => show_memory_storage(window, live, &state.config),
        AGENTS => state.agents.refresh(window),
        _ => {}
    }
}

fn cpu_tile(live: &Live) -> Tile {
    let load = live.latest("cpu.total.load");
    let uptime = live
        .latest("system.uptime")
        .map(|seconds| format!(" · up {}", format::duration(seconds as u64)))
        .unwrap_or_default();
    let (line, area) = sparkline(&live.values("cpu.total.load"), 100.0);
    Tile {
        title: "CPU".into(),
        value: or_dash(load.map(format::percent)),
        detail: format!("{} threads{uptime}", core_count(live)).into(),
        line,
        area,
        level: level_of(load, 85.0, 95.0),
    }
}

fn memory_tile(live: &Live) -> Tile {
    let used = live.latest("memory.used");
    let total = live.latest("memory.total").unwrap_or(0.0);
    let wsl = live
        .latest("memory.wsl")
        .filter(|&mb| mb > 0.0)
        .map(|mb| format!(" · WSL {}", format::bytes(mb * MB)))
        .unwrap_or_default();
    let (line, area) = sparkline(&live.values("memory.used"), total);
    Tile {
        title: "Memory".into(),
        value: or_dash(used.map(|mb| format::bytes(mb * MB))),
        detail: format!("of {}{wsl}", format::bytes(total * MB)).into(),
        line,
        area,
        level: level_of(used.map(|mb| mb / total * 100.0), 85.0, 95.0),
    }
}

fn storage_tile(live: &Live, config: &Config) -> Tile {
    let fullest = live
        .names("drive")
        .into_iter()
        .filter_map(|drive| Some((live.latest(&format!("drive.{drive}.used_pct"))?, drive)))
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let (line, area) = sparkline(&live.values("disk.total.active"), 100.0);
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

fn network_tile(live: &Live) -> Tile {
    let Some(interface) = busiest_interface(live) else {
        return Tile {
            title: "Network".into(),
            value: NO_VALUE.into(),
            ..Default::default()
        };
    };
    let down = live.values(&format!("net.{interface}.down"));
    let up = live.latest(&format!("net.{interface}.up")).unwrap_or(0.0);
    let (line, area) = sparkline(&down, chart::scale(&down, 1.0));
    Tile {
        title: "Network".into(),
        value: format!("↓ {}", format::mbit(down.last().copied().unwrap_or(0.0))).into(),
        detail: format!("↑ {} · {interface}", format::mbit(up)).into(),
        line,
        area,
        level: 0,
    }
}

fn show_cpu(window: &AppWindow, live: &Live) {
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

    let (line, area) = sparkline(&live.values("cpu.total.load"), 100.0);
    window.set_cpu_line(line);
    window.set_cpu_area(area);

    let facts = vec![
        fact("Load", live.latest("cpu.total.load").map(format::percent)),
        fact("Threads", Some(core_count(live).to_string())),
        fact(
            "Processes",
            live.latest("system.processes").map(|n| format!("{n:.0}")),
        ),
        fact(
            "Uptime",
            live.latest("system.uptime")
                .map(|s| format::duration(s as u64)),
        ),
    ];
    set_list(window.get_cpu_facts(), facts, |model| {
        window.set_cpu_facts(model)
    });
}

fn show_memory_storage(window: &AppWindow, live: &Live, config: &Config) {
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
    let (line, area) = sparkline(&live.values("memory.used"), total);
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

    let read = live.values("disk.total.read");
    let write = live.values("disk.total.write");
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

fn core_count(live: &Live) -> usize {
    (0..)
        .take_while(|i| live.latest(&format!("cpu.core{i}.load")).is_some())
        .count()
}

/// The interface that moved the most data in the last 10 minutes: the one worth showing.
fn busiest_interface(live: &Live) -> Option<String> {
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
