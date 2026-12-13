//! The collector thread reads the machine once a second and sends each batch to the UI and the writer.

pub mod agents;
pub mod background;
pub mod disk_io;
pub mod event_log;
pub mod gpu;
mod http;
pub mod lhm;
mod pdh;
pub mod ping;
pub mod plug;
pub mod power;
pub mod processes;
pub mod speedtest;
pub mod system;
pub mod wifi;
pub mod wsl_disk;

use crate::config::Config;
use crate::db::models::ProcessRow;
use crate::db::writer::Message;
use crate::sample::{Sample, unix_now};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Walking every process is the most expensive read, so it happens less often.
const PROCESSES_EVERY: i64 = 5;
/// The top processes are stored once a minute (the Processes page's history).
const SNAPSHOT_EVERY: i64 = 60;

/// What the hardware sources found, beyond numbers: names, sensor labels, and whether LHM answers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hardware {
    pub lhm: LhmState,
    pub cpu_name: Option<String>,
    pub gpu_name: Option<String>,
    /// "NVML" or "LHM".
    pub gpu_source: Option<&'static str>,
    pub sensors: Vec<lhm::SensorInfo>,
    pub drives: Vec<lhm::DriveHealth>,
    pub gpu_power_limit: Option<f64>,
    /// What holds the GPU's clock back right now.
    pub gpu_limit: Option<gpu::Limit>,
    /// What the smart plug measures, while there is one and it answers.
    pub plug_watts: Option<f64>,
    /// `None` while not connected.
    pub wifi: Option<wifi::Wifi>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum LhmState {
    #[default]
    Starting,
    Running,
    /// Why the last request failed.
    NotRunning(String),
}

pub type SharedHardware = Arc<Mutex<Hardware>>;
impl Hardware {
    /// Where the system's power comes from.
    pub fn power_source(&self) -> &'static str {
        match self.plug_watts {
            Some(_) => "measured",
            None => "estimated",
        }
    }
}

/// The busiest and largest processes as of the last read.
pub type SharedProcesses = Arc<Mutex<Vec<ProcessRow>>>;

/// `wsl_running` is kept up to date for the agents thread, `hardware` and `top` for the UI.
pub fn spawn(
    ui: Sender<Vec<Sample>>,
    db: Sender<Message>,
    wsl_running: Arc<AtomicBool>,
    hardware: SharedHardware,
    top: SharedProcesses,
    config: &Config,
) -> JoinHandle<()> {
    let lhm_url = config.sensors.lhm_url.clone();
    let baseline_watts = config.power.baseline_watts;
    thread::Builder::new()
        .name("collector".into())
        .spawn(move || run(ui, db, wsl_running, hardware, top, &lhm_url, baseline_watts))
        .expect("failed to start the collector thread")
}

/// Stops when the UI is gone. A missing database only means nothing gets stored.
fn run(
    ui: Sender<Vec<Sample>>,
    db: Sender<Message>,
    wsl_running: Arc<AtomicBool>,
    hardware: SharedHardware,
    top: SharedProcesses,
    lhm_url: &str,
    baseline_watts: f64,
) {
    let mut system = system::SystemCollector::new().ok();
    let mut disk_io = disk_io::DiskIo::new();
    let mut processes = processes::Processes::new();
    let gpu = gpu::Gpu::new();
    let mut lhm = lhm::Lhm::new(lhm_url);
    if let (Some(gpu), Ok(mut shared)) = (&gpu, hardware.lock()) {
        shared.gpu_name = Some(gpu.name.clone());
        shared.gpu_source = Some("NVML");
    }
    // Without the process counters there's no way to tell, so assume WSL runs.
    wsl_running.store(processes.is_none(), Ordering::Relaxed);
    loop {
        sleep_until_next_second();
        let ts = unix_now();
        let mut batch = Vec::with_capacity(64);
        if let Some(system) = system.as_mut() {
            system.poll(ts, &mut batch);
        }
        if let Some(disk_io) = disk_io.as_mut() {
            disk_io.poll(ts, &mut batch);
        }
        if let Some(processes) = processes.as_mut().filter(|_| ts % PROCESSES_EVERY == 0) {
            let rows = processes::top(processes.poll(ts, &mut batch), processes::TOP);
            if ts % SNAPSHOT_EVERY == 0 {
                let _ = db.send(Message::Processes(rows.clone()));
            }
            if let Ok(mut shared) = top.lock() {
                *shared = rows;
            }
            let wsl = batch.iter().find(|sample| sample.key == "memory.wsl");
            wsl_running.store(
                wsl.is_some_and(|sample| sample.value > 0.0),
                Ordering::Relaxed,
            );
        }
        if let Some(gpu) = &gpu {
            gpu.poll(ts, &mut batch);
            if let Ok(mut shared) = hardware.lock() {
                shared.gpu_power_limit = gpu.power_limit();
                shared.gpu_limit = gpu.limit();
            }
        }
        poll_lhm(&mut lhm, ts, gpu.is_none(), &hardware, &mut batch);
        let measured = hardware.lock().ok().and_then(|shared| shared.plug_watts);
        power::add_system(&mut batch, ts, measured, baseline_watts);
        let _ = db.send(Message::Samples(batch.clone()));
        if ui.send(batch).is_err() {
            return;
        }
    }
}

fn poll_lhm(
    lhm: &mut lhm::Lhm,
    ts: i64,
    include_gpu: bool,
    hardware: &SharedHardware,
    batch: &mut Vec<Sample>,
) {
    let result = lhm.poll(ts, include_gpu);
    let Ok(mut shared) = hardware.lock() else {
        return;
    };
    match result {
        Ok(Some(mapped)) => {
            batch.extend(mapped.samples);
            shared.lhm = LhmState::Running;
            shared.cpu_name = mapped.cpu_name;
            if include_gpu {
                shared.gpu_source = mapped.gpu_name.is_some().then_some("LHM");
                shared.gpu_name = mapped.gpu_name;
            }
            if shared.sensors != mapped.sensors {
                shared.sensors = mapped.sensors;
            }
            shared.drives = mapped.drives;
        }
        Ok(None) => {}
        Err(err) => shared.lhm = LhmState::NotRunning(err),
    }
}

/// Polling on the second keeps one timestamp per batch and lines charts up with the clock.
fn sleep_until_next_second() {
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    thread::sleep(Duration::from_nanos(
        1_000_000_000 - u64::from(since_epoch.subsec_nanos()),
    ));
}
