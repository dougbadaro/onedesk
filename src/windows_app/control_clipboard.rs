use std::ptr::null_mut;

use onedesk::control_wire::MAX_CLIPBOARD;
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RemoveClipboardFormatListener, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, MSG, PM_REMOVE, PeekMessageW, WM_CLIPBOARDUPDATE,
};

pub(super) struct Clipboard {
    sequence: u32,
    listener: HWND,
    changed: bool,
    imported: Option<String>,
}

impl Clipboard {
    pub(super) fn start() -> Self {
        let listener = message_window();
        if !listener.is_null() {
            unsafe { AddClipboardFormatListener(listener) };
        }
        Self {
            sequence: unsafe { GetClipboardSequenceNumber() },
            listener,
            changed: false,
            imported: None,
        }
    }

    pub(super) fn take_text(&mut self) -> Option<String> {
        let sequence = unsafe { GetClipboardSequenceNumber() };
        if !self.listener.is_null() {
            let mut message = MSG::default();
            while unsafe {
                PeekMessageW(
                    &mut message,
                    self.listener,
                    WM_CLIPBOARDUPDATE,
                    WM_CLIPBOARDUPDATE,
                    PM_REMOVE,
                )
            } != 0
            {
                self.changed = true;
            }
        }
        self.changed |= sequence != 0 && sequence != self.sequence;
        if !self.changed || unsafe { OpenClipboard(null_mut()) } == 0 {
            return None;
        }
        self.changed = false;
        let result = current_text().filter(|text| self.imported.as_ref() != Some(text));
        if result.is_some() {
            self.imported = None;
        }
        // Delayed rendering can itself advance the sequence number.
        self.sequence = unsafe { GetClipboardSequenceNumber() };
        unsafe { CloseClipboard() };
        result
    }

    pub(super) fn set_text(&mut self, text: &str) -> bool {
        if !(1..=MAX_CLIPBOARD).contains(&text.len()) || text.contains('\0') {
            return false;
        }
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let units: Vec<_> = text.encode_utf16().chain([0]).collect();
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, units.len() * size_of::<u16>());
            if handle.is_null() {
                return false;
            }
            let data = GlobalLock(handle).cast::<u16>();
            if data.is_null() {
                GlobalFree(handle);
                return false;
            }
            std::ptr::copy_nonoverlapping(units.as_ptr(), data, units.len());
            GlobalUnlock(handle);

            // A temporary window gives the clipboard an owner without leaving
            // a window that needs to process messages for the entire session.
            let owner = message_window();
            if owner.is_null() {
                GlobalFree(handle);
                return false;
            }
            let mut written = false;
            for attempt in 0..3 {
                if OpenClipboard(owner) != 0 {
                    let unchanged = current_text().as_deref() == Some(&text);
                    written = unchanged
                        || (EmptyClipboard() != 0
                            && !SetClipboardData(u32::from(CF_UNICODETEXT), handle).is_null());
                    if unchanged {
                        GlobalFree(handle);
                    }
                    // Record our write before another application can change the clipboard.
                    self.sequence = GetClipboardSequenceNumber();
                    if written {
                        self.imported = Some(text);
                    }
                    CloseClipboard();
                    break;
                }
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(12));
                }
            }
            DestroyWindow(owner);
            if !written {
                GlobalFree(handle);
            }
            written
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        if !self.listener.is_null() {
            unsafe {
                RemoveClipboardFormatListener(self.listener);
                DestroyWindow(self.listener);
            }
        }
    }
}

fn message_window() -> HWND {
    unsafe {
        CreateWindowExW(
            0,
            windows_sys::w!("STATIC"),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            null_mut(),
            std::ptr::null(),
        )
    }
}

fn current_text() -> Option<String> {
    unsafe {
        if IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) == 0 {
            return None;
        }
        let handle = GetClipboardData(u32::from(CF_UNICODETEXT));
        if handle.is_null() {
            return None;
        }
        let length = (GlobalSize(handle) / size_of::<u16>()).min(MAX_CLIPBOARD + 1);
        let data = GlobalLock(handle).cast::<u16>();
        if data.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(data, length);
        let text = units
            .iter()
            .position(|&unit| unit == 0)
            .map(|end| String::from_utf16_lossy(&units[..end]));
        GlobalUnlock(handle);
        text.filter(|text| (1..=MAX_CLIPBOARD).contains(&text.len()))
    }
}
