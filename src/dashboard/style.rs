use std::mem::size_of;

use native_windows_gui as nwg;
use windows_sys::Win32::Foundation::{COLORREF, HWND, RECT};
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
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_SETSTYLE, BS_OWNERDRAW, GetClientRect, GetWindowTextW, SPI_GETHIGHCONTRAST, SendMessageW,
    SystemParametersInfoW, WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_ERASEBKGND, WM_GETFONT,
    WM_SETTINGCHANGE, WM_SYSCOLORCHANGE,
};

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

const BACKGROUND: COLORREF = rgb(241, 245, 251);
const HEADER: COLORREF = rgb(16, 29, 52);
const WHITE: COLORREF = rgb(255, 255, 255);
const TEXT: COLORREF = rgb(21, 36, 60);
const MUTED: COLORREF = rgb(74, 90, 114);
const BORDER: COLORREF = rgb(213, 223, 236);
const BLUE: COLORREF = rgb(28, 79, 191);
const TINT: COLORREF = rgb(232, 240, 255);

#[derive(Clone, Copy)]
pub(super) enum LabelTone {
    Header,
    HeaderMuted,
    Logo,
    Text,
    Muted,
    Callout,
    Empty,
}

impl LabelTone {
    fn ink(self) -> COLORREF {
        match self {
            Self::Header | Self::Logo => WHITE,
            Self::HeaderMuted => rgb(186, 204, 232),
            Self::Text => TEXT,
            Self::Muted | Self::Empty => MUTED,
            Self::Callout => BLUE,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum ButtonTone {
    Primary,
    Secondary,
    Quiet,
}

pub(super) struct Theme {
    labels: Vec<(HWND, LabelTone)>,
    buttons: Vec<(HWND, ButtonTone)>,
    header: Brush,
    paper: Brush,
    logo: Brush,
    tint: Brush,
    canvas: Brush,
    border: Brush,
}

impl Theme {
    pub(super) fn new() -> Self {
        Self {
            labels: Vec::new(),
            buttons: Vec::new(),
            header: Brush::new(HEADER),
            paper: Brush::new(WHITE),
            logo: Brush::new(BLUE),
            tint: Brush::new(TINT),
            canvas: Brush::new(BACKGROUND),
            border: Brush::new(BORDER),
        }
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
        nwg::bind_raw_event_handler(&window.handle, 0x10000, move |hwnd, message, w, l| {
            let hwnd = hwnd.cast();
            match message {
                WM_ERASEBKGND => {
                    self.background(hwnd, w as HDC);
                    Some(1)
                }
                WM_CTLCOLORSTATIC => self
                    .labels
                    .iter()
                    .find(|(label, _)| *label == l as HWND)
                    .map(|(_, tone)| self.label_colors(w as HDC, *tone) as isize),
                WM_DRAWITEM if l != 0 => {
                    // Windows supplies this structure for the duration of WM_DRAWITEM.
                    let item = unsafe { &*(l as *const DRAWITEMSTRUCT) };
                    let (_, tone) = self.buttons.iter().find(|(id, _)| *id == item.hwndItem)?;
                    draw_button(item, *tone);
                    Some(1)
                }
                WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
                    unsafe { InvalidateRect(hwnd, std::ptr::null(), 1) };
                    None
                }
                _ => None,
            }
        })
    }

    fn background(&self, window: HWND, dc: HDC) {
        let mut client: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(window, &mut client) };
        if high_contrast() {
            unsafe { FillRect(dc, &client, GetSysColorBrush(COLOR_WINDOW)) };
            return;
        }
        let unit = client.right as f32 / super::WIDTH as f32;
        let rect = |left, top, right, bottom| {
            let scale = |value: i32| (value as f32 * unit).round() as i32;
            RECT {
                left: scale(left),
                top: scale(top),
                right: scale(right),
                bottom: scale(bottom),
            }
        };
        unsafe {
            FillRect(dc, &client, self.canvas.handle);
            FillRect(dc, &rect(0, 0, super::WIDTH, 104), self.header.handle);
        }
        let corner = (16.0 * unit).round() as i32;
        for card in [
            rect(24, 124, 434, 378),
            rect(450, 124, 860, 378),
            rect(24, 394, 860, 545),
        ] {
            rounded_surface(dc, &card, corner, WHITE, BORDER);
        }
        rounded_surface(dc, &rect(26, 28, 74, 76), corner, BLUE, BLUE);
        rounded_surface(dc, &rect(470, 218, 840, 266), corner, TINT, TINT);
        rounded_surface(dc, &rect(44, 470, 840, 530), corner, BACKGROUND, BACKGROUND);
        unsafe {
            FillRect(dc, &rect(0, 560, super::WIDTH, 561), self.border.handle);
            FillRect(
                dc,
                &rect(0, 561, super::WIDTH, super::HEIGHT),
                self.paper.handle,
            );
        }
    }

    fn label_colors(&self, dc: HDC, tone: LabelTone) -> HBRUSH {
        unsafe {
            let (foreground, background, brush) = if high_contrast() {
                (
                    GetSysColor(COLOR_WINDOWTEXT),
                    GetSysColor(COLOR_WINDOW),
                    GetSysColorBrush(COLOR_WINDOW),
                )
            } else {
                let brush = match tone {
                    LabelTone::Header | LabelTone::HeaderMuted => &self.header,
                    LabelTone::Logo => &self.logo,
                    LabelTone::Text | LabelTone::Muted => &self.paper,
                    LabelTone::Callout => &self.tint,
                    LabelTone::Empty => &self.canvas,
                };
                (tone.ink(), brush.color, brush.handle)
            };
            SetTextColor(dc, foreground);
            SetBkColor(dc, background);
            brush
        }
    }
}

fn draw_button(item: &DRAWITEMSTRUCT, tone: ButtonTone) {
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
        (rgb(245, 247, 250), BORDER, rgb(103, 119, 141))
    } else {
        match tone {
            ButtonTone::Primary => {
                let fill = if pressed { rgb(20, 56, 140) } else { BLUE };
                (fill, fill, WHITE)
            }
            ButtonTone::Secondary => (if pressed { TINT } else { WHITE }, BORDER, TEXT),
            ButtonTone::Quiet => (if pressed { TINT } else { WHITE }, WHITE, BLUE),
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
        let paper = Brush::new(WHITE);
        unsafe { FillRect(dc, &rect, paper.handle) };
        let outline = if focus { BLUE } else { outline };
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
