//! Renders one page offscreen with made-up readings and saves a few frames, a second apart, as BMP files: for
//! checking a layout at any window size without a screen.
//!
//! cargo run --example snapshot -- <page number> <width> <height> <output folder> [start second]
//! e.g. `-- 4 1920 1040 C:\shots` writes power-0.bmp, power-1.bmp and power-2.bmp. The made-up readings follow
//! waves; another start second shows other values.

use rig_meter::agents_page::AgentsPage;
use rig_meter::collectors::{SharedHardware, SharedProcesses, speedtest};
use rig_meter::config::Config;
use rig_meter::db;
use rig_meter::db::models::ProcessRow;
use rig_meter::history::History;
use rig_meter::network_page::NetworkPage;
use rig_meter::power_page::PowerPage;
use rig_meter::processes_page::ProcessesPage;
use rig_meter::sample::Sample;
use rig_meter::ui::AppWindow;
use rig_meter::ui_bridge::{self, PAGES, Pages};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, ModelRc, PhysicalSize, Rgb8Pixel, SharedString, VecModel};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const FRAMES: i64 = 3;

struct Offscreen {
    window: Rc<MinimalSoftwareWindow>,
    start: Instant,
}

impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (page, width, height, folder, start) = match args.as_slice() {
        [page, width, height, folder] => (page, width, height, folder, "0"),
        [page, width, height, folder, start] => (page, width, height, folder, start.as_str()),
        _ => {
            return Err(
                "usage: snapshot <page> <width> <height> <output folder> [start second]".into(),
            );
        }
    };
    let start: i64 = start.parse()?;
    let (page, width, height): (i32, u32, u32) = (page.parse()?, width.parse()?, height.parse()?);
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder)?;

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    window.set_size(PhysicalSize::new(width, height));
    slint::platform::set_platform(Box::new(Offscreen {
        window: window.clone(),
        start: Instant::now(),
    }))
    .map_err(|err| format!("{err:?}"))?;

    let app = AppWindow::new()?;
    let names: Vec<SharedString> = PAGES.iter().map(|&name| name.into()).collect();
    app.set_pages(ModelRc::new(VecModel::from(names)));
    app.set_current_page(page);
    let top = SharedProcesses::default();
    *top.lock().unwrap() = processes();
    let (samples, received) = mpsc::channel();
    let (db_sender, _db) = mpsc::channel();
    let pages = Pages {
        agents: AgentsPage::new(db::open(":memory:").ok(), Default::default()),
        power: PowerPage::new(db::open(":memory:").ok()),
        network: NetworkPage::new(
            db::open(":memory:").ok(),
            speedtest::spawn(0, None, db_sender),
        ),
        processes: ProcessesPage::new(db::open(":memory:").ok()),
        history: History::new(db::open(":memory:").ok()),
    };
    // Alerts show at once, so a frame can show them.
    let mut config = Config::default();
    config.alerts.hold_seconds = 0;
    let _timer = ui_bridge::start(
        &app,
        received,
        config,
        pages,
        SharedHardware::default(),
        top,
        mpsc::channel().0,
    );
    app.show()?;

    // Ten minutes of history for the charts, then one new reading per frame.
    for t in start..start + 600 {
        samples.send(readings(t))?;
    }
    let name = PAGES[page as usize].to_lowercase().replace([' ', '&'], "");
    let mut buffer = vec![Rgb8Pixel::default(); (width * height) as usize];
    for frame in 0..FRAMES {
        samples.send(readings(start + 600 + frame))?;
        std::thread::sleep(Duration::from_millis(1050));
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, width as usize);
        });
        let path = folder.join(format!("{name}-{frame}.bmp"));
        save_bmp(&path, &buffer, width, height)?;
        println!("{}", path.display());
    }
    Ok(())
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

/// 24-bit BMP: rows bottom-up, BGR, each row padded to 4 bytes.
fn save_bmp(path: &Path, pixels: &[Rgb8Pixel], width: u32, height: u32) -> std::io::Result<()> {
    let row_size = (width * 3).div_ceil(4) * 4;
    let image_size = row_size * height;
    let mut bytes = Vec::with_capacity(54 + image_size as usize);
    bytes.extend(b"BM");
    bytes.extend((54 + image_size).to_le_bytes());
    bytes.extend([0u8; 4]);
    bytes.extend(54u32.to_le_bytes());
    bytes.extend(40u32.to_le_bytes());
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(24u16.to_le_bytes());
    bytes.extend([0u8; 24]);
    for row in pixels.chunks(width as usize).rev() {
        for pixel in row {
            bytes.extend([pixel.b, pixel.g, pixel.r]);
        }
        bytes.resize(bytes.len() + (row_size - width * 3) as usize, 0);
    }
    std::fs::write(path, bytes)
}
