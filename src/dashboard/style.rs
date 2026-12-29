use std::cell::Cell;
use std::rc::Rc;
use std::{mem::size_of, ptr::null_mut};

use native_windows_gui as nwg;
use windows_sys::Win32::Foundation::{COLORREF, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
    COLOR_WINDOW, COLOR_WINDOWTEXT, CreateFontW, CreateSolidBrush, DC_BRUSH, DC_PEN, DT_CENTER,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteObject, DrawFocusRect, DrawTextW,
    FillRect, FrameRect, GetMonitorInfoW, GetStockObject, GetSysColor, GetSysColorBrush, HBRUSH,
    HDC, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, RestoreDC,
    RoundRect, SaveDC, ScreenToClient, SelectObject, SetBkColor, SetBkMode, SetDCBrushColor,
    SetDCPenColor, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_SETCUEBANNER, LVM_SETCOLUMNWIDTH, LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR,
    LVS_SHAREIMAGELISTS, ODS_DISABLED, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED, SetWindowTheme,
};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, VK_RETURN};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_CLICK, BM_SETSTYLE, BS_OWNERDRAW, BeginDeferWindowPos, DLGC_WANTALLKEYS, DeferWindowPos,
    EndDeferWindowPos, GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextW, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT,
    HTTOP, HTTOPLEFT, HTTOPRIGHT, IsWindowVisible, IsZoomed, MINMAXINFO, SIZE_MINIMIZED,
    SPI_GETHIGHCONTRAST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SendMessageW, SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW, WM_CHAR, WM_CTLCOLOREDIT,
    WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_ERASEBKGND, WM_GETDLGCODE, WM_GETFONT,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_NCCALCSIZE, WM_NCHITTEST, WM_SETTINGCHANGE, WM_SIZE,
    WM_SYSCOLORCHANGE, WS_BORDER, WS_EX_CLIENTEDGE, WS_EX_STATICEDGE, WS_OVERLAPPEDWINDOW,
};

use super::layout::{Layout, MIN_SIZE, Slot};

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

const BACKGROUND: COLORREF = rgb(29, 29, 29);
const TOOLBAR: COLORREF = rgb(34, 32, 32);
const PANEL: COLORREF = rgb(33, 33, 33);
const FIELD: COLORREF = rgb(19, 19, 19);
const TEXT: COLORREF = rgb(248, 248, 248);
const MUTED: COLORREF = rgb(164, 164, 164);
const BORDER: COLORREF = rgb(63, 63, 63);
const PRIMARY: COLORREF = rgb(235, 53, 47);
const ACCENT: COLORREF = rgb(240, 69, 63);
const TINT: COLORREF = rgb(52, 52, 52);

#[derive(Clone, Copy)]
pub(super) enum LabelTone {
    ToolbarText,
    LocalText,
    LocalMuted,
    Text,
    FooterText,
    Accent,
}

