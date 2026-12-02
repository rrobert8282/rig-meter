//! A small wrapper over Windows performance counters (PDH). They need no admin rights and see processes, like
//! WSL's protected `VmmemWSL`, that can't be opened directly.

use std::ptr::{null, null_mut};
use windows_sys::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};

/// PDH_CSTATUS_VALID_DATA and PDH_CSTATUS_NEW_DATA; anything higher is an error.
const VALID_STATUS: u32 = 1;

pub struct Query {
    query: PDH_HQUERY,
    counters: Vec<PDH_HCOUNTER>,
}

impl Query {
    /// One counter per path, e.g. `\PhysicalDisk(*)\Disk Read Bytes/sec`. `None` if any path isn't available.
    pub fn new(paths: &[&str]) -> Option<Self> {
        let mut query = null_mut();
        if unsafe { PdhOpenQueryW(null(), 0, &mut query) } != 0 {
            return None;
        }
        // Built before adding counters so Drop closes the query on any early return.
        let mut this = Self {
            query,
            counters: Vec::new(),
        };
        for path in paths {
            let path = wide(path);
            let mut counter = null_mut();
            if unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) } != 0 {
                return None;
            }
            this.counters.push(counter);
        }
        // Rates need two collections: this first one sets the baseline.
        this.collect();
        Some(this)
    }

    pub fn collect(&mut self) -> bool {
        unsafe { PdhCollectQueryData(self.query) == 0 }
    }

    /// (instance name, value) for each instance of counter `index`, as of the last `collect`.
    pub fn read(&self, index: usize) -> Vec<(String, f64)> {
        let counter = self.counters[index];
        let (mut size, mut count) = (0u32, 0u32);
        let status = unsafe {
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, null_mut())
        };
        if status != PDH_MORE_DATA {
            return Vec::new();
        }
        // u64 elements keep the buffer aligned for the item structs PDH writes into it.
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        if unsafe {
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, items)
        } != 0
        {
            return Vec::new();
        }
        let items = unsafe { std::slice::from_raw_parts(items, count as usize) };
        items
            .iter()
            .filter(|item| item.FmtValue.CStatus <= VALID_STATUS)
            .map(|item| {
                (from_wide(item.szName), unsafe {
                    item.FmtValue.Anonymous.doubleValue
                })
            })
            .collect()
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Reads a null-terminated UTF-16 string that PDH wrote into our buffer.
fn from_wide(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0;
    while unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) })
}
