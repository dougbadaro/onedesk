use std::cell::Cell;
use std::rc::Rc;
use std::{mem::size_of, ptr::null_mut};

use native_windows_gui as nwg;
use windows_sys::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BLACK_BRUSH, COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT,
    COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, CreateSolidBrush, DC_BRUSH, DC_PEN,
    DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawFocusRect, DrawTextW,
    FillRect, FrameRect, GetDC, GetMonitorInfoW, GetStockObject, GetSysColor, GetSysColorBrush,
    GetTextExtentPoint32W, HBRUSH, HDC, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, ReleaseDC, RestoreDC, RoundRect, SaveDC, ScreenToClient, SelectObject,
    SetBkColor, SetBkMode, SetDCBrushColor, SetDCPenColor, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::{
    CDDS_PREPAINT, CDRF_DODEFAULT, DRAWITEMSTRUCT, EM_SETCUEBANNER, LVM_SETBKCOLOR,
    LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETICONSPACING, LVM_SETTEXTBKCOLOR,
    LVM_SETTEXTCOLOR, LVS_EX_DOUBLEBUFFER, LVS_SHAREIMAGELISTS, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR,
    ODS_DISABLED, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED, PBM_SETBARCOLOR, PBM_SETBKCOLOR,
    SetWindowTheme,
};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, VK_RETURN};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_CLICK, BM_SETSTYLE, BS_OWNERDRAW, BeginDeferWindowPos, DI_NORMAL, DLGC_WANTALLKEYS,
    DeferWindowPos, DrawIconEx, EndDeferWindowPos, GWL_EXSTYLE, GWL_STYLE, GetClientRect,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextW, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
    HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsWindowVisible, IsZoomed,
    MINMAXINFO, SIZE_MINIMIZED, SPI_GETHIGHCONTRAST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW,
    WM_CHAR, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_ERASEBKGND,
    WM_GETDLGCODE, WM_GETFONT, WM_GETMINMAXINFO, WM_KEYDOWN, WM_NCCALCSIZE, WM_NCHITTEST,
    WM_NOTIFY, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOLORCHANGE, WS_BORDER, WS_EX_CLIENTEDGE,
    WS_EX_STATICEDGE, WS_OVERLAPPEDWINDOW,
};

use super::layout::{DEVICE_TILE_GAP, DEVICE_TILE_SIZE, Layout, MIN_SIZE, Slot, TITLE_HEIGHT};
use super::menu;
mod device_card;
use windows_sys::Win32::UI::Controls::{MEASUREITEMSTRUCT, ODT_MENU};
use windows_sys::Win32::UI::WindowsAndMessaging::WM_MEASUREITEM;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

const BACKGROUND: COLORREF = rgb(30, 30, 30);
const TOOLBAR: COLORREF = rgb(34, 32, 32);
const PANEL: COLORREF = rgb(34, 34, 34);
const FIELD: COLORREF = rgb(20, 20, 20);
const TEXT: COLORREF = rgb(245, 245, 245);
const MUTED: COLORREF = rgb(165, 165, 165);
const BORDER: COLORREF = rgb(74, 74, 74);
const PRIMARY: COLORREF = rgb(214, 55, 48);
const ACCENT: COLORREF = rgb(238, 76, 71);
const BANNER: COLORREF = rgb(250, 56, 48);
const TINT: COLORREF = rgb(52, 52, 52);

pub(super) fn menu_color(system: i32, color: COLORREF) -> COLORREF {
    if high_contrast() {
        unsafe { GetSysColor(system) }
    } else {
        color
    }
}

#[derive(Clone, Copy)]
pub(super) enum LabelTone {
    ToolbarText,
    ConnectionText,
    LocalText,
    LocalMuted,
    PanelText,
    PanelMuted,
    FooterText,
    Accent,
}

#[derive(Clone, Copy)]
pub(super) enum ButtonTone {
    Primary,
    Secondary,
    Quiet,
    Tab(bool),
    LibraryHeading,
    Close,
    Outline,
}

#[derive(Clone, Copy)]
pub(super) enum LibrarySurface {
    Empty,
    Devices,
    Updates,
}

