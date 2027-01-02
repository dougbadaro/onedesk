use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use minifb::{Key, MouseButton, Window, WindowOptions};
use native_windows_gui as nwg;
use onedesk::{
    internet::{CaptureProbe, ControlStream},
    protocol::Frame,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE, VK_F6, VK_F8, VK_F9,
    VK_LWIN, VK_RWIN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::control_clipboard::Clipboard;
use super::control_wire::LANES_GREETING;
use super::control_wire::{
    CLIPBOARD_PROBE_GREETING, CLIPBOARD_RESPONSE, CLIPBOARD_UPLOAD_GREETING, Event, GREETING,
    PREVIOUS_GREETING, RESPONSE, clipboard_length, clipboard_upload,
};
use super::diagnostics::{ControlSample, Report};
use super::lanes::{ClipboardLane, Motion};
use super::probe::{FIRST_COLOR, SECOND_COLOR, marker, opposite};
use onedesk::session::Result;

pub(super) type Open = Arc<dyn Fn() -> io::Result<ControlStream> + Send + Sync>;
const QUEUE: usize = 128;
const WAITING: u8 = 1;
const ENABLED: u8 = 2;
const ENDED: u8 = 3;

pub(super) struct Viewer {
    open: Open,
    hook: Hook,
    session: Option<Session>,
    label: &'static str,
    automatic_flag: u8,
    next: u32,
    probes: VecDeque<Probe>,
}

struct Session {
    state: Arc<AtomicU8>,
    input: SyncSender<QueuedInput>,
    replies: Receiver<ControlReport>,
}

type QueuedInput = (u32, Event, u8);

enum ControlReport {
    Sent(u32, Instant),
    Acknowledged(Reply),
}

struct Reply {
    id: u32,
    received: Instant,
    apply_us: u32,
    applied: bool,
}

enum Feedback {
    Acknowledged(Reply),
    Clipboard(String),
    Pulse,
}

fn read_feedback(
    mut read: impl FnMut(&mut [u8]) -> io::Result<()>,
    clipboard_enabled: bool,
) -> io::Result<Feedback> {
    let mut header = [0; RESPONSE];
    read(&mut header)?;
    if clipboard_enabled && header[8] == CLIPBOARD_RESPONSE {
        let length = clipboard_length(header)
            .ok_or_else(|| io::Error::other("Resposta de área de transferência inválida."))?;
        let mut bytes = vec![0; length];
        read(&mut bytes)?;
        return String::from_utf8(bytes)
            .map(Feedback::Clipboard)
            .map_err(io::Error::other);
    }
    let id = u32::from_be_bytes(header[..4].try_into().unwrap());
    if id == 0 {
        return Ok(Feedback::Pulse);
    }
    Ok(Feedback::Acknowledged(Reply {
        id,
        received: Instant::now(),
        apply_us: u32::from_be_bytes(header[4..8].try_into().unwrap()),
        applied: header[8] == 1,
    }))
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
    sent: Option<Instant>,
    capture: Option<CaptureProbe>,
}

impl Viewer {
    pub(super) fn new(hwnd: HWND, open: Open, enlarge: Rc<Cell<bool>>) -> io::Result<Self> {
        let mut viewer = Self {
            open,
            hook: Hook::new(hwnd, enlarge)?,
            session: None,
            label: "F6 Ativar controle",
            next: 0,
            automatic_flag: super::probe::AUTO,
            probes: VecDeque::new(),
        };
        viewer.toggle();
        Ok(viewer)
    }

    pub(super) fn label(&self) -> &'static str {
        self.label
    }

    pub(super) fn drag_position(&self) -> Option<(i32, i32)> {
        let state = self.hook.state.borrow();
        (state.enabled && state.buttons == 2 && unsafe { GetFocus() } == self.hook.hwnd).then(
            || {
                (
                    (state.position.0 as usize * state.dimensions.0 / 65536) as i32,
                    (state.position.1 as usize * state.dimensions.1 / 65536) as i32,
                )
            },
        )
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
            capture.keyboard_armed = false;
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
        self.hook.state.borrow_mut().dimensions = frame.desktop;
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
                        report.as_ref().is_some_and(|r| r.benchmark.is_none()),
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
            for response in session.replies.try_iter() {
                let id = match &response {
                    ControlReport::Sent(id, _) => *id,
                    ControlReport::Acknowledged(reply) => reply.id,
                };
                if let Some(probe) = self.probes.iter_mut().find(|probe| probe.id == id) {
                    match response {
                        ControlReport::Sent(_, instant) => probe.sent = Some(instant),
                        ControlReport::Acknowledged(reply) => probe.reply = Some(reply),
                    }
                }
            }
        }
        if let Some(report) = report.as_mut() {
            self.write_ready(report, route, false)?;
            if let Some(test) = &report.benchmark
                && test.ready()
                && self.active()
                && self.probes.is_empty()
                && let Some(session) = &self.session
            {
                let flag = self.automatic_flag;
                self.automatic_flag = flag.wrapping_add(1).max(super::probe::AUTO);
                let id = super::probe::auto_id(flag);
                let at = Instant::now();
                session
                    .input
                    .try_send((id, Event::Pulse, flag))
                    .map_err(|_| io::Error::other("Fila indisponível"))?;
                self.probes.push_back(Probe {
                    id,
                    at,
                    kind: test.kind(),
                    x: super::probe::CENTER,
                    y: super::probe::CENTER,
                    color: Some(super::probe::auto_color(flag)),
                    reply: None,
                    visible: None,
                    sent: None,
                    capture: None,
                });
            }
        }
        Ok(())
    }

    pub(super) fn stop_benchmark(&self) {
        if let Some(session) = &self.session {
            let _ = session
                .input
                .try_send((0, Event::Pulse, super::probe::STOP));
        }
    }

    pub(super) fn capture_probe(&mut self, sample: CaptureProbe) {
        if let Some(probe) = self
            .probes
            .iter_mut()
            .find(|probe| probe.id == sample.id && probe.color.is_some())
        {
            probe.capture = Some(sample);
        }
    }

    pub(super) fn inspect(&mut self, frame: &Frame) {
        for probe in &mut self.probes {
            if let Some(color) = probe.color
                && probe.visible.is_none()
                && (if matches!(probe.kind, "auto" | "warmup") {
                    super::probe::automatic_marker(frame, probe.id as u8)
                } else {
                    marker(frame, probe.x, probe.y) == Some(opposite(color))
                })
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
                !ack.applied
                    || probe.color.is_none()
                    || probe.visible.is_some_and(|(sequence, visible)| {
                        probe
                            .capture
                            .is_some_and(|sample| sample.sequence == sequence)
                            || visible.elapsed() >= Duration::from_millis(400)
                    })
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
            let captured = probe
                .capture
                .zip(probe.visible)
                .filter(|(sample, (sequence, _))| sample.sequence == *sequence);
            let (capture_to_view_us, network_uncertainty_us) =
                match (captured, probe.sent, probe.reply.as_ref()) {
                    (Some((capture, (_, visible))), Some(sent), Some(ack)) => {
                        let round_trip = ack.received.saturating_duration_since(sent).as_micros();
                        let half = round_trip.saturating_sub(u128::from(ack.apply_us)) / 2;
                        let delay = micros(visible)
                            .checked_sub(micros(sent) + half + u128::from(capture.host_capture_us));
                        (delay, delay.map(|_| half))
                    }
                    _ => (None, None),
                };
            let status = if matches!(probe.kind, "auto" | "warmup")
                && status == "visual"
                && (captured.is_none() || probe.reply.is_none())
            {
                "unconfirmed"
            } else {
                status
            };
            report.control(ControlSample {
                id: probe.id,
                route,
                kind: probe.kind,
                result: status,
                ack_us: probe.reply.as_ref().map(|ack| micros(ack.received)),
                host_us: probe.reply.map(|ack| ack.apply_us),
                visual: probe.visible.map(|(seq, at)| (seq, micros(at))),
                viewer_queue_us: probe.sent.map(micros),
                host_capture_us: captured.map(|(sample, _)| sample.host_capture_us),
                capture_to_view_us,
                network_uncertainty_us,
                capture_backend: captured.map(|(sample, _)| sample.backend),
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
        let mut flag = 0;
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
            flag = match color {
                Some(FIRST_COLOR) => 1,
                Some(SECOND_COLOR) => 2,
                _ => 0,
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
                sent: None,
                capture: None,
            });
        }
        session
            .input
            .try_send((id, event, flag))
            .map_err(|_| "Controle interrompido · F6 Solicitar")?;
    }
    Ok(())
}

