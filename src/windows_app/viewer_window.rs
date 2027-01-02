use std::cell::{Cell, RefCell};
use std::io;
use std::ptr::null_mut;
use std::rc::Rc;

use minifb::{Key, KeyRepeat, Window, WindowOptions};
use native_windows_gui as nwg;
use onedesk::{
    protocol::{Frame, ReceivedFrame},
    session::Result,
};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

mod gpu;

pub(super) enum ViewerWindow {
    Standalone(Box<Window>),
    Embedded(Embedded),
}

impl ViewerWindow {
    pub(super) fn new(parent: Option<usize>, options: WindowOptions) -> Result<Self> {
        if let Some(parent) = parent {
            return Ok(Self::Embedded(Embedded::new(parent as HWND)?));
        }
        let mut window = Window::new("OneDesk | Visualizador", 960, 540, options)?;
        window.set_target_fps(0);
        Ok(Self::Standalone(Box::new(window)))
    }

    pub(super) fn handle(&self) -> HWND {
        match self {
            Self::Standalone(window) => window.get_window_handle().cast(),
            Self::Embedded(window) => window.hwnd,
        }
    }

    pub(super) fn enlarge(&self) -> Rc<Cell<bool>> {
        match self {
            Self::Standalone(_) => Rc::new(Cell::new(true)),
            Self::Embedded(window) => window.enlarge.clone(),
        }
    }

    pub(super) fn is_open(&self) -> bool {
        match self {
            Self::Standalone(window) => window.is_open(),
            Self::Embedded(window) => unsafe { IsWindow(window.hwnd) != 0 },
        }
    }

    pub(super) fn visible(&self) -> bool {
        let hwnd = self.handle();
        unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
    }

    pub(super) fn test_requested(&self) -> bool {
        if let Self::Embedded(w) = self {
            let keys = w.keys.get();
            w.keys.set(keys & !16);
            return keys & 16 != 0;
        }
        false
    }

    pub(super) fn pressed(&self, key: Key) -> bool {
        match self {
            Self::Standalone(window) => window.is_key_pressed(key, KeyRepeat::No),
            Self::Embedded(window) => {
                let index = match key {
                    Key::Escape => 0,
                    Key::F6 => 1,
                    Key::F8 => 2,
                    Key::F9 => 3,
                    _ => return false,
                };
                let pressed = window.keys.get();
                window.keys.set(pressed & !(1 << index));
                pressed & (1 << index) != 0
            }
        }
    }

    pub(super) fn update(&mut self, frame: Option<&Rc<ReceivedFrame>>) -> Result<()> {
        match self {
            Self::Standalone(window) => {
                if let Some(frame) = frame {
                    window.update_with_buffer(
                        &frame.frame.pixels,
                        frame.frame.width,
                        frame.frame.height,
                    )?;
                } else {
                    window.update();
                }
            }
            Self::Embedded(window) => window.update(frame),
        }
        Ok(())
    }

    pub(super) fn preview(&self, offset: Option<(i32, i32)>) {
        if let Self::Embedded(window) = self
            && self.visible()
            && let Some(packet) = window.frame.borrow().as_deref()
            && let Ok(mut slot) = window.renderer.try_borrow_mut()
            && let Some(renderer) = slot.as_mut()
        {
            let _ = renderer.present(
                window.hwnd,
                &packet.frame,
                window.enlarge.get(),
                packet.damage,
                offset,
            );
        }
    }
    pub(super) fn title(&mut self, title: &str) {
        match self {
            Self::Standalone(window) => window.set_title(title),
            Self::Embedded(_) => println!("Estado da aba: {title}"),
        }
    }
}

pub(super) struct Embedded {
    hwnd: HWND,
    parent: HWND,
    handler: nwg::RawEventHandler,
    frame: Rc<RefCell<Option<Rc<ReceivedFrame>>>>,
    keys: Rc<Cell<u8>>,
    enlarge: Rc<Cell<bool>>,
    size: (i32, i32),
    renderer: Rc<RefCell<Option<gpu::Renderer>>>,
}