pub(super) struct Theme {
    controls: Vec<(HWND, Slot)>,
    labels: Vec<(HWND, LabelTone)>,
    buttons: Vec<(HWND, ButtonTone)>,
    canvas: Brush,
    toolbar: Brush,
    library: Rc<Cell<LibrarySurface>>,
    session_page: Rc<Cell<bool>>,
    panel: Brush,
    field: Brush,
    banner: Brush,
    mark: nwg::Icon,
}

impl Theme {
    pub(super) fn new(
        mark: nwg::Icon,
        library: Rc<Cell<LibrarySurface>>,
        session_page: Rc<Cell<bool>>,
    ) -> Self {
        Self {
            controls: Vec::new(),
            labels: Vec::new(),
            buttons: Vec::new(),
            canvas: Brush::new(BACKGROUND),
            toolbar: Brush::new(TOOLBAR),
            library,
            session_page,
            panel: Brush::new(PANEL),
            field: Brush::new(FIELD),
            banner: Brush::new(BANNER),
            mark,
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
        window.set_icon(Some(&self.mark));
        set_caption_colors(hwnd);
        self.resize(hwnd);
        let handler =
            nwg::bind_raw_event_handler(&window.handle, 0x10000, move |hwnd, message, w, l| {
                let hwnd = hwnd.cast();
                match message {
                    WM_NCCALCSIZE if w != 0 => Some(0),
                    WM_NCHITTEST => Some(self.hit_test(hwnd, l)),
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
                        Some(
                            set_colors(w as HDC, TEXT, self.field.color, self.field.handle)
                                as isize,
                        )
                    }
                    WM_NOTIFY if l != 0 => {
                        let notification = unsafe { &*(l as *const NMHDR) };
                        if notification.code != NM_CUSTOMDRAW
                            || !self.controls.iter().any(|(child, slot)| {
                                *child == notification.hwndFrom && matches!(slot, Slot::Devices)
                            })
                            || high_contrast()
                        {
                            return None;
                        }
                        let draw = unsafe { &*(l as *const NMCUSTOMDRAW) };
                        if draw.dwDrawStage == CDDS_PREPAINT {
                            let mut rect = RECT::default();
                            unsafe {
                                GetClientRect(notification.hwndFrom, &mut rect);
                                FillRect(draw.hdc, &rect, self.canvas.handle);
                            }
                        }
                        Some(device_card::paint(draw).unwrap_or(CDRF_DODEFAULT as isize))
                    }
                    WM_DRAWITEM if l != 0 => {
                        // Windows supplies this structure for the duration of WM_DRAWITEM.
                        let item = unsafe { &*(l as *const DRAWITEMSTRUCT) };
                        if item.CtlType == ODT_MENU {
                            menu::draw(hwnd, item);
                            return Some(1);
                        }
                        let (_, tone) = self.buttons.iter().find(|(id, _)| *id == item.hwndItem)?;
                        let slot = self
                            .controls
                            .iter()
                            .find(|(id, _)| *id == item.hwndItem)
                            .map(|(_, slot)| *slot);
                        let (tone, surface) = match slot {
                            Some(Slot::HomeTab) => {
                                if self.session_page.get() {
                                    (ButtonTone::Quiet, TOOLBAR)
                                } else {
                                    (ButtonTone::Tab(true), TOOLBAR)
                                }
                            }
                            Some(Slot::SessionTab) => {
                                (ButtonTone::Tab(self.session_page.get()), TOOLBAR)
                            }
                            Some(
                                Slot::Minimize
                                | Slot::Maximize
                                | Slot::Close
                                | Slot::Stop
                                | Slot::NewTab,
                            ) => (*tone, TOOLBAR),
                            Some(Slot::Updates) => (*tone, TOOLBAR),
                            Some(Slot::Paste | Slot::Connect) => (*tone, FIELD),
                            Some(
                                Slot::SessionScale
                                | Slot::SessionTest
                                | Slot::SessionControl
                                | Slot::SessionFolder
                                | Slot::StopViewing,
                            ) => (*tone, FIELD),
                            Some(Slot::Recent) => (ButtonTone::LibraryHeading, BACKGROUND),
                            Some(
                                Slot::Grid
                                | Slot::Compact
                                | Slot::Rows
                                | Slot::Revoke
                                | Slot::Copy
                                | Slot::LocalInfo
                                | Slot::Control,
                            ) => (*tone, BACKGROUND),
                            _ => (*tone, PANEL),
                        };
                        let symbol = match slot {
                            Some(Slot::Minimize) => Some("−"),
                            Some(Slot::Maximize) if unsafe { IsZoomed(hwnd) } != 0 => Some("❐"),
                            Some(Slot::Maximize) => Some("□"),
                            Some(Slot::Close) => Some("×"),
                            Some(Slot::Paste) => Some("⇥"),
                            Some(Slot::Connect) => Some("→"),
                            Some(Slot::Updates) => Some("☰"),
                            Some(Slot::Grid) => Some("▦"),
                            Some(Slot::Compact) => Some("⠿"),
                            Some(Slot::Rows) => Some("≡"),
                            Some(Slot::HomeTab) if self.session_page.get() => Some("▣+"),
                            Some(Slot::NewTab) => Some("▣+"),
                            Some(Slot::SessionScale) => Some("▣"),
                            Some(Slot::SessionTest) => Some("◷"),
                            Some(Slot::SessionControl) => Some("⌨"),
                            Some(Slot::SessionFolder) => Some("▤"),
                            Some(Slot::StopViewing) => Some("×"),
                            Some(Slot::Revoke) => Some("▣"),
                            Some(Slot::LocalInfo) => Some("ⓘ"),
                            _ => None,
                        };
                        draw_button(item, tone, surface, symbol, slot);
                        Some(1)
                    }
                    WM_MEASUREITEM if l != 0 => {
                        let item = unsafe { &mut *(l as *mut MEASUREITEMSTRUCT) };
                        if item.CtlType != ODT_MENU {
                            return None;
                        }
                        menu::measure(hwnd, item);
                        Some(1)
                    }
                    WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
                        set_caption_colors(hwnd);
                        unsafe { InvalidateRect(hwnd, std::ptr::null(), 1) };
                        None
                    }
                    _ => None,
                }
            })?;
        unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
        Ok(handler)
    }

    fn hit_test(&self, hwnd: HWND, position: isize) -> isize {
        let mut cursor = POINT {
            x: position as i16 as i32,
            y: (position >> 16) as i16 as i32,
        };
        let mut bounds = RECT::default();
        unsafe {
            GetWindowRect(hwnd, &mut bounds);
        }
        let metrics = Metrics::new(hwnd);
        if unsafe { IsZoomed(hwnd) } == 0 {
            let edge = metrics.pixels(7);
            let left = cursor.x < bounds.left + edge;
            let right = cursor.x >= bounds.right - edge;
            let top = cursor.y < bounds.top + edge;
            let bottom = cursor.y >= bounds.bottom - edge;
            match (left, right, top, bottom) {
                (true, _, true, _) => return HTTOPLEFT as isize,
                (_, true, true, _) => return HTTOPRIGHT as isize,
                (true, _, _, true) => return HTBOTTOMLEFT as isize,
                (_, true, _, true) => return HTBOTTOMRIGHT as isize,
                (true, _, _, _) => return HTLEFT as isize,
                (_, true, _, _) => return HTRIGHT as isize,
                (_, _, true, _) => return HTTOP as isize,
                (_, _, _, true) => return HTBOTTOM as isize,
                _ => {}
            }
        }
        unsafe {
            ScreenToClient(hwnd, &mut cursor);
        }
        if cursor.y < metrics.pixels(TITLE_HEIGHT)
            && !self.controls.iter().any(|(child, slot)| {
                if matches!(slot, Slot::Brand) || unsafe { IsWindowVisible(*child) } == 0 {
                    return false;
                }
                let rect = metrics.rect(self.position(*slot));
                (rect.left..rect.right).contains(&cursor.x)
                    && (rect.top..rect.bottom).contains(&cursor.y)
            })
        {
            HTCAPTION as isize
        } else {
            HTCLIENT as isize
        }
    }

    fn resize(&self, hwnd: HWND) {
        let metrics = Metrics::new(hwnd);
        let mut positions = unsafe { BeginDeferWindowPos(self.controls.len() as i32) };
        for &(child, slot) in &self.controls {
            if positions.is_null() {
                return;
            }
            let rect = metrics.rect(self.position(slot));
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
                for &(child, slot) in &self.controls {
                    if matches!(slot, Slot::Devices) {
                        set_device_list_colors(child);
                        SendMessageW(child, LVM_SETCOLUMNWIDTH, 0, -2);
                    }
                }
                InvalidateRect(hwnd, std::ptr::null(), 1);
            }
        }
    }

    fn position(&self, slot: Slot) -> Slot {
        match slot {
            Slot::HomeTab if self.session_page.get() => Slot::NewTab,
            Slot::SessionTab if self.session_page.get() => Slot::HomeTab,
            _ => slot,
        }
    }

    fn background(&self, window: HWND, dc: HDC) {
        let metrics = Metrics::new(window);
        if high_contrast() {
            unsafe {
                FillRect(dc, &metrics.client, GetSysColorBrush(COLOR_WINDOW));
            }
            return;
        }
        unsafe {
            FillRect(dc, &metrics.client, self.canvas.handle);
            FillRect(dc, &metrics.rect(Slot::Toolbar), self.toolbar.handle);
            FillRect(dc, &metrics.rect(Slot::ConnectionBar), self.field.handle);
            FillRect(dc, &metrics.rect(Slot::Footer), self.banner.handle);
            let mut lower_edge = metrics.client;
            lower_edge.top = (lower_edge.bottom - metrics.pixels(2)).max(0);
            FillRect(dc, &lower_edge, self.banner.handle);
            let mut title_edge = metrics.rect(Slot::Toolbar);
            title_edge.top = title_edge.bottom - 1;
            FillRect(dc, &title_edge, Brush::new(rgb(57, 54, 54)).handle);
        }
        if !self.session_page.get() {
            if matches!(self.library.get(), LibrarySurface::Updates) {
                rounded_surface(dc, &metrics.rect(Slot::UpdateSurface), 3, PANEL, BORDER);
            } else {
                unsafe {
                    FillRect(
                        dc,
                        &metrics.rect(Slot::LibraryRule),
                        Brush::new(rgb(101, 101, 101)).handle,
                    );
                }
            }
            if self.controls.iter().any(|(child, slot)| {
                matches!(slot, Slot::Name) && unsafe { IsWindowVisible(*child) } != 0
            }) {
                rounded_surface(dc, &metrics.rect(Slot::NameShell), 3, FIELD, BORDER);
            }
        }
        let mark = metrics.rect(Slot::Mark);
        unsafe {
            DrawIconEx(
                dc,
                mark.left,
                mark.top,
                self.mark.handle.cast(),
                mark.right - mark.left,
                mark.bottom - mark.top,
                0,
                null_mut(),
                DI_NORMAL,
            );
        }
        let green = rgb(22, 158, 63);
        rounded_surface(
            dc,
            &metrics.rect(Slot::StatusDot),
            metrics.pixels(15),
            green,
            green,
        );
        let mut dot = metrics.rect(Slot::StatusDot);
        dot.top -= metrics.pixels(1);
        unsafe {
            let saved = SaveDC(dc);
            if saved != 0 {
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, TEXT);
                DrawTextW(
                    dc,
                    windows_sys::w!("✓"),
                    1,
                    &mut dot,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                RestoreDC(dc, saved);
            }
        }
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
            LabelTone::ConnectionText => (TEXT, &self.field),
            LabelTone::LocalText => (TEXT, &self.canvas),
            LabelTone::LocalMuted => (MUTED, &self.canvas),
            LabelTone::PanelText => (TEXT, &self.panel),
            LabelTone::PanelMuted => (MUTED, &self.panel),
            LabelTone::FooterText => (TEXT, &self.banner),
            LabelTone::Accent => (ACCENT, &self.canvas),
        }
    }
}

