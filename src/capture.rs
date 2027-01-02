use std::ffi::c_void;
use std::io::{self, Write};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

mod desktop;
mod graphics;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDCW,
    CreateDIBSection, DEVMODEW, DIB_RGB_COLORS, DeleteDC, DeleteObject, ENUM_CURRENT_SETTINGS,
    EnumDisplaySettingsW, GdiFlush, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFOEXW, MonitorFromPoint, SRCCOPY, SelectObject,
};

pub struct CapturedFrame {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub struct Captured {
    pub frame: CapturedFrame,
    pub at: Instant,
    pub backend: u32,
    pub capture_time: Duration,
}

#[derive(Default)]
struct LatestState {
    latest: Option<io::Result<Captured>>,
    stopped: bool,
}

pub struct LatestCapture {
    shared: Arc<(Mutex<LatestState>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl LatestCapture {
    pub fn start(
        choose: impl Fn(Option<Instant>, u32) -> Option<u32> + Send + 'static,
    ) -> io::Result<Self> {
        Self::run(DesktopCapture::new, choose)
    }

    #[cfg(test)]
    pub(crate) fn start_with(
        create: impl FnOnce() -> io::Result<DesktopCapture> + Send + 'static,
    ) -> io::Result<Self> {
        Self::run(create, |_, _| None)
    }
    fn run(
        create: impl FnOnce() -> io::Result<DesktopCapture> + Send + 'static,
        choose: impl Fn(Option<Instant>, u32) -> Option<u32> + Send + 'static,
    ) -> io::Result<Self> {
        let shared = Arc::<(Mutex<LatestState>, Condvar)>::default();
        let output = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("onedesk-capture".to_owned())
            .spawn(move || {
                let (state, ready) = &*output;
                let mut capture = match create() {
                    Ok(capture) => capture,
                    Err(error) => {
                        state.lock().unwrap().latest = Some(Err(error));
                        ready.notify_one();
                        return;
                    }
                };
                let mut last_capture = None;
                let mut last_attempt = None::<Instant>;
                let mut acquiring = None;
                loop {
                    if state.lock().unwrap().stopped {
                        return;
                    }
                    // A WGC session may keep returning no updates without reporting an error.
                    // Keep the working backend if neither replacement can start.
                    if last_attempt.is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
                        && let Some(kind) = choose(last_capture, capture.backend())
                    {
                        last_attempt = Some(Instant::now());
                        if kind == capture.backend() {
                            if let DesktopCapture::Gdi(_, retry) = &mut capture {
                                *retry = None;
                            }
                        } else {
                            let next = if kind == 0 {
                                DesktopCapture::duplicate("WGC: timeout")
                            } else {
                                DesktopCapture::for_backend(kind)
                            };
                            match next {
                                Ok(next) => {
                                    last_capture = None;
                                    acquiring = None;
                                    capture = next;
                                }
                                Err(err) => {
                                    log_capture(&format!("Teste {kind} indisponível: {err:?}"))
                                }
                            }
                        }
                    }
                    let capture_start = *acquiring.get_or_insert_with(Instant::now);
                    let frame = match capture.frame() {
                        Ok(None) => {
                            if !capture.pending() {
                                acquiring = None;
                            }
                            continue;
                        }
                        Ok(Some(frame)) => Ok(Captured {
                            frame,
                            at: Instant::now(),
                            backend: capture.backend(),
                            capture_time: capture_start.elapsed(),
                        }),
                        Err(error) => Err(error),
                    };
                    acquiring = None;
                    last_capture = frame.as_ref().ok().map(|f| f.at);
                    let failed = frame.is_err();
                    state.lock().unwrap().latest = Some(frame);
                    ready.notify_one();
                    if failed {
                        return;
                    }
                }
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    pub fn next(&self) -> io::Result<Option<Captured>> {
        let (state, ready) = &*self.shared;
        let (mut state, _) = ready
            .wait_timeout_while(state.lock().unwrap(), Duration::from_millis(16), |state| {
                state.latest.is_none() && !state.stopped
            })
            .unwrap();
        state.latest.take().transpose()
    }
}

impl Drop for LatestCapture {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().stopped = true;
        self.shared.1.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub enum DesktopCapture {
    Dxgi {
        capture: Box<desktop::Desktop>,
        first_frame_deadline: Option<Instant>,
    },
    Graphics(Box<graphics::Graphics>),
    Gdi(GdiCapture, Option<Instant>),
}

fn log_capture(transition: &str) {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let directory = PathBuf::from(local)
            .join("OneDesk.DougBadaro-data")
            .join("diagnosticos");
        if std::fs::create_dir_all(&directory).is_ok()
            && let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(directory.join("OneDesk-captura.log"))
        {
            let timestamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs());
            let _ = writeln!(
                file,
                "{timestamp} v{} {transition}",
                env!("CARGO_PKG_VERSION")
            );
        }
    }
}
impl DesktopCapture {
    fn pending(&self) -> bool {
        match self {
            Self::Graphics(g) => g.read.pending(),
            Self::Dxgi { capture, .. } => capture.read.pending(),
            _ => false,
        }
    }

    pub(crate) fn for_backend(kind: u32) -> io::Result<Self> {
        match kind {
            1 => Ok(Self::Dxgi {
                capture: Box::new(desktop::Desktop::new().map_err(io::Error::other)?),
                first_frame_deadline: Some(Instant::now() + Duration::from_secs(2)),
            }),
            3 => Ok(Self::Graphics(Box::new(
                graphics::Graphics::new().map_err(io::Error::other)?,
            ))),
            _ => Ok(Self::Gdi(GdiCapture::new()?, None)),
        }
    }

    pub fn backend(&self) -> u32 {
        match self {
            Self::Dxgi { .. } => 1,
            Self::Gdi(..) => 2,
            Self::Graphics(..) => 3,
        }
    }
    pub fn new() -> io::Result<Self> {
        match graphics::Graphics::new() {
            Ok(capture) => Ok(Self::Graphics(Box::new(capture))),
            Err(e) => Self::duplicate(e),
        }
    }

    fn duplicate(reason: impl std::fmt::Debug) -> io::Result<Self> {
        match desktop::Desktop::new() {
            Ok(capture) => Ok(Self::Dxgi {
                capture: Box::new(capture),
                first_frame_deadline: Some(Instant::now() + Duration::from_secs(2)),
            }),
            Err(e) => Self::fallback(format!("WGC {reason:?}, DXGI {e:?}")),
        }
    }
    pub fn frame(&mut self) -> io::Result<Option<CapturedFrame>> {
        match self {
            Self::Dxgi {
                capture,
                first_frame_deadline,
            } => match capture.next() {
                Ok(Some(frame)) => {
                    *first_frame_deadline = None;
                    Ok(Some(frame))
                }
                Ok(None) if first_frame_deadline.is_none_or(|d| Instant::now() < d) => Ok(None),
                result => {
                    *self = Self::fallback(
                        result
                            .err()
                            .map_or_else(|| "Timeout".to_owned(), |e| e.to_string()),
                    )?;
                    self.frame()
                }
            },
            Self::Graphics(graphics) => match graphics.next() {
                Ok(frame) => Ok(frame),
                Err(e) => {
                    *self = Self::duplicate(e)?;
                    self.frame()
                }
            },
            Self::Gdi(capture, retry) => {
                if retry.is_some_and(|t| Instant::now() >= t) {
                    *retry = Some(Instant::now() + Duration::from_secs(10));
                    if let Ok(next) = desktop::Desktop::new() {
                        *self = Self::Dxgi {
                            capture: Box::new(next),
                            first_frame_deadline: Some(Instant::now() + Duration::from_secs(2)),
                        };
                        return self.frame();
                    }
                }
                capture.frame().map(Some)
            }
        }
    }

    fn fallback(reason: impl std::fmt::Debug) -> io::Result<Self> {
        let transition = format!("Captura → GDI: {reason:?}");
        log_capture(&transition);
        let capture = GdiCapture::new().map_err(|error| {
            io::Error::other(format!("O Windows não disponibilizou um monitor para captura. Mantenha o monitor ativo e a sessão desbloqueada. DXGI: {reason:?}. GDI: {error}"))
        })?;
        println!("Captura de compatibilidade GDI ativa ({transition}).");
        Ok(Self::Gdi(
            capture,
            Some(Instant::now() + Duration::from_secs(10)),
        ))
    }
}

fn primary_device() -> io::Result<[u16; 32]> {
    let mut monitor = MONITORINFOEXW::default();
    monitor.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    unsafe {
        let primary = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        if primary.is_null() || GetMonitorInfoW(primary, &mut monitor.monitorInfo) == 0 {
            return Err(io::Error::other("Monitor principal indisponível"));
        }
    }
    Ok(monitor.szDevice)
}

fn display_size(device: &[u16; 32]) -> Option<(usize, usize)> {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let ok = unsafe { EnumDisplaySettingsW(device.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) };
    (ok != 0).then_some((mode.dmPelsWidth as usize, mode.dmPelsHeight as usize))
}

pub struct GdiCapture {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut c_void,
    width: i32,
    height: i32,
    len: usize,
    next_frame: Instant,
}

impl GdiCapture {
    fn new() -> io::Result<Self> {
        let device = primary_device()?;
        let (width, height) = display_size(&device)
            .ok_or_else(|| io::Error::other("Dimensões do monitor principal indisponíveis"))?;
        let mut capture = Self {
            screen: null_mut(),
            memory: null_mut(),
            bitmap: null_mut(),
            previous: null_mut(),
            pixels: null_mut(),
            width: i32::try_from(width).map_err(io::Error::other)?,
            height: i32::try_from(height).map_err(io::Error::other)?,
            len: 0,
            next_frame: Instant::now(),
        };
        // The selected bitmap and both DCs stay owned by this value on the capture thread.
        unsafe {
            capture.screen = CreateDCW(null_mut(), device.as_ptr(), null_mut(), null_mut());
            if capture.screen.is_null() {
                return Err(io::Error::other("A área de trabalho está indisponível"));
            }
            capture.len = match capture.width.checked_mul(capture.height) {
                Some(pixels)
                    if capture.width > 0 && capture.height > 0 && pixels <= 4096 * 2160 =>
                {
                    pixels as usize * 4
                }
                _ => {
                    return Err(io::Error::other(
                        "Dimensões do monitor fora do limite de captura",
                    ));
                }
            };
            capture.memory = CreateCompatibleDC(capture.screen);
            if capture.memory.is_null() {
                return Err(io::Error::other("Falha ao preparar a captura do monitor"));
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: capture.width,
                    biHeight: -capture.height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            capture.bitmap = CreateDIBSection(
                capture.screen,
                &info,
                DIB_RGB_COLORS,
                &mut capture.pixels,
                null_mut(),
                0,
            );
            if capture.bitmap.is_null() || capture.pixels.is_null() {
                return Err(io::Error::other("Falha ao reservar a imagem do monitor"));
            }
            let previous = SelectObject(capture.memory, capture.bitmap.cast());
            if previous.is_null() || previous as isize == -1 {
                return Err(io::Error::other("Falha ao selecionar a imagem do monitor"));
            }
            capture.previous = previous;
        }
        Ok(capture)
    }

    fn frame(&mut self) -> io::Result<CapturedFrame> {
        let now = Instant::now();
        // HostProbe unparks this worker on input. Never wait out the idle
        // pacing interval while a click, keystroke or drag is pending.
        let remaining = self.next_frame.saturating_duration_since(now);
        if !remaining.is_zero() {
            std::thread::park_timeout(remaining);
        }
        self.next_frame = Instant::now() + Duration::from_micros(8_333);
        // GdiFlush completes the draw before the CPU reads the DIB's 32-bit pixels.
        let pixels = unsafe {
            if BitBlt(
                self.memory,
                0,
                0,
                self.width,
                self.height,
                self.screen,
                0,
                0,
                SRCCOPY | CAPTUREBLT,
            ) == 0
                || GdiFlush() == 0
            {
                return Err(io::Error::other(
                    "O Windows deixou de disponibilizar a imagem do monitor",
                ));
            }
            std::slice::from_raw_parts(self.pixels.cast::<u8>(), self.len).to_vec()
        };
        Ok(CapturedFrame {
            pixels,
            width: self.width as u32,
            height: self.height as u32,
        })
    }
}

impl Drop for GdiCapture {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.memory, self.previous);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap.cast());
            }
            if !self.memory.is_null() {
                DeleteDC(self.memory);
            }
            if !self.screen.is_null() {
                DeleteDC(self.screen);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requer Windows com área de trabalho desbloqueada"]
    fn stalled_graphics_capture_switches_without_reconnecting() {
        let cap = LatestCapture::run(
            || DesktopCapture::for_backend(3),
            |_, kind| (kind == 3).then_some(0),
        )
        .unwrap();
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < Duration::from_secs(5));
            if let Some(frame) = cap.next().unwrap() {
                assert!(matches!(frame.backend, 1 | 2));
                println!("WGC fallback backend {}", frame.backend);
                break;
            }
        }
    }

    #[test]
    #[ignore = "requer Windows com área de trabalho desbloqueada"]
    fn captures_with_gdi_when_dxgi_has_no_output() {
        let mut capture = DesktopCapture::fallback("NoOutput").unwrap();
        let frame = capture.frame().unwrap().unwrap();
        assert_eq!(
            (frame.width as usize, frame.height as usize),
            display_size(&primary_device().unwrap()).unwrap()
        );
        assert_eq!(
            frame.pixels.len(),
            frame.width as usize * frame.height as usize * 4
        );
        println!("Quadro GDI capturado: {}x{}", frame.width, frame.height);
    }
}
