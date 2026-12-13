//! Reading the user's registry (`HKEY_CURRENT_USER`).

use crate::wide::wide;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyW, RegGetValueW,
    RegOpenKeyExW,
};

/// Longer than any path Windows accepts.
const VALUE_BYTES: usize = 65_536;
/// Windows limits a key's name to 255 characters, plus the closing zero.
const KEY_NAME_CHARS: usize = 256;

/// A value's raw bytes, or `None` when it's missing or of another type than `kind` (`RRF_RT_…`).
pub fn read(key: &str, value: &str, kind: u32) -> Option<Vec<u8>> {
    let mut data = vec![0u8; VALUE_BYTES];
    let mut size = data.len() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(value).as_ptr(),
            kind,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    data.truncate(size as usize);
    (status == ERROR_SUCCESS).then_some(data)
}

pub fn read_text(key: &str, value: &str) -> Option<String> {
    let bytes = read(key, value, RRF_RT_REG_SZ)?;
    let units: Vec<u16> = bytes
        .as_chunks()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .take_while(|&unit| unit != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

/// The names of the keys directly under `key`; none when it doesn't exist.
pub fn subkeys(key: &str) -> Vec<String> {
    let mut handle = null_mut();
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            0,
            KEY_READ,
            &mut handle,
        )
    };
    if opened != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut names = Vec::new();
    let mut name = [0u16; KEY_NAME_CHARS];
    while unsafe {
        RegEnumKeyW(
            handle,
            names.len() as u32,
            name.as_mut_ptr(),
            name.len() as u32,
        )
    } == ERROR_SUCCESS
    {
        names.push(crate::wide::from_wide(name.as_ptr()));
    }
    unsafe { RegCloseKey(handle) };
    names
}