pub(super) fn share_image_lists(list: &nwg::ListView) {
    let hwnd = list.handle.hwnd().unwrap().cast();
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style | LVS_SHAREIMAGELISTS as isize);
    }
}

pub(super) fn flatten_input(input: &nwg::TextInput, placeholder: &str) {
    let hwnd = input.handle.hwnd().unwrap().cast();
    let hint: Vec<_> = placeholder
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        remove_control_border(hwnd);
        SendMessageW(hwnd, EM_SETCUEBANNER, 1, hint.as_ptr() as isize);
    }
}

fn remove_control_border(hwnd: HWND) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_BORDER as isize));
        let extended = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            extended & !((WS_EX_CLIENTEDGE | WS_EX_STATICEDGE) as isize),
        );
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

pub(super) fn input_padding() -> Option<[u8; 3]> {
    padding_color(FIELD)
}

pub(super) fn set_fitted_label(
    label: &nwg::Label,
    text: &str,
    regular: &nwg::Font,
    compact: &nwg::Font,
) {
    let hwnd = label.handle.hwnd().unwrap().cast();
    let utf16: Vec<_> = text.encode_utf16().collect();
    let fits = unsafe {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            false
        } else {
            let previous = SelectObject(dc, regular.handle.cast());
            let mut extent = SIZE::default();
            let mut bounds = RECT::default();
            let fits = GetTextExtentPoint32W(dc, utf16.as_ptr(), utf16.len() as i32, &mut extent)
                != 0
                && GetClientRect(hwnd, &mut bounds) != 0
                && extent.cx < bounds.right;
            SelectObject(dc, previous);
            ReleaseDC(hwnd, dc);
            fits
        }
    };
    label.set_font(Some(if fits { regular } else { compact }));
    label.set_text(text);
}

