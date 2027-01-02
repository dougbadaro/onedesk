use crate::capture::CapturedFrame;
use onedesk::{internet::CaptureProbe, protocol::Frame};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) const FIRST_COLOR: u32 = 0x1961da;
pub(super) const SECOND_COLOR: u32 = 0xc22f76;

#[derive(Clone, Default)]
pub(super) struct HostProbe {
    pending: Arc<Mutex<Option<Click>>>,
    worker: Arc<std::sync::OnceLock<std::thread::Thread>>,
    interaction: Arc<Mutex<Interaction>>,
    tuning: Arc<Mutex<Tuning>>,
}

#[derive(Default)]
struct Interaction {
    last: Option<Instant>,
    waiting: Option<Instant>,
    held: bool,
    point: Option<(u16, u16)>,
}

// Reserve a range of the existing marker protocol. Legacy sessions still
// recognize each color without interpreting the calibration phases.
pub(super) const START: u8 = 128;
pub(super) const TRIALS: [u32; 3] = [3, 1, 2];
pub(super) const BLOCK: usize = 8;
pub(super) const FIRST: usize = 3;
pub(super) const PICK: usize = FIRST + BLOCK * TRIALS.len();
pub(super) const WARMUP: usize = PICK + 3;

#[derive(Default)]
struct Tuning {
    samples: [Vec<u64>; 3],
    next: Option<u32>,
    trial: Option<u32>,
    paint: Option<(u32, u64)>,
    calibrating: bool,
}

impl Tuning {
    fn step(&mut self, flag: u8) {
        let Some(i) = flag.checked_sub(START).map(usize::from) else {
            return;
        };
        if i == 0 {
            *self = Self {
                calibrating: true,
                ..Default::default()
            };
        }
        if !self.calibrating {
            return;
        }
        if i == PICK {
            self.next = self.best();
            self.trial = None;
            self.calibrating = false;
        } else if (FIRST..PICK).contains(&i) {
            let kind = TRIALS[(i - FIRST) / BLOCK];
            match (i - FIRST) % BLOCK {
                0 => {
                    self.trial = None;
                    self.next = Some(kind);
                }
                2 => self.trial = Some(kind),
                _ => {}
            }
        }
    }
    fn record(&mut self, kind: u32, us: u64) {
        if self.trial == Some(kind) && (1..=3).contains(&kind) {
            let v = &mut self.samples[kind as usize - 1];
            if v.len() < 6 {
                v.push(us);
            }
        }
    }
    fn best(&self) -> Option<u32> {
        TRIALS
            .into_iter()
            .filter_map(|k| {
                let mut v = self.samples[k as usize - 1].clone();
                if v.len() < 4 {
                    return None;
                }
                v.sort_unstable();
                let n = v.len();
                Some((k, v[n / 2] * 2 + v[n - 2] + (6 - n) as u64 * 15000))
            })
            .min_by_key(|(_, score)| *score)
            .map(|(kind, _)| kind)
    }
}

struct Click {
    painted: Option<Instant>,
    id: u32,
    x: u16,
    y: u16,
    expected: u32,
    received: Instant,
}

