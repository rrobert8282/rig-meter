//! Network adapters and their byte counters, straight from Windows: a quarter of the time `sysinfo` needs, which also
//! looks up every address.

use crate::wide::from_wide;
use std::collections::HashMap;
use std::ptr::null_mut;
use std::slice;
use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2};
use windows_sys::Win32::NetworkManagement::Ndis::MediaConnectStateDisconnected;

pub struct Adapter {
    pub name: String,
    /// Bytes since the adapter started.
    pub received: u64,
    pub sent: u64,
}

/// The connected adapters.
pub fn read() -> Vec<Adapter> {
    let mut table = null_mut();
    if unsafe { GetIfTable2(&mut table) } != 0 {
        return Vec::new();
    }
    let rows =
        unsafe { slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize) };
    let connected: Vec<&MIB_IF_ROW2> = rows.iter().filter(|row| is_connected(row)).collect();

    // A filter driver shows up as more copies of its adapter, with a GUID that only differs at the start. Windows'
    // own layers come in such groups too; a real adapter is alone in its group.
    let mut copies = HashMap::new();
    for row in &connected {
        *copies.entry(group(row)).or_insert(0) += 1;
    }
    let adapters = connected
        .into_iter()
        .filter(|row| copies[&group(row)] == 1)
        .map(|row| Adapter {
            name: from_wide(row.Alias.as_ptr()),
            received: row.InOctets,
            sent: row.OutOctets,
        })
        .collect();
    unsafe { FreeMibTable(table.cast()) };
    adapters
}

fn is_connected(row: &MIB_IF_ROW2) -> bool {
    (row.TransmitLinkSpeed > 0 || row.ReceiveLinkSpeed > 0)
        && row.MediaConnectState != MediaConnectStateDisconnected
        && row.PhysicalAddressLength > 0
}

fn group(row: &MIB_IF_ROW2) -> (u16, u16, [u8; 8]) {
    let guid = &row.InterfaceGuid;
    (guid.data2, guid.data3, guid.data4)
}