pub(super) fn bind_viewport(
    handle: &nwg::ControlHandle,
) -> Result<nwg::RawEventHandler, nwg::NwgError> {
    nwg::bind_raw_event_handler(handle, 0x10002, |hwnd, message, dc, _| {
        if message != WM_ERASEBKGND {
            return None;
        }
        let mut bounds = RECT::default();
        unsafe {
            if GetClientRect(hwnd.cast(), &mut bounds) != 0 {
                FillRect(dc as HDC, &bounds, GetStockObject(BLACK_BRUSH).cast());
            }
        }
        Some(1)
    })
}

pub(super) fn color_update_progress(handle: &nwg::ControlHandle) {
    let hwnd = handle.hwnd().unwrap().cast();
    unsafe {
        if high_contrast() {
            SetWindowTheme(hwnd, null_mut(), null_mut());
        } else {
            let empty = [0u16];
            SetWindowTheme(hwnd, empty.as_ptr(), empty.as_ptr());
            SendMessageW(hwnd, PBM_SETBKCOLOR, 0, rgb(62, 62, 62) as isize);
            SendMessageW(hwnd, PBM_SETBARCOLOR, 0, ACCENT as isize);
        }
    }
}

pub(super) fn invalidate(window: &nwg::Window) {
    invalidate_control(&window.handle);
}

