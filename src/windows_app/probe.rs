use crate::capture::CapturedFrame;
use onedesk::{internet::CaptureProbe, protocol::Frame};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) const FIRST_COLOR: u32 = 0x1961da;
pub(super) const SECOND_COLOR: u32 = 0xc22f76;

#[derive(Clone, Default)]
pub(super) struct HostProbe(Arc<Mutex<Option<Click>>>);

struct Click {
    id: u32,
    x: u16,
    y: u16,
    expected: u32,
    received: Instant,
}

pub(super) const CENTER: u16 = 32768;
pub(super) const AUTO: u8 = 16;
pub(super) const STOP: u8 = 15;

pub(super) fn auto_id(flag: u8) -> u32 {
    0xffff0000 | u32::from(flag)
}
pub(super) fn auto_color(flag: u8) -> u32 {
    let n = u32::from(flag);
    0x203040 + (n % 8) * 0x180000 + ((n / 8) % 8) * 0x1800 + (n / 64) * 0x30
}

impl HostProbe {
    pub(super) fn automatic(&self, flag: u8, received: Instant) {
        *self.0.lock().unwrap() = Some(Click {
            id: auto_id(flag),
            x: CENTER,
            y: CENTER,
            expected: auto_color(flag),
            received,
        });
    }

    pub(super) fn arm(&self, id: u32, x: u16, y: u16, color: u8, received: Instant) {
        let expected = match color {
            1 => SECOND_COLOR,
            2 => FIRST_COLOR,
            _ => return,
        };
        *self.0.lock().unwrap() = Some(Click {
            id,
            x,
            y,
            expected,
            received,
        });
    }

    pub(super) fn clear(&self) {
        self.0.lock().unwrap().take();
    }

    pub(super) fn captured(
        &self,
        frame: &CapturedFrame,
        sequence: u32,
        backend: u32,
        at: Instant,
    ) -> Option<CaptureProbe> {
        let mut pending = self.0.lock().unwrap();
        let click = pending.as_ref()?;
        let elapsed = at.checked_duration_since(click.received)?;
        if elapsed >= Duration::from_secs(3) {
            pending.take();
            return None;
        }
        let color = match_patch(
            frame.width as usize,
            frame.height as usize,
            click.x,
            click.y,
            |index| {
                let start = index * 4;
                let pixel = frame.pixels.get(start..start + 4)?.try_into().ok()?;
                Some(u32::from_le_bytes(pixel))
            },
        );
        if color != Some(click.expected) {
            return None;
        }
        let result = CaptureProbe {
            id: click.id,
            sequence,
            host_capture_us: elapsed.as_micros() as u32,
            backend,
        };
        pending.take();
        Some(result)
    }
}

pub(super) fn opposite(color: u32) -> u32 {
    if color == FIRST_COLOR {
        SECOND_COLOR
    } else {
        FIRST_COLOR
    }
}

pub(super) fn marker(frame: &Frame, x: u16, y: u16) -> Option<u32> {
    match_patch(frame.width, frame.height, x, y, |index| {
        frame.pixels.get(index).copied()
    })
    .filter(|c| matches!(*c, FIRST_COLOR | SECOND_COLOR))
}

pub(super) fn automatic_marker(frame: &Frame, flag: u8) -> bool {
    match_patch(frame.width, frame.height, CENTER, CENTER, |index| {
        frame.pixels.get(index).copied()
    }) == Some(auto_color(flag))
}

fn match_patch(
    width: usize,
    height: usize,
    x: u16,
    y: u16,
    pixel: impl Fn(usize) -> Option<u32>,
) -> Option<u32> {
    let x = usize::from(x) * width / 65536;
    let y = usize::from(y) * height / 65536;
    if x < 12 || y < 12 || x + 12 >= width || y + 12 >= height {
        return None;
    }
    let color = pixel(y * width + x)? & 0x00ff_ffff;

    for row in [y - 12, y, y + 12] {
        for column in [x - 12, x, x + 12] {
            if pixel(row * width + column)? & 0x00ff_ffff != color {
                return None;
            }
        }
    }
    Some(color)
}

