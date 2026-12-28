use std::{mem::size_of, ptr::null_mut};

use native_windows_gui as nwg;
use windows_sys::Win32::Foundation::{COLORREF, HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
    COLOR_WINDOW, COLOR_WINDOWTEXT, CreateSolidBrush, DC_BRUSH, DC_PEN, DT_CENTER, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawFocusRect, DrawTextW, FillRect, FrameRect,
    GetStockObject, GetSysColor, GetSysColorBrush, HBRUSH, HDC, InvalidateRect, RestoreDC,
    RoundRect, SaveDC, SelectObject, SetBkColor, SetBkMode, SetDCBrushColor, SetDCPenColor,
    SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED,
};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, VK_RETURN};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_CLICK, BM_SETSTYLE, BS_OWNERDRAW, BeginDeferWindowPos, DLGC_WANTALLKEYS, DeferWindowPos,
    EndDeferWindowPos, GetClientRect, GetWindowTextW, MINMAXINFO, SIZE_MINIMIZED,
    SPI_GETHIGHCONTRAST, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SystemParametersInfoW,
    WM_CHAR, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_ERASEBKGND,
    WM_GETDLGCODE, WM_GETFONT, WM_GETMINMAXINFO, WM_KEYDOWN, WM_SETTINGCHANGE, WM_SIZE,
    WM_SYSCOLORCHANGE, WS_OVERLAPPEDWINDOW,
};

use super::layout::{Layout, MIN_SIZE, Slot};

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

const BACKGROUND: COLORREF = rgb(15, 21, 31);
const TOOLBAR: COLORREF = rgb(22, 30, 43);
const CONNECTION: COLORREF = rgb(28, 38, 55);
const PANEL: COLORREF = rgb(26, 36, 52);
const FIELD: COLORREF = rgb(18, 25, 39);
const TEXT: COLORREF = rgb(238, 243, 252);
const MUTED: COLORREF = rgb(170, 186, 209);
const BORDER: COLORREF = rgb(62, 79, 105);
const BLUE: COLORREF = rgb(65, 99, 218);
const ACCENT: COLORREF = rgb(177, 203, 255);
const TINT: COLORREF = rgb(35, 52, 83);
const WHITE: COLORREF = rgb(255, 255, 255);

#[derive(Clone, Copy)]
pub(super) enum LabelTone {
    ToolbarText,
    ConnectionText,
    LocalText,
    Logo,
    Text,
    Muted,
    FooterText,
    Accent,
    Empty,
}

#[derive(Clone, Copy)]
pub(super) enum ButtonTone {
    Primary,
    Secondary,
    Quiet,
}

pub(super) struct Theme {
    controls: Vec<(HWND, Slot)>,
    labels: Vec<(HWND, LabelTone)>,
    buttons: Vec<(HWND, ButtonTone)>,
    canvas: Brush,
    toolbar: Brush,
    connection: Brush,
    panel: Brush,
    field: Brush,
    logo: Brush,
    divider: Brush,
}

impl Theme {
    pub(super) fn new() -> Self {
        Self {
            controls: Vec::new(),
            labels: Vec::new(),
            buttons: Vec::new(),
            canvas: Brush::new(BACKGROUND),
            toolbar: Brush::new(TOOLBAR),
            connection: Brush::new(CONNECTION),
            panel: Brush::new(PANEL),
            field: Brush::new(FIELD),
            logo: Brush::new(BLUE),
            divider: Brush::new(BORDER),
        }
    }

    pub(super) fn place(&mut self, handle: &nwg::ControlHandle, slot: Slot) {
        self.controls.push((handle.hwnd().unwrap().cast(), slot));
    }

    pub(super) fn label(&mut self, label: &nwg::Label, tone: LabelTone) {
        self.labels
            .push((label.handle.hwnd().unwrap().cast(), tone));
    }

    pub(super) fn button(&mut self, button: &nwg::Button, tone: ButtonTone) {
        let hwnd = button.handle.hwnd().unwrap().cast();
        self.buttons.push((hwnd, tone));
        // Keep the real Windows button and let its parent paint its appearance.
        unsafe { SendMessageW(hwnd, BM_SETSTYLE, BS_OWNERDRAW as usize, 1) };
    }