pub(super) fn invalidate_control(handle: &nwg::ControlHandle) {
    unsafe { InvalidateRect(handle.hwnd().unwrap().cast(), std::ptr::null(), 1) };
}

pub(super) fn relayout(window: &nwg::Window) {
    unsafe { SendMessageW(window.handle.hwnd().unwrap().cast(), WM_SIZE, 0, 0) };
}

pub(super) fn device_tile_size(handle: &nwg::ControlHandle) -> (i32, i32) {
    let dpi = unsafe { GetDpiForWindow(handle.hwnd().unwrap().cast()) }.max(96) as i32;
    (
        (DEVICE_TILE_SIZE.0 * dpi + 48) / 96,
        (DEVICE_TILE_SIZE.1 * dpi + 48) / 96,
    )
}

pub(super) fn space_device_tiles(list: &nwg::ListView) {
    let (width, height) = device_tile_size(&list.handle);
    let hwnd = list.handle.hwnd().unwrap().cast();
    let gap = (DEVICE_TILE_GAP * unsafe { GetDpiForWindow(hwnd) }.max(96) as i32 + 48) / 96;
    let spacing = ((height + gap) << 16) | (width + gap);
    unsafe { SendMessageW(hwnd, LVM_SETICONSPACING, 0, spacing as isize) };
}

