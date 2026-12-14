//! Every running process from one Windows call. Performance counters give the same numbers, but build a text name
//! for each process and counter first, which takes many times longer.

use std::slice;
use windows_sys::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SystemProcessInformation,
};
use windows_sys::Win32::Foundation::{STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING};

/// Room for processes that start between asking for the size and reading.
const SPARE_BYTES: u32 = 64 * 1024;

pub struct Process {
    pub pid: usize,
    /// Without `.exe`.
    pub name: String,
    /// User and kernel time since it started, in 100 ns, over all cores.
    pub cpu_time: i64,
    /// Memory that no other process shares.
    pub private_bytes: i64,
}

/// The start of `SYSTEM_PROCESS_INFORMATION`. windows-sys calls most of these fields reserved, but Task Manager and
/// the performance counters read them too, and they haven't moved since Windows 7.
#[repr(C)]
struct Entry {
    next_offset: u32,
    threads: u32,
    private_bytes: i64,
    hard_faults: u32,
    most_threads: u32,
    cycles: u64,
    created: i64,
    user_time: i64,
    kernel_time: i64,
    name: UNICODE_STRING,
    base_priority: i32,
    pid: usize,
}

/// Keeps its buffer between reads, as the list is about as long every time.
#[derive(Default)]
pub struct ProcessList {
    /// u64 elements keep it aligned for `Entry`.
    buffer: Vec<u64>,
}

impl ProcessList {
    pub fn read(&mut self) -> Vec<Process> {
        if !self.fill() {
            return Vec::new();
        }
        let mut processes = Vec::with_capacity(512);
        let mut entry = self.buffer.as_ptr().cast::<Entry>();
        loop {
            let current = unsafe { &*entry };
            processes.push(Process {
                pid: current.pid,
                name: process_name(&current.name),
                cpu_time: current.user_time + current.kernel_time,
                private_bytes: current.private_bytes,
            });
            if current.next_offset == 0 {
                return processes;
            }
            entry = unsafe { entry.byte_add(current.next_offset as usize) };
        }
    }

    fn fill(&mut self) -> bool {
        loop {
            let size = (self.buffer.len() * 8) as u32;
            let mut needed = 0;
            let buffer = self.buffer.as_mut_ptr().cast();
            let status = unsafe {
                NtQuerySystemInformation(SystemProcessInformation, buffer, size, &mut needed)
            };
            if status != STATUS_INFO_LENGTH_MISMATCH {
                return status == 0;
            }
            self.buffer
                .resize((needed + SPARE_BYTES).div_ceil(8) as usize, 0);
        }
    }
}

fn process_name(name: &UNICODE_STRING) -> String {
    if name.Buffer.is_null() {
        return String::new();
    }
    let text = unsafe { slice::from_raw_parts(name.Buffer, usize::from(name.Length) / 2) };
    let name = String::from_utf16_lossy(text);
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}
