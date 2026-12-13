//! The Wi-Fi connection through Windows' WLAN API: network, signal, channel and link speed.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::NetworkManagement::WiFi::{
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST, WlanCloseHandle,
    WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
    wlan_interface_state_connected, wlan_intf_opcode_channel_number,
    wlan_intf_opcode_current_connection,
};
use windows_sys::core::GUID;

/// The API version since Windows Vista.
const CLIENT_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq)]
pub enum Wifi {
    Connected(Connection),
    /// Connected, but Windows only tells which network to apps allowed to know the location.
    Blocked,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub network: String,
    /// 0 to 100, where 100 is −50 dBm or better.
    pub signal_pct: f64,
    pub channel: Option<u32>,
    pub down_mbps: f64,
    pub up_mbps: f64,
}

pub struct Reader(HANDLE);

impl Reader {
    /// `None` without the WLAN service (no Wi-Fi adapter).
    pub fn new() -> Option<Self> {
        let (mut version, mut client) = (0, null_mut());
        let status = unsafe { WlanOpenHandle(CLIENT_VERSION, null(), &mut version, &mut client) };
        (status == ERROR_SUCCESS).then_some(Self(client))
    }

    /// The first connected adapter; `None` while there's no connection.
    pub fn poll(&self) -> Option<Wifi> {
        let adapter = self.connected_adapter()?;
        let attributes = match self
            .query::<WLAN_CONNECTION_ATTRIBUTES>(&adapter, wlan_intf_opcode_current_connection)
        {
            Ok(attributes) => attributes.wlanAssociationAttributes,
            Err(ERROR_ACCESS_DENIED) => return Some(Wifi::Blocked),
            Err(_) => return None,
        };
        let name = &attributes.dot11Ssid;
        let name_length = (name.uSSIDLength as usize).min(name.ucSSID.len());
        Some(Wifi::Connected(Connection {
            network: String::from_utf8_lossy(&name.ucSSID[..name_length]).into_owned(),
            signal_pct: f64::from(attributes.wlanSignalQuality),
            channel: self.query(&adapter, wlan_intf_opcode_channel_number).ok(),
            down_mbps: f64::from(attributes.ulRxRate) / 1000.0,
            up_mbps: f64::from(attributes.ulTxRate) / 1000.0,
        }))
    }

    fn connected_adapter(&self) -> Option<GUID> {
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = null_mut();
        if unsafe { WlanEnumInterfaces(self.0, null(), &mut list) } != ERROR_SUCCESS {
            return None;
        }
        // The array is declared with one element but holds `dwNumberOfItems`.
        let adapters = unsafe {
            let first = (&raw const (*list).InterfaceInfo).cast();
            std::slice::from_raw_parts::<WLAN_INTERFACE_INFO>(
                first,
                (*list).dwNumberOfItems as usize,
            )
        };
        let connected = adapters
            .iter()
            .find(|adapter| adapter.isState == wlan_interface_state_connected)
            .map(|adapter| adapter.InterfaceGuid);
        unsafe { WlanFreeMemory(list.cast()) };
        connected
    }

    /// One property of an adapter. `T` must be the type Windows documents for `property`.
    fn query<T: Copy>(&self, adapter: &GUID, property: i32) -> Result<T, u32> {
        let (mut size, mut data) = (0, null_mut::<c_void>());
        let status = unsafe {
            WlanQueryInterface(
                self.0,
                adapter,
                property,
                null(),
                &mut size,
                &mut data,
                null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(status);
        }
        let value = unsafe { data.cast::<T>().read_unaligned() };
        unsafe { WlanFreeMemory(data) };
        Ok(value)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        unsafe { WlanCloseHandle(self.0, null()) };
    }
}
