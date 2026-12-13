//! What the snapshot and bench examples share: an offscreen window on a clock they move by hand, and made-up
//! readings that change every second.

use rig_core::collectors::gpu::Limit;
use rig_core::collectors::lhm::DriveHealth;
use rig_core::collectors::wifi::{Connection, Wifi};
use rig_core::collectors::{Hardware, SharedHardware, SharedProcesses, speedtest};
use rig_core::config::Config;
use rig_core::db;
use rig_core::db::maintenance;
use rig_core::db::models::{Event, ProcessRow, UsageRecord};
use rig_core::db::samples::{self, MetricIds};
use rig_core::db::weekly::WEEK;
use rig_core::history::History;
use rig_core::sample::{Sample, unix_now};
use rig_meter::agents_page::AgentsPage;
use rig_meter::network_page::NetworkPage;
use rig_meter::power_page::PowerPage;
use rig_meter::processes_page::ProcessesPage;
use rig_meter::settings_page::SettingsPage;
use rig_meter::timeline_page::TimelinePage;
use rig_meter::ui::{AppWindow, Theme};
use rig_meter::ui_bridge::{self, PAGES, Pages};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, ModelRc, PhysicalSize, SharedString, Timer, VecModel};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

struct Offscreen {
    window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<Duration>>,
}

impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.clock.get()
    }
}

pub struct Rig {
    pub app: AppWindow,
    pub window: Rc<MinimalSoftwareWindow>,
    samples: Sender<Vec<Sample>>,
    clock: Rc<Cell<Duration>>,
    second: i64,
    _timer: Timer,
}

impl Rig {
    /// The app on `page`, with ten minutes of history from `start` (seconds into the made-up waves).
    pub fn new(page: i32, width: u32, height: u32, start: i64, buffer: RepaintBufferType) -> Self {
        let window = MinimalSoftwareWindow::new(buffer);
        window.set_size(PhysicalSize::new(width, height));
        let clock = Rc::new(Cell::new(Duration::ZERO));
        slint::platform::set_platform(Box::new(Offscreen {
            window: window.clone(),
            clock: clock.clone(),
        }))
        .expect("the platform is set once");

        let app = AppWindow::new().expect("the window builds");
        let names: Vec<SharedString> = PAGES.iter().map(|&name| name.into()).collect();
        app.set_pages(ModelRc::new(VecModel::from(names)));
        app.set_current_page(page);
        let top = SharedProcesses::default();
        *top.lock().unwrap() = processes();
        let (samples, received) = mpsc::channel();
        let (db_sender, _) = mpsc::channel();
        let pages = Pages {
            agents: AgentsPage::new(
                Some(agents_database()),
                Default::default(),
                &Config::default(),
            ),
            power: PowerPage::new(db::open(":memory:").ok()),
            network: NetworkPage::new(
                db::open(":memory:").ok(),
                speedtest::spawn(0, None, db_sender),
            ),
            processes: ProcessesPage::new(db::open(":memory:").ok()),
            timeline: TimelinePage::new(Some(events_database()), &Config::default()),
            settings: SettingsPage::new(None),
            history: History::new(Some(agents_database())),
        };
        // Alerts show at once, so a frame can show them.
        let mut config = Config::default();
        config.alerts.hold_seconds = 0;
        config.alerts.notifications = false;
        let timer = ui_bridge::start(
            &app,
            received,
            config,
            pages,
            SharedHardware::new(Mutex::new(hardware())),
            top,
            mpsc::channel().0,
        );
        app.show().expect("the window shows");
        app.invoke_page_changed();
        for t in start..start + 600 {
            samples.send(readings(t)).unwrap();
        }
        Self {
            app,
            window,
            samples,
            clock,
            second: start + 600,
            _timer: timer,
        }
    }

    /// One new reading and one second on the clock: the app's tick runs.
    pub fn tick(&mut self) {
        self.samples.send(readings(self.second)).unwrap();
        self.second += 1;
        self.clock.set(self.clock.get() + Duration::from_secs(1));
        slint::platform::update_timers_and_animations();
    }

    /// `default`, `terminal`, or `scanlines` (the terminal with its scanlines).
    pub fn set_look(&self, look: &str) {
        let theme = self.app.global::<Theme>();
        theme.set_terminal(look != "default");
        theme.set_scanlines(look == "scanlines");
    }
}

/// Readings that change every second, so values (and their text widths) move like the real ones.
fn readings(t: i64) -> Vec<Sample> {
    let wave = |period: f64, low: f64, high: f64| {
        low + (high - low) * (0.5 + 0.5 * (t as f64 / period).sin())
    };
    let mut batch = vec![
        Sample::new("cpu.total.load", t, wave(30.0, 3.0, 95.0)),
        Sample::new("cpu.package.temp", t, wave(50.0, 40.0, 88.0)),
        Sample::new("cpu.package.power", t, wave(7.0, 9.0, 142.0)),
        Sample::new("cpu.clock", t, wave(20.0, 2900.0, 5400.0)),
        Sample::new("gpu.load", t, wave(40.0, 0.0, 100.0)),
        Sample::new("gpu.temp", t, wave(60.0, 35.0, 80.0)),
        Sample::new("gpu.power", t, wave(11.0, 8.0, 310.0)),
        Sample::new("memory.total", t, 32_768.0),
        Sample::new("memory.used", t, wave(90.0, 9_000.0, 24_000.0)),
        Sample::new("net.Ethernet.down", t, wave(13.0, 0.01, 480.0)),
        Sample::new("net.Ethernet.up", t, wave(17.0, 0.01, 40.0)),
        Sample::new("gpu.memory_clock", t, 1_400.0),
        Sample::new("wsl_disk.Ubuntu.gb", t, 36.8),
        Sample::new("drive.C:.used_pct", t, 71.0),
        Sample::new("drive.C:.free_gb", t, 270.0),
        Sample::new("drive.C:.total_gb", t, 930.0),
    ];
    let system = 40.0 + batch[2].value + batch[6].value;
    batch.push(Sample::new("power.system", t, system));
    for core in 0..16 {
        batch.push(Sample::new(
            format!("cpu.core{core}.load"),
            t,
            wave(10.0 + core as f64, 0.0, 100.0),
        ));
    }
    if t % 5 == 0 {
        batch.push(Sample::new("ping.gateway.latency", t, wave(9.0, 0.4, 3.0)));
        batch.push(Sample::new("ping.gateway.loss", t, 0.0));
        batch.push(Sample::new(
            "ping.1.1.1.1.latency",
            t,
            wave(9.0, 18.0, 90.0),
        ));
        batch.push(Sample::new("ping.1.1.1.1.jitter", t, wave(9.0, 1.0, 12.0)));
        batch.push(Sample::new("ping.1.1.1.1.loss", t, 2.5));
    }
    batch
}

