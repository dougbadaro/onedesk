use std::ffi::c_void;
use std::io::{self, Write};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dxgi_capture_rs::{CaptureError, DXGIManager};
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDCW,
    CreateDIBSection, DEVMODEW, DIB_RGB_COLORS, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP,
    DISPLAY_DEVICEW, DeleteDC, DeleteObject, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW,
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
    pub fn start() -> io::Result<Self> {
        let shared = Arc::<(Mutex<LatestState>, Condvar)>::default();
        let output = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("onedesk-capture".to_owned())
            .spawn(move || {
                let (state, ready) = &*output;
                let mut capture = match DesktopCapture::new() {
                    Ok(capture) => capture,
                    Err(error) => {
                        state.lock().unwrap().latest = Some(Err(error));
                        ready.notify_one();
                        return;
                    }
                };
                loop {
                    if state.lock().unwrap().stopped {
                        return;
                    }
                    let frame = match capture.frame() {
                        Ok(None) => continue,
                        Ok(Some(frame)) => Ok(Captured {
                            frame,
                            at: Instant::now(),
                            backend: capture.backend(),
                        }),
                        Err(error) => Err(error),
                    };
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
        capture: Box<DXGIManager>,
        first_frame_deadline: Option<Instant>,
    },
    Gdi(GdiCapture),
}

impl DesktopCapture {
    pub fn backend(&self) -> u32 {
        match self {
            Self::Dxgi { .. } => 1,
            Self::Gdi(_) => 2,
        }
    }
    pub fn new() -> io::Result<Self> {
        match DXGIManager::new(16) {
            Ok(capture) if dxgi_geometry_identifies_primary(capture.geometry()) => Ok(Self::Dxgi {
                capture: Box::new(capture),
                first_frame_deadline: Some(Instant::now() + Duration::from_secs(2)),
            }),
            Ok(_) => {
                Self::fallback("Não foi possível confirmar que a saída DXGI é o monitor principal")
            }
            Err(error) => Self::fallback(error),
        }
    }

    pub fn frame(&mut self) -> io::Result<Option<CapturedFrame>> {
        match self {
            Self::Dxgi {
                capture,
                first_frame_deadline,
            } => match capture.capture_frame_components() {
                Ok((pixels, (width, height))) => {
                    *first_frame_deadline = None;
                    Ok(Some(CapturedFrame {
                        pixels,
                        width: width as u32,
                        height: height as u32,
                    }))
                }
                Err(CaptureError::Timeout)
                    if first_frame_deadline.is_some_and(|deadline| Instant::now() >= deadline) =>
                {
                    *self = Self::fallback("O DXGI não entregou o primeiro quadro")?;
                    self.frame()
                }
                Err(CaptureError::Timeout) => Ok(None),
                Err(error) => {
                    *self = Self::fallback(error)?;
                    self.frame()
                }
            },
            Self::Gdi(capture) => capture.frame().map(Some),
        }
    }

    fn fallback(reason: impl std::fmt::Debug) -> io::Result<Self> {
        let transition = format!("DXGI → GDI: {reason:?}");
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
        let capture = GdiCapture::new().map_err(|error| {
            io::Error::other(format!("O Windows não disponibilizou um monitor para captura. Mantenha o monitor ativo e a sessão desbloqueada. DXGI: {reason:?}. GDI: {error}"))
        })?;
        println!("Captura de compatibilidade GDI ativa ({transition}).");
        Ok(Self::Gdi(capture))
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

fn dxgi_geometry_identifies_primary(size: (usize, usize)) -> bool {
    let Ok(primary) = primary_device() else {
        return false;
    };
    if display_size(&primary) != Some(size) {
        return false;
    }
    for index in 0.. {
        let mut device = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if unsafe { EnumDisplayDevicesW(null_mut(), index, &mut device, 0) } == 0 {
            return true;
        }
        if device.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0
            && device.DeviceName != primary
            && display_size(&device.DeviceName).is_none_or(|other| other == size)
        {
            // The DXGI wrapper exposes only dimensions. Use a named GDI device if
            // another output could be mistaken for the primary monitor.
            return false;
        }
    }
    false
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
        std::thread::sleep(self.next_frame.saturating_duration_since(now));
        self.next_frame = Instant::now() + Duration::from_millis(24);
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
