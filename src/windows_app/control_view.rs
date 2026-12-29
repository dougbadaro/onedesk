use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use minifb::{Key, MouseButton, Window, WindowOptions};
use native_windows_gui as nwg;
use onedesk::{internet::ControlStream, protocol::Frame};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_F6, VK_F8, VK_F9,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::control_wire::{Event, GREETING, RESPONSE};
use super::diagnostics::{ControlSample, Report};
use onedesk::session::Result;

pub(super) type Open = Arc<dyn Fn() -> io::Result<ControlStream> + Send + Sync>;
const FIRST_COLOR: u32 = 0x1961da;
const SECOND_COLOR: u32 = 0xc22f76;
const QUEUE: usize = 128;
const WAITING: u8 = 1;
const ENABLED: u8 = 2;
const ENDED: u8 = 3;

pub(super) struct Viewer {
    open: Open,
    hook: Hook,
    session: Option<Session>,
    label: &'static str,
    next: u32,
    probes: VecDeque<Probe>,
}

struct Session {
    state: Arc<AtomicU8>,
    input: SyncSender<(u32, Event)>,
    replies: Receiver<Reply>,
}

struct Reply {
    id: u32,
    received: Instant,
    apply_us: u32,
    applied: bool,
}

struct Probe {
    id: u32,
    at: Instant,
    kind: &'static str,
    x: u16,
    y: u16,
    color: Option<u32>,
    reply: Option<Reply>,
    visible: Option<(u32, Instant)>,
}

impl Viewer {
    pub(super) fn new(window: &Window, open: Open) -> io::Result<Self> {
        let mut viewer = Self {
            open,
            hook: Hook::new(window)?,
            session: None,
            label: "F6 Ativar controle",
            next: 0,
            probes: VecDeque::new(),
        };
        viewer.toggle();
        Ok(viewer)
    }

    pub(super) fn label(&self) -> &'static str {
        self.label
    }

    pub(super) fn active(&self) -> bool {
        self.hook.state.borrow().enabled
    }

    pub(super) fn toggle(&mut self) {
        if self.session.is_some() {
            self.end("F6 Ativar controle");
        } else {
            let (input, events) = mpsc::sync_channel(QUEUE);
            let (returning, replies) = mpsc::sync_channel(QUEUE);
            let state = Arc::new(AtomicU8::new(WAITING));
            let status = state.clone();
            let open = self.open.clone();
            thread::spawn(move || {
                let _ = connect(open, events, returning, &status);
                status.store(ENDED, Ordering::Release);
            });
            self.session = Some(Session {
                state,
                input,
                replies,
            });
            self.label = "Ativando controle · F6 Cancelar";
        }
    }

    fn end(&mut self, label: &'static str) {
        if let Some(session) = self.session.take() {
            session.state.store(ENDED, Ordering::Release);
        }
        {
            let mut capture = self.hook.state.borrow_mut();
            capture.enabled = false;
            capture.events.clear();
            capture.overflow = false;
            capture.buttons = 0;
        }
        unsafe {
            ReleaseCapture();
        }
        self.label = label;
    }

    pub(super) fn poll(
        &mut self,
        frame: &Frame,
        mut report: Option<&mut Report>,
        route: u8,
    ) -> io::Result<()> {
        self.hook.state.borrow_mut().dimensions = (frame.width, frame.height);
        if report.is_none() {
            self.probes.clear();
        }
        if let Some(session) = self.session.as_ref() {
            let state = session.state.load(Ordering::Acquire);
            let overflow = self.hook.state.borrow().overflow;
            if overflow {
                self.end("Fila de controle cheia · F6 Ativar");
            } else if state == ENDED {
                self.end("Controle indisponível · F6 Tentar novamente");
            } else if state == ENABLED {
                self.label = "Controle ativo · F6 Liberar";
                let sent = {
                    let mut capture = self.hook.state.borrow_mut();
                    capture.enabled = true;
                    feed(
                        session,
                        &mut capture.events,
                        frame,
                        report.is_some(),
                        &mut self.next,
                        &mut self.probes,
                    )
                };
                if let Err(label) = sent {
                    self.end(label);
                }
            }
        }
        if let Some(session) = &self.session {
            for reply in session.replies.try_iter() {
                if let Some(probe) = self.probes.iter_mut().find(|probe| probe.id == reply.id) {
                    probe.reply = Some(reply);
                }
            }
        }
        if let Some(report) = report.as_mut() {
            self.write_ready(report, route, false)?;
        }
        Ok(())
    }

    pub(super) fn inspect(&mut self, frame: &Frame) {
        for probe in &mut self.probes {
            if let Some(color) = probe.color
                && probe.visible.is_none()
                && marker(frame, probe.x, probe.y) == Some(opposite(color))
            {
                probe.visible = Some((frame.sequence, Instant::now()));
            }
        }
    }

    pub(super) fn write_ready(
        &mut self,
        report: &mut Report,
        route: u8,
        finish: bool,
    ) -> io::Result<()> {
        while let Some(probe) = self.probes.front() {
            let complete = probe.reply.as_ref().is_some_and(|ack| {
                !ack.applied || probe.color.is_none() || probe.visible.is_some()
            });
            if !finish && !complete && probe.at.elapsed() < Duration::from_secs(3) {
                break;
            }
            let probe = self.probes.pop_front().unwrap();
            let status = match (&probe.reply, probe.color, probe.visible) {
                (Some(ack), _, _) if !ack.applied => "rejected",
                (_, _, Some(_)) => "visual",
                (Some(_), None, _) => "applied",
                _ if finish => "recording_ended",
                (None, _, _) => "ack_timeout",
                _ => "visual_timeout",
            };
            let micros = |time: Instant| time.saturating_duration_since(probe.at).as_micros();
            report.control(ControlSample {
                id: probe.id,
                route,
                kind: probe.kind,
                result: status,
                ack_us: probe.reply.as_ref().map(|ack| micros(ack.received)),
                host_us: probe.reply.map(|ack| ack.apply_us),
                visual: probe.visible.map(|(seq, at)| (seq, micros(at))),
            })?;
        }
        Ok(())
    }
}

