//! The speed test thread: download, upload and latency against Cloudflare's speed endpoints, every
//! `speedtest_minutes` and on demand. A test moves about 35 MB and takes 10–20 seconds, so it has its own thread.
//!
//! Latency is the time of an empty request on a warm connection, less the time Cloudflare says it spent on it
//! (`server-timing`), measured on an idle line and again on a second connection while the download runs: the
//! difference is bufferbloat.

use super::system::{is_virtual_interface, mbit_per_s};
use crate::db::models::SpeedTest;
use crate::db::writer::Message;
use crate::sample::unix_now;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::Networks;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const BASE_URL: &str = "https://speed.cloudflare.com";
const DOWNLOAD_BYTES: u64 = 25_000_000;
const UPLOAD_BYTES: usize = 10_000_000;
const LATENCY_PROBES: usize = 5;
const LOADED_PROBE_GAP: Duration = Duration::from_millis(200);
/// A slow line needs a while for 25 MB: 60 s is 3.3 Mbit/s.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Don't test right at startup: the PC is busy and the user may only be glancing.
const STARTUP_DELAY: i64 = 60;
/// A scheduled test is skipped while the PC already moves this much; it would distort the result.
const BUSY_MBIT_PER_S: f64 = 5.0;
const BUSY_RETRY: i64 = 10 * 60;

/// What the thread tells the UI.
#[derive(Default)]
struct Shared {
    running: AtomicBool,
    /// Unix seconds of the next scheduled test; 0 when only on demand.
    next_at: AtomicI64,
    /// Why the last scheduled test was put off, if it was.
    skipped: Mutex<Option<String>>,
}

/// The UI's handle on the thread, which stops once every `Control` is dropped.
#[derive(Clone)]
pub struct Control {
    requests: Sender<()>,
    shared: Arc<Shared>,
}

impl Control {
    pub fn run_now(&self) {
        let _ = self.requests.send(());
    }

    pub fn running(&self) -> bool {
        self.shared.running.load(Ordering::Relaxed)
    }

    pub fn next_at(&self) -> Option<i64> {
        Some(self.shared.next_at.load(Ordering::Relaxed)).filter(|&ts| ts > 0)
    }

    pub fn skipped(&self) -> Option<String> {
        self.shared.skipped.lock().ok()?.clone()
    }
}

/// `every_minutes` 0 runs tests only on demand. `last_ts` is the last stored test, so a restart doesn't test again
/// right away.
pub fn spawn(every_minutes: u32, last_ts: Option<i64>, db: Sender<Message>) -> Control {
    let (requests, received) = mpsc::channel();
    let shared = Arc::new(Shared::default());
    let every = (every_minutes > 0).then(|| i64::from(every_minutes) * 60);
    let thread_shared = shared.clone();
    thread::Builder::new()
        .name("speedtest".into())
        .spawn(move || run(every, last_ts, received, &thread_shared, db))
        .expect("failed to start the speed test thread");
    Control { requests, shared }
}

/// When the first scheduled test is due: one interval after the last test, but not during startup.
pub fn first_due(last_ts: Option<i64>, now: i64, every: i64) -> i64 {
    last_ts
        .map_or(now, |last| last + every)
        .max(now + STARTUP_DELAY)
}