    pub(super) fn bind(self, window: &nwg::Window) -> Result<nwg::RawEventHandler, nwg::NwgError> {
        let hwnd = window.handle.hwnd().unwrap().cast();
        set_caption_colors(hwnd);
        self.resize(hwnd);
        nwg::bind_raw_event_handler(&window.handle, 0x10000, move |hwnd, message, w, l| {
            let hwnd = hwnd.cast();
            match message {
                WM_SIZE if w != SIZE_MINIMIZED as usize => {
                    self.resize(hwnd);
                    None
                }
                WM_GETMINMAXINFO if l != 0 => {
                    // Windows supplies the structure and its default maximum size.
                    let limits = unsafe { &mut *(l as *mut MINMAXINFO) };
                    set_minimum_size(hwnd, limits);
                    Some(0)
                }
                WM_ERASEBKGND => {
                    self.background(hwnd, w as HDC);
                    Some(1)
                }
                WM_CTLCOLORSTATIC => self
                    .labels
                    .iter()
                    .find(|(label, _)| *label == l as HWND)
                    .map(|(_, tone)| self.label_colors(w as HDC, *tone) as isize),
                WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX if !high_contrast() => {
                    Some(set_colors(w as HDC, TEXT, self.field.color, self.field.handle) as isize)
                }
                WM_DRAWITEM if l != 0 => {
                    // Windows supplies this structure for the duration of WM_DRAWITEM.
                    let item = unsafe { &*(l as *const DRAWITEMSTRUCT) };
                    let (_, tone) = self.buttons.iter().find(|(id, _)| *id == item.hwndItem)?;
                    let surface = self
                        .controls
                        .iter()
                        .find(|(id, _)| *id == item.hwndItem)
                        .map(|(_, slot)| match slot {
                            Slot::Paste | Slot::Connect => CONNECTION,
                            Slot::Stop => TOOLBAR,
                            Slot::Reconnect | Slot::Remove => BACKGROUND,
                            _ => PANEL,
                        })
                        .unwrap_or(PANEL);
                    draw_button(item, *tone, surface);
                    Some(1)
                }
                WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
                    set_caption_colors(hwnd);
                    unsafe { InvalidateRect(hwnd, std::ptr::null(), 1) };
                    None
                }
                _ => None,
            }
        })
    }

    fn resize(&self, hwnd: HWND) {
        let metrics = Metrics::new(hwnd);
        let mut positions = unsafe { BeginDeferWindowPos(self.controls.len() as i32) };
        for &(child, slot) in &self.controls {
            if positions.is_null() {
                return;
            }
            let rect = metrics.rect(slot);
            positions = unsafe {
                DeferWindowPos(
                    positions,
                    child,
                    null_mut(),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )
            };
        }
        if !positions.is_null() {
            unsafe {
                EndDeferWindowPos(positions);
                InvalidateRect(hwnd, std::ptr::null(), 1);
            }
        }
    }

    fn background(&self, window: HWND, dc: HDC) {
        let metrics = Metrics::new(window);
        if high_contrast() {
            unsafe { FillRect(dc, &metrics.client, GetSysColorBrush(COLOR_WINDOW)) };
            return;
        }
        unsafe {
            FillRect(dc, &metrics.client, self.canvas.handle);
            FillRect(dc, &metrics.rect(Slot::Toolbar), self.toolbar.handle);
            FillRect(
                dc,
                &metrics.rect(Slot::ConnectionBar),
                self.connection.handle,
            );
            FillRect(dc, &metrics.rect(Slot::LocalPanel), self.panel.handle);
            FillRect(dc, &metrics.rect(Slot::DevicesPanel), self.canvas.handle);
            FillRect(dc, &metrics.rect(Slot::DevicesDivider), self.divider.handle);
            FillRect(dc, &metrics.rect(Slot::Footer), self.toolbar.handle);
        }
        let corner = metrics.pixels(14);
        for (slot, color) in [(Slot::Mark, BLUE), (Slot::Devices, FIELD)] {
            rounded_surface(dc, &metrics.rect(slot), corner, color, color);
        }
        let dot = metrics.pixels(8);
        rounded_surface(dc, &metrics.rect(Slot::StatusDot), dot, ACCENT, ACCENT);
    }

    fn label_colors(&self, dc: HDC, tone: LabelTone) -> HBRUSH {
        if high_contrast() {
            return unsafe {
                set_colors(
                    dc,
                    GetSysColor(COLOR_WINDOWTEXT),
                    GetSysColor(COLOR_WINDOW),
                    GetSysColorBrush(COLOR_WINDOW),
                )
            };
        }
        let (ink, brush) = self.label_palette(tone);
        set_colors(dc, ink, brush.color, brush.handle)
    }

    pub(super) fn label_padding(&self, tone: LabelTone) -> Option<[u8; 3]> {
        padding_color(self.label_palette(tone).1.color)
    }

    fn label_palette(&self, tone: LabelTone) -> (COLORREF, &Brush) {
        match tone {
            LabelTone::ToolbarText => (TEXT, &self.toolbar),
            LabelTone::ConnectionText => (TEXT, &self.connection),
            LabelTone::LocalText => (TEXT, &self.panel),
            LabelTone::Logo => (WHITE, &self.logo),
            LabelTone::Text => (TEXT, &self.canvas),
            LabelTone::Muted => (MUTED, &self.canvas),
            LabelTone::FooterText => (MUTED, &self.toolbar),
            LabelTone::Accent => (ACCENT, &self.panel),
            LabelTone::Empty => (MUTED, &self.field),
        }
    }
}