fn feed(
    session: &Session,
    queue: &mut VecDeque<(Instant, Event)>,
    frame: &Frame,
    recording: bool,
    next: &mut u32,
    probes: &mut VecDeque<Probe>,
) -> std::result::Result<(), &'static str> {
    while let Some((at, event)) = queue.pop_front() {
        let mut id = 0;
        let sample = match event {
            Event::Point {
                x, y, down: true, ..
            } => Some(("click", x, y)),
            Event::Point { wheel, .. } if wheel != 0 => Some(("wheel", 0, 0)),
            Event::Key { down: true, .. } => Some(("key", 0, 0)),
            _ => None,
        };
        if recording
            && probes.len() < QUEUE
            && let Some((kind, x, y)) = sample
        {
            *next = next.wrapping_add(1).max(1);
            id = *next;
            let color = if !matches!(event, Event::Point { button: 1, .. })
                || probes
                    .iter()
                    .any(|probe| probe.color.is_some() && probe.visible.is_none())
            {
                None
            } else {
                marker(frame, x, y)
            };
            probes.push_back(Probe {
                id,
                at,
                kind,
                x,
                y,
                color,
                reply: None,
                visible: None,
            });
        }
        session
            .input
            .try_send((id, event))
            .map_err(|_| "Controle interrompido · F6 Solicitar")?;
    }
    Ok(())
}

