//! The ping thread: every 5 seconds it pings each target once and sends latency, jitter and loss.
//!
//! `IcmpSendEcho` works without admin rights. Its own round-trip time has 1 ms resolution (a LAN ping reads 0 ms),
//! so the call is timed with `Instant` instead. It has its own thread because a lost ping blocks for its timeout.

use crate::db::writer::Message;
use crate::sample::{Sample, unix_now};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::net::{Ipv4Addr, ToSocketAddrs};
use std::ptr::null;
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetBestRoute, ICMP_ECHO_REPLY, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, MIB_IPFORWARDROW,
};

pub const EVERY_SECONDS: i64 = 5;
/// Loss and jitter are measured over the last 60 pings: 5 minutes.
pub const WINDOW: usize = 60;
/// The ping target that means "the default gateway", whatever its address is now.
pub const GATEWAY: &str = "gateway";
const TIMEOUT_MS: u32 = 1000;
const PAYLOAD: [u8; 32] = [0x61; 32];

/// The last `WINDOW` pings to one target: round-trip ms, or `None` for a lost one.
#[derive(Debug, Default)]
pub struct PingWindow {
    results: VecDeque<Option<f64>>,
}

impl PingWindow {
    pub fn push(&mut self, rtt_ms: Option<f64>) {
        if self.results.len() == WINDOW {
            self.results.pop_front();
        }
        self.results.push_back(rtt_ms);
    }

    pub fn loss_pct(&self) -> f64 {
        if self.results.is_empty() {
            return 0.0;
        }
        let lost = self.results.iter().filter(|rtt| rtt.is_none()).count();
        lost as f64 / self.results.len() as f64 * 100.0
    }

    /// The mean difference between consecutive replies, skipping lost pings. `None` with fewer than two replies.
    pub fn jitter(&self) -> Option<f64> {
        let replies: Vec<f64> = self.results.iter().flatten().copied().collect();
        let differences: Vec<f64> = replies.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        (!differences.is_empty())
            .then(|| differences.iter().sum::<f64>() / differences.len() as f64)
    }

    /// `ping.<target>.latency` (only when the last ping was answered), `.jitter` and `.loss`.
    pub fn samples(&self, target: &str, ts: i64) -> Vec<Sample> {
        let key = |measure: &str| format!("ping.{target}.{measure}");
        let mut samples = vec![Sample::new(key("loss"), ts, self.loss_pct())];
        if let Some(Some(rtt)) = self.results.back() {
            samples.push(Sample::new(key("latency"), ts, *rtt));
        }
        if let Some(jitter) = self.jitter() {
            samples.push(Sample::new(key("jitter"), ts, jitter));
        }
        samples
    }
}

/// `None` (no thread) when there's nothing to ping or ICMP isn't available.
pub fn spawn(
    targets: Vec<String>,
    ui: Sender<Vec<Sample>>,
    db: Sender<Message>,
) -> Option<JoinHandle<()>> {
    if targets.is_empty() {
        return None;
    }
    let icmp = Icmp::new()?;
    let thread = thread::Builder::new()
        .name("ping".into())
        .spawn(move || run(icmp, targets, ui, db))
        .expect("failed to start the ping thread");
    Some(thread)
}

/// Stops when the UI is gone.
fn run(icmp: Icmp, targets: Vec<String>, ui: Sender<Vec<Sample>>, db: Sender<Message>) {
    let mut windows: Vec<PingWindow> = targets.iter().map(|_| PingWindow::default()).collect();
    loop {
        sleep_until_next_round();
        let mut batch = Vec::new();
        for (target, window) in targets.iter().zip(&mut windows) {
            // A target that can't be resolved (offline, no gateway) counts as lost.
            window.push(resolve(target).and_then(|address| icmp.ping(address)));
        }
        // Stamped when the pings are done, like every other batch, so the writer's averager sees time move forward.
        let ts = unix_now();
        for (target, window) in targets.iter().zip(&windows) {
            batch.extend(window.samples(target, ts));
        }
        let _ = db.send(Message::Samples(batch.clone()));
        if ui.send(batch).is_err() {
            return;
        }
    }
}

fn sleep_until_next_round() {
    let now = unix_now();
    let next = now - now.rem_euclid(EVERY_SECONDS) + EVERY_SECONDS;
    thread::sleep(Duration::from_secs((next - now) as u64));
}

/// `gateway`, an IPv4 address, or a host name (its first IPv4 address).
pub fn resolve(target: &str) -> Option<Ipv4Addr> {
    if target == GATEWAY {
        return default_gateway();
    }
    if let Ok(address) = target.parse() {
        return Some(address);
    }
    (target, 0)
        .to_socket_addrs()
        .ok()?
        .find_map(|address| match address.ip() {
            std::net::IpAddr::V4(v4) => Some(v4),
            _ => None,
        })
}

/// The next hop on the route to the internet, from the routing table. `None` when offline.
pub fn default_gateway() -> Option<Ipv4Addr> {
    let mut route = MIB_IPFORWARDROW::default();
    let internet = u32::from_ne_bytes([1, 1, 1, 1]);
    if unsafe { GetBestRoute(internet, 0, &mut route) } != 0 {
        return None;
    }
    let next_hop = Ipv4Addr::from(route.dwForwardNextHop.to_ne_bytes());
    (!next_hop.is_unspecified()).then_some(next_hop)
}

pub struct Icmp(HANDLE);

// The handle may be used from any thread, one call at a time.
unsafe impl Send for Icmp {}

impl Icmp {
    pub fn new() -> Option<Self> {
        let handle = unsafe { IcmpCreateFile() };
        (handle != INVALID_HANDLE_VALUE).then_some(Self(handle))
    }

    /// Round-trip time in ms, or `None` when there's no reply within a second.
    pub fn ping(&self, address: Ipv4Addr) -> Option<f64> {
        // Room for one reply, its copy of the payload and an ICMP error; u64 keeps it aligned for the struct.
        let size = size_of::<ICMP_ECHO_REPLY>() + PAYLOAD.len() + 8;
        let mut buffer = vec![0u64; size.div_ceil(8)];
        let start = Instant::now();
        let replies = unsafe {
            IcmpSendEcho(
                self.0,
                u32::from_ne_bytes(address.octets()),
                PAYLOAD.as_ptr().cast::<c_void>(),
                PAYLOAD.len() as u16,
                null(),
                buffer.as_mut_ptr().cast::<c_void>(),
                size as u32,
                TIMEOUT_MS,
            )
        };
        let elapsed = start.elapsed();
        if replies == 0 {
            return None;
        }
        let reply = unsafe { &*buffer.as_ptr().cast::<ICMP_ECHO_REPLY>() };
        // IP_SUCCESS; anything else is an ICMP error (unreachable, TTL expired).
        (reply.Status == 0).then_some(elapsed.as_secs_f64() * 1000.0)
    }
}

impl Drop for Icmp {
    fn drop(&mut self) {
        unsafe { IcmpCloseHandle(self.0) };
    }
}