impl Embedded {
    fn new(parent: HWND) -> Result<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                windows_sys::w!("Tela remota"),
                WS_CHILD | WS_CLIPSIBLINGS | WS_VISIBLE,
                0,
                0,
                1,
                1,
                parent,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        let keys = Rc::new(Cell::new(0u8));
        let frame = Rc::new(RefCell::new(None::<Rc<ReceivedFrame>>));
        let pressed = keys.clone();
        let pixels = frame.clone();
        let renderer = Rc::new(RefCell::new(gpu::Renderer::new(hwnd).ok()));
        let painter = renderer.clone();
        let enlarge = Rc::new(Cell::new(false));
        let scaling = enlarge.clone();
        let handle = nwg::ControlHandle::Hwnd(hwnd.cast());
        let handler =
            match nwg::bind_raw_event_handler(&handle, 0x10001, move |hwnd, message, w, l| {
                let hwnd = hwnd.cast();
                match message {
                    WM_PAINT => {
                        let mut paint = PAINTSTRUCT::default();
                        let dc = unsafe { BeginPaint(hwnd, &mut paint) };
                        paint_frame(
                            &painter,
                            hwnd,
                            dc,
                            pixels.borrow().as_deref(),
                            true,
                            scaling.get(),
                        );
                        unsafe {
                            EndPaint(hwnd, &paint);
                        }
                        Some(0)
                    }
                    WM_PRINTCLIENT => {
                        draw(
                            hwnd,
                            w as HDC,
                            pixels.borrow().as_deref().map(|p| &p.frame),
                            true,
                            scaling.get(),
                        );
                        Some(0)
                    }
                    super::TEST_LATENCY => {
                        pressed.set(pressed.get() | 16);
                        Some(0)
                    }
                    super::RESIZE_REMOTE_IMAGE => {
                        scaling.set(w != 0);
                        unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
                        Some(0)
                    }
                    WM_ERASEBKGND => Some(1),
                    WM_NCHITTEST => Some(HTCLIENT as isize),
                    WM_LBUTTONDOWN => {
                        unsafe {
                            SetFocus(hwnd);
                        }
                        None
                    }
                    WM_KEYDOWN if l & (1 << 30) == 0 => {
                        let flag = match w {
                            0x1b => 1,
                            0x75 => 2,
                            0x77 => 4,
                            0x78 => 8,
                            _ => 0,
                        };
                        pressed.set(pressed.get() | flag);
                        None
                    }
                    _ => None,
                }
            }) {
                Ok(handler) => handler,
                Err(error) => {
                    unsafe {
                        DestroyWindow(hwnd);
                    }
                    return Err(error.into());
                }
            };
        let mut window = Self {
            hwnd,
            parent,
            handler,
            frame,
            keys,
            enlarge,
            size: (0, 0),
            renderer,
        };
        window.update(None);
        Ok(window)
    }

    fn update(&mut self, frame: Option<&Rc<ReceivedFrame>>) {
        let mut client = RECT::default();
        if unsafe { GetClientRect(self.parent, &mut client) } == 0 {
            return;
        }
        let size = (client.right.max(1), client.bottom.max(1));
        let resized = self.size != size;
        if resized {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    null_mut(),
                    0,
                    0,
                    size.0,
                    size.1,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
            self.size = size;
        }
        if let Some(frame) = frame {
            let different_size = self.frame.borrow().as_ref().is_none_or(|previous| {
                (previous.frame.width, previous.frame.height)
                    != (frame.frame.width, frame.frame.height)
            });
            *self.frame.borrow_mut() = Some(frame.clone());
            if unsafe { IsWindowVisible(self.hwnd) } != 0 {
                let dc = unsafe { GetDC(self.hwnd) };
                paint_frame(
                    &self.renderer,
                    self.hwnd,
                    dc,
                    Some(frame),
                    resized || different_size,
                    self.enlarge.get(),
                );
                unsafe {
                    ReleaseDC(self.hwnd, dc);
                }
            }
        }
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            if message.message == WM_QUIT {
                break;
            }
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

impl Drop for Embedded {
    fn drop(&mut self) {
        let _ = nwg::unbind_raw_event_handler(&self.handler);
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

fn paint_frame(
    renderer: &RefCell<Option<gpu::Renderer>>,
    hwnd: HWND,
    dc: HDC,
    packet: Option<&ReceivedFrame>,
    clear: bool,
    enlarge: bool,
) {
    if let Some(packet) = packet {
        let Ok(mut slot) = renderer.try_borrow_mut() else {
            return;
        };
        if let Some(gpu) = slot.as_mut() {
            if gpu
                .present(hwnd, &packet.frame, enlarge, packet.damage, None)
                .is_ok()
            {
                return;
            }
            *slot = None;
        }
    }
    draw(hwnd, dc, packet.map(|p| &p.frame), clear, enlarge)
}

fn draw(hwnd: HWND, dc: HDC, frame: Option<&Frame>, clear: bool, enlarge: bool) {
    if dc.is_null() {
        return;
    }
    let mut rect = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return;
    }
    if clear || frame.is_none() {
        unsafe {
            FillRect(dc, &rect, GetStockObject(BLACK_BRUSH).cast());
        }
    }
    let Some(frame) = frame else { return };
    let (x, y, width, height) = fit((rect.right, rect.bottom), frame.desktop, enlarge);
    if clear {
        let edge = RECT {
            left: x - 1,
            top: y - 1,
            right: x + width + 1,
            bottom: y + height + 1,
        };
        unsafe {
            SetDCBrushColor(dc, 0x00848484);
            FrameRect(dc, &edge, GetStockObject(DC_BRUSH).cast());
        }
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: frame.width as i32,
            biHeight: -(frame.height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        StretchDIBits(
            dc,
            x,
            y,
            width,
            height,
            0,
            0,
            frame.width as i32,
            frame.height as i32,
            frame.pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

pub(super) fn fit(
    (client_width, client_height): (i32, i32),
    (width, height): (usize, usize),
    enlarge: bool,
) -> (i32, i32, i32, i32) {
    if width == 0 || height == 0 || client_width <= 0 || client_height <= 0 {
        return (0, 0, 0, 0);
    }
    let limit = if enlarge { f64::INFINITY } else { 1.0 };
    let scale = limit
        .min(f64::from(client_width) / width as f64)
        .min(f64::from(client_height) / height as f64);
    let width = (width as f64 * scale) as i32;
    let height = (height as f64 * scale) as i32;
    (
        (client_width - width) / 2,
        (client_height - height) / 2,
        width,
        height,
    )
}
