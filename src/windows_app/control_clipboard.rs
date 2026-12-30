use std::ptr::null_mut;

use onedesk::control_wire::MAX_CLIPBOARD;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
    OpenClipboard,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

pub(super) struct Clipboard {
    sequence: u32,
}

impl Clipboard {
    pub(super) fn start() -> Self {
        Self {
            sequence: unsafe { GetClipboardSequenceNumber() },
        }
    }

    pub(super) fn take_text(&mut self) -> Option<String> {
        let sequence = unsafe { GetClipboardSequenceNumber() };
        if sequence == 0 || sequence == self.sequence || unsafe { OpenClipboard(null_mut()) } == 0 {
            return None;
        }
        self.sequence = unsafe { GetClipboardSequenceNumber() };
        let result = current_text();
        // Delayed rendering can itself advance the sequence number.
        self.sequence = unsafe { GetClipboardSequenceNumber() };
        unsafe { CloseClipboard() };
        result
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