#[derive(Clone, Copy)]
pub(super) enum ButtonTone {
    Primary,
    Secondary,
    Quiet,
    Tab(bool),
    Close,
    Card(usize),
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
            field: Brush::new(FIELD),
            banner: Brush::new(rgb(248, 57, 48)),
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
                    WM_DRAWITEM if l != 0 => {
                        // Windows supplies this structure for the duration of WM_DRAWITEM.
                        let item = unsafe { &*(l as *const DRAWITEMSTRUCT) };
                        let (_, tone) = self.buttons.iter().find(|(id, _)| *id == item.hwndItem)?;
                        let slot = self
                            .controls
                            .iter()
                            .find(|(id, _)| *id == item.hwndItem)
                            .map(|(_, slot)| *slot);
                        let (tone, surface) = match slot {
                            Some(Slot::HomeTab) => {
                                (ButtonTone::Tab(!self.session_page.get()), TOOLBAR)
                            }
                            Some(Slot::SessionTab) => {
                                (ButtonTone::Tab(self.session_page.get()), TOOLBAR)
                            }
                            Some(Slot::Minimize | Slot::Maximize | Slot::Close | Slot::Stop) => {
                                (*tone, TOOLBAR)
                            }
                            Some(Slot::Updates | Slot::Paste | Slot::Connect) => (*tone, FIELD),
                            Some(Slot::Copy) => (ButtonTone::Outline, BACKGROUND),
                            Some(Slot::Recent | Slot::Favorites | Slot::Grid | Slot::Rows) => {
                                (*tone, BACKGROUND)
                            }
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
                            Some(Slot::Rows) => Some("≡"),
                            _ => None,
                        };
                        draw_button(item, tone, surface, symbol);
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
        if cursor.y < metrics.pixels(39)
            && !self.controls.iter().any(|(child, slot)| {
                if matches!(slot, Slot::Brand) || unsafe { IsWindowVisible(*child) } == 0 {
                    return false;
                }
                let rect = metrics.rect(*slot);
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
                for &(child, slot) in &self.controls {
                    if matches!(slot, Slot::Devices) {
                        let colors = if high_contrast() {
                            (GetSysColor(COLOR_WINDOWTEXT), GetSysColor(COLOR_WINDOW))
                        } else {
                            (TEXT, FIELD)
                        };
                        SendMessageW(child, LVM_SETTEXTCOLOR, 0, colors.0 as isize);
                        SendMessageW(child, LVM_SETTEXTBKCOLOR, 0, colors.1 as isize);
                        SendMessageW(
                            child,
                            windows_sys::Win32::UI::Controls::LVM_SETBKCOLOR,
                            0,
                            colors.1 as isize,
                        );
                        SendMessageW(child, LVM_SETCOLUMNWIDTH, 0, -2);
                    }
                }
                InvalidateRect(hwnd, std::ptr::null(), 1);
            }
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
            FillRect(dc, &metrics.rect(Slot::ConnectionBar), self.toolbar.handle);
            FillRect(dc, &metrics.rect(Slot::Footer), self.banner.handle);
        }
        rounded_surface(dc, &metrics.rect(Slot::InviteShell), 4, FIELD, BORDER);
        if !self.session_page.get() {
            if matches!(self.library.get(), LibrarySurface::Updates) {
                rounded_surface(dc, &metrics.rect(Slot::UpdateSurface), 3, PANEL, BORDER);
            } else {
                let mut rule = metrics.rect(Slot::DevicesPanel);
                rule.top -= metrics.pixels(14);
                rule.bottom = rule.top + 1;
                unsafe {
                    FillRect(dc, &rule, Brush::new(rgb(114, 114, 114)).handle);
                }
                if metrics.client.bottom >= metrics.pixels(840)
                    && self.controls.iter().any(|(child, slot)| {
                        matches!(slot, Slot::Card(0)) && unsafe { IsWindowVisible(*child) } != 0
                    })
                {
                    for (index, (color, title)) in [
                        (rgb(39, 62, 84), "OneDesk"),
                        (rgb(165, 66, 111), "Acesso sem confirmação"),
                        (rgb(61, 104, 137), "Conexão criptografada"),
                        (rgb(224, 161, 61), "Computadores salvos"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let mut rail = metrics.rect(Slot::Card(index));
                        rail.bottom = rail.top - metrics.pixels(10);
                        rail.top -= metrics.pixels(90);
                        let title: Vec<_> = title.encode_utf16().collect();
                        unsafe {
                            FillRect(dc, &rail, Brush::new(color).handle);
                            let saved = SaveDC(dc);
                            SetBkMode(dc, TRANSPARENT as i32);
                            SetTextColor(dc, TEXT);
                            let font =
                                GetStockObject(windows_sys::Win32::Graphics::Gdi::DEFAULT_GUI_FONT);
                            SelectObject(dc, font);
                            DrawTextW(
                                dc,
                                title.as_ptr(),
                                title.len() as i32,
                                &mut rail,
                                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                            );
                            RestoreDC(dc, saved);
                        }
                    }
                }
            }
            rounded_surface(dc, &metrics.rect(Slot::NameShell), 3, FIELD, BORDER);
        }
        let mut mark = metrics.rect(Slot::Mark);
        mark.bottom -= metrics.pixels(4);
        let red = Brush::new(ACCENT);
        unsafe {
            FrameRect(dc, &mark, red.handle);
            mark.top = mark.bottom + 1;
            mark.bottom = mark.top + metrics.pixels(2);
            mark.left += metrics.pixels(7);
            mark.right -= metrics.pixels(7);
            FillRect(dc, &mark, red.handle);
        }
        let green = rgb(31, 162, 59);
        rounded_surface(
            dc,
            &metrics.rect(Slot::StatusDot),
            metrics.pixels(17),
            green,
            green,
        );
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
            LabelTone::LocalText => (TEXT, &self.canvas),
            LabelTone::LocalMuted => (MUTED, &self.canvas),
            LabelTone::Text => (TEXT, &self.canvas),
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
        let no_theme = [0u16];
        SetWindowTheme(hwnd, no_theme.as_ptr(), no_theme.as_ptr());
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
        SendMessageW(hwnd, EM_SETCUEBANNER, 1, hint.as_ptr() as isize);
    }
}

pub(super) fn input_padding() -> Option<[u8; 3]> {
    padding_color(FIELD)
}

pub(super) fn invalidate(window: &nwg::Window) {
    unsafe { InvalidateRect(window.handle.hwnd().unwrap().cast(), std::ptr::null(), 1) };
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

fn draw_button(item: &DRAWITEMSTRUCT, tone: ButtonTone, surface: COLORREF, symbol: Option<&str>) {
    if let ButtonTone::Card(index) = tone
        && !high_contrast()
    {
        draw_card(item, index);
        return;
    }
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
            ButtonTone::Tab(true) => (TINT, BORDER, TEXT),
            ButtonTone::Tab(false) => (if pressed { PANEL } else { surface }, surface, MUTED),
            ButtonTone::Close => (if pressed { PRIMARY } else { surface }, surface, TEXT),
            ButtonTone::Outline => (if pressed { TINT } else { surface }, ACCENT, ACCENT),
            ButtonTone::Card(_) => (PANEL, BORDER, TEXT),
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

fn draw_card(item: &DRAWITEMSTRUCT, index: usize) {
    let colors = [
        rgb(86, 94, 99),
        rgb(205, 42, 41),
        rgb(141, 29, 63),
        rgb(52, 102, 151),
        rgb(182, 54, 84),
    ];
    let glyphs = ["⇥", "⚿", "↻", "◉", "▣"];
    let area = item.rcItem;
    let dc = item.hDC;
    let shade = colors[index];
    let body = Brush::new(shade);
    unsafe {
        FillRect(dc, &area, body.handle);
    }
    let horizontal = matches!(index, 0 | 2) && area.bottom - area.top >= 140;
    let mut art = area;
    if horizontal {
        art.bottom = area.top + (area.bottom - area.top) * 4 / 9;
    } else {
        art.right = area.left + (area.right - area.left) * 4 / 10;
    }
    let channels = [shade & 255, (shade >> 8) & 255, (shade >> 16) & 255];
    for step in 0..18 {
        let darkness = if horizontal { 10 + step } else { 28 - step };
        let color = channels.map(|value| (value * (34 - darkness) / 34) as u8);
        let brush = Brush::new(rgb(color[0], color[1], color[2]));
        let mut slice = art;
        if horizontal {
            slice.top = art.top + (art.bottom - art.top) * step as i32 / 18;
            slice.bottom = art.top + (art.bottom - art.top) * (step as i32 + 1) / 18;
        } else {
            slice.left = art.left + (art.right - art.left) * step as i32 / 18;
            slice.right = art.left + (art.right - art.left) * (step as i32 + 1) / 18;
        }
        unsafe {
            FillRect(dc, &slice, brush.handle);
        }
    }
    let mut title = area;
    title.left = if horizontal {
        area.left + 15
    } else {
        art.right + 12
    };
    title.right -= 9;
    title.top = if horizontal {
        art.bottom + 13
    } else {
        area.top + 14
    };
    title.bottom -= 24;
    let mut text = [0u16; 192];
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, rgb(201, 194, 194));
        let icon = CreateFontW(
            (art.bottom - art.top).min(65) * -3 / 4,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            windows_sys::w!("Segoe UI Symbol"),
        );
        if !icon.is_null() {
            let previous = SelectObject(dc, icon.cast());
            let code: Vec<_> = glyphs[index].encode_utf16().collect();
            DrawTextW(
                dc,
                code.as_ptr(),
                code.len() as i32,
                &mut art,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(dc, previous);
            DeleteObject(icon.cast());
        }
        SetTextColor(dc, TEXT);
        let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0);
        if font != 0 {
            SelectObject(dc, font as _);
        }
        let length = GetWindowTextW(item.hwndItem, text.as_mut_ptr(), text.len() as i32);
        DrawTextW(
            dc,
            text.as_ptr(),
            length,
            &mut title,
            DT_WORDBREAK | DT_NOPREFIX,
        );
        if area.right - area.left >= 190 {
            let mut action = RECT {
                left: area.right - 86,
                top: area.bottom - 29,
                right: area.right - 12,
                bottom: area.bottom - 7,
            };
            DrawTextW(
                dc,
                windows_sys::w!("Abrir →"),
                -1,
                &mut action,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
        if item.itemState & ODS_FOCUS != 0 {
            DrawFocusRect(dc, &area);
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