fn connect(
    open: Open,
    events: Receiver<(u32, Event)>,
    returning: SyncSender<Reply>,
    state: &Arc<AtomicU8>,
) -> io::Result<()> {
    let mut stream = open()?;
    stream.write_packet(GREETING)?;
    let mut grant = [0; 8];
    stream.read_packet(&mut grant, Duration::from_secs(28))?;
    let (mut send, mut read) = stream.split();
    let status = state.clone();
    thread::spawn(move || {
        loop {
            let mut bytes = [0; RESPONSE];
            if read
                .read_packet(&mut bytes, Duration::from_secs(4))
                .is_err()
            {
                break;
            }
            let id = u32::from_be_bytes(bytes[..4].try_into().unwrap());
            if id != 0
                && returning
                    .try_send(Reply {
                        id,
                        received: Instant::now(),
                        apply_us: u32::from_be_bytes(bytes[4..8].try_into().unwrap()),
                        applied: bytes[8] == 1,
                    })
                    .is_err()
            {
                break;
            }
        }
        status.store(ENDED, Ordering::Release);
    });
    if state
        .compare_exchange(WAITING, ENABLED, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok(());
    }
    let mut last_pulse = Instant::now();
    let mut following = None;
    while state.load(Ordering::Acquire) == ENABLED {
        match following
            .take()
            .map_or_else(|| events.recv_timeout(Duration::from_millis(250)), Ok)
        {
            Ok((id, event)) => {
                let event = if event.is_motion() {
                    newest_motion(event, &events, &mut following)
                } else {
                    event
                };
                if state.load(Ordering::Acquire) == ENABLED {
                    send.write_packet(&event.encode(grant, id))?;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if last_pulse.elapsed() >= Duration::from_millis(750) {
            send.write_packet(&Event::Pulse.encode(grant, 0))?;
            last_pulse = Instant::now();
        }
    }
    send.write_packet(&Event::Release.encode(grant, 0))
}

fn newest_motion(
    mut event: Event,
    queued: &Receiver<(u32, Event)>,
    following: &mut Option<(u32, Event)>,
) -> Event {
    for (id, next) in queued.try_iter().take(QUEUE) {
        if !next.is_motion() {
            *following = Some((id, next));
            break;
        }
        event = next;
    }
    event
}

struct Hook {
    handler: nwg::RawEventHandler,
    state: Rc<RefCell<Capture>>,
}
#[derive(Default)]
struct Capture {
    enabled: bool,
    overflow: bool,
    buttons: u8,
    dimensions: (usize, usize),
    events: VecDeque<(Instant, Event)>,
}

impl Hook {
    fn new(window: &Window) -> io::Result<Self> {
        let handle = nwg::ControlHandle::Hwnd(window.get_window_handle().cast());
        let state = Rc::<RefCell<Capture>>::default();
        let capture = Rc::clone(&state);
        let handler = nwg::bind_raw_event_handler(&handle, 0x10000, move |hwnd, msg, w, l| {
            // SetCapture and ReleaseCapture can synchronously send a nested message.
            let mut capture = capture.try_borrow_mut().ok()?;
            input(hwnd.cast(), msg, w, l, &mut capture)
        })
        .map_err(io::Error::other)?;
        Ok(Self { handler, state })
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        let _ = nwg::unbind_raw_event_handler(&self.handler);
    }
}

fn input(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, state: &mut Capture) -> Option<LRESULT> {
    if state.enabled {
        match msg {
            WM_KILLFOCUS | WM_CANCELMODE | WM_CAPTURECHANGED
                if msg != WM_CAPTURECHANGED || state.buttons != 0 =>
            {
                state.events.clear();
                state.buttons = 0;
                state.events.push_back((Instant::now(), Event::Release));
                if msg != WM_CAPTURECHANGED {
                    unsafe {
                        ReleaseCapture();
                    }
                }
            }
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP
                if ![VK_F6, VK_F8, VK_F9].contains(&(w as u16)) =>
            {
                let scan = ((l >> 16) & 0xff) as u8;
                if (1..=127).contains(&scan) {
                    state.push(Event::Key {
                        scan,
                        extended: l & (1 << 24) != 0,
                        down: matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN),
                    });
                }
                return Some(0);
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN
            | WM_MBUTTONUP | WM_MOUSEMOVE | WM_MOUSEWHEEL => {
                let mut position = POINT {
                    x: (l & 0xffff) as i16 as i32,
                    y: ((l >> 16) & 0xffff) as i16 as i32,
                };
                let mut rect = RECT::default();
                let wheel = if msg == WM_MOUSEWHEEL {
                    unsafe {
                        ScreenToClient(hwnd, &mut position);
                    }
                    ((w >> 16) & 0xffff) as i16
                } else {
                    0
                };
                let button = match msg {
                    WM_LBUTTONDOWN | WM_LBUTTONUP => 1,
                    WM_RBUTTONDOWN | WM_RBUTTONUP => 2,
                    WM_MBUTTONDOWN | WM_MBUTTONUP => 3,
                    _ => 0,
                };
                let down = matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN);
                if unsafe { GetClientRect(hwnd, &mut rect) } != 0
                    && let Some((x, y)) = normalized(
                        position,
                        (rect.right, rect.bottom),
                        state.dimensions,
                        state.buttons != 0,
                    )
                {
                    state.push(Event::Point {
                        x,
                        y,
                        button,
                        down,
                        wheel,
                    });
                    if down {
                        state.buttons |= 1 << button;
                        unsafe {
                            SetCapture(hwnd);
                        }
                    } else if button != 0 && state.buttons != 0 {
                        state.buttons &= !(1 << button);
                        if state.buttons == 0 {
                            unsafe {
                                ReleaseCapture();
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    None
}

impl Capture {
    fn push(&mut self, event: Event) {
        if event.is_motion()
            && self
                .events
                .back()
                .is_some_and(|&(_, previous)| previous.is_motion())
        {
            self.events.pop_back();
        }
        if self.events.len() < QUEUE {
            self.events.push_back((Instant::now(), event));
        } else {
            self.overflow = true;
        }
    }
}

fn normalized(
    point: POINT,
    client: (i32, i32),
    frame: (usize, usize),
    drag: bool,
) -> Option<(u16, u16)> {
    if client.0 <= 0 || client.1 <= 0 || frame.0 == 0 || frame.1 == 0 {
        return None;
    }
    let scale = (f64::from(client.0) / frame.0 as f64).min(f64::from(client.1) / frame.1 as f64);
    let (width, height) = (
        (frame.0 as f64 * scale) as i32,
        (frame.1 as f64 * scale) as i32,
    );
    let x = point.x - (client.0 - width) / 2;
    let y = point.y - (client.1 - height) / 2;
    if width == 0 || height == 0 || (!drag && (x < 0 || y < 0 || x >= width || y >= height)) {
        return None;
    }
    let axis = |coord: i32, size: i32| {
        (((2 * i64::from(coord.clamp(0, size - 1)) + 1) * 32768) / i64::from(size)) as u16
    };
    Some((axis(x, width), axis(y, height)))
}

fn opposite(color: u32) -> u32 {
    if color == FIRST_COLOR {
        SECOND_COLOR
    } else {
        FIRST_COLOR
    }
}

fn marker(frame: &Frame, x: u16, y: u16) -> Option<u32> {
    let x = usize::from(x) * frame.width / 65536;
    let y = usize::from(y) * frame.height / 65536;
    let color = frame.pixels.get(y * frame.width + x)? & 0x00ff_ffff;
    if ![FIRST_COLOR, SECOND_COLOR].contains(&color)
        || x < 12
        || y < 12
        || x + 12 >= frame.width
        || y + 12 >= frame.height
    {
        return None;
    }
    for row in [y - 12, y, y + 12] {
        for col in [x - 12, x, x + 12] {
            if frame.pixels.get(row * frame.width + col)? & 0x00ff_ffff != color {
                return None;
            }
        }
    }
    Some(color)
}

pub(super) fn test_target() -> Result<()> {
    let (width, height) = (380, 220);
    let mut window = Window::new(
        "OneDesk · Alvo de latência · Clique para mudar de cor",
        width,
        height,
        WindowOptions::default(),
    )?;
    let mut color = FIRST_COLOR;
    let mut screen = vec![color; width * height];
    window.set_target_fps(120);
    let mut pressed = false;
    while window.is_open() && !window.is_key_down(Key::Escape) {
        window.update_with_buffer(&screen, width, height)?;
        let now = window.get_mouse_down(MouseButton::Left);
        if now && !pressed {
            color = opposite(color);
            screen.fill(color);
        }
        pressed = now;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalescing_motion_keeps_the_next_click_in_order() {
        let (sender, queued) = mpsc::channel();
        let position = |x, button| Event::Point {
            x,
            y: 20,
            button,
            down: button != 0,
            wheel: 0,
        };
        sender.send((0, position(20, 0))).unwrap();
        sender.send((0, position(30, 0))).unwrap();
        sender.send((3, position(30, 1))).unwrap();
        sender.send((0, position(40, 0))).unwrap();
        let mut following = None;
        assert_eq!(
            newest_motion(position(10, 0), &queued, &mut following),
            position(30, 0)
        );
        assert_eq!(following, Some((3, position(30, 1))));
        assert_eq!(queued.try_recv().unwrap(), (0, position(40, 0)));
    }

    #[test]
    fn excludes_letterbox_and_clamps_drags() {
        let frame = (1920, 1080);
        assert!(normalized(POINT { x: 500, y: 20 }, (1000, 1000), frame, false).is_none());
        assert!(
            normalized(POINT { x: 500, y: 20 }, (1000, 1000), frame, true)
                .unwrap()
                .1
                < 70
        );
        let (x, y) = normalized(POINT { x: 500, y: 500 }, (1000, 1000), frame, false).unwrap();
        assert!((32768..32900).contains(&x));
        assert!((32768..32900).contains(&y));
    }

    #[test]
    fn visual_marker_requires_the_entire_patch() {
        let mut frame = Frame {
            width: 100,
            height: 100,
            sequence: 4,
            pixels: vec![FIRST_COLOR; 10000],
        };
        assert_eq!(marker(&frame, 32768, 32768), Some(FIRST_COLOR));
        frame.pixels[5050] = SECOND_COLOR;
        assert_eq!(marker(&frame, 32768, 32768), None);
    }
}