fn hardware() -> Hardware {
    Hardware {
        gpu_name: Some("NVIDIA GeForce RTX 4080".into()),
        gpu_source: Some("NVML"),
        gpu_power_limit: Some(340.0),
        gpu_limit: Some(Limit::Power),
        drives: vec![DriveHealth {
            name: "Samsung SSD 970 EVO 1TB".into(),
            temp: Some(47.0),
            temp_limit: Some(84.0),
            life_pct: Some(84.0),
            spare_pct: Some(50.0),
            spare_limit: Some(10.0),
            written_gb: Some(262_126.0),
        }],
        wifi: Some(Wifi::Connected(Connection {
            network: "Home".into(),
            signal_pct: 78.0,
            channel: Some(36),
            down_mbps: 866.0,
            up_mbps: 780.0,
        })),
        ..Default::default()
    }
}

/// Three Claude sessions and a few Qwen calls from the last days.
fn agents_database() -> diesel::SqliteConnection {
    let mut conn = db::open(":memory:").expect("a database in memory opens");
    let record = |i: i64, agent: &str, model: &str| UsageRecord {
        dedupe_key: format!("{agent}{i}"),
        ts: unix_now() - i * 7_000,
        agent: agent.into(),
        project: if i % 2 == 0 {
            "rig-meter"
        } else {
            "my-app"
        }
        .into(),
        session: Some(format!("session {}", i % 3)),
        model: model.into(),
        ..Default::default()
    };
    let claude = (0..40).map(|i| UsageRecord {
        input: 12,
        cache_write: 4_000 + i * 90,
        cache_read: 90_000 + i * 2_500,
        output: 900 + i * 20,
        thinking: 300,
        tool_calls: vec![format!("call {i}")],
        ..record(i, "claude", "claude-opus-5-5")
    });
    let qwen = (0..12).map(|i| UsageRecord {
        tool: Some("qwen_edit_file".into()),
        input: 1_500,
        output: 640,
        ok: Some(i % 4 != 0),
        returned_chars: 300,
        seconds: 90,
        ..record(i, "qwen", "qwen")
    });
    let records: Vec<UsageRecord> = claude.chain(qwen).collect();
    db::usage::store(&mut conn, &records, &["call 3".into()], &[]).expect("records are stored");
    conn
}

fn events_database() -> diesel::SqliteConnection {
    let mut conn = db::open(":memory:").expect("a database in memory opens");
    let event = |minute: i64, kind: &str, message: &str| Event {
        ts: 1_797_000_000 + minute * 60,
        kind: kind.into(),
        subject: String::new(),
        message: message.into(),
    };
    let events = [
        event(
            0,
            "shutdown",
            "Windows stopped without shutting down: power loss, crash or reset",
        ),
        event(5, "alert", "GPU at 91 °C (limit 90 °C)"),
        event(7, "alert_cleared", "GPU at 91 °C (limit 90 °C)"),
        event(50, "app_crash", "game.exe crashed"),
        event(90, "sleep", "Went to sleep"),
        event(400, "wake", "Woke up"),
    ];
    db::events::store(&mut conn, &events, &[]).expect("events are stored");
    store_weeks(&mut conn);
    conn
}

/// One hour of power, heat and packet loss in each of the last two weeks.
fn store_weeks(conn: &mut diesel::SqliteConnection) {
    let now = unix_now();
    let mut batch = Vec::new();
    for (week_ago, watts, celsius) in [(1, 190.0, 81.0), (0, 240.0, 78.0)] {
        let start = now - week_ago * WEEK - 7_200;
        for ts in (start..start + 3_600).step_by(60) {
            batch.push(Sample::new("power.system", ts, watts));
            batch.push(Sample::new("cpu.package.temp", ts, celsius));
            batch.push(Sample::new("gpu.temp", ts, celsius - 10.0));
            batch.push(Sample::new("ping.1.1.1.1.loss", ts, 0.4));
        }
    }
    samples::insert(conn, &mut MetricIds::default(), &batch).expect("samples are stored");
    maintenance::run(conn, now).expect("maintenance runs");
}

fn processes() -> Vec<ProcessRow> {
    let row = |name: &str, count: i32, cpu_pct: f64, mem_mb: f64| ProcessRow {
        ts: 0,
        name: name.into(),
        count,
        cpu_pct,
        mem_mb,
    };
    vec![
        row("chrome", 31, 12.5, 4_200.0),
        row("VmmemWSL", 1, 8.0, 9_800.0),
        row("Code", 9, 3.1, 1_900.0),
        row("rig-meter", 1, 0.6, 45.0),
        row("System", 1, 0.4, 0.2),
    ]
}