pub(super) fn input_padding() -> Option<[u8; 3]> {
    padding_color(FIELD)
}

fn padding_color(color: COLORREF) -> Option<[u8; 3]> {
    if high_contrast() {
        return None;
    }
    let [red, green, blue, _] = color.to_le_bytes();
    Some([red, green, blue])
}

fn set_colors(dc: HDC, ink: COLORREF, background: COLORREF, brush: HBRUSH) -> HBRUSH {
    unsafe {
        SetTextColor(dc, ink);
        SetBkColor(dc, background);
    }
    brush
}

struct Metrics {
    client: RECT,
    dpi: i32,
    layout: Layout,
}

impl Metrics {
    fn new(hwnd: HWND) -> Self {
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) };
        let width = (client.right * 96 + dpi / 2) / dpi;
        let height = (client.bottom * 96 + dpi / 2) / dpi;
        Self {
            client,
            dpi,
            layout: Layout::new(width, height),
        }
    }

    fn pixels(&self, value: i32) -> i32 {
        (value * self.dpi + 48) / 96
    }

    fn rect(&self, slot: Slot) -> RECT {
        let (x, y, width, height) = self.layout.rect(slot);
        RECT {
            left: self.pixels(x),
            top: self.pixels(y),
            right: self.pixels(x + width),
            bottom: self.pixels(y + height),
        }
    }
}

fn set_minimum_size(hwnd: HWND, limits: &mut MINMAXINFO) {
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let mut bounds = RECT {
        right: MIN_SIZE.0 * dpi as i32 / 96,
        bottom: MIN_SIZE.1 * dpi as i32 / 96,
        ..RECT::default()
    };
    unsafe { AdjustWindowRectExForDpi(&mut bounds, WS_OVERLAPPEDWINDOW, 0, 0, dpi) };
    limits.ptMinTrackSize.x = bounds.right - bounds.left;
    limits.ptMinTrackSize.y = bounds.bottom - bounds.top;
}

fn set_caption_colors(hwnd: HWND) {
    let (background, text) = if high_contrast() {
        (u32::MAX, u32::MAX) // DWMWA_COLOR_DEFAULT
    } else {
        (TOOLBAR, TEXT)
    };
    for (attribute, color) in [(DWMWA_CAPTION_COLOR, background), (DWMWA_TEXT_COLOR, text)] {
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                (&color as *const COLORREF).cast(),
                size_of::<COLORREF>() as u32,
            );
        }
    }
}

