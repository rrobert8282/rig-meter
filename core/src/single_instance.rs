//! One copy at a time. Two copies would both write the history and count everything twice, and two ways of launching
//! at login (an old Startup shortcut and the Settings switch) used to open two. A second launch brings the open window
//! forward and quits.

use crate::wide::wide;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

/// Per user session: the history in `%APPDATA%` is per user too.
pub const NAME: &str = r"Local\rig-meter";

/// Held for as long as the app runs. Windows releases it when the process ends, even after a crash, so a copy that
/// died never blocks the next start.
pub struct Instance {
    handle: HANDLE,
}

impl Instance {
    /// `None` when a copy (this process included) already holds `name`. When Windows can't make the mutex at all,
    /// this still says yes: better two copies than none.
    pub fn claim(name: &str) -> Option<Self> {
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide(name).as_ptr()) };
        // Read at once: any other call can overwrite it.
        let taken = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let instance = Self { handle };
        // Dropping the refused one closes its handle, or the mutex would outlive the copy that holds it.
        (!taken).then_some(instance)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { CloseHandle(self.handle) };
        }
    }
}

/// Brings the open copy's window to the front, restored if it was minimised. The class is winit's; the title is the
/// one in `ui/app.slint`.
pub fn show_open_window() {
    let window = unsafe { FindWindowW(wide("Window Class").as_ptr(), wide("rig-meter").as_ptr()) };
    if window.is_null() {
        return;
    }
    unsafe {
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        // Allowed: a copy the user just launched may take the foreground.
        SetForegroundWindow(window);
    }
}
