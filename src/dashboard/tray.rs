use std::cell::Cell;
use std::io;
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use native_windows_gui as nwg;
use winapi::um::shellapi::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
    NIN_KEYSELECT, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, DestroyMenu, EnumWindows, GetCursorPos,
    GetPropW, GetWindowThreadProcessId, MF_CHECKED, MF_SEPARATOR, MF_STRING, PostMessageW,
    RegisterWindowMessageW, RemovePropW, SetForegroundWindow, SetPropW, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CONTEXTMENU, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP,
};
use windows_sys::core::w;

const PROPERTY: *const u16 = w!("OneDesk.DougBadaro.Dashboard");
const SHOW_WINDOW: *const u16 = w!("OneDesk.DougBadaro.ShowDashboard");
pub(super) const CALLBACK: u32 = WM_APP + 60;

#[derive(Clone, Copy)]
pub(super) enum Action {
    Show,
    Startup,
    Exit,
}

pub(super) struct Tray {
    hwnd: HWND,
    icon: nwg::Icon,
    installed: Cell<bool>,
    version_four: Cell<bool>,
    pub(super) show_message: u32,
    pub(super) taskbar_created: u32,
}

impl Tray {
    pub(super) fn new(window: &nwg::Window, icon: nwg::Icon) -> io::Result<Self> {
        let hwnd = window.handle.hwnd().unwrap().cast();
        let show_message = register_message(SHOW_WINDOW)?;
        let taskbar_created = register_message(w!("TaskbarCreated"))?;
        if unsafe { SetPropW(hwnd, PROPERTY, hwnd) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            hwnd,
            icon,
            installed: Cell::new(false),
            version_four: Cell::new(false),
            show_message,
            taskbar_created,
        })
    }

    pub(super) fn ensure_visible(&self) -> bool {
        if self.installed.get() {
            return true;
        }
        let mut data = self.icon_data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_SHOWTIP | NIF_TIP;
        data.uCallbackMessage = CALLBACK;
        data.hIcon = self.icon.handle.cast();
        let mut tip = [0; 128];
        for (out, unit) in tip.iter_mut().zip("OneDesk · acesso remoto".encode_utf16()) {
            *out = unit;
        }
        data.szTip = tip;
        if unsafe { Shell_NotifyIconW(NIM_ADD, &mut data) } == 0 {
            return false;
        }
        self.installed.set(true);
        let mut version = data.u;
        unsafe { *version.uVersion_mut() = NOTIFYICON_VERSION_4 };
        data.u = version;
        self.version_four
            .set(unsafe { Shell_NotifyIconW(NIM_SETVERSION, &mut data) } != 0);
        true
    }

    pub(super) fn restore_icon(&self) {
        self.installed.set(false);
        self.ensure_visible();
    }

    pub(super) fn action(
        &self,
        packed_position: usize,
        event: isize,
        startup: impl FnOnce() -> bool,
    ) -> Option<Action> {
        match event as u16 as u32 {
            NIN_SELECT | NIN_KEYSELECT => Some(Action::Show),
            WM_LBUTTONUP if !self.version_four.get() => Some(Action::Show),
            WM_CONTEXTMENU if self.version_four.get() => {
                let x = packed_position as i16 as i32;
                let y = (packed_position >> 16) as i16 as i32;
                self.menu(x, y, startup())
            }
            WM_RBUTTONUP if !self.version_four.get() => {
                let mut point = POINT::default();
                if unsafe { GetCursorPos(&mut point) } == 0 {
                    return None;
                }
                self.menu(point.x, point.y, startup())
            }
            _ => None,
        }
    }

    fn menu(&self, x: i32, y: i32, startup: bool) -> Option<Action> {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            AppendMenuW(menu, MF_STRING, 1, w!("Abrir OneDesk"));
            let check = if startup { MF_CHECKED } else { 0 };
            AppendMenuW(menu, MF_STRING | check, 2, w!("Iniciar com o Windows"));
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(menu, MF_STRING, 3, w!("Finalizar OneDesk"));
            SetForegroundWindow(self.hwnd);
            let item = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                x,
                y,
                0,
                self.hwnd,
                std::ptr::null(),
            );
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
            match item {
                1 => Some(Action::Show),
                2 => Some(Action::Startup),
                3 => Some(Action::Exit),
                _ => None,
            }
        }
    }

    fn icon_data(&self) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd.cast();
        data.uID = 1;
        data
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            if self.installed.get() {
                Shell_NotifyIconW(NIM_DELETE, &mut self.icon_data());
            }
            RemovePropW(self.hwnd, PROPERTY);
        }
    }
}

pub(super) fn show_existing() -> io::Result<bool> {
    let message = register_message(SHOW_WINDOW)?;
    // The first process holds the profile lock before its window is ready.
    for _ in 0..20 {
        let mut hwnd: HWND = null_mut();
        unsafe {
            EnumWindows(Some(find_window), (&mut hwnd as *mut HWND) as LPARAM);
            if !hwnd.is_null() {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid != 0 {
                    AllowSetForegroundWindow(pid);
                }
                if PostMessageW(hwnd, message, 0, 0) != 0 {
                    return Ok(true);
                }
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(false)
}

unsafe extern "system" fn find_window(hwnd: HWND, output: LPARAM) -> i32 {
    unsafe {
        if GetPropW(hwnd, PROPERTY).is_null() {
            return 1;
        }
        *(output as *mut HWND) = hwnd;
    }
    0
}

fn register_message(name: *const u16) -> io::Result<u32> {
    let message = unsafe { RegisterWindowMessageW(name) };
    if message == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(message)
    }
}
