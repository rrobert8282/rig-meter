//! Launching at login: an entry in the user's `Run` registry key, the list Windows shows under "Startup apps".
//! Windows keeps this setting, not `config.toml`, so the two can't disagree.

use std::io;
use std::ptr;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows notes the entries switched off in Task Manager or its Settings.
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const ENTRY: &str = "rig-meter";

pub struct Startup {
    run_key: String,
    approved_key: String,
    command: String,
}

impl Startup {
    /// Launches this `.exe` from where it is now.
    pub fn for_this_app() -> io::Result<Self> {
        let exe = std::env::current_exe()?;
        // Quoted: the path can contain spaces.
        let command = format!("\"{}\"", exe.display());
        Ok(Self::new(RUN_KEY, APPROVED_KEY, &command))
    }

    /// Both keys are under `HKEY_CURRENT_USER`.
    pub fn new(run_key: &str, approved_key: &str, command: &str) -> Self {
        Self {
            run_key: run_key.into(),
            approved_key: approved_key.into(),
            command: command.into(),
        }
    }

    /// An entry left by a copy of the app somewhere else doesn't launch this one, so it counts as off.
    pub fn is_enabled(&self) -> bool {
        let command: Vec<u8> = wide(&self.command)
            .iter()
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        read(&self.run_key, RRF_RT_REG_SZ) == Some(command) && !self.switched_off_in_windows()
    }

    pub fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        if enabled {
            write_text(&self.run_key, &self.command)?;
            // Otherwise an entry switched off in Task Manager would stay off.
            delete(&self.approved_key)
        } else {
            delete(&self.run_key)
        }
    }

    /// The first byte is odd for an entry that's switched off; there's no value until it's first switched.
    fn switched_off_in_windows(&self) -> bool {
        read(&self.approved_key, RRF_RT_REG_BINARY)
            .and_then(|data| data.first().copied())
            .is_some_and(|flag| flag % 2 == 1)
    }
}

/// The entry's raw bytes, or `None` when it's missing or of another type.
fn read(key: &str, kind: u32) -> Option<Vec<u8>> {
    // Longer than any path Windows launches.
    let mut data = vec![0u8; 65_536];
    let mut size = data.len() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(ENTRY).as_ptr(),
            kind,
            ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    data.truncate(size as usize);
    (status == ERROR_SUCCESS).then_some(data)
}

fn write_text(key: &str, text: &str) -> io::Result<()> {
    let text = wide(text);
    check(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(ENTRY).as_ptr(),
            REG_SZ,
            text.as_ptr().cast(),
            size_of_val(text.as_slice()) as u32,
        )
    })
}

/// Deleting an entry that isn't there is fine.
fn delete(key: &str) -> io::Result<()> {
    let status =
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(ENTRY).as_ptr()) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(status)
}

fn check(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

/// UTF-16 with the closing zero Windows expects.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