pub(super) fn selected_device_row(list: &nwg::ListView) -> Option<usize> {
    use windows_sys::Win32::UI::Controls::{LVM_GETNEXTITEM, LVNI_SELECTED};
    let row = unsafe {
        SendMessageW(
            list.handle.hwnd().unwrap().cast(),
            LVM_GETNEXTITEM,
            usize::MAX,
            LVNI_SELECTED as isize,
        )
    };
    usize::try_from(row).ok()
}

pub(super) fn color_device_list(handle: &nwg::ControlHandle) {
    set_device_list_colors(handle.hwnd().unwrap().cast());
}

pub(super) fn prepare_device_list(handle: &nwg::ControlHandle) {
    let hwnd = handle.hwnd().unwrap().cast();
    let no_theme = [0u16];
    unsafe {
        // Use the list's configured colors for its background as well as its text.
        SetWindowTheme(hwnd, no_theme.as_ptr(), no_theme.as_ptr());
        remove_control_border(hwnd);
        SendMessageW(
            hwnd,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            LVS_EX_DOUBLEBUFFER as usize,
            LVS_EX_DOUBLEBUFFER as isize,
        );
    }
}

fn set_device_list_colors(hwnd: HWND) {
    unsafe {
        let (text, background) = if high_contrast() {
            (GetSysColor(COLOR_WINDOWTEXT), GetSysColor(COLOR_WINDOW))
        } else {
            (TEXT, BACKGROUND)
        };
        SendMessageW(hwnd, LVM_SETTEXTCOLOR, 0, text as isize);
        SendMessageW(hwnd, LVM_SETTEXTBKCOLOR, 0, background as isize);
        SendMessageW(hwnd, LVM_SETBKCOLOR, 0, background as isize);
    }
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
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe {
        GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
    } != 0
    {
        limits.ptMaxPosition.x = monitor.rcWork.left - monitor.rcMonitor.left;
        limits.ptMaxPosition.y = monitor.rcWork.top - monitor.rcMonitor.top;
        limits.ptMaxSize.x = monitor.rcWork.right - monitor.rcWork.left;
        limits.ptMaxSize.y = monitor.rcWork.bottom - monitor.rcWork.top;
    }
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

fn draw_button(
    item: &DRAWITEMSTRUCT,
    tone: ButtonTone,
    surface: COLORREF,
    symbol: Option<&str>,
    slot: Option<Slot>,
) {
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
        let outline = if matches!(tone, ButtonTone::Tab(_)) {
            surface
        } else {
            BORDER
        };
        (surface, outline, rgb(121, 121, 121))
    } else {
        match tone {
            ButtonTone::Primary => {
                let fill = if pressed { rgb(193, 45, 37) } else { PRIMARY };
                (fill, ACCENT, TEXT)
            }
            ButtonTone::Secondary => (if pressed { TINT } else { surface }, BORDER, TEXT),
            ButtonTone::Quiet => (if pressed { TINT } else { surface }, surface, TEXT),
            ButtonTone::Tab(true) => (FIELD, FIELD, TEXT),
            ButtonTone::Tab(false) => (if pressed { PANEL } else { surface }, surface, MUTED),
            ButtonTone::LibraryHeading => (if pressed { PANEL } else { surface }, surface, ACCENT),
            ButtonTone::Close => (if pressed { PRIMARY } else { surface }, surface, TEXT),
            ButtonTone::Outline => (if pressed { TINT } else { surface }, ACCENT, ACCENT),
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
        rounded_surface(dc, &rect, 4, background, outline);
    }
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        let length = if let Some(symbol) = symbol {
            let mut count = 0;
            for (cell, code) in text.iter_mut().zip(symbol.encode_utf16()) {
                *cell = code;
                count += 1;
            }
            count
        } else {
            GetWindowTextW(item.hwndItem, text.as_mut_ptr(), text.len() as i32)
        };
        let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0);
        if font != 0 {
            SelectObject(dc, font as _);
        }
        SetTextColor(dc, ink);
        SetBkMode(dc, TRANSPARENT as i32);
        let mut rect = item.rcItem;
        let tab = matches!(slot, Some(Slot::HomeTab | Slot::SessionTab));
        let invite = matches!(slot, Some(Slot::Copy)) && matches!(tone, ButtonTone::Outline);
        let leading_icon = (tab && symbol.is_none()) || invite;
        let icon = match slot {
            Some(Slot::HomeTab | Slot::NewTab | Slot::SessionTab | Slot::SessionScale) => {
                Some(ChromeIcon::Monitor)
            }
            Some(Slot::Paste) => Some(ChromeIcon::Paste),
            Some(Slot::Connect) => Some(ChromeIcon::Arrow),
            Some(Slot::Updates) => Some(ChromeIcon::Menu),
            Some(Slot::Grid) => Some(ChromeIcon::Tiles),
            Some(Slot::Compact) => Some(ChromeIcon::Compact),
            Some(Slot::Rows) => Some(ChromeIcon::Rows),
            Some(Slot::SessionControl) => Some(ChromeIcon::Keyboard),
            Some(Slot::SessionFolder) => Some(ChromeIcon::Folder),
            Some(Slot::SessionTest) => Some(ChromeIcon::Record),
            Some(Slot::LocalInfo) => Some(ChromeIcon::Info),
            Some(Slot::Copy) if invite => Some(ChromeIcon::Reply),
            Some(Slot::Revoke) => Some(ChromeIcon::Lock),
            _ => None,
        };
        if let Some(icon) = icon {
            let dpi = GetDpiForWindow(item.hwndItem).max(96) as i32;
            let center = if leading_icon {
                rect.left + 16 * dpi / 96
            } else {
                (rect.left + rect.right) / 2
            };
            icon.draw(
                dc,
                center,
                (rect.top + rect.bottom) / 2,
                dpi,
                ink,
                matches!(slot, Some(Slot::HomeTab | Slot::NewTab)) && !leading_icon,
            );
            if leading_icon {
                rect.left += (if invite { 25 } else { 29 }) * dpi / 96;
            }
        }
        let category = matches!(slot, Some(Slot::Recent));
        if leading_icon || icon.is_none() {
            DrawTextW(
                dc,
                text.as_ptr(),
                length,
                &mut rect,
                (if leading_icon || category {
                    0
                } else {
                    DT_CENTER
                }) | DT_VCENTER
                    | DT_SINGLELINE
                    | DT_NOPREFIX
                    | windows_sys::Win32::Graphics::Gdi::DT_END_ELLIPSIS,
            );
        }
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

#[derive(Clone, Copy)]
enum ChromeIcon {
    Monitor,
    Arrow,
    Paste,
    Menu,
    Lock,
    Tiles,
    Compact,
    Rows,
    Keyboard,
    Folder,
    Record,
    Info,
    Reply,
}

impl ChromeIcon {
    fn draw(self, dc: HDC, x: i32, y: i32, dpi: i32, color: COLORREF, plus: bool) {
        use windows_sys::Win32::Graphics::Gdi::{LineTo, MoveToEx};
        let paths: &[&[(i32, i32)]] = match self {
            Self::Monitor => &[
                &[(-9, -7), (9, -7), (9, 5), (-9, 5), (-9, -7)],
                &[(-4, 8), (4, 8)],
                &[(0, 5), (0, 8)],
            ],
            Self::Arrow => &[&[(-8, 0), (7, 0)], &[(1, -6), (7, 0), (1, 6)]],
            Self::Paste => &[
                &[(-5, -6), (-7, -6), (-7, 8), (7, 8), (7, -6), (5, -6)],
                &[(-4, -8), (4, -8), (4, -4), (-4, -4), (-4, -8)],
                &[(-3, 0), (3, 0)],
                &[(-3, 4), (3, 4)],
            ],
            Self::Menu => &[&[(-9, -7), (9, -7)], &[(-9, 0), (9, 0)], &[(-9, 7), (9, 7)]],
            Self::Lock => &[
                &[(-6, -1), (6, -1), (6, 8), (-6, 8), (-6, -1)],
                &[(-4, -1), (-4, -6), (-2, -8), (2, -8), (4, -6), (4, -1)],
                &[(0, 2), (0, 5)],
            ],
            Self::Tiles | Self::Compact | Self::Record => &[],
            Self::Info => &[&[(0, -3), (0, -2)], &[(0, 0), (0, 5)]],
            Self::Reply => &[&[
                (-8, 5),
                (-7, 1),
                (-4, -2),
                (0, -3),
                (2, -3),
                (2, -7),
                (8, -1),
                (2, 5),
                (2, 1),
                (-2, 1),
                (-6, 3),
                (-8, 5),
            ]],
            Self::Rows => &[
                &[(-4, -6), (9, -6)],
                &[(-4, 0), (9, 0)],
                &[(-4, 6), (9, 6)],
                &[(-9, -6), (-7, -6)],
                &[(-9, 0), (-7, 0)],
                &[(-9, 6), (-7, 6)],
            ],
            Self::Keyboard => &[
                &[(-9, -5), (9, -5), (9, 5), (-9, 5), (-9, -5)],
                &[(-6, 1), (-4, 1)],
                &[(-2, 1), (0, 1)],
                &[(2, 1), (4, 1)],
                &[(6, 1), (7, 1)],
                &[(-4, 3), (4, 3)],
            ],
            Self::Folder => &[&[
                (-9, -7),
                (-3, -7),
                (0, -4),
                (9, -4),
                (9, 6),
                (-9, 6),
                (-9, -7),
            ]],
        };
        let additions: &[&[(i32, i32)]] = if plus {
            &[&[(6, 9), (12, 9)], &[(9, 6), (9, 12)]]
        } else {
            &[]
        };
        unsafe {
            SelectObject(dc, GetStockObject(DC_PEN));
            SetDCPenColor(dc, color);
            if matches!(
                self,
                Self::Tiles | Self::Compact | Self::Record | Self::Info
            ) {
                SelectObject(
                    dc,
                    GetStockObject(windows_sys::Win32::Graphics::Gdi::NULL_BRUSH),
                );
            }
            if matches!(self, Self::Record | Self::Info) {
                let radius = 7 * dpi / 96;
                windows_sys::Win32::Graphics::Gdi::Ellipse(
                    dc,
                    x - radius,
                    y - radius,
                    x + radius + 1,
                    y + radius + 1,
                );
                if matches!(self, Self::Record) {
                    let inner = 4 * dpi / 96;
                    windows_sys::Win32::Graphics::Gdi::Ellipse(
                        dc,
                        x - inner,
                        y - inner,
                        x + inner + 1,
                        y + inner + 1,
                    );
                }
            }
            if matches!(self, Self::Tiles | Self::Compact) {
                let rows: &[i32] = if matches!(self, Self::Tiles) {
                    &[-8, 2]
                } else {
                    &[-8, -2, 4]
                };
                let height = if matches!(self, Self::Tiles) { 7 } else { 5 };
                for &row in rows {
                    for column in [-8, 2] {
                        windows_sys::Win32::Graphics::Gdi::Ellipse(
                            dc,
                            x + column * dpi / 96,
                            y + row * dpi / 96,
                            x + (column + 7) * dpi / 96,
                            y + (row + height) * dpi / 96,
                        );
                    }
                }
            }
            for path in paths.iter().chain(additions) {
                let (start_x, start_y) = path[0];
                MoveToEx(
                    dc,
                    x + start_x * dpi / 96,
                    y + start_y * dpi / 96,
                    null_mut(),
                );
                for &(dx, dy) in &path[1..] {
                    LineTo(dc, x + dx * dpi / 96, y + dy * dpi / 96);
                }
            }
        }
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