pub(super) const CENTER: u16 = 32768;
#[cfg(test)]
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
    pub(super) fn paint_us(&self, seq: u32) -> u64 {
        self.tuning
            .lock()
            .unwrap()
            .paint
            .filter(|p| p.0 == seq)
            .map_or(0, |p| p.1)
    }
    pub(super) fn choose(&self, kind: u32) -> Option<u32> {
        self.worker.get_or_init(std::thread::current);
        let calibrating = {
            let mut t = self.tuning.lock().unwrap();
            if let Some(next) = t.next.take() {
                return Some(next);
            }
            t.calibrating
        };
        if kind == 3 && self.stalled_for(Instant::now(), if calibrating { 700 } else { 90 }) {
            Some(0)
        } else {
            None
        }
    }
    pub(super) fn point(&self, x: u16, y: u16) {
        self.interaction.lock().unwrap().point = Some((x, y));
    }
    pub(super) fn pointer(&self) -> Option<(u16, u16)> {
        let s = self.interaction.lock().unwrap();
        s.point.filter(|_| {
            s.held
                || s.last
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(180))
        })
    }
    fn wake(&self) {
        if let Some(worker) = self.worker.get() {
            worker.unpark();
        }
    }
    pub(super) fn clicked(&self, at: Instant) {
        self.wake();
        let mut state = self.interaction.lock().unwrap();
        state.last = Some(at);
        if state.held {
            state.waiting.get_or_insert(at);
        }
    }
    pub(super) fn buttons(&self, held: bool, at: Instant) {
        self.wake();
        let mut state = self.interaction.lock().unwrap();
        state.last = Some(at);
        state.held = held;
        state.waiting = None;
    }
    pub(super) fn dragging(&self) -> bool {
        self.interaction.lock().unwrap().held
    }
    pub(super) fn reset_input(&self) {
        *self.interaction.lock().unwrap() = Interaction::default();
    }
    #[cfg(test)]
    pub(super) fn capture_stalled(&self, at: Instant) -> bool {
        self.stalled_for(at, 90)
    }
    fn stalled_for(&self, at: Instant, ms: u64) -> bool {
        let limit = Duration::from_millis(ms);
        let waiting = self.interaction.lock().unwrap().waiting;
        waiting.is_some_and(|t| at.saturating_duration_since(t) >= limit)
            || self.pending.lock().unwrap().as_ref().is_some_and(|p| {
                at.saturating_duration_since(p.painted.unwrap_or(p.received)) >= limit
            })
    }
    pub(super) fn frame_received(&self, at: Instant) {
        let mut state = self.interaction.lock().unwrap();
        if state.waiting.is_some_and(|t| at >= t) {
            state.waiting = None;
        }
    }
    pub(super) fn preserve_detail(&self, at: Instant) -> bool {
        let state = self.interaction.lock().unwrap();
        state.held
            || state.last.is_some_and(|click| {
                at.saturating_duration_since(click) < Duration::from_millis(550)
            })
    }
    pub(super) fn automatic(&self, flag: u8, received: Instant) {
        self.tuning.lock().unwrap().step(flag);
        *self.pending.lock().unwrap() = Some(Click {
            painted: None,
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
        *self.pending.lock().unwrap() = Some(Click {
            painted: None,
            id,
            x,
            y,
            expected,
            received,
        });
    }

    pub(super) fn clear(&self) {
        *self.tuning.lock().unwrap() = Tuning::default();
        self.pending.lock().unwrap().take();
    }

    pub(super) fn captured(
        &self,
        frame: &CapturedFrame,
        sequence: u32,
        backend: u32,
        at: Instant,
    ) -> Option<CaptureProbe> {
        self.frame_received(at);
        let mut pending = self.pending.lock().unwrap();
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
        if let Some(painted) = click.painted
            && let Some(delay) = at.checked_duration_since(painted)
        {
            let mut t = self.tuning.lock().unwrap();
            t.paint = Some((
                sequence,
                painted.duration_since(click.received).as_micros() as u64,
            ));
            t.record(backend, delay.as_micros() as u64);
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
pub(super) fn painter(probe: Option<HostProbe>) -> std::sync::mpsc::SyncSender<u32> {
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
            let painted = Instant::now();
            if let Some(p) = &probe {
                p.wake();
            }
            if let Some(p) = &probe
                && let Some(click) = p.pending.lock().unwrap().as_mut()
                && click.expected == rgb
                && click.received <= painted
            {
                click.painted = Some(painted);
            }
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
        let painter = painter(None);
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
    fn calibration_ignores_spikes_and_selects_best_stable_backend() {
        let mut t = Tuning::default();
        for i in 0..WARMUP {
            t.step(START + i as u8);
            if let Some(kind) = t.trial {
                let ms = match kind {
                    3 => {
                        if i == 10 {
                            130
                        } else {
                            16
                        }
                    }
                    1 => 25,
                    _ => 47,
                };
                t.record(kind, ms * 1000);
            }
        }
        assert!(t.samples.iter().all(|v| v.len() == 6));
        assert_eq!(t.next, Some(3));
        t.samples[2].clear();
        assert_eq!(t.best(), Some(1));
        t.step(START);
        assert_eq!(t.best(), None);
    }

    #[test]
    fn drag_protection_follows_button_state_and_stalled_capture_requires_input() {
        let p = HostProbe::default();
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        assert!(!p.capture_stalled(at(5000)));
        p.buttons(true, t);
        assert!(!p.capture_stalled(at(200)));
        p.clicked(t);
        assert!(!p.capture_stalled(at(89)));
        assert!(p.capture_stalled(at(90)));
        p.frame_received(at(95));
        assert!(!p.capture_stalled(at(500)));
        assert!(p.preserve_detail(at(5000)));
        p.buttons(false, at(5100));
        assert!(p.preserve_detail(at(5500)));
        assert!(!p.preserve_detail(at(5650)));
        p.buttons(true, at(6000));
        p.reset_input();
        assert!(!p.preserve_detail(at(6100)));
        p.automatic(AUTO, at(6200));
        p.frame_received(at(6230));
        assert!(p.capture_stalled(at(6300)));
        p.clear();
        assert!(!p.capture_stalled(at(6310)));
    }

    #[test]
    fn a_click_stops_lossy_motion_even_during_full_screen_transitions() {
        use onedesk::protocol::{AdaptiveEncoder, NativeDecoder, read_viewer_frame};
        let host = HostProbe::default();
        let mut enc = AdaptiveEncoder::default();
        let mut dec = NativeDecoder::default();
        let at = Instant::now();
        assert!(!host.preserve_detail(at));
        let input = host.clone();
        input.clicked(at);
        for seq in 1..=10 {
            if seq == 6 {
                input.clicked(at + Duration::from_millis(450));
            }
            let instant = at + Duration::from_millis(seq * 90);
            assert!(host.preserve_detail(instant));
            enc.set_lossless_only(host.preserve_detail(instant));
            let mut packet = Vec::new();
            enc.write(
                &mut packet,
                seq as u32,
                800,
                600,
                vec![seq as u8; 800 * 600 * 4],
            )
            .unwrap()
            .unwrap();
            let frame = read_viewer_frame(&mut packet.as_slice(), &mut dec)
                .unwrap()
                .unwrap();
            assert!(frame.native_tiles.is_some());
            assert_eq!(frame.frame.pixels[0], seq as u32 * 0x010101);
        }
        assert!(!host.preserve_detail(at + Duration::from_millis(1000)));
    }

    #[test]
    #[ignore = "visible local marker; no keyboard or mouse events, no screen data stored or sent"]
    fn compare_capture_backends() {
        use crate::capture::{DesktopCapture, LatestCapture};
        let paint = painter(None);
        for kind in [2, 3, 1] {
            let cap = LatestCapture::start_with(move || DesktopCapture::for_backend(kind)).unwrap();
            let started = Instant::now();
            let available = loop {
                match cap.next() {
                    Ok(Some(_)) => break true,
                    Ok(None) if started.elapsed() < Duration::from_secs(3) => continue,
                    _ => break false,
                }
            };
            if !available {
                println!("backend {kind} unavailable");
                continue;
            };
            let mut timings = vec![];
            for i in 0..33 {
                let flag = AUTO + kind as u8 * 40 + i;
                let host = HostProbe::default();
                let at = Instant::now();
                host.automatic(flag, at);
                paint.send(auto_color(flag)).unwrap();
                loop {
                    assert!(at.elapsed() < Duration::from_secs(3));
                    if let Some(captured) = cap.next().unwrap()
                        && host
                            .captured(&captured.frame, 1, kind, captured.at)
                            .is_some()
                    {
                        assert_eq!(captured.backend, kind);
                        if i > 2 {
                            timings.push(captured.at.duration_since(at).as_micros());
                        }
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(78 + i as u64 * 13 % 61));
            }
            println!(
                "backend {kind}: {:?} us, mean {} us",
                timings,
                timings.iter().sum::<u128>() / timings.len() as u128
            );
        }
    }

    #[test]
    #[ignore = "local marker only; no image sent or saved"]
    fn calibrates_live_session() {
        use crate::capture::LatestCapture;
        let host = HostProbe::default();
        let signal = host.clone();
        let cap = LatestCapture::start(move |_, kind| signal.choose(kind)).unwrap();
        let paint = painter(Some(host.clone()));
        let mut final_samples = Vec::new();
        for i in 0..WARMUP + 60 {
            let at = Instant::now();
            let flag = START + i as u8;
            host.automatic(flag, at);
            paint.send(auto_color(flag)).unwrap();
            loop {
                assert!(at.elapsed() < Duration::from_secs(3), "marker {i}");
                if let Some(f) = cap.next().unwrap()
                    && let Some(probe) = host.captured(&f.frame, i as u32 + 1, f.backend, f.at)
                {
                    if i >= WARMUP {
                        final_samples.push((probe.backend, probe.host_capture_us));
                    }
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(160 + i as u64 * 19 % 60));
        }
        let t = host.tuning.lock().unwrap();
        println!(
            "DXGI/GDI/WGC {:?}, best {:?}, final {:?}, mean {} us",
            t.samples,
            t.best(),
            final_samples[0].0,
            final_samples.iter().map(|p| p.1).sum::<u32>() / 60
        );
        assert_eq!(final_samples.len(), 60);
        assert!(t.best().is_some());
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