// The receiver owns the window. Dropping the session sender closes it even on disconnect.
pub(super) fn painter() -> std::sync::mpsc::SyncSender<u32> {
    use std::ptr::null_mut;
    use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
    let (tx, rx) = std::sync::mpsc::sync_channel::<u32>(1);
    std::thread::spawn(move || unsafe {
        use windows_sys::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
        };
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_TRANSPARENT,
            windows_sys::w!("STATIC"),
            std::ptr::null(),
            WS_POPUP | WS_DISABLED,
            GetSystemMetrics(SM_CXSCREEN) / 2 - 32,
            GetSystemMetrics(SM_CYSCREEN) / 2 - 32,
            64,
            64,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        );
        if hwnd.is_null() {
            return;
        }
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let rect = RECT {
            left: 0,
            top: 0,
            right: 64,
            bottom: 64,
        };
        let mut message = MSG::default();
        while let Ok(rgb) = rx.recv_timeout(Duration::from_secs(4)) {
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
            let dc = GetDC(hwnd);
            if dc.is_null() {
                break;
            }
            let brush = CreateSolidBrush(rgb.swap_bytes() >> 8);
            FillRect(dc, &rect, brush);
            GdiFlush();
            DeleteObject(brush);
            ReleaseDC(hwnd, dc);
        }
        DestroyWindow(hwnd);
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an unlocked interactive Windows desktop"]
    fn marker_is_visible_on_primary_monitor() {
        use windows_sys::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
        };
        use windows_sys::Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::*};
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let painter = painter();
        let desktop = std::ptr::null_mut();
        for flag in AUTO..AUTO + 4 {
            let color = auto_color(flag);
            painter.send(color).unwrap();
            let start = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(10));
                let pixel = unsafe {
                    let dc = GetDC(desktop);
                    let pixel = GetPixel(
                        dc,
                        GetSystemMetrics(SM_CXSCREEN) / 2,
                        GetSystemMetrics(SM_CYSCREEN) / 2,
                    );
                    ReleaseDC(desktop, dc);
                    pixel
                };
                if pixel == color.swap_bytes() >> 8 {
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(2),
                    "marker failed to appear flag {flag} pixel {pixel:x}"
                );
            }
        }
    }

    #[test]
    fn automatic_pulses_are_distinct_and_correlated_through_the_video_codec() {
        use onedesk::protocol::{AdaptiveEncoder, NativeDecoder, read_viewer_frame};
        let mut encoder = AdaptiveEncoder::default();
        let mut decoder = NativeDecoder::default();
        let host = HostProbe::default();
        let mut colors = std::collections::HashSet::new();
        let mut pixels = vec![0; 640 * 360 * 4];
        for flag in AUTO..=u8::MAX {
            let color = auto_color(flag);
            assert!(colors.insert(color));
            if flag > AUTO + 33 {
                continue;
            }
            let mut heartbeat = super::super::control_wire::Event::Pulse.encode([1; 8], 0);
            heartbeat[super::super::control_wire::PACKET - 1] = flag;
            let signal = std::mem::take(heartbeat.last_mut().unwrap());
            assert_eq!(
                super::super::control_wire::Event::decode(heartbeat, [1; 8]),
                Some((0, super::super::control_wire::Event::Pulse))
            );
            let instant = Instant::now();
            host.automatic(signal, instant);
            for y in 148..212 {
                for x in 288..352 {
                    let i = (y * 640 + x) * 4;
                    pixels[i..i + 4].copy_from_slice(&color.to_le_bytes());
                }
            }
            let frame = CapturedFrame {
                width: 640,
                height: 360,
                pixels,
            };
            let seq = u32::from(flag);
            let sample = host.captured(&frame, seq, 1, instant).unwrap();
            let mut data = Vec::new();
            pixels = frame.pixels;
            encoder
                .write(&mut data, seq, 640, 360, pixels.clone())
                .unwrap()
                .unwrap();
            let received = read_viewer_frame(&mut data.as_slice(), &mut decoder)
                .unwrap()
                .unwrap();
            assert_eq!(sample.id, auto_id(flag));
            assert_eq!(sample.sequence, received.frame.sequence);
            assert!(automatic_marker(&received.frame, flag));
            assert!(!automatic_marker(&received.frame, flag - 1));
        }
    }

    #[test]
    fn host_marker_correlates_only_the_changed_pixels_with_the_click() {
        let probe = HostProbe::default();
        let receipt = Instant::now();
        probe.arm(7, 32768, 32768, 1, receipt);
        let frame = |color: u32| CapturedFrame {
            width: 32,
            height: 32,
            pixels: color.to_le_bytes().repeat(32 * 32),
        };
        assert!(probe.captured(&frame(FIRST_COLOR), 1, 1, receipt).is_none());
        let result = probe
            .captured(
                &frame(SECOND_COLOR),
                2,
                1,
                receipt + Duration::from_millis(12),
            )
            .unwrap();
        assert_eq!(
            (result.id, result.sequence, result.host_capture_us),
            (7, 2, 12000)
        );
        assert!(
            probe
                .captured(&frame(SECOND_COLOR), 3, 1, receipt)
                .is_none()
        );
    }
}
