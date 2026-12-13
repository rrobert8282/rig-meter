//! Windows notifications, through a notification area icon: Windows 10 and 11 show its messages as toasts. The icon
//! stays while there's something to see and goes when it's over.

use crate::wide::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, LoadIconW,
};

/// The app icon's number in `ui/icon.rc`.
const APP_ICON: usize = 1;

pub struct Notifier {
    /// An icon must belong to a window; this hidden one takes no part in the app's.
    window: HWND,
    icon_shown: bool,
}

impl Notifier {
    /// Create and use it on a thread that handles window messages. `None` if Windows refuses the window.
    pub fn new() -> Option<Self> {
        let window = unsafe {
            CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                null(),
            )
        };
        (!window.is_null()).then_some(Self {
            window,
            icon_shown: false,
        })
    }

    pub fn show(&mut self, title: &str, text: &str) {
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_TIP | NIF_INFO;
        data.hIcon = unsafe { LoadIconW(GetModuleHandleW(null()), APP_ICON as *const u16) };
        data.dwInfoFlags = NIIF_WARNING;
        copy(&mut data.szTip, "rig-meter");
        copy(&mut data.szInfoTitle, title);
        copy(&mut data.szInfo, text);
        let action = if self.icon_shown { NIM_MODIFY } else { NIM_ADD };
        if unsafe { Shell_NotifyIconW(action, &data) } != 0 {
            self.icon_shown = true;
        }
    }

    /// Takes the icon away.
    pub fn clear(&mut self) {
        if self.icon_shown {
            unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
            self.icon_shown = false;
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            ..Default::default()
        }
    }
}

impl Drop for Notifier {
    fn drop(&mut self) {
        self.clear();
        unsafe { DestroyWindow(self.window) };
    }
}

/// Cuts text that doesn't fit, leaving the closing zero Windows expects.
fn copy(field: &mut [u16], text: &str) {
    let room = field.len() - 1;
    for (to, from) in field[..room].iter_mut().zip(text.encode_utf16()) {
        *to = from;
    }
}