pub(super) fn bind_enter(
    source: &nwg::ControlHandle,
    button: &nwg::Button,
) -> Result<nwg::RawEventHandler, nwg::NwgError> {
    let button = button.handle.hwnd().unwrap().cast();
    nwg::bind_raw_event_handler(source, 0x10000, move |_, message, key, key_data| {
        if key != usize::from(VK_RETURN) {
            return None;
        }
        match message {
            WM_GETDLGCODE if key_data != 0 => Some(DLGC_WANTALLKEYS as isize),
            WM_KEYDOWN => {
                // Ignore autorepeat and use the same action as clicking the button.
                unsafe {
                    if key_data & (1 << 30) == 0 && IsWindowEnabled(button) != 0 {
                        SendMessageW(button, BM_CLICK, 0, 0);
                    }
                }
                Some(0)
            }
            WM_CHAR => Some(0),
            _ => None,
        }
    })
}

fn draw_button(item: &DRAWITEMSTRUCT, tone: ButtonTone, surface: COLORREF) {
    let disabled = item.itemState & ODS_DISABLED != 0;
    let pressed = item.itemState & ODS_SELECTED != 0;
    let focus = item.itemState & ODS_FOCUS != 0 && item.itemState & ODS_NOFOCUSRECT == 0;
    let high_contrast = high_contrast();
    let (background, outline, ink) = if high_contrast {
        unsafe {
            if pressed {
                (
                    GetSysColor(COLOR_HIGHLIGHT),
                    GetSysColor(COLOR_BTNTEXT),
                    GetSysColor(COLOR_HIGHLIGHTTEXT),
                )
            } else {
                let text = if disabled {
                    COLOR_GRAYTEXT
                } else {
                    COLOR_BTNTEXT
                };
                (
                    GetSysColor(COLOR_BTNFACE),
                    GetSysColor(COLOR_BTNTEXT),
                    GetSysColor(text),
                )
            }
        }
    } else if disabled {
        (surface, BORDER, rgb(141, 158, 183))
    } else {
        match tone {
            ButtonTone::Primary => {
                let fill = if pressed { rgb(54, 83, 194) } else { BLUE };
                (fill, fill, WHITE)
            }
            ButtonTone::Secondary => (if pressed { TINT } else { surface }, BORDER, TEXT),
            ButtonTone::Quiet => (if pressed { TINT } else { surface }, surface, ACCENT),
        }
    };
    let mut text = [0u16; 128];
    let dc = item.hDC;
    let rect = item.rcItem;
    if high_contrast {
        let fill = Brush::new(background);
        let border = Brush::new(outline);
        unsafe {
            FillRect(dc, &rect, fill.handle);
            FrameRect(dc, &rect, border.handle);
        }
    } else {
        let paper = Brush::new(surface);
        unsafe { FillRect(dc, &rect, paper.handle) };
        let outline = if focus { ACCENT } else { outline };
        rounded_surface(dc, &rect, (rect.bottom - rect.top) / 4, background, outline);
    }
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        let length = GetWindowTextW(item.hwndItem, text.as_mut_ptr(), text.len() as i32);
        let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0);
        if font != 0 {
            SelectObject(dc, font as _);
        }
        SetTextColor(dc, ink);
        SetBkMode(dc, TRANSPARENT as i32);
        let mut rect = item.rcItem;
        DrawTextW(
            dc,
            text.as_ptr(),
            length,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        if focus {
            rect.left += 3;
            rect.top += 3;
            rect.right -= 3;
            rect.bottom -= 3;
            DrawFocusRect(dc, &rect);
        }
        RestoreDC(dc, saved);
    }
}

fn rounded_surface(dc: HDC, rect: &RECT, corner: i32, fill: COLORREF, outline: COLORREF) {
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        SelectObject(dc, GetStockObject(DC_BRUSH));
        SelectObject(dc, GetStockObject(DC_PEN));
        SetDCBrushColor(dc, fill);
        SetDCPenColor(dc, outline);
        RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            corner,
            corner,
        );
        RestoreDC(dc, saved);
    }
}

fn high_contrast() -> bool {
    let mut settings = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        dwFlags: 0,
        lpszDefaultScheme: std::ptr::null_mut(),
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            settings.cbSize,
            (&mut settings as *mut HIGHCONTRASTW).cast(),
            0,
        ) != 0
            && settings.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

struct Brush {
    handle: HBRUSH,
    color: COLORREF,
}

impl Brush {
    fn new(color: COLORREF) -> Self {
        Self {
            handle: unsafe { CreateSolidBrush(color) },
            color,
        }
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.handle) };
    }
}