fn connect(
    open: Open,
    events: Receiver<QueuedInput>,
    returning: SyncSender<ControlReport>,
    state: &Arc<AtomicU8>,
) -> io::Result<()> {
    let handshake = |greeting: &[u8; 8]| -> io::Result<_> {
        let mut stream = open()?;
        stream.write_packet(greeting)?;
        let mut grant = [0; 8];
        stream.read_packet(&mut grant, Duration::from_secs(3))?;
        Ok((stream, grant))
    };
    let (greeting, (stream, grant)) = [
        LANES_GREETING,
        CLIPBOARD_PROBE_GREETING,
        CLIPBOARD_UPLOAD_GREETING,
        GREETING,
        PREVIOUS_GREETING,
    ]
    .into_iter()
    .take_while(|_| state.load(Ordering::Acquire) == WAITING)
    .find_map(|greeting| handshake(greeting).ok().map(|stream| (greeting, stream)))
    .ok_or_else(|| io::Error::other("Não foi possível abrir o canal de controle."))?;
    let separate = greeting == LANES_GREETING;
    let lane = if separate {
        Some(ClipboardLane::open(&stream, true, grant)?)
    } else {
        None
    };
    let send_move = stream.motion_sender();
    let mut motion = Motion::default();
    let mut pending_move = None::<Event>;
    let mut settled = Instant::now();
    let details = separate || greeting == CLIPBOARD_PROBE_GREETING || greeting == GREETING;
    let clipboard_enabled =
        separate || greeting == CLIPBOARD_PROBE_GREETING || greeting == CLIPBOARD_UPLOAD_GREETING;
    let mut clipboard = clipboard_enabled.then(Clipboard::start);
    let incoming = Arc::new(Mutex::new(None::<String>));
    let (mut send, mut read) = stream.split();
    let status = state.clone();
    let acknowledgements = returning.clone();
    let remote_clipboard = incoming.clone();
    thread::spawn(move || {
        while let Ok(feedback) = read_feedback(
            |bytes| read.read_packet(bytes, Duration::from_secs(4)),
            clipboard_enabled,
        ) {
            match feedback {
                Feedback::Clipboard(text) => {
                    *remote_clipboard.lock().unwrap() = Some(text);
                }
                Feedback::Acknowledged(reply) => {
                    if acknowledgements
                        .try_send(ControlReport::Acknowledged(reply))
                        .is_err()
                    {
                        break;
                    }
                }
                Feedback::Pulse => {}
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
    let poll = Duration::from_millis(if clipboard_enabled { 100 } else { 250 });
    let pulse = Duration::from_millis(if clipboard_enabled { 150 } else { 750 });
    while state.load(Ordering::Acquire) == ENABLED {
        let event = following.take().map_or_else(
            || {
                events.recv_timeout(if pending_move.is_some() {
                    Duration::from_millis(16)
                } else {
                    poll
                })
            },
            Ok,
        );
        if state.load(Ordering::Acquire) != ENABLED {
            break;
        }
        if let Some(clipboard) = &mut clipboard {
            let mut remote = incoming.lock().unwrap().take();
            if let Some(channel) = &lane {
                while let Some(text) = channel.take(false)? {
                    remote = Some(text);
                }
            }
            if let Some(text) = clipboard.take_text() {
                // Send a local copy before forwarding a queued Ctrl+V.
                let mut packet = clipboard_upload(grant, text.len(), false).to_vec();
                if let Some(channel) = &lane {
                    channel.send(text)?;
                } else {
                    packet.extend_from_slice(text.as_bytes());
                }
                send.write_packet(&packet)?;
            } else if let Some(text) = remote
                && !text.contains('\0')
                && !clipboard.set_text(&text)
            {
                incoming.lock().unwrap().get_or_insert(text);
            }
        }
        // End each burst with a reliable position. Keep it ordered before a button or key.
        if !matches!(&event,Ok((_,e,_)) if e.is_motion())
            && let Some(last) = pending_move.take()
        {
            send.write_packet(&last.encode(grant, 0))?;
            motion.advance(last);
            settled = Instant::now();
        }
        match event {
            Ok((id, event, flag)) => {
                let event = if event.is_motion() {
                    newest_motion(event, &events, &mut following)
                } else {
                    event
                };
                if state.load(Ordering::Acquire) == ENABLED {
                    if separate
                        && event.is_motion()
                        && let Event::Point { x, y, .. } = event
                        && settled.elapsed() < Duration::from_millis(65)
                        && send_move(motion.packet(grant, x, y))
                    {
                        pending_move = Some(event);
                        continue;
                    }
                    if event.is_motion() {
                        settled = Instant::now();
                        pending_move = None;
                    }
                    motion.advance(event);
                    let mut packet =
                        event.encode(grant, if matches!(event, Event::Pulse) { 0 } else { id });
                    if details {
                        packet[super::control_wire::PACKET - 1] = flag;
                    }
                    if id != 0 {
                        let _ = returning.try_send(ControlReport::Sent(id, Instant::now()));
                    }
                    send.write_packet(&packet)?;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if last_pulse.elapsed() >= pulse {
            send.write_packet(&Event::Pulse.encode(grant, 0))?;
            last_pulse = Instant::now();
        }
    }
    send.write_packet(&Event::Release.encode(grant, 0))
}

fn newest_motion(
    mut event: Event,
    queued: &Receiver<QueuedInput>,
    following: &mut Option<QueuedInput>,
) -> Event {
    for (id, next, flag) in queued.try_iter().take(QUEUE) {
        if !next.is_motion() {
            *following = Some((id, next, flag));
            break;
        }
        event = next;
    }
    event
}

struct Hook {
    hwnd: HWND,
    handler: nwg::RawEventHandler,
    state: Rc<RefCell<Capture>>,
    system_keys: HHOOK,
}

struct KeyboardTarget {
    hwnd: HWND,
    state: Weak<RefCell<Capture>>,
}

thread_local! {
    static KEY_TARGET: RefCell<Option<KeyboardTarget>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct Capture {
    enabled: bool,
    keyboard_armed: bool,
    local_diagnostics: bool,
    system_keys: bool,
    overflow: bool,
    buttons: u8,
    position: (u16, u16),
    dimensions: (usize, usize),
    events: VecDeque<(Instant, Event)>,
}

impl Hook {
    fn new(hwnd: HWND, enlarge: Rc<Cell<bool>>) -> io::Result<Self> {
        let handle = nwg::ControlHandle::Hwnd(hwnd.cast());
        let state = Rc::new(RefCell::new(Capture {
            local_diagnostics: std::env::var_os("ONEDESK_INTERNAL_DIAGNOSTICS").is_some(),
            ..Capture::default()
        }));
        let capture = Rc::clone(&state);
        let handler = nwg::bind_raw_event_handler(&handle, 0x10000, move |hwnd, msg, w, l| {
            // SetCapture and ReleaseCapture can synchronously send a nested message.
            let mut capture = capture.try_borrow_mut().ok()?;
            input(hwnd.cast(), msg, w, l, &mut capture, enlarge.get())
        })
        .map_err(io::Error::other)?;
        let system_keys = unsafe {
            SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(system_keyboard),
                GetModuleHandleW(std::ptr::null()),
                0,
            )
        };
        if !system_keys.is_null() {
            state.borrow_mut().system_keys = true;
            KEY_TARGET.with(|target| {
                target.replace(Some(KeyboardTarget {
                    hwnd,
                    state: Rc::downgrade(&state),
                }));
            });
        }
        Ok(Self {
            hwnd,
            handler,
            state,
            system_keys,
        })
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        if !self.system_keys.is_null() {
            KEY_TARGET.with(|target| target.replace(None));
            unsafe { UnhookWindowsHookEx(self.system_keys) };
        }
        let _ = nwg::unbind_raw_event_handler(&self.handler);
    }
}

unsafe extern "system" fn system_keyboard(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && data != 0
        && KEY_TARGET.with(|target| {
            let target = target.borrow();
            let Some(KeyboardTarget { hwnd, state }) = target.as_ref() else {
                return false;
            };
            if unsafe {
                GetFocus() != *hwnd || GetForegroundWindow() != GetAncestor(*hwnd, GA_ROOT)
            } {
                return false;
            }
            let Some(state) = state.upgrade() else {
                return false;
            };
            let Ok(mut state) = state.try_borrow_mut() else {
                return false;
            };
            let key = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
            if key.flags & LLKHF_INJECTED != 0 {
                return false;
            }
            state.key(
                key.vkCode as u16,
                key.scanCode,
                key.flags & LLKHF_EXTENDED != 0,
                key.flags & LLKHF_UP == 0,
            )
        })
    {
        return 1;
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, message, data) }
}

fn input(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    state: &mut Capture,
    enlarge: bool,
) -> Option<LRESULT> {
    if state.enabled {
        match msg {
            WM_KILLFOCUS | WM_CANCELMODE | WM_CAPTURECHANGED
                if msg != WM_CAPTURECHANGED || state.buttons != 0 =>
            {
                state.events.clear();
                state.buttons = 0;
                if msg != WM_CAPTURECHANGED {
                    state.keyboard_armed = false;
                }
                state.events.push_back((Instant::now(), Event::Release));
                if msg != WM_CAPTURECHANGED {
                    unsafe {
                        ReleaseCapture();
                    }
                }
            }
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP
                if !state.system_keys && unsafe { GetFocus() == hwnd } =>
            {
                let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
                let windows_held = down
                    && [VK_LWIN, VK_RWIN]
                        .iter()
                        .any(|key| unsafe { GetKeyState(i32::from(*key)) < 0 });
                if !windows_held
                    && !matches!(w as u16, VK_LWIN | VK_RWIN)
                    && state.key(
                        w as u16,
                        ((l >> 16) & 0xff) as u32,
                        l & (1 << 24) != 0,
                        down,
                    )
                {
                    return Some(0);
                }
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
                        enlarge,
                    )
                {
                    state.position = (x, y);
                    state.push(Event::Point {
                        x,
                        y,
                        button,
                        down,
                        wheel,
                    });
                    if down {
                        state.keyboard_armed = true;
                        state.buttons |= 1 << button;
                        unsafe {
                            SetFocus(hwnd);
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
    fn key(&mut self, key: u16, scan: u32, extended: bool, down: bool) -> bool {
        if !self.enabled
            || !self.keyboard_armed
            || self.overflow
            || matches!(key, VK_ESCAPE | VK_F6)
            || self.local_diagnostics && matches!(key, VK_F8 | VK_F9)
        {
            return false;
        }
        if !(1..=127).contains(&scan) {
            return false;
        }
        self.push(Event::Key {
            scan: scan as u8,
            extended,
            down,
        });
        !self.overflow
    }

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
    enlarge: bool,
) -> Option<(u16, u16)> {
    let (left, top, width, height) = super::viewer_window::fit(client, frame, enlarge);
    let x = point.x - left;
    let y = point.y - top;
    if width == 0 || height == 0 || (!drag && (x < 0 || y < 0 || x >= width || y >= height)) {
        return None;
    }
    let axis = |coord: i32, size: i32| {
        (((2 * i64::from(coord.clamp(0, size - 1)) + 1) * 32768) / i64::from(size)) as u16
    };
    Some((axis(x, width), axis(y, height)))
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
    fn system_keys_require_an_armed_viewport_and_the_control_toggle_stays_local() {
        let mut capture = Capture {
            enabled: true,
            ..Default::default()
        };
        assert!(!capture.key(VK_LWIN, 0x5b, true, true));
        capture.keyboard_armed = true;
        assert!(!capture.key(VK_F6, 0x40, false, true));
        assert!(capture.key(VK_LWIN, 0x5b, true, true));
        assert!(capture.key(VK_LWIN, 0x5b, true, false));
        assert!(matches!(
            capture.events.pop_front().unwrap().1,
            Event::Key {
                scan: 0x5b,
                extended: true,
                down: true
            }
        ));
        assert!(matches!(
            capture.events.pop_front().unwrap().1,
            Event::Key {
                scan: 0x5b,
                extended: true,
                down: false
            }
        ));
        assert!(capture.events.is_empty());
    }

    #[test]
    fn leaving_the_remote_viewport_releases_held_inputs() {
        let mut capture = Capture {
            enabled: true,
            keyboard_armed: true,
            ..Default::default()
        };
        assert!(capture.key(0x41, 0x1e, false, true));
        input(
            std::ptr::null_mut(),
            WM_KILLFOCUS,
            0,
            0,
            &mut capture,
            false,
        );
        assert!(!capture.key(0x41, 0x1e, false, false));
        assert!(!capture.keyboard_armed);
        assert!(matches!(
            capture.events.pop_front().unwrap().1,
            Event::Release
        ));
        assert!(capture.events.is_empty());
    }

    #[test]
    fn alt_tab_keeps_modifier_and_tab_events_in_order() {
        let mut capture = Capture {
            enabled: true,
            keyboard_armed: true,
            ..Default::default()
        };
        for (key, scan, down) in [
            (0xa4, 0x38, true),
            (0x09, 0x0f, true),
            (0x09, 0x0f, false),
            (0xa4, 0x38, false),
        ] {
            assert!(capture.key(key, scan, false, down));
        }
        let sequence: Vec<_> = capture
            .events
            .into_iter()
            .map(|(_, event)| {
                let Event::Key { scan, down, .. } = event else {
                    unreachable!()
                };
                (scan, down)
            })
            .collect();
        assert_eq!(
            sequence,
            [(0x38, true), (0x0f, true), (0x0f, false), (0x38, false)]
        );
    }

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
        sender.send((0, position(20, 0), 0)).unwrap();
        sender.send((0, position(30, 0), 0)).unwrap();
        sender.send((3, position(30, 1), 0)).unwrap();
        sender.send((0, position(40, 0), 0)).unwrap();
        let mut following = None;
        assert_eq!(
            newest_motion(position(10, 0), &queued, &mut following),
            position(30, 0)
        );
        assert_eq!(following, Some((3, position(30, 1), 0)));
        assert_eq!(queued.try_recv().unwrap(), (0, position(40, 0), 0));
    }

    #[test]
    fn reads_clipboard_text_without_consuming_the_next_input_acknowledgement() {
        use std::io::Read;

        use super::super::control_wire::{clipboard_header, reply};

        let text = "Área de transferência\n🎯";
        let mut bytes = clipboard_header(text.len()).to_vec();
        bytes.extend_from_slice(text.as_bytes());
        bytes.extend_from_slice(&reply(42, 210, true));
        let mut stream = bytes.as_slice();
        assert!(matches!(
            read_feedback(|buffer| stream.read_exact(buffer), true).unwrap(),
            Feedback::Clipboard(value) if value == text
        ));
        assert!(matches!(
            read_feedback(|buffer| stream.read_exact(buffer), true).unwrap(),
            Feedback::Acknowledged(Reply {
                id: 42,
                apply_us: 210,
                applied: true,
                ..
            })
        ));
        assert!(stream.is_empty());
    }

    #[test]
    fn excludes_letterbox_and_clamps_drags() {
        let frame = (1920, 1080);
        assert!(normalized(POINT { x: 500, y: 20 }, (1000, 1000), frame, false, true).is_none());
        assert!(
            normalized(POINT { x: 500, y: 20 }, (1000, 1000), frame, true, true)
                .unwrap()
                .1
                < 70
        );
        let (x, y) =
            normalized(POINT { x: 500, y: 500 }, (1000, 1000), frame, false, true).unwrap();
        assert!((32768..32900).contains(&x));
        assert!((32768..32900).contains(&y));
    }

    #[test]
    fn smaller_remote_screen_stays_centered_and_ignores_margins_at_original_size() {
        let client = (1920, 1000);
        let frame = (1366, 768);
        assert_eq!(
            super::super::viewer_window::fit(client, frame, false),
            (277, 116, 1366, 768)
        );
        assert_eq!(
            normalized(POINT { x: 276, y: 116 }, client, frame, false, false),
            None
        );
        assert!(normalized(POINT { x: 277, y: 116 }, client, frame, false, false).is_some());
        assert!(normalized(POINT { x: 276, y: 116 }, client, frame, false, true).is_some());
    }

    #[test]
    fn visual_marker_requires_the_entire_patch() {
        let mut frame = Frame {
            desktop: (100, 100),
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