fn run(
    every: Option<i64>,
    last_ts: Option<i64>,
    requests: Receiver<()>,
    shared: &Shared,
    db: Sender<Message>,
) {
    let mut next = every.map(|every| first_due(last_ts, unix_now(), every));
    loop {
        shared.next_at.store(next.unwrap_or(0), Ordering::Relaxed);
        let request = match next {
            Some(next) => {
                let wait = (next - unix_now()).max(0) as u64;
                requests.recv_timeout(Duration::from_secs(wait))
            }
            None => requests.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let scheduled = match request {
            Ok(()) => false,
            Err(RecvTimeoutError::Timeout) => true,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if scheduled && let Some(mbit) = busy() {
            set_skipped(
                shared,
                Some(format!(
                    "Scheduled test put off: the PC was moving {mbit:.0} Mbit/s."
                )),
            );
            next = Some(unix_now() + BUSY_RETRY);
            continue;
        }

        set_skipped(shared, None);
        shared.running.store(true, Ordering::Relaxed);
        let test = run_test();
        shared.running.store(false, Ordering::Relaxed);
        let _ = db.send(Message::SpeedTest(test));
        // Clicks while the test ran don't queue more tests.
        while requests.try_recv().is_ok() {}
        next = every.map(|every| unix_now() + every);
    }
}

fn set_skipped(shared: &Shared, reason: Option<String>) {
    if let Ok(mut skipped) = shared.skipped.lock() {
        *skipped = reason;
    }
}

/// The current traffic in Mbit/s when it's above the busy threshold, measured over 2 seconds. `None` also when
/// it can't be measured: better a distorted test than none.
fn busy() -> Option<f64> {
    const SECONDS: u64 = 2;
    let mut networks = Networks::new_with_refreshed_list().ok()?;
    thread::sleep(Duration::from_secs(SECONDS));
    networks.refresh(true);
    let bytes = networks
        .iter()
        .filter(|(name, _)| !is_virtual_interface(&name.to_string_lossy()))
        .map(|(_, data)| data.received() + data.transmitted())
        .sum();
    let mbit = mbit_per_s(bytes, SECONDS as f64);
    (mbit > BUSY_MBIT_PER_S).then_some(mbit)
}

pub fn run_test() -> SpeedTest {
    let ts = unix_now();
    match measure() {
        Ok(test) => SpeedTest { ts, ..test },
        Err(err) => SpeedTest {
            ts,
            down_mbps: None,
            up_mbps: None,
            idle_ms: None,
            loaded_ms: None,
            server: None,
            error: Some(err.to_string()),
        },
    }
}

fn measure() -> Result<SpeedTest, ureq::Error> {
    let agent = new_agent();
    // The first request pays for the TLS handshake; it only tells which data centre answered.
    let response = agent.get(format!("{BASE_URL}/__down?bytes=0")).call()?;
    let server = response
        .headers()
        .get("cf-ray")
        .and_then(|ray| ray.to_str().ok())
        .and_then(data_centre)
        .map(str::to_owned);
    let idle: Vec<f64> = (0..LATENCY_PROBES)
        .map(|_| probe(&agent))
        .collect::<Result<_, _>>()?;

    let done = AtomicBool::new(false);
    let (download, loaded) = thread::scope(|scope| {
        let loaded = scope.spawn(|| probe_until(&done));
        let download = download(&agent);
        done.store(true, Ordering::Relaxed);
        (download, loaded.join().unwrap_or_default())
    });
    let down_mbps = download?;
    let up_mbps = upload(&agent)?;

    Ok(SpeedTest {
        ts: 0,
        down_mbps: Some(down_mbps),
        up_mbps: Some(up_mbps),
        idle_ms: median(&idle),
        loaded_ms: median(&loaded),
        server,
        error: None,
    })
}

/// Windows' own TLS (schannel) and certificate store: no crypto library to bundle.
fn new_agent() -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(REQUEST_TIMEOUT))
        .build()
        .into()
}

/// The network time of an empty request, in ms.
fn probe(agent: &Agent) -> Result<f64, ureq::Error> {
    let start = Instant::now();
    let mut response = agent.get(format!("{BASE_URL}/__down?bytes=0")).call()?;
    response.body_mut().read_to_vec()?;
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    let server = response
        .headers()
        .get("server-timing")
        .and_then(|timing| timing.to_str().ok())
        .map_or(0.0, server_ms);
    Ok((elapsed - server).max(0.0))
}

/// The time the server spent on a request, from `server-timing`: `cfSpeedEdge;dur=2, cfSpeedWorker;dur=17` → 19.
pub fn server_ms(server_timing: &str) -> f64 {
    server_timing
        .split([',', ';'])
        .filter_map(|part| part.trim().strip_prefix("dur=")?.parse::<f64>().ok())
        .sum()
}

/// Probes on a connection of its own until `done`; the first probe (the handshake) is left out.
fn probe_until(done: &AtomicBool) -> Vec<f64> {
    let agent = new_agent();
    let mut times = Vec::new();
    while !done.load(Ordering::Relaxed) {
        match probe(&agent) {
            Ok(ms) => times.push(ms),
            Err(_) => break,
        }
        thread::sleep(LOADED_PROBE_GAP);
    }
    times.into_iter().skip(1).collect()
}

fn download(agent: &Agent) -> Result<f64, ureq::Error> {
    let start = Instant::now();
    let mut response = agent
        .get(format!("{BASE_URL}/__down?bytes={DOWNLOAD_BYTES}"))
        .call()?;
    let bytes = io::copy(&mut response.body_mut().as_reader(), &mut io::sink())?;
    Ok(mbit_per_s(bytes, start.elapsed().as_secs_f64()))
}

fn upload(agent: &Agent) -> Result<f64, ureq::Error> {
    let data = vec![0u8; UPLOAD_BYTES];
    let start = Instant::now();
    agent
        .post(format!("{BASE_URL}/__up"))
        .send(&data[..])?
        .body_mut()
        .as_reader()
        .read_to_end(&mut Vec::new())?;
    Ok(mbit_per_s(
        UPLOAD_BYTES as u64,
        start.elapsed().as_secs_f64(),
    ))
}

/// The data centre code at the end of a `cf-ray` header: `8f1a2b3c4d5e6f70-LAX` → `LAX`.
pub fn data_centre(cf_ray: &str) -> Option<&str> {
    let (_, code) = cf_ray.rsplit_once('-')?;
    (!code.is_empty()).then_some(code)
}

pub fn median(values: &[f64]) -> Option<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    match sorted.len() {
        0 => None,
        n if n % 2 == 1 => Some(sorted[middle]),
        _ => Some((sorted[middle - 1] + sorted[middle]) / 2.0),
    }
}
